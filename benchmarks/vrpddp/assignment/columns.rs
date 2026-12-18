use super::fragments::Data;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::Instant;

pub struct Pool {
    pub windows: Vec<Vec<usize>>,
    pub columns: Vec<(usize, Vec<usize>, i64, bool)>,
    pub proposals: u64,
    pub truncated: bool,
    pub stats: Vec<[u64; 3]>,
    pub mining_us: u64,
    pub streams: [u64; 4],
    pub witnesses: Vec<Vec<usize>>,
}

fn expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|end| Instant::now() >= end)
}

fn site(d: &Data<'_>, service: usize) -> usize {
    if service > d.n {
        service - d.n
    } else {
        service
    }
}

fn insertion_score(
    d: &Data<'_>,
    from: &[usize],
    to: &[usize],
    end: Option<Instant>,
) -> Option<i128> {
    let mut best = i128::MAX;
    for &service in from {
        let s = site(d, service);
        for gap in 0..=to.len() {
            if expired(end) {
                return None;
            }
            let a = if gap == 0 { 0 } else { site(d, to[gap - 1]) };
            let b = if gap == to.len() { 0 } else { site(d, to[gap]) };
            best = best.min(d.dist[a][s] as i128 + d.dist[s][b] as i128 - d.dist[a][b] as i128);
        }
    }
    Some(best)
}

fn windows(d: &Data<'_>, base: &[Vec<usize>], end: Option<Instant>) -> Option<Vec<Vec<usize>>> {
    if base.len() < 2 {
        return Some(Vec::new());
    }
    if base.len() <= 4 {
        return Some(vec![(0..base.len()).collect()]);
    }
    let mut neighbors = vec![Vec::new(); base.len()];
    for (i, route) in base.iter().enumerate() {
        for j in i + 1..base.len() {
            let score = insertion_score(d, route, &base[j], end)?
                .min(insertion_score(d, &base[j], route, end)?);
            for (a, b) in [(i, j), (j, i)] {
                neighbors[a].push((score, b));
                neighbors[a]
                    .sort_unstable_by(|x, y| x.0.cmp(&y.0).then_with(|| base[x.1].cmp(&base[y.1])));
                neighbors[a].truncate(3);
            }
        }
    }
    let mut ordered: Vec<_> = neighbors
        .into_iter()
        .enumerate()
        .map(|(i, nearest)| {
            let score = nearest[0].0;
            let mut indices: Vec<_> = nearest.into_iter().map(|(_, j)| j).chain([i]).collect();
            indices.sort_unstable();
            let mut signature: Vec<_> = indices.iter().map(|&j| &base[j]).collect();
            signature.sort_unstable();
            (score, signature, indices)
        })
        .collect();
    ordered.sort_unstable();
    // Equal windows can have different anchor scores and need not be adjacent.
    let mut distinct = BTreeSet::new();
    ordered.retain(|item| distinct.insert(item.2.clone()));
    Some(
        ordered
            .into_iter()
            .take(16)
            .map(|(_, _, ids)| ids)
            .collect(),
    )
}

