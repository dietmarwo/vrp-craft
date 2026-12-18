//! Construct and retain complete alternatives to a frozen set of routes.
use super::{
    packing,
    repair::{self, Work},
    starts::{self, Start},
};
use crate::vrpddp::{Instance, Route, Solution};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, HashSet},
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

fn fingerprint<T: Hash>(v: &T) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

#[derive(Clone)]
struct Package {
    start: Start,
    routes: Vec<Route>,
    pre_routes: Vec<Route>,
    pre: i64,
    gain: i64,
    trace: String,
}
impl Package {
    fn json(&self) -> String {
        let s = &self.start;
        format!(
            r#"{{"hash":{},"slots":{:?},"from":{},"to":{},"block":{:?},"displaced":{:?},"receiver":{:?},"donor":{:?},"routes":{:?},"pre_routes":{:?},"pre":{},"gain":{},"trace":{:?}}}"#,
            fingerprint(s),
            s.window,
            s.from,
            s.to,
            s.block,
            s.displaced,
            s.receiver,
            s.donor,
            self.routes,
            self.pre_routes,
            self.pre,
            self.gain,
            self.trace
        )
    }
}

fn price(inst: &Instance, rs: &[Route]) -> Option<i64> {
    rs.iter()
        .filter(|r| !r.is_empty())
        .try_fold(0_i64, |z, r| z.checked_add(inst.route_cost(r)?))
}

// A single best relocation per edited route. Never move or split the seed block.
fn polish(
    inst: &Instance,
    base: &[Route],
    s: &Start,
    arm: &str,
    rs: &mut [Route],
    editable: Option<&[usize]>,
    w: &mut Work,
) -> Option<i64> {
    for (&slot, r) in s.window.iter().zip(rs.iter_mut()) {
        if r.len() < 2 || *r == base[slot] || (arm == "f" && slot == s.to) {
            continue;
        }
        let mut best = inst.route_cost(r)?;
        let mut next = None;
        let mut q = r.clone();
        for i in 0..r.len() {
            let id = r[i];
            if s.block.contains(&id) || editable.is_some_and(|ids| !ids.contains(&id)) {
                continue;
            }
            q.remove(i);
            for j in 0..r.len() {
                if i == j
                    || (slot == s.to
                        && j > 0
                        && j < q.len()
                        && s.block.contains(&q[j - 1])
                        && s.block.contains(&q[j]))
                {
                    continue;
                }
                if w.end.is_some_and(|t| Instant::now() >= t)
                    || (w.max_eval > 0 && w.evaluations >= w.max_eval)
                {
                    w.stopped = true;
                    return None;
                }
                q.insert(j, id);
                w.evaluations += 1;
                if let Some(cost) = inst.route_cost(&q) {
                    if cost < best {
                        best = cost;
                        next = Some(q.clone());
                    }
                }
                q.remove(j);
            }
            q.insert(i, id);
        }
        if let Some(t) = next {
            *r = t;
        }
    }
    price(inst, rs)
}

fn assemble(
    inst: &Instance,
    base: &Solution,
    packs: &[Package],
    indices: &[usize],
    end: Option<Instant>,
) -> Option<Solution> {
    let mut slots = base.routes.clone();
    let mut used = vec![false; slots.len()];
    let mut target = base.cost;
    for &ix in indices {
        let p = packs.get(ix)?;
        if p.gain <= 0 || p.routes.len() != p.start.window.len() {
            return None;
        }
        target = target.checked_sub(p.gain)?;
        for (&slot, r) in p.start.window.iter().zip(&p.routes) {
            if std::mem::replace(used.get_mut(slot)?, true) {
                return None;
            }
            slots[slot] = r.clone();
        }
    }
    slots.retain(|r| !r.is_empty());
    let out = inst.evaluate(&slots).ok()?;
    (out.cost == target && out.cost <= base.cost && super::valid(end)).then_some(out)
}

