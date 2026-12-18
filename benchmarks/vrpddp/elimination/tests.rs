use super::*;

fn reference_cost(instance: &Instance, route: &[usize]) -> Option<i64> {
    let n = instance.n();
    let mut current = 0i128;
    for &service in route {
        if service <= n {
            current += i128::from(instance.demand(service));
        }
    }
    if current > i128::from(instance.capacity()) {
        return None;
    }
    for (index, &service) in route.iter().enumerate() {
        if index > 0 && service <= n && route[index - 1] == n + service {
            return None;
        }
        if service <= n {
            current -= i128::from(instance.demand(service));
        } else {
            current += i128::from(instance.demand(service));
        }
        if current < 0 || current > i128::from(instance.capacity()) {
            return None;
        }
    }
    if route.is_empty() {
        return Some(0);
    }
    let cost = std::iter::once(&0)
        .chain(route)
        .zip(route.iter().chain(std::iter::once(&0)))
        .map(|(&left, &right)| i128::from(instance.dist(left, right)))
        .sum::<i128>();
    i64::try_from(cost).ok()
}

// The reference materializes every moved route and walks its load from scratch.
// It traverses one state at a time without cached profiles or beam pruning.
fn exact(
    instance: &Instance,
    routes: &[Route],
    outstanding: &[usize],
    chain: &[usize],
    previous_receiver: Option<usize>,
    max_depth: usize,
) -> Option<i64> {
    if outstanding.is_empty() {
        return routes.iter().try_fold(0i64, |cost, route| {
            cost.checked_add(reference_cost(instance, route)?)
        });
    }
    let mut services = Vec::new();
    for &service in outstanding {
        if chain.last().is_some_and(|&active| active != service) {
            continue;
        }
        let mut insertions = Vec::new();
        for (r, route) in routes.iter().enumerate() {
            if previous_receiver == Some(r) {
                continue;
            }
            for gap in 0..=route.len() {
                let mut changed = route.clone();
                changed.insert(gap, service);
                if let Some(cost) = reference_cost(instance, &changed) {
                    let delta =
                        i128::from(cost) - i128::from(reference_cost(instance, route).unwrap());
                    insertions.push((delta, r, changed));
                }
            }
        }
        insertions.sort_by_key(|entry| entry.0);
        let priority = match insertions.as_slice() {
            [] => 0,
            [_] => -i128::MAX,
            [first, second, ..] => first.0 - second.0,
        };
        services.push((insertions.len(), priority, service, insertions));
    }
    services.sort_by_key(|entry| (entry.0, entry.1, entry.2));
    let (_, _, service, moves) = services.remove(0);
    let mut pending: Vec<_> = outstanding
        .iter()
        .copied()
        .filter(|&id| id != service)
        .collect();
    if !moves.is_empty() {
        return moves
            .into_iter()
            .filter_map(|(_, r, changed)| {
                let mut branch = routes.to_vec();
                branch[r] = changed;
                exact(instance, &branch, &pending, &[], None, max_depth)
            })
            .min();
    }
    if chain.len().saturating_sub(1) >= max_depth {
        return None;
    }

    let mut best = None;
    for (r, route) in routes.iter().enumerate() {
        if previous_receiver == Some(r) {
            continue;
        }
        for (index, &removed) in route.iter().enumerate() {
            if chain.contains(&removed) {
                continue;
            }
            let mut branch_chain = if chain.is_empty() {
                vec![service]
            } else {
                chain.to_vec()
            };
            branch_chain.push(removed);
            pending.push(removed);
            for gap in 0..route.len() {
                let mut changed = route.clone();
                changed.remove(index);
                changed.insert(gap, service);
                if reference_cost(instance, &changed).is_some() {
                    let mut branch = routes.to_vec();
                    branch[r] = changed;
                    if let Some(score) = exact(
                        instance,
                        &branch,
                        &pending,
                        &branch_chain,
                        Some(r),
                        max_depth,
                    ) {
                        best = Some(best.map_or(score, |cost: i64| cost.min(score)));
                    }
                }
            }
            pending.pop();
        }
    }
    best
}