fn templates(d: &Data<'_>, route: &[usize], end: Option<Instant>) -> Option<Vec<Vec<usize>>> {
    let mut ranked = BTreeSet::new();
    for start in 0..route.len() {
        for stop in start + 1..=route.len().min(start + 4) {
            for next in stop..=route.len() {
                for finish in next..=route.len().min(next + 4) {
                    if expired(end) {
                        return None;
                    }
                    if next == finish && next != stop {
                        continue;
                    }
                    let r: Vec<_> = route[..start]
                        .iter()
                        .chain(&route[stop..next])
                        .chain(&route[finish..])
                        .copied()
                        .collect();
                    let dist = if r.is_empty() { 0 } else { d.distance(&r) };
                    ranked.insert((dist, r));
                    if ranked.len() > 15 {
                        ranked.pop_last();
                    }
                }
            }
        }
    }
    let best: Vec<_> = ranked.into_iter().map(|(_, r)| r).collect();
    Some(std::iter::once(route.to_vec()).chain(best).collect())
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Partial {
    distance: i64,
    route: Vec<usize>,
    // Indices of members whose preceding gap is protected.
    blocked: Vec<usize>,
    blocks: u8,
    recurring: bool,
    witness: Vec<usize>,
}

fn place(
    d: &Data<'_>,
    state: &Partial,
    block: &[usize],
    recurring: bool,
    gap: usize,
) -> Option<Partial> {
    if state.blocked.contains(&gap) || block.iter().any(|x| state.route.contains(x)) {
        return None;
    }
    let route: Vec<_> = state.route[..gap]
        .iter()
        .chain(block)
        .chain(&state.route[gap..])
        .copied()
        .collect();
    if route.iter().any(|&s| {
        s == 0
            || s > d.n.saturating_mul(2)
            || site(d, s) >= d.del.len()
            || site(d, s) >= d.pick.len()
    }) {
        return None;
    }
    let del: i128 = route
        .iter()
        .map(|&s| if s <= d.n { d.del[s] as i128 } else { 0 })
        .sum();
    let pick: i128 = route
        .iter()
        .map(|&s| if s > d.n { d.pick[s - d.n] as i128 } else { 0 })
        .sum();
    if del > d.cap as i128 || pick > d.cap as i128 {
        return None;
    }
    let mut blocked: Vec<_> = state
        .blocked
        .iter()
        .map(|&i| if i >= gap { i + block.len() } else { i })
        .collect();
    blocked.extend(gap + 1..gap + block.len());
    blocked.sort_unstable();
    Some(Partial {
        distance: d.distance(&route),
        route,
        blocked,
        blocks: state.blocks + u8::from(block.len() > 1),
        recurring: state.recurring || recurring,
        witness: if recurring {
            block.to_vec()
        } else {
            state.witness.clone()
        },
    })
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Column {
    cost: i64,
    route: Vec<usize>,
    recurring: bool,
    source: usize,
    exchanged: usize,
    regret: i128,
    witness: Vec<usize>,
}
type Retained = BTreeMap<Vec<usize>, Column>;

struct Scorer<'a, 'b> {
    d: &'a Data<'b>,
    original: HashSet<Vec<usize>>,
    seen: HashSet<Vec<usize>>,
    proposals: u64,
    limit: u64,
    end: Option<Instant>,
    bytes: usize,
    allocation: Vec<i128>,
}

impl Scorer<'_, '_> {
    fn stopped(&self) -> bool {
        expired(self.end)
            || (self.limit != 0 && self.proposals >= self.limit)
            || self.bytes >= 12 * 1024 * 1024
    }

    fn offer(&mut self, kept: &mut Retained, state: Partial, source: usize, exchanged: usize) {
        if self.stopped() || state.route.is_empty() || self.original.contains(&state.route) {
            return;
        }
        let mut key = state.route.clone();
        key.sort_unstable();
        // Credit only the first distinct proposal sent for scoring, regardless of
        // later duplicates in this or any other window.
        if !self.seen.insert(state.route.clone()) {
            return;
        }
        self.bytes = self
            .bytes
            .saturating_add(96 + state.route.len() * std::mem::size_of::<usize>());
        self.proposals += 1;
        let Some(cost) = self.d.cost(&state.route) else {
            return;
        };
        let allocation: i128 = state.route.iter().map(|&s| self.allocation[s]).sum();
        let regret = i128::from(cost) * 1024 - allocation;
        let new = Column {
            cost,
            route: state.route,
            recurring: state.recurring,
            witness: state.witness,
            source,
            exchanged,
            regret,
        };
        if kept.get(&key).is_some_and(|prior| prior <= &new) {
            return;
        }
        kept.insert(key, new);
        if kept.len() <= 128 {
            return;
        }
        let mut reserved: BTreeMap<_, (&Vec<usize>, &Column)> = BTreeMap::new();
        for (key, candidate) in kept.iter() {
            let best = reserved
                .entry((candidate.source, candidate.exchanged))
                .or_insert((key, candidate));
            if (candidate.regret, candidate) < (best.1.regret, best.1) {
                *best = (key, candidate);
            }
        }
        let evict = kept
            .iter()
            .filter(|(key, item)| reserved[&(item.source, item.exchanged)].0 != *key)
            .max_by_key(|(_, item)| (item.regret, *item))
            .or_else(|| kept.iter().max_by_key(|(_, item)| (item.regret, *item)))
            .map(|(key, _)| key.clone());
        if let Some(key) = evict {
            kept.remove(&key);
        }
    }
}

fn compose(d: &Data<'_>, route: Vec<usize>) -> Partial {
    let distance = if route.is_empty() {
        0
    } else {
        d.distance(&route)
    };
    Partial {
        distance,
        route,
        blocked: Vec::new(),
        blocks: 0,
        recurring: false,
        witness: vec![],
    }
}

fn expand(
    scorer: &mut Scorer<'_, '_>,
    pending: &mut Vec<(Partial, usize)>,
    template: &[usize],
    pieces: &[(Vec<usize>, bool)],
    block_stream: bool,
) {
    let mut beams: [BTreeSet<Partial>; 5] = Default::default();
    beams[0].insert(compose(scorer.d, template.to_vec()));
    for depth in 0..=4 {
        for state in std::mem::take(&mut beams[depth]) {
            if scorer.stopped() {
                return;
            }
            if depth > 0 {
                pending.push((state.clone(), depth));
            }
            for (piece, recurring) in pieces {
                let next = depth + piece.len();
                // Force one block before singles can fill the entire beam. Insertions
                // may still go on either side. Empty block slots fall back to singles.
                if (block_stream && depth == 0 && piece.len() == 1)
                    || next > 4
                    || (piece.len() > 1 && (!block_stream || state.blocks == 2))
                {
                    continue;
                }
                for gap in 0..=state.route.len() {
                    if scorer.stopped() {
                        return;
                    }
                    if let Some(candidate) = place(scorer.d, &state, piece, *recurring, gap) {
                        beams[next].insert(candidate);
                        if beams[next].len() > 32 {
                            beams[next].pop_last();
                        }
                    }
                }
            }
        }
    }
}

fn sequences(routes: &[Vec<usize>]) -> HashSet<&[usize]> {
    routes
        .iter()
        .flat_map(|r| (2..=4).flat_map(move |n| r.windows(n)))
        .collect()
}

pub fn generate(
    d: &Data<'_>,
    base: &[Vec<usize>],
    early: &[Vec<usize>],
    late: &[Vec<usize>],
    arm: &str,
    seed: u64,
    limit: u64,
    deadline: Option<Instant>,
) -> Pool {
    let setup = Instant::now();
    let setup_end =
        deadline.map(|end| setup + end.saturating_duration_since(setup).mul_f64(0.10 / 0.65));
    let Some(windows) = windows(d, base, setup_end) else {
        return Pool {
            streams: [0; 4],
            witnesses: vec![],
            windows: Vec::new(),
            columns: Vec::new(),
            proposals: 0,
            truncated: true,
            stats: Vec::new(),
            mining_us: setup.elapsed().as_micros() as u64,
        };
    };
    let mut kept: Vec<Retained> = (0..windows.len()).map(|_| BTreeMap::new()).collect();
    let mut cached_templates = BTreeMap::new();
    let mut cached_blocks = BTreeMap::new();
    for &source in windows.iter().flatten() {
        if expired(setup_end) {
            break;
        }
        if cached_templates.contains_key(&source) {
            continue;
        }
        let Some(ts) = templates(d, &base[source], setup_end) else {
            break;
        };
        cached_templates.insert(source, ts);
        let bs = d.rank_until(&base[source], early, late, arm, seed, || expired(setup_end));
        cached_blocks.insert(source, bs);
    }
    let mut streams = [0u64; 4];
    let early_set = sequences(early);
    let late_set = sequences(late);
    let mut allocation = vec![0; d.n * 2 + 1];
    for route in base {
        if !route.is_empty() {
            let share = i128::from(d.distance(route)) * 1024 / route.len() as i128;
            for &service in route {
                allocation[service] = share;
            }
        }
    }
    let mut scorer = Scorer {
        d,
        original: base.iter().cloned().collect(),
        seen: HashSet::new(),
        proposals: 0,
        limit,
        end: deadline,
        bytes: 0,
        allocation,
    };

    let mining_us = setup.elapsed().as_micros() as u64;
    let mut stats: Vec<_> = (0..windows.len()).map(|w| [w as u64, 0, 0]).collect();
    // Visit each window before advancing to the next source/template.
    'generate: for slot in 0..16 {
        for source_slot in 0..4 {
            for (w, window) in windows.iter().enumerate() {
                if scorer.stopped() {
                    break 'generate;
                }
                let Some(&source) = window.get(source_slot) else {
                    continue;
                };
                let visit = Instant::now();
                let before = scorer.proposals;
                let Some(ts) = cached_templates.get(&source) else {
                    continue;
                };
                // Rotate templates so a short run can test both cut and intact routes.
                let index = (slot + (w + source_slot) % ts.len()) % ts.len();
                if slot >= ts.len() {
                    continue;
                }
                let Some(template) = ts.get(index) else {
                    continue;
                };
                let mut pieces = Vec::new();
                for &other in window {
                    if source == other {
                        continue;
                    }
                    pieces.extend(base[other].iter().map(|&s| (vec![s], false)));
                    if arm != "f" {
                        let Some(blocks) = cached_blocks.get(&other) else {
                            continue;
                        };
                        pieces.extend(blocks.iter().map(|block| {
                            let recurring = early_set.contains(block.as_slice())
                                && late_set.contains(block.as_slice());
                            (block.clone(), recurring)
                        }));
                    }
                    if slot == 0 && other > source {
                        // Interleave suffix swaps with beam work so both families are visited.
                        for a in 1..base[source].len() {
                            for b in 1..base[other].len() {
                                if scorer.stopped() {
                                    break;
                                }
                                let left = base[source][..a]
                                    .iter()
                                    .chain(&base[other][b..])
                                    .copied()
                                    .collect();
                                let right = base[other][..b]
                                    .iter()
                                    .chain(&base[source][a..])
                                    .copied()
                                    .collect();
                                scorer.offer(
                                    &mut kept[w],
                                    compose(d, left),
                                    source,
                                    base[other].len() - b,
                                );
                                scorer.offer(
                                    &mut kept[w],
                                    compose(d, right),
                                    other,
                                    base[source].len() - a,
                                );
                            }
                        }
                    }
                }
                scorer.offer(&mut kept[w], compose(d, template.clone()), source, 0);
                streams[0] += scorer.proposals - before;
                // Equal alternating offers at a given template. If no block is
                // available, reallocate its slot to the next distinct singleton.
                let mut singles = Vec::new();
                let mut blocks = Vec::new();
                if arm != "f" {
                    expand(&mut scorer, &mut blocks, template, &pieces, true);
                }
                expand(&mut scorer, &mut singles, template, &pieces, false);
                let mut singles = singles.into_iter();
                let mut blocks = blocks.into_iter();
                let mut turn = (slot + source_slot + w) % 2;
                while !scorer.stopped() {
                    let use_block = arm != "f" && turn == 1;
                    let (item, kind) = if use_block && blocks.len() > 0 {
                        (blocks.next(), 2)
                    } else {
                        (singles.next(), if use_block { 3 } else { 1 })
                    };
                    let Some((state, depth)) = item else {
                        if !use_block && blocks.len() > 0 && streams[2] < streams[1] + streams[3] {
                            turn = 1;
                            continue;
                        }
                        break;
                    };
                    let prev = scorer.proposals;
                    scorer.offer(&mut kept[w], state, source, depth);
                    if scorer.proposals > prev {
                        streams[kind] += 1;
                        turn ^= 1;
                    }
                }
                stats[w][1] += scorer.proposals - before;
                stats[w][2] += visit.elapsed().as_micros() as u64;
            }
        }
    }
    // One verified order per service set across all overlapping windows.
    let mut best = BTreeMap::new();
    for (w, routes) in kept.into_iter().enumerate() {
        for (key, col) in routes {
            let old = best.entry(key).or_insert_with(|| (w, col.clone()));
            if col < old.1 {
                *old = (w, col);
            }
        }
    }
    let mut witnesses = Vec::new();
    let columns = best
        .into_values()
        .map(|(w, c)| {
            witnesses.push(c.witness);
            (w, c.route, c.cost, c.recurring)
        })
        .collect();
    Pool {
        windows,
        columns,
        witnesses,
        proposals: scorer.proposals,
        truncated: scorer.stopped(),
        stats,
        streams,
        mining_us,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(d: &Data<'_>, route: &[usize]) -> Option<i64> {
        if route.is_empty() {
            return None;
        }
        let mut load = 0;
        for &service in route {
            if service <= d.n {
                load += d.del[service];
            }
        }
        if load > d.cap {
            return None;
        }
        let mut last = 0;
        let mut cost = 0;
        for &service in route {
            if last > d.n && service + d.n == last {
                return None;
            }
            let from = if last > d.n { last - d.n } else { last };
            let to = if service > d.n {
                service - d.n
            } else {
                service
            };
            cost += d.dist[from][to];
            if service > d.n {
                load += d.pick[service - d.n];
            } else {
                load -= d.del[service];
            }
            if load < 0 || load > d.cap {
                return None;
            }
            last = service;
        }
        let from = if last > d.n { last - d.n } else { last };
        Some(cost + d.dist[from][0])
    }

    #[test]
    fn exhaustive_insertions_on_1024_split_service_fixtures() {
        let mut seed = 530u64;
        let mut draw = |bound: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 32) as usize) % bound
        };
        let mut bounded_omissions = 0;
        for fixture in 0..1024 {
            let n = 2 + draw(4);
            let mut services: Vec<_> = (1..=2 * n).collect();
            for i in (1..services.len()).rev() {
                services.swap(i, draw(i + 1));
            }
            let del: Vec<_> = (0..=n)
                .map(|i| if i > 0 { draw(4) as i64 } else { 0 })
                .collect();
            let pick: Vec<_> = (0..=n)
                .map(|i| if i > 0 { draw(4) as i64 } else { 0 })
                .collect();
            let dist: Vec<Vec<_>> = (0..=n)
                .map(|_| (0..=n).map(|_| draw(23) as i64).collect())
                .collect();
            let d = Data {
                n,
                cap: 3 + draw(9) as i64,
                del: &del,
                pick: &pick,
                dist: &dist,
            };
            let split = draw(services.len() + 1);
            let (template, donors) = services.split_at(split);
            let mut state = compose(&d, template.to_vec());
            if template.len() >= 2 && fixture % 3 == 0 {
                state.blocked.push(1);
            }

            // Enumerate ordered contiguous donor pieces and all gap placements without beam/template caps.
            let mut expected = BTreeMap::new();
            let mut actual = BTreeMap::new();
            for start in 0..donors.len() {
                for stop in start + 1..=donors.len().min(start + 4) {
                    let block = &donors[start..stop];
                    for gap in 0..=template.len() {
                        let mut reconstructed = template.to_vec();
                        reconstructed.splice(gap..gap, block.iter().copied());
                        if state.blocked.binary_search(&gap).is_err() {
                            if let Some(cost) = walk(&d, &reconstructed) {
                                expected.insert(reconstructed.clone(), cost);
                            }
                        }
                        if let Some(candidate) = place(&d, &state, block, true, gap) {
                            assert_eq!(candidate.route, reconstructed);
                            for adjacent in block.windows(2) {
                                let position = candidate
                                    .route
                                    .iter()
                                    .position(|s| *s == adjacent[1])
                                    .unwrap();
                                assert!(candidate.blocked.contains(&position));
                            }
                            if let Some(cost) = d.cost(&candidate.route) {
                                assert_eq!(candidate.distance, cost);
                                actual.insert(candidate.route, cost);
                            }
                        }
                    }
                }
            }
            assert_eq!(actual, expected, "fixture {fixture}");
            bounded_omissions += actual.len().saturating_sub(32);
        }
        eprintln!("one-step legal options in excess of 32 per fixture: {bounded_omissions}");
    }

    #[test]
    fn distinct_windows_survive_different_anchor_scores() {
        for seed in 0..64usize {
            let n = 18;
            let q = vec![0; n + 1];
            let dist: Vec<Vec<i64>> = (0..=n)
                .map(|i| {
                    (0..=n)
                        .map(|j| ((i * j + seed * (i + j) + i.abs_diff(j)) % 19) as i64)
                        .collect()
                })
                .collect();
            let data = Data {
                n,
                cap: 8,
                del: &q,
                pick: &q,
                dist: &dist,
            };
            let cover: Vec<_> = (1..=n).map(|s| vec![s, n + s]).collect();
            let w = windows(&data, &cover, None).unwrap();
            assert_eq!(w.iter().collect::<BTreeSet<_>>().len(), w.len());
        }
    }
    #[test]
    fn arms_match_windows_and_admit_only_verified_routes() {
        let n = 5;
        let values = vec![0; n + 1];
        let dist: Vec<Vec<_>> = (0..=n)
            .map(|i| (0..=n).map(|j| ((i * 3 + j * 7) % 11 + 1) as i64).collect())
            .collect();
        let d = Data {
            n,
            cap: 7,
            del: &values,
            pick: &values,
            dist: &dist,
        };
        let base: Vec<_> = (1..=n).map(|s| vec![s, n + s]).collect();
        let reference = generate(&d, &base, &base, &base, "f", 530, 200, None);
        assert!(!reference.windows.is_empty());
        for arm in ["f", "g", "u", "r"] {
            let pool = generate(&d, &base, &base, &base, arm, 530, 200, None);
            assert_eq!(pool.windows, reference.windows);
            assert_eq!(pool.streams.iter().sum::<u64>(), pool.proposals);
            assert_eq!(
                pool.windows.iter().collect::<BTreeSet<_>>().len(),
                pool.windows.len()
            );
            assert!(pool.proposals > 0 && pool.proposals <= 200);
            assert_eq!(
                pool.stats.iter().map(|row| row[1]).sum::<u64>(),
                pool.proposals
            );
            assert!(!pool.columns.is_empty());
            for (w, route, cost, _) in pool.columns {
                assert_eq!(walk(&d, &route), Some(cost));
                assert!(!base.contains(&route));
                assert!(route
                    .iter()
                    .all(|s| pool.windows[w].iter().any(|&i| base[i].contains(s))));
            }
        }
        let stopped = generate(&d, &base, &base, &base, "r", 530, 0, Some(Instant::now()));
        assert!(stopped.truncated && stopped.proposals == 0);
    }
}
#[cfg(test)]
mod multi_insertion_tests {
    use super::*;