pub(super) fn oracle(inst: &Instance, base: &Solution, arm: &str, slots: &[usize], ids: &[usize]) {
    let (_, starts, _) = starts::generate(inst, &base.routes, None);
    let mut seen = HashSet::new();
    let mut output = base.routes.clone();
    let mut best = base.cost;
    let mut w = Work::default();
    let mut closures = 0;
    let mut unclosed_starts = 0;
    let mut rejected_starts = 0;
    let mut duplicate_starts = 0;
    for mut s in starts {
        if !slots.contains(&s.from)
            || !slots.contains(&s.to)
            || !s.block.iter().chain(&s.displaced).all(|i| ids.contains(i))
        {
            rejected_starts += 1;
            continue;
        }
        s.window = slots.to_vec();
        if !seen.insert(s.clone()) {
            duplicate_starts += 1;
            continue;
        }
        let previous_closures = closures;
        repair::repair_restricted(
            inst,
            &base.routes,
            &s,
            arm,
            &mut w,
            Some(ids),
            |mut rs, _, _, work| {
                if polish(inst, &base.routes, &s, arm, &mut rs, Some(ids), work).is_none() {
                    return;
                }
                closures += 1;
                let mut sol = base.routes.clone();
                for (&idx, r) in slots.iter().zip(rs) {
                    sol[idx] = r;
                }
                let valid: Vec<_> = sol.iter().filter(|r| !r.is_empty()).cloned().collect();
                let cost = inst.evaluate(&valid).expect("invalid closure").cost;
                if cost < best {
                    best = cost;
                    output = sol;
                }
            },
        );
        unclosed_starts += usize::from(closures == previous_closures);
    }
    println!(
        concat!(
            r#"{{"routes":{:?},"cost":{},"starts":{},"closures":{},"stats":{{"#,
            r#""unclosed_starts":{},"out_of_domain_starts":{},"duplicate_starts":{},"evaluations":{},"states":{},"edits":{},"duplicate_states":{},"cap_hits":{}}}}}"#,
        ),
        output,
        best,
        seen.len(),
        closures,
        unclosed_starts,
        rejected_starts,
        duplicate_starts,
        w.evaluations,
        w.states,
        w.edits,
        w.duplicates,
        w.caps,
    );
}

pub(super) fn run(
    inst: &Instance,
    base: &Solution,
    arm: &str,
    ms: u64,
    max_eval: usize,
    max_states: usize,
    prefix: usize,
) {
    assert!(matches!(arm, "j" | "l" | "f"));
    let begin = Instant::now();
    let cutoff = |pct: u64| (ms != 0).then(|| begin + Duration::from_micros(ms * 10 * pct));
    let (windows, mut stream, setup_cut) = starts::generate(inst, &base.routes, cutoff(10));
    if arm == "l" {
        stream.retain(|s| s.block.len() == 1 && s.displaced.len() <= 1);
    }
    let setup = begin.elapsed().as_micros();
    let available = stream.len();
    let mut work = Work {
        max_eval,
        max_states,
        end: cutoff(90),
        ..Default::default()
    };
    let mut pool = BTreeMap::<Vec<usize>, Package>::new();
    let mut hashes = Vec::new();
    let mut closures = 0usize;
    let mut improved = HashSet::new();
    let mut misses = 0;
    let mut attempts = 0;
    let mut raw_wins = 0;
    let mut winner_before = 0;
    let mut truncated = false;
    for s in &stream {
        // A just-completed start may have consumed exactly the last unit.
        if (max_states != 0 && work.states >= max_states)
            || (max_eval != 0 && work.evaluations >= max_eval)
        {
            work.stopped = true;
            break;
        }
        if (prefix > 0 && hashes.len() >= prefix) || !super::valid(work.end) {
            break;
        }
        let original = s
            .window
            .iter()
            .map(|&slot| inst.route_cost(&base.routes[slot]).unwrap())
            .sum::<i64>();
        let old = closures;
        attempts += 1;
        repair::repair(
            inst,
            &base.routes,
            s,
            arm,
            &mut work,
            |mut rs, pre, trace, w| {
                closures += 1;
                let pre_routes = rs.clone();
                let Some(cost) = polish(inst, &base.routes, s, arm, &mut rs, None, w) else {
                    return;
                };
                if pre < original {
                    winner_before += 1
                }
                if cost >= original || !super::valid(w.end) {
                    return;
                }
                raw_wins += 1;
                if improved.len() >= 65536 {
                    truncated = true;
                    w.stopped = true;
                    return;
                }
                improved.insert(fingerprint(&(&s.window, &rs)));
                let gain = original - cost;
                if pool
                    .get(&s.window)
                    .is_none_or(|p| gain > p.gain || (gain == p.gain && rs < p.routes))
                {
                    pool.insert(
                        s.window.clone(),
                        Package {
                            start: s.clone(),
                            routes: rs,
                            pre_routes,
                            pre,
                            gain,
                            trace,
                        },
                    );
                }
            },
        );
        if work.stopped {
            break;
        }
        hashes.push(fingerprint(s));
        if old == closures {
            misses += 1
        }
    }
    let generation = begin.elapsed().as_micros();
    let mut packs: Vec<Package> = pool.into_values().collect();
    packs.sort_by(|a, b| {
        b.gain
            .cmp(&a.gain)
            .then(a.start.window.cmp(&b.start.window))
    });
    packs.truncate(128);
    let items: Vec<_> = packs
        .iter()
        .map(|p| (p.start.window.clone(), p.gain))
        .collect();
    let pick = packing::pack(&items, cutoff(95), 20000);
    let packing_us = begin.elapsed().as_micros() - generation;
    let out = assemble(inst, base, &packs, &pick.chosen, cutoff(100));
    let fallback = out.is_none();
    let answer = out.as_ref().unwrap_or(base);
    let chosen = if fallback { &[][..] } else { &pick.chosen[..] };
    let elapsed = begin.elapsed().as_micros();
    let distance = super::search::distance(base, answer);
    let packages = packs
        .iter()
        .map(Package::json)
        .collect::<Vec<_>>()
        .join(",");
    let details = format!(
        r#"{{"windows":{windows:?},"hashes":{hashes:?},"available":{available},"attempts":{attempts},"setup_cut":{setup_cut},"unique_cap":{truncated},"setup_us":{setup},"generation_us":{},"packing_us":{packing_us},"evaluations":{},"states":{},"edits":{},"duplicates":{},"caps":{},"stopped":{},"misses":{misses},"closures":{closures},"raw_wins":{raw_wins},"before_wins":{winner_before},"unique_wins":{},"packages":[{packages}],"chosen":{chosen:?},"best":{},"greedy":{},"nodes":{},"proved":{}}}"#,
        generation - setup,
        work.evaluations,
        work.states,
        work.edits,
        work.duplicates,
        work.caps,
        work.stopped,
        improved.len(),
        pick.best,
        pick.greedy,
        pick.nodes,
        pick.proved
    );
    println!(
        r#"{{"cost":{},"routes":{:?},"completed":{},"fallback":{fallback},"us":{elapsed},"distance":{distance},"detail":{details}}}"#,
        answer.cost,
        answer.routes,
        hashes.len()
    );
}

