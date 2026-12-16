//! Search controller following the iteration order of PyVRP 0.14.1.

use std::collections::BTreeSet;
use std::time::Instant;

use super::local::Local;
use super::rng::Rng;
use super::state::{Model, Score, State};
use super::{Exchange, IlsMode, IlsOutcome, IlsTrace};
use crate::vrpddp::warm::{construct, Profile};
use crate::vrpddp::{Instance, Route, Solution};

const MIN_PENALTY: f64 = 0.1;
const MAX_PENALTY: f64 = 100_000.0;
const INITIAL_PENALTY: f64 = MIN_PENALTY + (MAX_PENALTY - MIN_PENALTY) / 2.0;
const PENALTY_BATCH: u64 = 500;
const TARGET_FEASIBLE: f64 = 0.65;
const FEASIBILITY_TOLERANCE: f64 = 0.05;
const PENALTY_INCREASE: f64 = 1.50;
const PENALTY_DECREASE: f64 = 0.90;
const HISTORY_LENGTH: usize = 300;
const RESTART_AFTER: u64 = 150_000;

pub(in crate::vrpddp) fn run(
    inst: &Instance,
    mode: IlsMode,
    seed: u64,
    iterations: u64,
    end: Option<Instant>,
    safety: &Solution,
    pool_limit: usize,
) -> Result<IlsOutcome, String> {
    run_profile(inst, mode, seed, iterations, end, safety, pool_limit, None)
}

