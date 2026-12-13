use std::cmp::Reverse;

use crate::{
    checker::{check_routes, CheckError, Fleet},
    instance::Instance,
    solution::Solution,
};

use super::{
    fleet_limit, fresh_solution, insert_best_fit, mark_dirty, strictly_better, ConstructionRng,
    Incumbent,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StartPolicy {
    worker: usize,
}

impl StartPolicy {
    pub(crate) fn for_worker(worker: usize) -> Self {
        assert!(worker < 8);
        Self { worker }
    }

    pub(crate) fn warm_removal_percent(self) -> Option<usize> {
        match self.worker {
            2 => Some(5),
            3 => Some(10),
            _ => None,
        }
    }

    pub(crate) fn fresh_only(self) -> bool {
        self.worker >= 4
    }

    pub(crate) fn cold(
        self,
        instance: &Instance,
        fleet: Fleet,
        seed: u64,
        stop: &mut dyn FnMut() -> bool,
    ) -> Option<Solution> {
        if self.worker == 0 {
            return fresh_solution(instance, fleet, 0, &mut ConstructionRng(seed), stop);
        }
        if stop() {
            return None;
        }
        let customers = instance.size() - 1;
        let slots = match fleet {
            Fleet::Exactly(limit) => limit,
            Fleet::AtMost(_) if self.fresh_only() => fleet_limit(fleet).min(customers),
            Fleet::AtMost(_) => instance.min_number_routes().max(usize::from(customers > 0)),
        };
        let mut pending: Vec<_> = (1..instance.size()).collect();
        // Domain-separate attempt zero from the original restart stream.
        shuffle(
            &mut pending,
            &mut ConstructionRng(seed ^ 0x55CE_EA23_D630_E7ED),
        );
        if matches!(self.worker, 1 | 4 | 5) {
            pending.sort_by_key(|&node| Reverse(instance.demand[node]));
        }
        let mut solution = Solution::new(instance.size(), slots);
        for node in pending {
            if !insert_best_fit(instance, &mut solution, node, stop) {
                return None;
            }
        }
        mark_dirty(&mut solution);
        Some(solution)
    }
}

pub(crate) fn perturb_warm(
    instance: &Instance,
    fleet: Fleet,
    initial: &Solution,
    seed: u64,
    percent: usize,
    stop: &mut dyn FnMut() -> bool,
) -> Option<Solution> {
    if stop() {
        return None;
    }
    let mut pending: Vec<_> = (1..instance.size()).collect();
    let quota = pending.len().saturating_mul(percent).div_ceil(100);
    // Use a separate construction stream and retain the original candidate for fallback.
    shuffle(
        &mut pending,
        &mut ConstructionRng(seed ^ 0xC4F7_81C7_7916_A82B),
    );
    let mut candidate = initial.clone();
    let mut removed = Vec::new();
    for node in pending {
        if removed.len() == quota {
            break;
        }
        if stop() {
            return None;
        }
        let route = candidate.route_of(node);
        if matches!(fleet, Fleet::Exactly(_)) && candidate.routes[route].len() == 1 {
            continue;
        }
        candidate.remove(node, instance);
        removed.push(node);
    }
    for node in removed {
        if !insert_best_fit(instance, &mut candidate, node, stop) {
            return None;
        }
    }
    mark_dirty(&mut candidate);
    Some(candidate)
}

fn shuffle(values: &mut [usize], rng: &mut ConstructionRng) {
    for end in (1..values.len()).rev() {
        let index = (rng.next() % (end as u64 + 1)) as usize;
        values.swap(index, end);
    }
}

pub(crate) fn undirected_edges(routes: &[Vec<usize>]) -> Vec<(usize, usize)> {
    let mut edges = Vec::new();
    for route in routes.iter().filter(|route| !route.is_empty()) {
        let mut previous = 0;
        for next in route.iter().copied().chain(std::iter::once(0)) {
            edges.push((previous.min(next), previous.max(next)));
            previous = next;
        }
    }
    edges.sort_unstable();
    edges
}

fn sufficiently_different(reference: &[Vec<usize>], donor: &[Vec<usize>]) -> bool {
    let reference = undirected_edges(reference);
    let donor = undirected_edges(donor);
    let total = reference.len().max(donor.len());
    let mut common = 0;
    let (mut left, mut right) = (0, 0);
    while left < reference.len() && right < donor.len() {
        match reference[left].cmp(&donor[right]) {
            std::cmp::Ordering::Less => left += 1,
            std::cmp::Ordering::Greater => right += 1,
            std::cmp::Ordering::Equal => {
                common += 1;
                left += 1;
                right += 1;
            }
        }
    }
    total > 0 && total - common >= total.div_ceil(20)
}

// The donor was checked before publication. Rebuild using only its route order and
// independently recheck the copy before the receiver touches its search state.
pub(crate) fn prepare_import(
    instance: &Instance,
    fleet: Fleet,
    reference: &Solution,
    donor: &Incumbent,
) -> Result<Option<Solution>, CheckError> {
    let reference_cost = check_routes(instance, &reference.routes, fleet, None)?.cost;
    if !strictly_better(donor.cost, reference_cost)
        || !sufficiently_different(&reference.routes, &donor.solution.routes)
    {
        return Ok(None);
    }
    let mut imported =
        Solution::from_routes(instance.size(), donor.solution.routes.clone(), instance);
    mark_dirty(&mut imported);
    check_routes(instance, &imported.routes, fleet, Some(donor.cost))?;
    Ok(Some(imported))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::Cost;

    fn line(customers: usize) -> Instance {
        Instance::from_matrix(
            i64::try_from(customers).unwrap(),
            std::iter::once(0)
                .chain(std::iter::repeat_n(1, customers))
                .collect(),
            (0..=customers)
                .map(|row| {
                    (0..=customers)
                        .map(|col| row.abs_diff(col) as u64)
                        .collect()
                })
                .collect(),
            customers,
        )
        .unwrap()
    }

    #[test]
    fn cold_uses_specified_slots_and_original_worker_order() {
        let instance = line(12);
        for worker in 0..8 {
            let solution = StartPolicy::for_worker(worker)
                .cold(&instance, Fleet::AtMost(6), worker as u64, &mut || false)
                .unwrap();
            assert_eq!(solution.routes.len(), if worker < 4 { 1 } else { 6 });
            check_routes(&instance, &solution.routes, Fleet::AtMost(6), None).unwrap();
            let exact = StartPolicy::for_worker(worker)
                .cold(&instance, Fleet::Exactly(6), worker as u64, &mut || false)
                .unwrap();
            assert_eq!(exact.routes.len(), 6);
        }
        let expected = fresh_solution(
            &instance,
            Fleet::AtMost(6),
            0,
            &mut ConstructionRng(0),
            &mut || false,
        )
        .unwrap();
        let original = StartPolicy::for_worker(0)
            .cold(&instance, Fleet::AtMost(6), 0, &mut || false)
            .unwrap();
        assert_eq!(original.routes, expected.routes);
    }

    #[test]
    fn warm_perturbation_caps_removal_at_exact_occupancy() {
        let instance = line(3);
        let routes = vec![vec![1], vec![2], vec![3]];
        let initial = Solution::from_routes(instance.size(), routes.clone(), &instance);
        for percent in [5, 10, 100] {
            let reopened = perturb_warm(
                &instance,
                Fleet::Exactly(3),
                &initial,
                41,
                percent,
                &mut || false,
            )
            .unwrap();
            assert_eq!(reopened.routes, routes);
            check_routes(&instance, &reopened.routes, Fleet::Exactly(3), None).unwrap();
        }
        assert!(
            perturb_warm(&instance, Fleet::Exactly(3), &initial, 41, 5, &mut || true).is_none()
        );
        assert_eq!(initial.routes, routes);
    }

    #[test]
    fn edge_multiset_is_canonical_and_retains_singleton_multiplicity() {
        let edges = undirected_edges(&[vec![2, 3], vec![], vec![1]]);
        assert_eq!(edges, [(0, 1), (0, 1), (0, 2), (0, 3), (2, 3)]);
        assert_eq!(edges, undirected_edges(&[vec![1], vec![3, 2]]));
        assert!(!sufficiently_different(
            &[vec![2, 3], vec![1]],
            &[vec![1], vec![3, 2]]
        ));
        assert!(sufficiently_different(
            &[vec![2, 1], vec![3]],
            &[vec![1], vec![3, 2]]
        ));
    }

    #[test]
    fn import_requires_better_cost_different_edges_and_rebuilds_state() {
        let instance = line(4);
        let reference = Solution::from_routes(instance.size(), vec![vec![2, 4, 1, 3]], &instance);
        let donor = Incumbent {
            solution: Solution::from_routes(instance.size(), vec![vec![1, 2, 3, 4]], &instance),
            cost: Cost::Integer(8),
            iteration: 1,
        };
        let rebuilt = prepare_import(&instance, Fleet::Exactly(1), &reference, &donor)
            .unwrap()
            .unwrap();
        assert_eq!(rebuilt.routes, donor.solution.routes);
        assert_eq!(rebuilt.load(0), 4);
        assert_eq!(rebuilt.next(3), 4);
        assert!(rebuilt.node_modified.iter().all(|&value| value));
        assert!(
            prepare_import(&instance, Fleet::Exactly(1), &rebuilt, &donor)
                .unwrap()
                .is_none()
        );

        let false_claim = Incumbent {
            cost: Cost::Integer(7),
            ..donor
        };
        assert!(matches!(
            prepare_import(&instance, Fleet::Exactly(1), &reference, &false_claim),
            Err(CheckError::ObjectiveMismatch { .. })
        ));
    }
}
