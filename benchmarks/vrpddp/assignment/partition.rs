//! Bounded set partitioning over a verified incoming cover and replacement routes.
use std::time::Instant;

#[derive(Debug)]
pub struct Selection {
    pub indices: Vec<usize>,
    pub nodes: u64,
    pub complete: bool,
    pub cost: i64,
}

fn expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|end| Instant::now() >= end)
}

/// The first `k` routes must be a disjoint cover of the touched services.
/// An invalid candidate pool or exhausted budget leaves the proof incomplete.
pub fn select(
    routes: &[Vec<usize>],
    costs: &[i64],
    k: usize,
    node_limit: u64,
    deadline: Option<Instant>,
) -> Selection {
    let mut result = Selection {
        indices: Vec::new(),
        nodes: 0,
        complete: false,
        cost: i64::MAX,
    };
    let Some(original) = routes.get(..k) else {
        return result;
    };
    let Some(original_costs) = costs.get(..k) else {
        return result;
    };
    let Some(cost) = original_costs
        .iter()
        .try_fold(0_i128, |sum, &cost| sum.checked_add(i128::from(cost)))
        .and_then(|sum| i64::try_from(sum).ok())
    else {
        return result;
    };
    if original.iter().any(Vec::is_empty) {
        return result;
    }
    result.indices.extend(0..k);
    result.cost = cost;
    if routes.len() != costs.len() || node_limit == 0 || expired(deadline) {
        return result;
    }
    let mut services: Vec<_> = original.iter().flatten().copied().collect();
    services.sort_unstable();
    if services.first() == Some(&0) || services.windows(2).any(|pair| pair[0] == pair[1]) {
        result.indices.clear();
        result.cost = i64::MAX;
        return result;
    }

    let words = services.len().div_ceil(64);
    let Some(mask_words) = words.checked_mul(routes.len()) else {
        return result;
    };
    // Bound the selector's dense masks and inverted index independently of IDs.
    let bytes = mask_words.checked_mul(size_of::<u64>()).and_then(|bytes| {
        routes.iter().try_fold(bytes, |bytes, route| {
            bytes.checked_add(route.len().checked_mul(2 * size_of::<usize>())?)
        })
    });
    if bytes.is_none_or(|bytes| bytes > 24 * 1024 * 1024) || expired(deadline) {
        return result;
    }
    let mut masks = vec![0_u64; mask_words];
    if expired(deadline) {
        return result;
    }
    let mut by_service = vec![Vec::new(); services.len()];
    let mut shares = Vec::with_capacity(routes.len());
    for (index, route) in routes.iter().enumerate() {
        if expired(deadline) || route.is_empty() {
            return result;
        }
        shares.push(costs[index].div_euclid(route.len() as i64));
        for &id in route {
            let Ok(service) = services.binary_search(&id) else {
                return result;
            };
            let word = &mut masks[index * words + service / 64];
            let bit = 1_u64 << (service % 64);
            if *word & bit != 0 {
                return result;
            }
            *word |= bit;
            by_service[service].push(index);
        }
    }
    for columns in &mut by_service {
        if expired(deadline) {
            return result;
        }
        columns.sort_unstable_by_key(|&index| (shares[index], costs[index], index));
    }
    if expired(deadline) {
        return result;
    }
    let mut search = Search {
        costs,
        shares: &shares,
        masks: &masks,
        words,
        by_service: &by_service,
        uncovered: vec![0; words],
        selected: Vec::with_capacity(k),
        limit: node_limit,
        deadline,
        result,
    };
    for service in 0..services.len() {
        search.uncovered[service / 64] |= 1_u64 << (service % 64);
    }
    search.result.complete = search.visit(0, k);
    search.result
}

struct Search<'a> {
    costs: &'a [i64],
    shares: &'a [i64],
    masks: &'a [u64],
    words: usize,
    by_service: &'a [Vec<usize>],
    uncovered: Vec<u64>,
    selected: Vec<usize>,
    limit: u64,
    deadline: Option<Instant>,
    result: Selection,
}