fn limits(max_depth: usize) -> Limits {
    Limits {
        deadline: None,
        work: u64::MAX,
        beam: usize::MAX,
        max_depth,
        random: false,
        seed: 530,
        interrupt_at: None,
    }
}

fn test_donor<'a>(
    instance: &'a Instance,
    baseline: &'a Solution,
    id: usize,
    limits: Limits,
) -> (State, Search<'a>, Donor) {
    let cost = reference_cost(instance, &baseline.routes[id]).unwrap();
    let initial = starting_state(baseline, id, cost);
    let mut search = Search {
        instance,
        baseline,
        limits,
        outcome: Outcome {
            best: baseline.clone(),
            best_closure: None,
            best_depth: 0,
            best_donor: None,
            events: Vec::new(),
            counts: Counts::default(),
        },
    };
    let mut donor = Donor {
        index: id,
        ..Donor::default()
    };
    search
        .search_donor(initial.clone(), &mut donor, usize::MAX)
        .unwrap();
    (initial, search, donor)
}

fn rand(seed: &mut u64, max: u64) -> u64 {
    *seed = seed
        .wrapping_mul(2862933555777941757)
        .wrapping_add(3037000493);
    (*seed >> 32) % max
}

#[test]
fn one_thousand_seeded_oracles_and_cached_placement_equivalence() {
    let mut probes = 0;
    let mut feasible = [0; 3];
    for original in 0..1024 {
        let mut seed = original + 530;
        let n = 3;
        let capacity = 10;
        let delivery = (0..n).map(|_| rand(&mut seed, 9) as i64).collect();
        let pickup = (0..n).map(|_| rand(&mut seed, 9) as i64).collect();
        let mut matrix = vec![vec![0; n + 1]; n + 1];
        for i in 0..=n {
            for j in 0..=i {
                let distance = rand(&mut seed, 33) as i64;
                matrix[i][j] = distance;
                matrix[j][i] = distance;
            }
        }
        let instance = Instance::new(capacity, delivery, pickup, matrix).unwrap();
        let mut active: Vec<_> = (1..=2 * n).collect();
        shuffled(&mut active, seed);
        let split: Vec<_> = active.chunks(2).map(|chunk| chunk.to_vec()).collect();
        let baseline = verify(&instance, &split).unwrap_or_else(|_| instance.fallback());
        let donor = original as usize % baseline.routes.len();
        for route in &baseline.routes {
            for removal in 0..=route.len() {
                let mut base = route.clone();
                if removal < route.len() {
                    base.remove(removal);
                }
                let profile = Profile::new(&instance, &base);
                for service in 1..=2 * n {
                    if base.contains(&service) {
                        continue;
                    }
                    for gap in 0..=base.len() {
                        let mut inserted = base.clone();
                        inserted.insert(gap, service);
                        assert_eq!(
                            profile.insert(&instance, &base, service, gap).ok(),
                            reference_cost(&instance, &inserted).map(i128::from)
                        );
                        probes += 1;
                    }
                }
            }
        }
        for (depth, count) in feasible.iter_mut().enumerate() {
            let (initial, search, attempted) =
                test_donor(&instance, &baseline, donor, limits(depth));
            let reference = exact(
                &instance,
                &initial.routes,
                &initial.outstanding,
                &[],
                None,
                depth,
            );
            assert_eq!(
                attempted.best_cost, reference,
                "seed {original}, depth {depth}"
            );
            assert_eq!(search.outcome.counts.truncated, "");
            if let Some(closure) = search.outcome.best_closure {
                assert_eq!(
                    verify(&instance, &closure.routes).unwrap().cost,
                    reference.unwrap()
                );
                *count += 1;
            }
        }
    }
    println!("seeds=1024 depth_comparisons=3072 cached_placement_probes={probes} feasible_by_depth={feasible:?}");
}

fn ejection_case() -> (Instance, Solution) {
    let instance = Instance::new(10, vec![5, 4, 3, 6], vec![0; 4], vec![vec![1; 5]; 5]).unwrap();
    let baseline = verify(&instance, &[vec![1, 5], vec![2, 3, 6, 7], vec![4, 8]]).unwrap();
    (instance, baseline)
}

