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
    return source + "\n#[allow(clippy::too_many_arguments)]\n" + SIGNATURE + body + SUPPORT + TESTS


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

if __name__ == "__main__":
    main()