// Retrospective diagnostic. Re-run a precise J seed with its receiver fixed.
pub(super) fn frozen(inst: &Instance, base: &Solution, hash: u64) {
    let (_, stream, _) = starts::generate(inst, &base.routes, None);
    let s = stream
        .iter()
        .find(|s| fingerprint(*s) == hash)
        .expect("unknown transfer");
    let mut w = Work::default();
    let mut closures = 0;
    let mut best = None;
    repair::repair(inst, &base.routes, s, "f", &mut w, |mut rs, _, _, work| {
        assert_eq!(
            rs[s.window.iter().position(|&i| i == s.to).unwrap()],
            s.receiver
        );
        if let Some(cost) = polish(inst, &base.routes, s, "f", &mut rs, None, work) {
            closures += 1;
            best = Some(best.map_or(cost, |old: i64| old.min(cost)));
        }
    });
    let cost = best.map_or_else(|| "null".to_string(), |v| v.to_string());
    println!(r#"{{"hash":{hash},"closures":{closures},"best_window_cost":{cost}}}"#);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atomic_publication_rejects_corruption_overlap_and_timeout() {
        let inst = Instance::new(
            2,
            vec![1, 1],
            vec![1, 1],
            vec![vec![0, 10, 11], vec![10, 0, 1], vec![11, 1, 0]],
        )
        .unwrap();
        let before = inst.evaluate(&[vec![1, 3], vec![2, 4]]).unwrap();
        let original = before.clone();
        let mut p = Package {
            start: Start {
                window: vec![0, 1],
                from: 0,
                to: 1,
                block: vec![3],
                donor: vec![1],
                receiver: vec![2, 4, 3],
                displaced: vec![],
            },
            routes: vec![vec![], vec![1, 3, 2, 4]],
            pre_routes: vec![],
            pre: 22,
            gain: 20,
            trace: String::new(),
        };
        let call = |p: &Package, ids: &[usize], end| {
            assemble(&inst, &before, std::slice::from_ref(p), ids, end)
        };
        assert_eq!(call(&p, &[0], None).unwrap().cost, 22);
        assert!(call(&p, &[0, 0], None).is_none());
        assert!(call(&p, &[0], Some(Instant::now())).is_none());
        p.gain = 21;
        assert!(call(&p, &[0], None).is_none());
        p.gain = 20;
        p.routes[1] = vec![1, 3, 4, 2];
        assert!(call(&p, &[0], None).is_none());
        p.routes[1] = vec![1, 1, 2, 4];
        assert!(call(&p, &[0], None).is_none());
        assert_eq!(before, original);
    }
}
