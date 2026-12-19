"""Add a benchmark-only intervention to a copy of the original ILS loop."""
HEADER = """
pub(in crate::vrpddp) fn run_stalled(
    inst: &Instance, seed: u64, iterations: u64, end: Option<Instant>,
    safety: &Solution, policy: &mut crate::vrpddp::assignment::stagnation::Policy,
) -> Result<IlsOutcome, String> {
    let mode = IlsMode::Separate;
    let pool_limit: usize = 0;
    let neighborhood: Option<usize> = None;
    let elite: Option<(Option<&Solution>, Exchange)> = None;
    let profile: Option<Profile> = None;
"""
HOOK = """
        if outcome.iterations % 128 == 0 && !expired(end) {
            let last = outcome.trace.best_events.last().map_or(0, |event| event.0);
            let cover = checked_solution(&model, &current, &current_score)?;
            if let Some((child, deadline)) = policy.offer(inst, outcome.iterations, last,
                                                          &outcome.best, cover, end) {
                let staged = State::from_solution(&model, &child)?
                    .ok_or_else(|| "unrepresentable child".to_string())?;
                if staged.export(&model)? != child {
                    return Err("offspring failed round trip".into());
                }
                if !expired(deadline) {
                    policy.adopted();
                    current = staged;
                    current_score = current.score();
                    initial_score.clone_from(&current_score);
                    history.clear();
                    stagnation.observe(true);
                    if better_feasible(&current_score, &search_best_score) {
                        search_best.clone_from(&current);
                        search_best_score.clone_from(&current_score);
                        publish_best(&model, &search_best, &search_best_score, started,
                                     &mut columns, &mut outcome)?;
                    }
                }
            }
        }
"""


def _between(text, start, stop):
    if text.count(start) != 1:
        raise ValueError(f"Unexpected controller source at {start!r}. Review intervention point.")
    rest = text.split(start, 1)[1]
    if stop not in rest:
        raise ValueError(f"Unexpected controller source at {stop!r}. Review intervention point.")
    return rest.split(stop, 1)[0]


def stalled(source):
    body = _between(source, "fn run_controlled(", "\nfn expired(")
    signature = "-> Result<IlsOutcome, String> {"
    if body.count(signature) != 1:
        raise ValueError(f"Unexpected controller source at {signature!r}. Review intervention point.")
    body = body.split(signature, 1)[1]
    anchor = "    }\n\n    outcome.pool = columns.finish"
    if body.count(anchor) != 1:
        raise ValueError("Unexpected ILS loop. Review intervention point.")
    return HEADER + body.replace(anchor, HOOK + anchor)