/// A positive neighbor count enables early load penalty calibration.
#[allow(clippy::too_many_arguments)]
pub(in crate::vrpddp) fn run_profile(
    inst: &Instance,
    mode: IlsMode,
    seed: u64,
    iterations: u64,
    end: Option<Instant>,
    safety: &Solution,
    pool_limit: usize,
    neighborhood: Option<usize>,
) -> Result<IlsOutcome, String> {
    run_controlled(
        inst,
        mode,
        seed,
        iterations,
        end,
        safety,
        pool_limit,
        neighborhood,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::vrpddp) fn run_elite(
    inst: &Instance,
    mode: IlsMode,
    seed: u64,
    iterations: u64,
    end: Option<Instant>,
    safety: &Solution,
    pool_limit: usize,
    warm: Option<&Solution>,
    exchange: Exchange,
) -> Result<IlsOutcome, String> {
    run_controlled(
        inst,
        mode,
        seed,
        iterations,
        end,
        safety,
        pool_limit,
        None,
        Some((warm, exchange)),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::vrpddp) fn run_warm(
    inst: &Instance,
    mode: IlsMode,
    seed: u64,
    iterations: u64,
    end: Option<Instant>,
    safety: &Solution,
    pool_limit: usize,
    warm: Option<&Solution>,
    exchange: Exchange,
    profile: Profile,
) -> Result<IlsOutcome, String> {
    run_controlled(
        inst,
        mode,
        seed,
        iterations,
        end,
        safety,
        pool_limit,
        None,
        Some((warm, exchange)),
        Some(profile),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_controlled(
    inst: &Instance,
    mode: IlsMode,
    seed: u64,
    iterations: u64,
    end: Option<Instant>,
    safety: &Solution,
    pool_limit: usize,
    neighborhood: Option<usize>,
    elite: Option<(Option<&Solution>, Exchange)>,
    profile: Option<Profile>,
) -> Result<IlsOutcome, String> {
    let started = Instant::now();
    let mut outcome = IlsOutcome {
        best: safety.clone(),
        pool: safety.routes.clone(),
        iterations: 0,
        accepted: 0,
        improvements: 0,
        trace: IlsTrace::default(),
    };
    if iterations == 0 || expired(end) {
        return Ok(outcome);
    }

    let mut offered = elite.as_ref().and_then(|(warm, _)| *warm);
    let constructed = profile.and_then(|p| {
        let counts = outcome.trace.warm.get_or_insert_with(Default::default);
        construct(
            inst,
            mode,
            p,
            seed,
            0,
            offered,
            end,
            counts,
            &mut outcome.best,
        )
    });
    if let Some(s) = constructed.as_ref() {
        offered = Some(s);
        outcome.pool.clone_from(&outcome.best.routes);
    }
    let model = Model::new(inst, mode);
    let search = match neighborhood.or(profile.map(|p| p.width)) {
        Some(limit) => Local::with_limit(&model, end, limit),
        None => Local::new(&model, end),
    };
    let Some(mut local) = search else {
        return Ok(outcome);
    };
    let mut rng = Rng::new(seed);
    let seeded = match offered {
        Some(warm) => State::from_solution(&model, warm)?,
        None => None,
    };
    outcome.trace.warm_started = seeded.is_some();
    let mut current = seeded
        .clone()
        .unwrap_or_else(|| State::random(&model, &mut rng));
    if !local.improve(
        &model,
        &mut current,
        MAX_PENALTY,
        true,
        &mut rng,
        end,
        &mut outcome.trace,
    ) {
        return Ok(outcome);
    }

    let mut initial_score = current.score();
    let mut current_score = initial_score.clone();
    let (mut search_best, mut search_best_score) = match seeded {
        Some(seed) => {
            let seed_score = seed.score();
            if better_feasible(&initial_score, &seed_score) {
                (current.clone(), initial_score.clone())
            } else {
                (seed, seed_score)
            }
        }
        None => (current.clone(), initial_score.clone()),
    };
    let mut candidate = current.clone();
    let mut penalties = PenaltyWindow::default();
    if neighborhood.is_some() {
        // Normalize a capacity violation to the distance scale of this input.
        let radius =
            (1..=inst.n()).map(|i| inst.dist(0, i) as f64).sum::<f64>() / inst.n().max(1) as f64;
        penalties.coefficient =
            (4.0 * radius / inst.capacity() as f64).clamp(MIN_PENALTY, MAX_PENALTY);
        penalties.batch = 64;
    }
    let mut history = LateAcceptance::new();
    let mut stagnation = Stagnation::new(profile.and_then(|p| p.restart).unwrap_or(RESTART_AFTER));
    let mut columns = CheckedColumns::new(inst, pool_limit);
    if search_best_score.feasible() {
        outcome.trace.first_feasible = Some((0, started.elapsed()));
        publish_best(
            &model,
            &search_best,
            &search_best_score,
            started,
            &mut columns,
            &mut outcome,
        )?;
    }

    let mut offered_cost = i128::MAX;
    while outcome.iterations < iterations && !expired(end) {
        if let Some((_, exchange)) = elite
            .as_ref()
            .filter(|(_, exchange)| exchange.due(outcome.iterations))
        {
            let offer = if search_best_score.distance < offered_cost {
                checked_solution(&model, &search_best, &search_best_score)?
            } else {
                None
            };
            let (sent, received) = exchange.share(offer);
            if sent {
                offered_cost = search_best_score.distance;
                outcome.trace.elite_offers += 1;
            }
            outcome.trace.elite_received += u64::from(received.is_some());
            let received = received.filter(|cover| {
                !expired(end)
                    && (!search_best_score.feasible()
                        || i128::from(cover.cost) < search_best_score.distance)
            });
            let imported = match received {
                Some(cover) => State::from_solution(&model, &cover)?,
                None => None,
            };
            if let Some(imported) = imported {
                current = imported;
                current_score = current.score();
                initial_score.clone_from(&current_score);
                search_best.clone_from(&current);
                search_best_score.clone_from(&current_score);
                // The peer already holds this cover.
                offered_cost = current_score.distance;
                history.clear();
                stagnation.observe(true);
                outcome.trace.elite_adoptions += 1;
                outcome
                    .trace
                    .first_feasible
                    .get_or_insert_with(|| (outcome.iterations, started.elapsed()));
                publish_best(
                    &model,
                    &search_best,
                    &search_best_score,
                    started,
                    &mut columns,
                    &mut outcome,
                )?;
            }
        }
        if stagnation.restart_due() {
            current.clone_from(&search_best);
            current_score.clone_from(&search_best_score);
            history.clear();
            outcome.trace.restarts += 1;
            if let Some(p) = profile.filter(|p| p.restart.is_some()) {
                let source = checked_solution(&model, &search_best, &search_best_score)?;
                let counters = outcome.trace.warm.as_mut().expect("warm counters");
                if let Some(plan) = construct(
                    inst,
                    mode,
                    p,
                    seed,
                    outcome.trace.restarts,
                    source.as_ref(),
                    end,
                    counters,
                    &mut outcome.best,
                ) {
                    if let Some(rebuilt) = State::from_solution(&model, &plan)? {
                        current = rebuilt;
                        current_score = current.score();
                        initial_score.clone_from(&current_score);
                        if better_feasible(&current_score, &search_best_score) {
                            search_best.clone_from(&current);
                            search_best_score.clone_from(&current_score);
                            publish_best(
                                &model,
                                &search_best,
                                &search_best_score,
                                started,
                                &mut columns,
                                &mut outcome,
                            )?;
                        }
                    }
                }
            }
        }

        let penalty = penalties.coefficient;
        candidate.clone_from(&current);
        if !local.improve(
            &model,
            &mut candidate,
            penalty,
            false,
            &mut rng,
            end,
            &mut outcome.trace,
        ) {
            break;
        }

        outcome.iterations += 1;
        let mut candidate_score = candidate.score();
        let feasible = candidate_score.feasible();
        if feasible {
            outcome.trace.feasible_candidates += 1;
            outcome
                .trace
                .first_feasible
                .get_or_insert_with(|| (outcome.iterations, started.elapsed()));
        }
        if let Some(feasible_in_batch) = penalties.register(feasible) {
            outcome.trace.penalty_updates.push((
                outcome.iterations,
                penalties.coefficient,
                feasible_in_batch,
            ));
        }

        let improves_best = better_feasible(&candidate_score, &search_best_score);
        stagnation.observe(improves_best);
        if improves_best {
            intensify_best(
                &mut search_best,
                &mut search_best_score,
                &mut candidate,
                &mut candidate_score,
                |candidate| {
                    local.improve(
                        &model,
                        candidate,
                        penalty,
                        true,
                        &mut rng,
                        end,
                        &mut outcome.trace,
                    )
                },
            );

            publish_best(
                &model,
                &search_best,
                &search_best_score,
                started,
                &mut columns,
                &mut outcome,
            )?;
        } else if pool_limit != 0 {
            if let Some(checked) = checked_solution(&model, &candidate, &candidate_score)? {
                columns.add(&checked);
            }
        }

        if history.accept(&current_score, &candidate_score, &initial_score, penalty) {
            std::mem::swap(&mut current, &mut candidate);
            current_score = candidate_score;
            outcome.accepted += 1;
        }
    }

    outcome.pool = columns.finish(&outcome.best);
    Ok(outcome)
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn better_feasible(candidate: &Score, best: &Score) -> bool {
    candidate.feasible() && (!best.feasible() || candidate.distance < best.distance)
}

fn intensify_best(
    best: &mut State,
    best_score: &mut Score,
    candidate: &mut State,
    candidate_score: &mut Score,
    improve: impl FnOnce(&mut State) -> bool,
) {
    best.clone_from(candidate);
    best_score.clone_from(candidate_score);
    if improve(candidate) {
        *candidate_score = candidate.score();
        // Late acceptance still considers a completed exhaustive candidate,
        // even if it acquired a load violation.
        if candidate_score.feasible() && candidate_score.distance <= best_score.distance {
            best.clone_from(candidate);
            best_score.clone_from(candidate_score);
        }
    } else {
        // A timed-out pass can leave an incomplete state.
        candidate.clone_from(best);
        candidate_score.clone_from(best_score);
    }
}

fn checked_solution(
    model: &Model,
    state: &State,
    score: &Score,
) -> Result<Option<Solution>, String> {
    if score.feasible() && i64::try_from(score.distance).is_ok() {
        state.export(model).map(Some)
    } else {
        Ok(None)
    }
}

fn publish_best(
    model: &Model,
    state: &State,
    score: &Score,
    started: Instant,
    columns: &mut CheckedColumns<'_>,
    outcome: &mut IlsOutcome,
) -> Result<(), String> {
    if let Some(checked) = checked_solution(model, state, score)? {
        outcome
            .trace
            .best_events
            .push((outcome.iterations, started.elapsed(), checked.cost));
        columns.add(&checked);
        if checked.cost < outcome.best.cost {
            outcome.best = checked;
            outcome.improvements += 1;
        }
    }
    Ok(())
}

struct PenaltyWindow {
    batch: u64,
    coefficient: f64,
    registered: u64,
    feasible: u64,
}

impl Default for PenaltyWindow {
    fn default() -> Self {
        Self {
            coefficient: INITIAL_PENALTY,
            batch: PENALTY_BATCH,
            registered: 0,
            feasible: 0,
        }
    }
}

impl PenaltyWindow {
    fn register(&mut self, feasible: bool) -> Option<u64> {
        self.registered += 1;
        self.feasible += u64::from(feasible);
        if self.registered < self.batch {
            return None;
        }

        self.registered = 0;
        let feasible = std::mem::take(&mut self.feasible);
        // Preserve the pinned controller's floating-point subtraction at the
        // tolerance boundaries.
        let difference = TARGET_FEASIBLE - feasible as f64 / self.batch as f64;
        if difference.abs() >= FEASIBILITY_TOLERANCE {
            let factor = if difference > 0.0 {
                PENALTY_INCREASE
            } else {
                PENALTY_DECREASE
            };
            self.coefficient = (self.coefficient * factor).clamp(MIN_PENALTY, MAX_PENALTY);
        }
        Some(feasible)
    }
}

struct LateAcceptance {
    slots: Vec<Option<Score>>,
    next: usize,
}

impl LateAcceptance {
    fn new() -> Self {
        Self {
            slots: vec![None; HISTORY_LENGTH],
            next: 0,
        }
    }

    fn clear(&mut self) {
        self.slots.fill(None);
        self.next = 0;
    }

    fn accept(
        &mut self,
        current: &Score,
        candidate: &Score,
        initial: &Score,
        penalty: f64,
    ) -> bool {
        let slot = &mut self.slots[self.next];
        let historical_cost = slot.as_ref().unwrap_or(initial).penalized(penalty);
        let candidate_cost = candidate.penalized(penalty);
        let current_cost = current.penalized(penalty);
        let accepted = candidate_cost < historical_cost || candidate_cost < current_cost;
        let (result, result_cost) = if accepted {
            (candidate, candidate_cost)
        } else {
            (current, current_cost)
        };
        if slot.is_none() || result_cost < historical_cost {
            *slot = Some(result.clone());
        }
        self.next = (self.next + 1) % self.slots.len();
        accepted
    }
}

struct Stagnation {
    since_improvement: u64,
    limit: u64,
}

impl Stagnation {
    fn new(limit: u64) -> Self {
        Self {
            since_improvement: 0,
            limit,
        }
    }

    fn restart_due(&mut self) -> bool {
        if self.since_improvement < self.limit {
            return false;
        }
        self.since_improvement = 0;
        true
    }

    fn observe(&mut self, improved: bool) {
        self.since_improvement = if improved {
            0
        } else {
            self.since_improvement + 1
        };
    }
}

struct CheckedColumns<'a> {
    inst: &'a Instance,
    limit: usize,
    columns: BTreeSet<(i128, Route)>,
}

impl<'a> CheckedColumns<'a> {
    fn new(inst: &'a Instance, limit: usize) -> Self {
        Self {
            inst,
            limit,
            columns: BTreeSet::new(),
        }
    }

    fn add(&mut self, checked: &Solution) {
        if self.limit == 0 {
            return;
        }

        for route in &checked.routes {
            if let Some(cost) = self.inst.route_cost(route) {
                let individual_cost: i128 = route
                    .iter()
                    .map(|&node| {
                        i128::from(self.inst.dist(0, node)) + i128::from(self.inst.dist(node, 0))
                    })
                    .sum();
                self.columns
                    .insert((i128::from(cost) - individual_cost, route.clone()));
                if self.columns.len() > self.limit {
                    self.columns.pop_last();
                }
            }
        }
    }

    fn finish(self, best: &Solution) -> Vec<Route> {
        let mut pool = best.routes.clone();
        let pinned: BTreeSet<_> = best.routes.iter().collect();
        pool.extend(
            self.columns
                .into_iter()
                .map(|(_, route)| route)
                .filter(|route| !pinned.contains(route)),
        );
        pool
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(window: &mut PenaltyWindow, feasible: u64) {
        for index in 0..PENALTY_BATCH {
            assert_eq!(
                window.register(index < feasible),
                (index + 1 == PENALTY_BATCH).then_some(feasible)
            );
        }
    }

    #[test]
    fn penalties_update_only_after_a_complete_batch() {
        let mut window = PenaltyWindow::default();
        assert_eq!(window.coefficient.to_bits(), 0x40e8_6a01_9999_9999);

        for _ in 0..499 {
            assert_eq!(window.register(true), None);
            assert_eq!(window.coefficient, INITIAL_PENALTY);
        }
        assert_eq!(window.register(true), Some(500));
        assert_eq!(window.coefficient, INITIAL_PENALTY * 0.9);
        assert_eq!(window.register(false), None);
        assert_eq!((window.registered, window.feasible), (1, 0));
    }

    #[test]
    fn penalty_tolerance_matches_the_pinned_floating_point_boundaries() {
        for (feasible, factor) in [
            (299, 1.5),
            (300, 1.5),
            (301, 1.0),
            (325, 1.0),
            (349, 1.0),
            (350, 1.0),
            (351, 0.9),
        ] {
            let mut window = PenaltyWindow::default();
            batch(&mut window, feasible);
            assert_eq!(window.coefficient, INITIAL_PENALTY * factor, "{feasible}");
        }
    }

    #[test]
    fn penalties_can_oscillate_and_clip_at_both_bounds() {
        let mut window = PenaltyWindow::default();
        batch(&mut window, 0);
        assert_eq!(window.coefficient, INITIAL_PENALTY * 1.5);
        batch(&mut window, 500);
        assert_eq!(window.coefficient, INITIAL_PENALTY * 1.5 * 0.9);
        for _ in 0..10 {
            batch(&mut window, 0);
        }
        assert_eq!(window.coefficient, MAX_PENALTY);
        for _ in 0..140 {
            batch(&mut window, 500);
        }
        assert_eq!(window.coefficient, MIN_PENALTY);
    }

    fn cost(distance: i128) -> Score {
        Score::for_test(distance, &[])
    }

    #[test]
    fn acceptance_uses_strict_improvement_against_either_cost() {
        let mut history = LateAcceptance::new();
        // A tie with current and initial fills the empty slot with current.
        assert!(!history.accept(&cost(10), &cost(10), &cost(10), 1.0));
        assert_eq!(history.slots[0].as_ref().unwrap().distance, 10);
        // Better than current is sufficient even when worse than history.
        assert!(history.accept(&cost(12), &cost(11), &cost(10), 1.0));
        // Better than history is sufficient even when worse than current.
        assert!(history.accept(&cost(8), &cost(9), &cost(10), 1.0));
        assert_eq!(history.slots[2].as_ref().unwrap().distance, 9);
    }

    #[test]
    fn history_rescores_raw_route_excess() {
        let mut history = LateAcceptance::new();
        let historical = Score::for_test(3, &[2]);
        let initial = cost(5);
        history.slots[0] = Some(historical.clone());
        history.slots[1] = Some(historical);
        assert!(!history.accept(&cost(9), &cost(9), &initial, 1.0));
        assert!(history.accept(&cost(9), &cost(9), &initial, 5.0));
        assert_eq!(history.slots[1].as_ref().unwrap().distance, 9);
    }

    #[test]
    fn history_keeps_better_slots_while_wrapping_and_can_reset() {
        let mut history = LateAcceptance::new();
        let initial = cost(10);
        for _ in 0..HISTORY_LENGTH {
            assert!(!history.accept(&cost(7), &cost(11), &initial, 1.0));
        }
        assert_eq!(history.next, 0);
        for _ in 0..HISTORY_LENGTH {
            assert!(history.accept(&cost(9), &cost(8), &initial, 1.0));
        }
        assert_eq!(history.next, 0);
        assert!(history
            .slots
            .iter()
            .all(|slot| slot.as_ref().unwrap().distance == 7));

        assert!(!history.accept(&cost(9), &cost(9), &initial, 1.0));
        assert_eq!(history.slots[0].as_ref().unwrap().distance, 7);
        assert!(history.accept(&cost(9), &cost(6), &initial, 1.0));
        assert_eq!(history.slots[1].as_ref().unwrap().distance, 6);
        history.clear();
        assert_eq!(history.next, 0);
        assert!(history.slots.iter().all(Option::is_none));
        assert!(history.accept(&cost(9), &cost(9), &initial, 1.0));
    }

    #[test]
    fn best_improvement_can_coincide_with_a_deferred_penalty_update() {
        let mut penalties = PenaltyWindow::default();
        for _ in 0..499 {
            assert_eq!(penalties.register(true), None);
        }
        let penalty_snapshot = penalties.coefficient;
        let restricted = cost(98_500);
        assert_eq!(penalties.register(restricted.feasible()), Some(500));
        assert!(better_feasible(&restricted, &cost(150_000)));

        let current = Score::for_test(0, &[2]);
        let after_exhaustive = Score::for_test(48_000, &[1]);
        assert!(LateAcceptance::new().accept(
            &current,
            &after_exhaustive,
            &current,
            penalty_snapshot,
        ));
        assert!(!LateAcceptance::new().accept(
            &current,
            &after_exhaustive,
            &current,
            penalties.coefficient,
        ));
    }

    #[test]
    fn stagnation_restarts_at_the_threshold_and_resets_on_new_best() {
        let mut stagnation = Stagnation::new(2);
        assert!(!stagnation.restart_due());
        stagnation.observe(false);
        assert!(!stagnation.restart_due());
        stagnation.observe(true);
        stagnation.observe(false);
        assert!(!stagnation.restart_due());
        stagnation.observe(false);
        assert!(stagnation.restart_due());
        assert!(!stagnation.restart_due());
        stagnation.observe(false);
        stagnation.observe(false);
        assert!(stagnation.restart_due());
    }

    fn fixture() -> Instance {
        Instance::new(
            3,
            vec![2, 2],
            vec![2, 2],
            vec![vec![0, 4, 5], vec![4, 0, 1], vec![5, 1, 0]],
        )
        .unwrap()
    }

    #[test]
    fn exhaustive_pass_keeps_the_first_feasible_incumbent_on_overload_or_timeout() {
        let inst = fixture();
        let model = Model::new(&inst, IlsMode::Joint);
        let overloaded = State::new(&model, vec![vec![1, 2]]);
        let feasible = State::new(&model, vec![vec![1], vec![2]]);

        for completed in [true, false] {
            let mut incumbent = overloaded.clone();
            let mut incumbent_score = incumbent.score();
            let mut candidate = feasible.clone();
            let mut candidate_score = candidate.score();
            assert!(better_feasible(&candidate_score, &incumbent_score));
            intensify_best(
                &mut incumbent,
                &mut incumbent_score,
                &mut candidate,
                &mut candidate_score,
                |state| {
                    if completed {
                        state.clone_from(&overloaded);
                    } else {
                        *state = State::new(&model, vec![vec![1]]);
                    }
                    completed
                },
            );
            assert_eq!(incumbent.export(&model).unwrap(), inst.fallback());
            assert!(incumbent_score.feasible());
            assert_eq!(candidate_score.feasible(), !completed);
            if !completed {
                assert_eq!(candidate.export(&model).unwrap(), inst.fallback());
            }
        }
    }

    #[test]
    fn checked_publication_skips_unrepresentable_objectives() {
        let inst = Instance::new(
            2,
            vec![1, 1],
            vec![1, 1],
            vec![vec![0, 1, 1], vec![1, 0, i64::MAX], vec![1, i64::MAX, 0]],
        )
        .unwrap();
        let model = Model::new(&inst, IlsMode::Joint);
        let state = State::new(&model, vec![vec![1, 2]]);
        let score = state.score();
        assert!(score.feasible());
        assert!(score.distance > i128::from(i64::MAX));
        assert!(checked_solution(&model, &state, &score).unwrap().is_none());
    }

    #[test]
    fn no_work_returns_the_checked_safety_cover() {
        let inst = fixture();
        let safety = inst.evaluate(&inst.fallback().routes).unwrap();
        for (iterations, end) in [(0, None), (500, Some(Instant::now()))] {
            let result = run(&inst, IlsMode::Joint, 13, iterations, end, &safety, 7).unwrap();
            assert_eq!(result.best, safety);
            assert_eq!(result.pool, safety.routes);
            assert_eq!(result.iterations, 0);
            assert_eq!(result.trace.first_feasible, None);
        }
    }

    #[test]
    fn infeasible_initialization_keeps_the_checked_safety_cover() {
        let inst = Instance::new(
            3,
            vec![2, 2],
            vec![2, 2],
            vec![
                vec![0, 1_000_000, 1_000_000],
                vec![1_000_000, 0, 1],
                vec![1_000_000, 1, 0],
            ],
        )
        .unwrap();
        let safety = inst.fallback();
        let result = run(&inst, IlsMode::Joint, 13, 1, None, &safety, 7).unwrap();
        assert_ne!(
            result.trace.first_feasible.map(|(iteration, _)| iteration),
            Some(0)
        );
        assert_eq!(result.best, safety);
        assert!(result
            .pool
            .iter()
            .all(|route| inst.route_cost(route).is_some()));
    }

    #[test]
    fn checked_safety_cover_leaves_the_reference_trajectory_unchanged() {
        let inst = Instance::new(
            3,
            vec![2, 2],
            vec![2, 2],
            vec![vec![0, 4, 5], vec![4, 10, 1], vec![5, 1, 10]],
        )
        .unwrap();
        let fallback = inst.fallback();
        let warm = inst.evaluate(&[vec![1, 4], vec![2, 3]]).unwrap();
        assert!(warm.cost < fallback.cost);
        let a = run(&inst, IlsMode::Joint, 71, 501, None, &fallback, 0).unwrap();
        let b = run(&inst, IlsMode::Joint, 71, 501, None, &warm, 0).unwrap();
        assert_eq!(a.best, fallback);
        assert_eq!(b.best, warm);
        assert_eq!(a.accepted, b.accepted);
        assert_eq!(a.trace.attempted_moves, b.trace.attempted_moves);
        assert_eq!(a.trace.penalty_updates, b.trace.penalty_updates);
        assert_eq!(a.trace.penalty_updates.len(), 1);
        assert_eq!(a.trace.penalty_updates[0].0, 500);
    }

    #[test]
    fn fixed_seed_and_work_budget_replay_from_the_same_initial_state() {
        let inst = fixture();
        let safety = inst.fallback();
        for mode in [IlsMode::Joint, IlsMode::Separate] {
            let a = run(&inst, mode, 71, 25, None, &safety, 5).unwrap();
            let b = run(&inst, mode, 71, 25, None, &safety, 5).unwrap();
            assert_eq!(a.best, inst.evaluate(&a.best.routes).unwrap());
            assert_eq!(a.best, b.best);
            assert_eq!(a.pool, b.pool);
            assert_eq!(a.iterations, 25);
            assert_eq!(a.iterations, b.iterations);
            assert_eq!(a.accepted, b.accepted);
            assert_eq!(
                a.trace.first_feasible.map(|(iteration, _)| iteration),
                b.trace.first_feasible.map(|(iteration, _)| iteration),
            );
            assert!(a.pool.iter().all(|route| inst.route_cost(route).is_some()));
        }
    }
}
