"""Add the private assignment-search replay entry point to a scratch mirror."""

import argparse
from pathlib import Path


SIGNATURE = """pub(in crate::vrpddp) fn experiment(
    inst: &Instance,
    seed: u64,
    iterations: u64,
    end: Option<Instant>,
    safety: &Solution,
    initial: Option<&Solution>,
    at: &[u64],
    hook: &mut dyn FnMut(u64, &Solution) -> Option<Solution>,
) -> Result<IlsOutcome, String> {"""

SUPPORT = r'''
fn experiment_fingerprint<'a>(routes: impl IntoIterator<Item = &'a [usize]>) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for route in routes {
        for value in std::iter::once(route.len()).chain(route.iter().copied()) {
            for byte in (value as u64).to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
    }
    hash
}

fn experiment_state_hash(state: &State) -> u64 {
    experiment_fingerprint(
        state.routes.iter().filter(|r| !r.nodes.is_empty()).map(|r| r.nodes.as_slice()),
    )
}

fn experiment_cover_hash(cover: &Solution) -> u64 {
    experiment_fingerprint(cover.routes.iter().map(Vec::as_slice))
}

fn experiment_best(event: &str, outcome: &IlsOutcome, started: Instant) {
    eprintln!(
        "{{\"event\":\"{}\",\"iteration\":{},\"elapsed_us\":{},\"cost\":{},\"hash\":\"{:016x}\"}}",
        event, outcome.iterations, started.elapsed().as_micros(), outcome.best.cost,
        experiment_cover_hash(&outcome.best),
    );
}

#[allow(clippy::too_many_arguments)]
fn experiment_checkpoint(
    model: &Model,
    end: Option<Instant>,
    started: Instant,
    current: &mut State,
    current_score: &mut Score,
    search_best: &mut State,
    search_best_score: &mut Score,
    columns: &mut CheckedColumns<'_>,
    outcome: &mut IlsOutcome,
    hook: &mut dyn FnMut(u64, &Solution) -> Option<Solution>,
) -> bool {
    let previous_hash = experiment_state_hash(current);
    let previous_score = current_score.distance;
    let previous_feasible = current_score.feasible();
    let incumbent_hash = experiment_cover_hash(&outcome.best);
    let incumbent_cost = outcome.best.cost;
    experiment_best("prefix", outcome, started);
    let mut status = "noop";
    let mut adopted = false;
    if !expired(end) {
        if let Some(proposed) = hook(outcome.iterations, &outcome.best) {
            if expired(end) {
                status = "interrupted";
            } else {
                match State::from_solution(model, &proposed) {
                    Ok(Some(staged)) => {
                        let score = staged.score();
                        match staged.export(model) {
                            Ok(exported) if exported == proposed && !expired(end) => {
                                *current = staged;
                                *current_score = score;
                                if better_feasible(current_score, search_best_score) {
                                    search_best.clone_from(current);
                                    search_best_score.clone_from(current_score);
                                    outcome.trace.best_events.push((
                                        outcome.iterations, started.elapsed(), exported.cost,
                                    ));
                                    columns.add(&exported);
                                }
                                if exported.cost < outcome.best.cost {
                                    outcome.best = exported;
                                    outcome.improvements += 1;
                                }
                                status = "adopted";
                                adopted = true;
                            }
                            _ if expired(end) => status = "interrupted",
                            _ => status = "rejected",
                        }
                    }
                    _ if expired(end) => status = "interrupted",
                    _ => status = "rejected",
                }
            }
        } else if expired(end) {
            status = "interrupted";
        }
    } else {
        status = "interrupted";
    }
    let after_hash = experiment_state_hash(current);
    eprintln!(
        concat!(
            "{{\"event\":\"checkpoint\",\"iteration\":{},\"elapsed_us\":{},",
            "\"status\":\"{}\",\"before_hash\":\"{:016x}\",\"before_score\":{},",
            "\"after_hash\":\"{:016x}\",\"after_score\":{},\"before_feasible\":{},",
            "\"after_feasible\":{},\"before_best_hash\":\"{:016x}\",\"before_best_cost\":{},",
            "\"after_best_hash\":\"{:016x}\",\"after_best_cost\":{},\"rollback\":{}}}"
        ),
        outcome.iterations, started.elapsed().as_micros(), status, previous_hash, previous_score,
        after_hash, current_score.distance, previous_feasible, current_score.feasible(),
        incumbent_hash, incumbent_cost, experiment_cover_hash(&outcome.best), outcome.best.cost,
        !adopted
            && previous_hash == after_hash
            && previous_score == current_score.distance
            && previous_feasible == current_score.feasible()
            && incumbent_hash == experiment_cover_hash(&outcome.best)
            && incumbent_cost == outcome.best.cost,
    );
    if outcome.best.cost < incumbent_cost {
        experiment_best("best", outcome, started);
    }
    adopted
}
'''


