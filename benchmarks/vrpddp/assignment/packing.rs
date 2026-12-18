use std::time::Instant;

pub(super) struct ResultSet {
    pub chosen: Vec<usize>,
    pub best: i64,
    pub greedy: i64,
    pub nodes: usize,
    pub proved: bool,
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn intersects(left: &[usize], right: &[usize]) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        match left[i].cmp(&right[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

struct Search<'a> {
    weights: &'a [i64],
    conflicts: &'a [u128],
    end: Option<Instant>,
    cap: usize,
    nodes: usize,
    incumbent: u128,
    gain: i64,
}

impl Search<'_> {
    fn visit(&mut self, remaining: u128, picked: u128, gain: i64) -> bool {
        if self.nodes >= self.cap || expired(self.end) {
            return false;
        }
        self.nodes += 1;
        if gain > self.gain {
            self.gain = gain;
            self.incumbent = picked;
        }
        let upper = bits(remaining).fold(gain, |bound, i| bound.saturating_add(self.weights[i]));
        if upper <= self.gain {
            return true;
        }
        let i = remaining.trailing_zeros() as usize;
        let bit = 1u128 << i;
        self.visit(
            remaining & !self.conflicts[i],
            picked | bit,
            gain.saturating_add(self.weights[i]),
        ) && self.visit(remaining & !bit, picked, gain)
    }
}

fn bits(mut mask: u128) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let index = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(index)
    })
}

/// Select whole packages from a single incoming cover. Each package has a
/// sorted mask of old route IDs and an exact positive saving.
pub(super) fn pack(
    items: &[(Vec<usize>, i64)],
    end: Option<Instant>,
    node_cap: usize,
) -> ResultSet {
    assert!(items.len() <= u128::BITS as usize);
    let mut result = ResultSet {
        chosen: Vec::new(),
        best: 0,
        greedy: 0,
        nodes: 0,
        proved: items.is_empty(),
    };
    if items.is_empty() || expired(end) {
        return result;
    }
    let mut order: Vec<_> = (0..items.len()).collect();
    order.sort_unstable_by_key(|&i| (std::cmp::Reverse(items[i].1), i));
    result.best = items[order[0]].1;
    result.chosen.push(order[0]);
    let mut conflicts = [0u128; 128];
    let mut weights = [0i64; 128];
    let mut greedy_mask = 0;
    for (i, &item) in order.iter().enumerate() {
        if expired(end) {
            return result;
        }
        weights[i] = items[item].1;
        let bit = 1u128 << i;
        conflicts[i] = bit;
        for (j, &previous) in order[..i].iter().enumerate() {
            if intersects(&items[item].0, &items[previous].0) {
                conflicts[i] |= 1u128 << j;
                conflicts[j] |= bit;
            }
        }
        if conflicts[i] & greedy_mask == 0 {
            greedy_mask |= bit;
            result.greedy = result.greedy.saturating_add(weights[i]);
            if i != 0 {
                result.chosen.push(item);
            }
        }
    }
    let mut search = Search {
        weights: &weights,
        conflicts: &conflicts,
        end,
        cap: node_cap,
        nodes: 0,
        incumbent: greedy_mask,
        gain: result.greedy,
    };
    let remaining = u128::MAX >> (128 - items.len());
    result.proved = search.visit(remaining, 0, 0);
    result.nodes = search.nodes;
    if search.incumbent != greedy_mask {
        result.chosen.clear();
        result
            .chosen
            .extend(bits(search.incumbent).map(|i| order[i]));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn gain(items: &[(Vec<usize>, i64)], chosen: impl IntoIterator<Item = usize>) -> Option<i64> {
        let mut occupied = BTreeSet::new();
        let mut total = 0;
        for i in chosen {
            if !items[i].0.iter().all(|route| occupied.insert(*route)) {
                return None;
            }
            total += items[i].1;
        }
        Some(total)
    }

    #[test]
    fn matches_500_exhaustive_pools() {
        let mut seed = 530u64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..500 {
            let items: Vec<_> = (0..case % 12)
                .map(|_| {
                    let mask = 1 + random() % 255;
                    let ids = bits(mask.into()).map(|i| 97 + i * 67).collect();
                    (ids, 1 + (random() % 99) as i64)
                })
                .collect();
            let optimum = (0..1u128 << items.len())
                .filter_map(|mask| gain(&items, bits(mask)))
                .max();
            let packed = pack(&items, None, 20_000);
            assert!(packed.proved, "case {case}");
            assert_eq!(gain(&items, packed.chosen), optimum, "case {case}");
            assert!(packed.greedy >= packed.best);
        }
    }

    #[test]
    fn improves_greedy_and_preserves_fallback_on_cutoff() {
        let items = vec![(vec![2, 70], 10), (vec![2], 7), (vec![70], 8)];
        let packed = pack(&items, None, 20_000);
        assert!(packed.proved);
        assert_eq!((packed.best, packed.greedy), (10, 10));
        assert_eq!(gain(&items, packed.chosen), Some(15));
        for cap in [0, 1, 2, 3] {
            let cut = pack(&items, None, cap);
            assert!(!cut.proved);
            assert_eq!(cut.nodes, cap);
            assert!(gain(&items, cut.chosen).unwrap() >= 10);
        }
        let expired = pack(&items, Some(Instant::now()), 20_000);
        assert!(!expired.proved);
        assert!(expired.chosen.is_empty());
    }

    #[test]
    fn supports_all_128_packages() {
        let items: Vec<_> = (0..128).rev().map(|i| (vec![i * 257], 2)).collect();
        let packed = pack(&items, None, 20_000);
        assert!(packed.proved);
        assert_eq!(packed.chosen, (0..128).collect::<Vec<_>>());
        assert_eq!(packed.greedy, 256);
    }
}