    fn walk(d: &Data<'_>, route: &[usize]) -> Option<i64> {
        let mut load: i64 = route.iter().filter(|&&s| s <= d.n).map(|&s| d.del[s]).sum();
        let mut distance = 0;
        let mut previous = 0;
        if load > d.cap {
            return None;
        }
        for &service in route {
            if previous > d.n && previous - d.n == service {
                return None;
            }
            let from = if previous > d.n {
                previous - d.n
            } else {
                previous
            };
            let to = if service > d.n {
                service - d.n
            } else {
                service
            };
            distance += d.dist[from][to];
            if service > d.n {
                load += d.pick[to];
            } else {
                load -= d.del[to];
            }
            if !(0..=d.cap).contains(&load) {
                return None;
            }
            previous = service;
        }
        let from = if previous > d.n {
            previous - d.n
        } else {
            previous
        };
        Some(distance + d.dist[from][0])
    }

    fn enumerate_insertions(
        d: &Data<'_>,
        state: &Partial,
        pieces: &[&[usize]],
        output: &mut BTreeMap<Vec<usize>, i64>,
    ) {
        let Some((&piece, rest)) = pieces.split_first() else {
            if let Some(cost) = d.cost(&state.route) {
                assert_eq!(state.distance, cost);
                output.insert(state.route.clone(), cost);
            }
            return;
        };
        // Every final arrangement can be reconstructed by inserting pieces in this order.
        for gap in 0..=state.route.len() {
            if let Some(next) = place(d, state, piece, false, gap) {
                enumerate_insertions(d, &next, rest, output);
            }
        }
    }