def replace_once(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f"Unexpected controller source at {old!r}")
    return text.replace(old, new, 1)


def instrument(source):
    if SIGNATURE in source:
        return source
    original = source.split("fn run_controlled(", 1)[1].split("\nfn expired(", 1)[0]
    body = original.split("-> Result<IlsOutcome, String> {", 1)[1]
    first = body.index("    let mut offered = ")
    last = body.index("    let Some(mut local)", first)
    body = body[:first] + """    let model = Model::new(inst, IlsMode::Separate);
    let search = Local::new(&model, end);
""" + body[last:]
    body = replace_once(body, "let seeded = match offered", "let seeded = match initial")
    body = replace_once(
        body,
        "Some(warm) => State::from_solution(&model, warm)?,",
        """Some(warm) => Some(
            State::from_solution(&model, warm)?
                .ok_or("experiment initial cover does not fit the vehicle model")?,
        ),""",
    )
    body = replace_once(body, "\n    if !local.improve(", r'''
    if let Some(original) = initial {
        let checked = current.export(&model)?;
        if &checked != original {return Err("initial state mismatch".into());}
        eprintln!("{{\"event\":\"imported\",\"hash\":\"{:016x}\",\"cost\":{}}}",experiment_state_hash(&current),checked.cost);
    }
    if !local.improve(''')
    first = body.index("    let mut penalties =")
    last = body.index("    if search_best_score.feasible()", first)
    body = body[:first] + """    let mut penalties = PenaltyWindow::default();
    let mut history = LateAcceptance::new();
    let mut stagnation = Stagnation::new(RESTART_AFTER);
    let mut columns = CheckedColumns::new(inst, 0);
""" + body[last:]
    first = body.index("    let mut offered_cost")
    last = body.index("        let penalty =", first)
    body = body[:first] + r'''    experiment_best("best", &outcome, started);
    eprintln!(
        "{{\"event\":\"initial\",\"iteration\":0,\"elapsed_us\":{},\"hash\":\"{:016x}\",\"score\":{},\"feasible\":{},\"explicit\":{}}}",
        started.elapsed().as_micros(), experiment_state_hash(&current),
        current_score.distance, current_score.feasible(), initial.is_some(),
    );
    while outcome.iterations < iterations && !expired(end) {
        if stagnation.restart_due() {
            current.clone_from(&search_best);
            current_score.clone_from(&search_best_score);
            history.clear();
            outcome.trace.restarts += 1;
        }

''' + body[last:]
    body = replace_once(
        body,
        "        let improves_best =",
        "        let best_before = outcome.best.cost;\n        let improves_best =",
    )
    first = body.index("        } else if pool_limit != 0")
    last = body.index("        if history.accept", first)
    body = body[:first] + """        }
        if outcome.best.cost < best_before {
            experiment_best("best", &outcome, started);
        }

""" + body[last:]
    body = replace_once(
        body,
        "    let mut initial_score =",
        "    let initial_score =",
    )
    body = replace_once(
        body,
        "            outcome.accepted += 1;\n        }",
        """            outcome.accepted += 1;
        }
        if at.contains(&outcome.iterations) {
            experiment_checkpoint(
                &model, end, started, &mut current, &mut current_score,
                &mut search_best, &mut search_best_score, &mut columns, &mut outcome, hook,
            );
        }""",
    )
    patched = source + "\n#[allow(clippy::too_many_arguments)]\n" + SIGNATURE + body + SUPPORT + TESTS
    return instrument_initial(patched)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mirror", type=Path)
    mirror = parser.parse_args().mirror.resolve()
    if mirror == Path(__file__).resolve().parents[3]:
        parser.error("refusing to modify this checkout; pass a disposable source mirror")
    controller = mirror / "src/vrpddp/ils/controller.rs"
    source = controller.read_text()
    patched = instrument(source)
    if patched != source:
        controller.write_text(patched)