#[test]
fn ejection_only_and_every_injected_checkpoint() {
    let (instance, baseline) = ejection_case();
    let saved = baseline.clone();
    assert_eq!(
        test_donor(&instance, &baseline, 0, limits(0)).2.best_cost,
        None
    );
    let (_, finished, donor) = test_donor(&instance, &baseline, 0, limits(1));
    assert_eq!(donor.best_depth, 1);
    assert_eq!(donor.best_cost, Some(baseline.cost - 1));
    let checkpoints = finished.outcome.counts.read_checks;
    for checkpoint in 1..=checkpoints {
        let mut interrupted = limits(1);
        interrupted.interrupt_at = Some(checkpoint);
        let (_, actual, _) = test_donor(&instance, &baseline, 0, interrupted);
        assert_eq!(actual.outcome.counts.truncated, "injected");
        assert_eq!(baseline, saved);
        let checked = verify(&instance, &actual.outcome.best.routes).unwrap();
        assert!(checked == baseline || checked.cost == donor.best_cost.unwrap());
    }
    let mut expired = limits(1);
    expired.deadline = Some(Instant::now());
    assert_eq!(
        test_donor(&instance, &baseline, 0, expired).1.outcome.best,
        baseline
    );
    println!("injected_checkpoints={checkpoints}");
}

#[test]
fn direct_closure_higher_cost_and_impossibility() {
    let cheap = Instance::new(10, vec![1, 1], vec![0, 0], vec![vec![1; 3]; 3]).unwrap();
    let baseline = cheap.fallback();
    assert_eq!(
        test_donor(&cheap, &baseline, 0, limits(0)).2.best_cost,
        Some(5)
    );

    let expensive = Instance::new(
        10,
        vec![1, 1],
        vec![0, 0],
        vec![vec![0, 1, 1], vec![1, 0, 100], vec![1, 100, 0]],
    )
    .unwrap();
    let baseline = expensive.fallback();
    let (_, result, donor) = test_donor(&expensive, &baseline, 0, limits(0));
    assert_eq!(result.outcome.best, baseline);
    assert_eq!(donor.best_cost, Some(102));

    let full = Instance::new(10, vec![6, 6], vec![0, 0], vec![vec![1; 3]; 3]).unwrap();
    let baseline = full.fallback();
    let result = eliminate(&full, &baseline, limits(2)).unwrap();
    assert_eq!(result.counts.eligibility, "capacity");
    assert_eq!(result.best, baseline);

    let fit_total = Instance::new(10, vec![6, 6, 6], vec![0; 3], vec![vec![1; 4]; 4]).unwrap();
    let baseline = fit_total.fallback();
    let result = eliminate(&fit_total, &baseline, limits(2)).unwrap();
    assert_eq!(result.counts.eligibility, "eligible");
    assert_eq!(result.best_closure, None);
}

#[test]
fn forbidden_arc_prefix_capacity_asymmetry_and_overflow() {
    let instance = Instance::new(10, vec![7, 0], vec![0, 8], vec![vec![1; 3]; 3]).unwrap();
    assert_eq!(
        Profile::new(&instance, &[1]).insert(&instance, &[1], 4, 0),
        Err(Infeasible::Prefix)
    );
    assert_eq!(
        Profile::new(&instance, &[3, 1]).insert(&instance, &[3, 1], 2, 0),
        Err(Infeasible::Arc)
    );
    assert!(Profile::new(&instance, &[3, 1])
        .insert(&instance, &[3, 1], 2, 1)
        .is_ok());
    assert!(Instance::new(10, vec![0], vec![0], vec![vec![0, 1], vec![2, 0]]).is_err());
    let huge = Instance::new(
        10,
        vec![0, 0],
        vec![0, 0],
        vec![vec![0, 1, 1], vec![1, 0, i64::MAX], vec![1, i64::MAX, 0]],
    )
    .unwrap();
    assert_eq!(
        Profile::new(&huge, &[1]).insert(&huge, &[1], 2, 1),
        Err(Infeasible::Overflow)
    );
}