    // Merge in arbitrary donor-unit order. Existing units preserve relative order.
    fn enumerate_merges(
        d: &Data<'_>,
        fixed: &[&[usize]],
        pieces: &[&[usize]],
        used: usize,
        route: &mut Vec<usize>,
        output: &mut BTreeMap<Vec<usize>, i64>,
    ) {
        if fixed.is_empty() && used.count_ones() as usize == pieces.len() {
            if let Some(cost) = walk(d, route) {
                output.insert(route.clone(), cost);
            }
            return;
        }
        let size = route.len();
        if let Some((next, rest)) = fixed.split_first() {
            route.extend_from_slice(next);
            enumerate_merges(d, rest, pieces, used, route, output);
            route.truncate(size);
        }
        for (i, &piece) in pieces.iter().enumerate() {
            if used & (1 << i) != 0 {
                continue;
            }
            route.extend_from_slice(piece);
            enumerate_merges(d, fixed, pieces, used | (1 << i), route, output);
            route.truncate(size);
        }
    }

    #[test]
    fn uncapped_multi_insertion_matches_independent_unit_merge() {
        let mut seed = 707u64;
        let mut draw = |bound: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 32) as usize) % bound
        };
        let mut placements = 0;
        let mut mixed_placements = 0;
        let mut protected_fixtures = 0;
        for fixture in 0..1024 {
            let n = 3 + draw(3);
            let mut services: Vec<_> = (1..=2 * n).collect();
            for i in (1..services.len()).rev() {
                services.swap(i, draw(i + 1));
            }
            let del: Vec<_> = (0..=n)
                .map(|i| if i == 0 { 0 } else { draw(4) as i64 })
                .collect();
            let pick: Vec<_> = (0..=n)
                .map(|i| if i == 0 { 0 } else { draw(4) as i64 })
                .collect();
            let dist: Vec<Vec<_>> = (0..=n)
                .map(|_| (0..=n).map(|_| (1 + draw(31)) as i64).collect())
                .collect();
            let d = Data {
                n,
                cap: 4 + draw(8) as i64,
                del: &del,
                pick: &pick,
                dist: &dist,
            };
            let added = 2 + draw(3);
            let from = services.len() - added;
            let template_len = 2 + draw(from - 1);
            let template = &services[..template_len];
            let donors = &services[from..];
            let mut fixed = Vec::new();
            let mut state = compose(&d, template.to_vec());
            if fixture % 2 == 0 {
                let index = draw(template_len - 1);
                fixed.extend(template[..index].chunks(1));
                fixed.push(&template[index..index + 2]);
                fixed.extend(template[index + 2..].chunks(1));
                state.blocked.push(index + 1);
                assert!(place(&d, &state, &donors[..1], false, index + 1).is_none());
                protected_fixtures += 1;
            } else {
                fixed.extend(template.chunks(1));
            }
            let mut partitions = vec![donors.chunks(1).collect::<Vec<_>>()];
            if donors.len() >= 3 {
                partitions.push(
                    std::iter::once(&donors[..2])
                        .chain(donors[2..].chunks(1))
                        .collect(),
                );
            }
            if donors.len() == 4 {
                partitions.push(vec![&donors[..3], &donors[3..]]);
                partitions.push(vec![&donors[..2], &donors[2..]]);
            }
            for pieces in partitions {
                let mut expected = BTreeMap::new();
                enumerate_merges(&d, &fixed, &pieces, 0, &mut Vec::new(), &mut expected);
                let mut actual = BTreeMap::new();
                enumerate_insertions(&d, &state, &pieces, &mut actual);
                assert_eq!(actual, expected, "fixture {fixture} pieces {pieces:?}");
                placements += actual.len();
                if pieces.iter().any(|piece| piece.len() > 1) {
                    mixed_placements += actual.len();
                }
            }
        }
        assert!(placements > 1000 && mixed_placements > 1000);
        eprintln!(
            "1024 fixtures, {protected_fixtures} protected initial boundaries, {placements} matching legal placements including {mixed_placements} with inserted blocks"
        );
    }
}