TESTS = r'''
#[cfg(test)]
mod experiment_tests {
    use super::*;

    fn fixture() -> Instance {
        Instance::new(
            3, vec![2, 2], vec![2, 2],
            vec![vec![0, 4, 5], vec![4, 10, 1], vec![5, 1, 10]],
        ).unwrap()
    }

    fn trajectory(a: &IlsOutcome, b: &IlsOutcome) {
        assert_eq!(a.best, b.best);
        assert_eq!(a.iterations, b.iterations);
        assert_eq!(a.accepted, b.accepted);
        assert_eq!(a.trace.attempted_moves, b.trace.attempted_moves);
        assert_eq!(a.trace.penalty_updates, b.trace.penalty_updates);
        let events = |r: &IlsOutcome| r.trace.best_events.iter()
            .map(|&(iteration, _, cost)| (iteration, cost)).collect::<Vec<_>>();
        assert_eq!(events(a), events(b));
    }

    #[test]
    fn noop_and_failed_import_preserve_reference_trajectory() {
        let inst = fixture();
        let safety = inst.fallback();
        let reference = run(&inst, IlsMode::Separate, 530, 501, None, &safety, 0).unwrap();
        let mut checkpoints = Vec::new();
        let replay = experiment(&inst, 530, 501, None, &safety, None, &[5, 10, 501],
            &mut |iteration, cover| {
                checkpoints.push(iteration);
                assert_eq!(inst.evaluate(&cover.routes).unwrap(), *cover);
                (iteration == 10).then(|| {
                    let mut broken = cover.clone();
                    broken.cost += 1;
                    broken
                })
            },
        ).unwrap();
        assert_eq!(checkpoints, [5, 10, 501]);
        trajectory(&reference, &replay);
    }

    #[test]
    fn checkpoint_commits_only_verified_and_in_time_imports() {
        let inst = fixture();
        let model = Model::new(&inst, IlsMode::Separate);
        let safety = inst.fallback();
        let alternate = inst.evaluate(&[vec![1, 4], vec![2, 3]]).unwrap();
        assert!(alternate.cost < safety.cost);
        for interrupt in [false, true] {
            let mut current = State::from_solution(&model, &safety).unwrap().unwrap();
            let mut current_score = current.score();
            let mut best = current.clone();
            let mut best_score = current_score.clone();
            let mut columns = CheckedColumns::new(&inst, 0);
            let mut outcome = run(&inst, IlsMode::Separate, 530, 0, None, &safety, 0).unwrap();
            let started = Instant::now();
            let end = interrupt.then(|| started + std::time::Duration::from_millis(100));
            let adopted = experiment_checkpoint(
                &model, end, started, &mut current, &mut current_score, &mut best,
                &mut best_score, &mut columns, &mut outcome,
                &mut |_, _| {
                    if let Some(end) = end {
                        while Instant::now() < end {
                            std::thread::yield_now();
                        }
                    }
                    Some(alternate.clone())
                },
            );
            let expected = if interrupt { &safety } else { &alternate };
            assert_eq!(adopted, !interrupt);
            assert_eq!(current.export(&model).unwrap(), *expected);
            assert_eq!(outcome.best, *expected);
        }
    }

    #[test]
    fn successful_import_resumes_budget_and_explicit_start_is_checked() {
        let inst = fixture();
        let safety = inst.fallback();
        let alternate = inst.evaluate(&[vec![1, 4], vec![2, 3]]).unwrap();
        let explicit = experiment(&inst, 530, 20, None, &safety, Some(&alternate), &[],
            &mut |_, _| unreachable!()).unwrap();
        assert!(explicit.trace.warm_started);
        assert!(explicit.best.cost <= alternate.cost);
        let resumed = experiment(&inst, 530, 20, None, &safety, None, &[5],
            &mut |_, _| Some(alternate.clone())).unwrap();
        assert_eq!(resumed.iterations, 20);
        assert!(resumed.best.cost <= alternate.cost);
    }
}
'''