impl Search<'_> {
    fn compatible(&self, column: usize) -> bool {
        self.masks[column * self.words..][..self.words]
            .iter()
            .zip(&self.uncovered)
            .all(|(&mask, &uncovered)| mask & !uncovered == 0)
    }

    fn toggle(&mut self, column: usize) {
        for (uncovered, mask) in self
            .uncovered
            .iter_mut()
            .zip(&self.masks[column * self.words..][..self.words])
        {
            *uncovered ^= *mask;
        }
    }

    fn visit(&mut self, cost: i128, slots: usize) -> bool {
        if self.result.nodes >= self.limit || expired(self.deadline) {
            return false;
        }
        self.result.nodes += 1;
        let mut branch = None;
        let mut fewest = usize::MAX;
        let mut bound = cost;
        for (word, &bits) in self.uncovered.iter().enumerate() {
            let mut pending = bits;
            while pending != 0 {
                if slots == 0 {
                    return true;
                }
                if expired(self.deadline) {
                    return false;
                }
                let service = word * 64 + pending.trailing_zeros() as usize;
                pending &= pending - 1;
                let mut count = 0;
                for (position, &column) in self.by_service[service].iter().enumerate() {
                    if position % 256 == 255 && expired(self.deadline) {
                        return false;
                    }
                    if self.compatible(column) {
                        if count == 0 {
                            let Some(next) = bound.checked_add(i128::from(self.shares[column]))
                            else {
                                return false;
                            };
                            bound = next;
                        }
                        count += 1;
                        if count >= fewest {
                            break;
                        }
                    }
                }
                if count == 0 {
                    return true;
                }
                if count < fewest {
                    fewest = count;
                    branch = Some(service);
                }
            }
        }
        let Some(service) = branch else {
            if cost < i128::from(self.result.cost) {
                let Ok(cost) = i64::try_from(cost) else {
                    return false;
                };
                self.result.cost = cost;
                self.result.indices.clone_from(&self.selected);
                self.result.indices.sort_unstable();
            }
            return true;
        };
        // Each selected route pays for all its services. Its per-service share
        // rounds down, so independently minimizing shares can only lower cost.
        if bound >= i128::from(self.result.cost) {
            return true;
        }
        for index in 0..self.by_service[service].len() {
            if expired(self.deadline) {
                return false;
            }
            let column = self.by_service[service][index];
            if !self.compatible(column) {
                continue;
            }
            let Some(next) = cost.checked_add(i128::from(self.costs[column])) else {
                return false;
            };
            self.toggle(column);
            self.selected.push(column);
            let complete = self.visit(next, slots - 1);
            self.selected.pop();
            self.toggle(column);
            if !complete {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_subset_enumeration_on_500_pools() {
        let mut random = 530_u64;
        let mut draw = |n| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random as usize) % n
        };
        for case in 0..500 {
            let service_count = 2 + draw(6);
            let k = 1 + draw(service_count);
            let mut routes: Vec<Vec<usize>> = (1..=k).map(|id| vec![id]).collect();
            for id in k + 1..=service_count {
                routes[draw(k)].push(id);
            }
            for _ in 0..8 {
                let set = 1 + draw((1 << service_count) - 1);
                let mut route: Vec<_> = (1..=service_count)
                    .filter(|&id| set & (1 << (id - 1)) != 0)
                    .collect();
                if draw(2) == 0 {
                    route.reverse();
                }
                routes.push(route);
            }
            let costs: Vec<_> = routes.iter().map(|_| draw(61) as i64 - 20).collect();
            let masks: Vec<_> = routes
                .iter()
                .map(|route| route.iter().fold(0, |mask, id| mask | 1 << (id - 1)))
                .collect();
            let mut optimum = i64::MAX;
            for subset in 1_u32..1 << routes.len() {
                if subset.count_ones() as usize > k {
                    continue;
                }
                let mut seen = 0;
                let mut cost = 0;
                for index in 0..routes.len() {
                    if subset & (1 << index) == 0 {
                        continue;
                    }
                    if seen & masks[index] != 0 {
                        break;
                    }
                    seen |= masks[index];
                    cost += costs[index];
                }
                // Adding a further overlapping route after obtaining a cover
                // has no effect on its cost and merely repeats a valid subset.
                if seen == (1 << service_count) - 1 {
                    optimum = optimum.min(cost);
                }
            }
            let answer = select(&routes, &costs, k, u64::MAX, None);
            assert!(answer.complete, "case {case}");
            assert_eq!(answer.cost, optimum, "case {case}");
            assert!(answer.indices.len() <= k);
            let mut cover: Vec<_> = answer
                .indices
                .iter()
                .flat_map(|&index| routes[index].iter().copied())
                .collect();
            cover.sort_unstable();
            assert_eq!(cover, (1..=service_count).collect::<Vec<_>>());
            assert_eq!(
                answer.cost,
                answer.indices.iter().map(|&index| costs[index]).sum()
            );
        }
    }

    #[test]
    fn handles_sparse_multiword_ids_and_warm_start() {
        let ids: Vec<_> = (1..=400).map(|id| id * 71).collect();
        let routes = vec![ids[..195].to_vec(), ids[195..].to_vec(), ids];
        let costs = [17, 19, 30];
        let capped = select(&routes, &costs, 2, 1, None);
        assert!(!capped.complete);
        assert_eq!(capped.nodes, 1);
        assert_eq!(capped.indices, vec![0, 1]);
        assert_eq!(capped.cost, 36);
        let timed = select(&routes, &costs, 2, 100, Some(Instant::now()));
        assert!(!timed.complete);
        assert_eq!(timed.nodes, 0);
        assert_eq!(timed.indices, vec![0, 1]);
        let exact = select(&routes, &costs, 2, 100, None);
        assert!(exact.complete);
        assert_eq!(exact.indices, vec![2]);
        assert_eq!(exact.cost, 30);
    }

    #[test]
    fn rejects_bad_pool_and_unrepresentable_cost() {
        for candidate in [vec![3], vec![1, 1], vec![], vec![0]] {
            let answer = select(&[vec![1], vec![2], candidate], &[3, 5, 1], 2, 100, None);
            assert!(!answer.complete);
            assert_eq!(answer.indices, vec![0, 1]);
            assert_eq!(answer.cost, 8);
        }
        let answer = select(&[vec![1], vec![2]], &[i64::MAX, 1], 2, 100, None);
        assert!(!answer.complete);
        assert!(answer.indices.is_empty());
        let answer = select(
            &[vec![1], vec![2], vec![1]],
            &[0, -1, i64::MIN],
            2,
            100,
            None,
        );
        assert!(!answer.complete);
        assert_eq!(answer.cost, -1);
    }
}