def instrument_initial(source):
    start = source.index("fn run_controlled(")
    stop = source.index("\nfn expired(", start)
    body = source[start:stop].replace("fn run_controlled(", "fn run_observed(", 1)
    body = replace_once(body, "    profile: Option<Profile>,", """    profile: Option<Profile>,
    mut initial: Option<&mut InitialObservation<'_>>,""")
    body = replace_once(
        body,
        "    if iterations == 0 || expired(end) {",
        """    if (iterations == 0 && initial.is_none()) || expired(end) {
        if let Some(obs) = initial.as_deref_mut() {
            obs.expire_import();
        }""",
    )
    body = replace_once(body, "    let search = match neighborhood", """    let mut rng = Rng::new(seed);
    let staged = initial.as_deref_mut().and_then(|obs| {
        obs.rng_entry = Some(initial_rng_hash(&rng));
        obs.stage(&model, end, started, &mut outcome)
    });
    let search = match neighborhood""")
    body = replace_once(body, """    let mut rng = Rng::new(seed);
    let seeded = match offered {
        Some(warm) => State::from_solution(&model, warm)?,
        None => None,
    };""", """    let seeded = match (staged, offered) {
        (Some(staged), _) => Some(staged),
        (None, Some(warm)) => State::from_solution(&model, warm)?,
        (None, None) => None,
    };""")
    body = replace_once(body, "    let mut offered_cost = i128::MAX;", """    if let Some(obs) = initial.as_deref_mut() {
        obs.checkpoint("postinit", &current, &current_score, &outcome, &rng, started);
    }

    let mut offered_cost = i128::MAX;""")
    body = replace_once(body, """            outcome.accepted += 1;
        }
    }""", """            outcome.accepted += 1;
        }
        if let Some(obs) = initial.as_deref_mut() {
            obs.observe_incumbent(&outcome, started);
            if matches!(outcome.iterations, 50 | 500 | 2000) {
                obs.checkpoint("iteration", &current, &current_score, &outcome, &rng, started);
            }
        }
    }
    if let Some(obs) = initial.as_deref_mut() {
        obs.checkpoint("final", &current, &current_score, &outcome, &rng, started);
    }""")
    return source + "\n#[allow(clippy::too_many_arguments)]\n" + body + INITIAL_SUPPORT


INITIAL_SUPPORT = r'''
fn initial_rng_hash(rng: &Rng) -> u64 {
    rng.initial_words().into_iter().flat_map(u32::to_le_bytes)
        .fold(0xcbf29ce484222325_u64, |hash, byte|
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3))
}

fn initial_checked_state(
    model: &Model,
    solution: &Solution,
    interrupted: impl Fn() -> bool,
) -> Result<State, &'static str> {
    if interrupted() { return Err("expired"); }
    if solution.routes.len() > model.inst.n() { return Err("too_many_routes"); }
    for route in &solution.routes {
        if interrupted() { return Err("expired"); }
        if model.inst.route_cost(route).is_none() { return Err("invalid_route"); }
    }
    if model.inst.evaluate(&solution.routes).as_ref() != Ok(solution) {
        return Err("invalid_cover");
    }
    if interrupted() { return Err("expired"); }
    let state = State::from_solution(model, solution)
        .map_err(|_| "invalid_state")?.ok_or("invalid_state")?;
    if state.export(model).as_ref() != Ok(solution) { return Err("roundtrip_failed"); }
    if interrupted() { return Err("expired"); }
    Ok(state)
}

struct InitialObservation<'a> {
    offered: Option<&'a Solution>,
    offered_cost: Option<i64>,
    imported_cost: Option<i64>,
    status: &'static str,
    rng_entry: Option<u64>,
    rng_postinit: Option<u64>,
    checkpoints: Vec<String>,
    incumbent_events: Vec<(u64, u128, i64, u64)>,
    incumbent_cost: i64,
    imported_elapsed_us: Option<u128>,
    postinit_incumbent_cost: Option<i64>,
}

impl<'a> InitialObservation<'a> {
    fn new(safety: &Solution, offered: Option<&'a Solution>) -> Self {
        Self {
            offered, offered_cost: offered.map(|cover| cover.cost), imported_cost: None,
            status: "none", rng_entry: None, rng_postinit: None, checkpoints: Vec::new(),
            incumbent_events: vec![(0, 0, safety.cost, experiment_cover_hash(safety))],
            incumbent_cost: safety.cost, imported_elapsed_us: None, postinit_incumbent_cost: None,
        }
    }

    fn expire_import(&mut self) {
        if self.offered.is_some() { self.status = "expired"; }
    }

    fn stage(
        &mut self, model: &Model, end: Option<Instant>, started: Instant, outcome: &mut IlsOutcome,
    ) -> Option<State> {
        let solution = self.offered.take()?;
        match initial_checked_state(model, solution, || expired(end)) {
            Ok(state) => {
                self.status = "imported";
                self.imported_cost = Some(solution.cost);
                self.imported_elapsed_us = Some(started.elapsed().as_micros());
                if solution.cost < outcome.best.cost {
                    outcome.best.clone_from(solution);
                    outcome.pool.clone_from(&solution.routes);
                    outcome.improvements += 1;
                    self.observe_incumbent(outcome, started);
                }
                Some(state)
            }
            Err(status) => {
                self.status = status;
                None
            }
        }
    }

    fn observe_incumbent(&mut self, outcome: &IlsOutcome, started: Instant) {
        if outcome.best.cost < self.incumbent_cost {
            self.incumbent_cost = outcome.best.cost;
            self.incumbent_events.push((
                outcome.iterations, started.elapsed().as_micros(),
                outcome.best.cost, experiment_cover_hash(&outcome.best),
            ));
        }
    }

    fn checkpoint(
        &mut self, event: &str, state: &State, score: &Score,
        outcome: &IlsOutcome, rng: &Rng, started: Instant,
    ) {
        self.observe_incumbent(outcome, started);
        let rng_hash = initial_rng_hash(rng);
        if event == "postinit" {
            self.rng_postinit = Some(rng_hash);
            self.postinit_incumbent_cost = Some(outcome.best.cost);
        }
        // Retain vehicle slots so the fingerprint describes the actual current state.
        let routes: Vec<_> = state.routes.iter().map(|route| route.nodes.as_slice()).collect();
        self.checkpoints.push(format!(
            concat!(
                "{{\"event\":\"{}\",\"iteration\":{},\"elapsed_us\":{},\"rng\":\"{:016x}\",",
                "\"current\":{{\"cost\":{},\"feasible\":{},\"routes\":{:?},\"hash\":\"{:016x}\"}},",
                "\"best\":{{\"cost\":{},\"routes\":{:?},\"hash\":\"{:016x}\"}}}}"),
            event, outcome.iterations, started.elapsed().as_micros(), rng_hash,
            score.distance, score.feasible(), routes, experiment_fingerprint(routes.iter().copied()),
            outcome.best.cost, outcome.best.routes, experiment_cover_hash(&outcome.best),
        ));
    }

    fn json(&self, outcome: &IlsOutcome) -> String {
        let trace = &outcome.trace;
        let number = |value: Option<i64>| value.map_or("null".into(), |value| value.to_string());
        let hash = |value: Option<u64>| value.map_or("null".into(), |value| format!("\"{value:016x}\""));
        let first = self.imported_elapsed_us.map(|us| (0, us)).or_else(|| {
            trace.first_feasible.map(|(iteration, elapsed)| (iteration, elapsed.as_micros()))
        });
        let first = first.map_or("null".into(), |(iteration, us)| format!("[{iteration},{us}]"));
        let best_events: Vec<_> = trace.best_events.iter().map(|(iteration, elapsed, cost)| {
            format!("[{iteration},{},{cost}]", elapsed.as_micros())
        }).collect();
        let incumbent_events: Vec<_> = self.incumbent_events.iter()
            .map(|(i,t,c,h)| format!("[{i},{t},{c},\"{h:016x}\"]")).collect();
        let penalties: Vec<_> = trace.penalty_updates.iter()
            .map(|(i,p,n)| format!("[{i},{p},{n}]")).collect();
        format!(
            concat!(
                "{{\"iterations\":{},\"imported\":{},\"import_status\":\"{}\",",
                "\"before_import_cost\":{},\"after_import_cost\":{},\"postinit_incumbent_cost\":{},",
                "\"rng_entry\":{},\"rng_after_initialization\":{},\"first_feasible\":{},",
                "\"checkpoints\":[{}],\"best_events\":[{}],\"incumbent_events\":[{}],\"penalty_updates\":[{}],",
                "\"counters\":{{\"accepted\":{},\"improvements\":{},\"attempted_moves\":{:?},",
                "\"accepted_moves\":{:?},\"candidate_positions\":{},\"fragment_queries\":{},",
                "\"cached_fragments\":{},\"full_scans\":{},\"restricted_scans\":{},",
                "\"feasible_candidates\":{},\"restarts\":{}}}}}"),
            outcome.iterations, self.imported_cost.is_some(), self.status,
            number(self.offered_cost), number(self.imported_cost),
            number(self.postinit_incumbent_cost), hash(self.rng_entry), hash(self.rng_postinit),
            first, self.checkpoints.join(","), best_events.join(","), incumbent_events.join(","),
            penalties.join(","), outcome.accepted, outcome.improvements, trace.attempted_moves,
            trace.accepted_moves, trace.candidate_positions, trace.fragment_queries,
            trace.cached_fragments, trace.full_scans, trace.restricted_scans,
            trace.feasible_candidates, trace.restarts,
        )
    }
}

pub(in crate::vrpddp) fn initial_trial(
    inst: &Instance, safety: &Solution, offered: Option<&Solution>,
    seed: u64, iterations: u64, end: Option<Instant>,
) -> (Solution, String) {
    let mut obs = InitialObservation::new(safety, offered);
    match run_observed(inst, IlsMode::Separate, seed, iterations, end, safety, 0, None, None, None, Some(&mut obs)) {
        Ok(outcome) => {
            let report = obs.json(&outcome);
            (outcome.best, report)
        }
        Err(_) => {
            // The checked incumbent is independent of transient or unpublishable search state.
            let best = offered.filter(|cover| obs.imported_cost == Some(cover.cost) && cover.cost < safety.cost)
                .unwrap_or(safety).clone();
            (best, "{\"error\":\"controller_failed\"}".into())
        }
    }
}
#[cfg(test)]
mod initial_tests {
    use super::*;

    fn fixture() -> Instance {
        Instance::new(3, vec![2, 2], vec![2, 2],
            vec![vec![0, 4, 5], vec![4, 10, 1], vec![5, 1, 10]]).unwrap()
    }

    fn observed<'a>(
        inst: &Instance, safety: &Solution, obs: &mut InitialObservation<'a>, iterations: u64,
    ) -> IlsOutcome {
        run_observed(inst, IlsMode::Separate, 530, iterations, None,
            safety, 0, None, None, None, Some(obs)).unwrap()
    }

    #[test]
    fn initial_noop_keeps_native_random_trajectory() {
        let inst = fixture();
        let safety = inst.fallback();
        let native = run(&inst, IlsMode::Separate, 530, 2000, None, &safety, 0).unwrap();
        let mut obs = InitialObservation::new(&safety, None);
        let replay = observed(&inst, &safety, &mut obs, 2000);
        assert_eq!(native.best, replay.best);
        assert_eq!(native.accepted, replay.accepted);
        assert_eq!(native.improvements, replay.improvements);
        assert_eq!(native.trace.events, replay.trace.events);
        assert_eq!(native.trace.penalty_updates, replay.trace.penalty_updates);
        assert_eq!(native.trace.attempted_moves, replay.trace.attempted_moves);
        let events = |out: &IlsOutcome| out.trace.best_events.iter()
            .map(|(i, _, c)| (*i, *c)).collect::<Vec<_>>();
        assert_eq!(events(&native), events(&replay));
        assert_eq!(obs.checkpoints.len(), 5);
        for (checkpoint, i) in obs.checkpoints.iter().zip([0, 50, 500, 2000, 2000]) {
            assert!(checkpoint.contains(&format!("\"iteration\":{i},")));
        }
        assert_eq!(obs.rng_entry, Some(initial_rng_hash(&Rng::new(530))));
        assert_ne!(obs.rng_entry, obs.rng_postinit);
    }

    #[test]
    fn initial_explicit_streams_and_postinit_checkpoint() {
        let inst = fixture();
        let safety = inst.fallback();
        let alternate = inst.evaluate(&[vec![1, 4], vec![2, 3]]).unwrap();
        assert!(alternate.cost < safety.cost);
        let mut a = InitialObservation::new(&safety, Some(&alternate));
        let mut b = InitialObservation::new(&safety, Some(&safety));
        let a_out = observed(&inst, &safety, &mut a, 0);
        let b_out = observed(&inst, &safety, &mut b, 0);
        assert_eq!(a.rng_entry, b.rng_entry);
        assert_eq!(a.rng_postinit, b.rng_postinit);
        assert!(a.rng_postinit.is_some());
        assert_eq!(a_out.iterations, 0);
        assert_eq!(b_out.iterations, 0);
        assert_eq!(a.imported_cost, Some(alternate.cost));
        assert!(a_out.best.cost <= alternate.cost);
        assert!(a.checkpoints[0].contains("\"event\":\"postinit\""));
    }

    #[test]
    fn initial_import_rejects_invalid_or_expired_work() {
        let inst = fixture();
        let safety = inst.fallback();
        let model = Model::new(&inst, IlsMode::Separate);
        let alternate = inst.evaluate(&[vec![1, 4], vec![2, 3]]).unwrap();
        let too_many = inst.evaluate(&[vec![1, 3], vec![2], vec![4]]).unwrap();
        let mut bad_cost = alternate.clone();
        bad_cost.cost += 1;
        let mut bad_route = alternate.clone();
        bad_route.routes[0][0] = 0;
        for (cover, status) in [(&too_many, "too_many_routes"), (&bad_cost, "invalid_cover"),
            (&bad_route, "invalid_route")] {
            assert_eq!(initial_checked_state(&model, cover, || false).err(), Some(status));
            let mut obs = InitialObservation::new(&safety, Some(cover));
            let result = observed(&inst, &safety, &mut obs, 0);
            let mut baseline = InitialObservation::new(&safety, None);
            let reference = observed(&inst, &safety, &mut baseline, 0);
            assert_eq!(result.best, reference.best);
            assert_eq!(obs.rng_postinit, baseline.rng_postinit);
            assert!(!result.trace.warm_started);
        }
        for expiry in 1..=5 {
            let checks = std::cell::Cell::new(0);
            let result = initial_checked_state(&model, &alternate, || {
                checks.set(checks.get() + 1);
                checks.get() >= expiry
            });
            assert_eq!(result.err(), Some("expired"));
        }
        let (best, json) = initial_trial(&inst, &safety, Some(&alternate), 530, 2000, Some(Instant::now()));
        assert_eq!(best, safety);
        assert!(json.contains("\"import_status\":\"expired\""));
    }
}
'''


if __name__ == "__main__":
    main()
