use crate::dp::{self, Entry, GapRoute, Limits, Region, Stage, Stop};
use crate::regions::Arm;
use crate::vrpddp::{Instance, Route};
use std::time::Instant;

struct Random(u64);

impl Random {
    fn next(&mut self, upper: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 32) as usize) % upper
    }
}

fn walk(inst: &Instance, route: &[usize]) -> Option<i128> {
    let n = inst.n();
    let mut load: i128 = route
        .iter()
        .filter(|&&id| id <= n)
        .map(|&id| i128::from(inst.demand(id)))
        .sum();
    let bound = 0..=i128::from(inst.capacity());
    if !bound.contains(&load) {
        return None;
    }
    let mut previous = 0;
    let mut cost = 0i128;
    for &id in route {
        if id <= n {
            if previous == id + n {
                return None;
            }
            load -= i128::from(inst.demand(id));
        } else {
            load += i128::from(inst.demand(id));
        }
        if !bound.contains(&load) {
            return None;
        }
        cost += i128::from(inst.dist(previous, id));
        previous = id;
    }
    if previous != 0 {
        cost += i128::from(inst.dist(previous, 0));
    }
    Some(cost)
}

struct Enumeration<'a> {
    inst: &'a Instance,
    spec: &'a GapRoute,
    movable: &'a [usize],
    costs: Vec<Option<i128>>,
}

impl Enumeration<'_> {
    // Enumerate all interleavings and all assigned subsets. We test actual
    // starting delivery loads only after obtaining a complete sequence.
    fn visit(&mut self, j: usize, mask: usize, route: &mut Route) {
        if j == self.spec.fixed.len() {
            if let Some(cost) = walk(self.inst, route) {
                let best = &mut self.costs[mask];
                if best.is_none_or(|old| cost < old) {
                    *best = Some(cost);
                }
            }
        } else {
            route.push(self.spec.fixed[j]);
            self.visit(j + 1, mask, route);
            route.pop();
        }
        if self.spec.open[j] {
            for (bit, &node) in self.movable.iter().enumerate() {
                if mask & (1 << bit) == 0 {
                    route.push(node);
                    self.visit(j, mask | (1 << bit), route);
                    route.pop();
                }
            }
        }
    }
}

fn compare_table(
    inst: &Instance,
    spec: &GapRoute,
    movable: &[usize],
    tag: u64,
) -> (Vec<Option<Entry>>, Vec<Option<i128>>) {
    let result = dp::route_table(inst, spec, movable, &mut Limits::default()).unwrap();
    let mut oracle = Enumeration {
        inst,
        spec,
        movable,
        costs: vec![None; 1 << movable.len()],
    };
    oracle.visit(0, 0, &mut Route::new());
    for (mask, entry) in result.iter().enumerate() {
        assert_eq!(
            entry.as_ref().map(|e| e.cost),
            oracle.costs[mask],
            "seed {tag}, mask {mask}"
        );
        if let Some(entry) = entry {
            assert_eq!(walk(inst, &entry.route), Some(entry.cost));
            let mut fixed = 0;
            let mut seen = 0;
            for &node in &entry.route {
                if spec.fixed.get(fixed) == Some(&node) {
                    fixed += 1;
                } else {
                    assert!(spec.open[fixed]);
                    let bit = 1 << movable.iter().position(|&id| id == node).unwrap();
                    assert_eq!(seen & bit, 0);
                    seen |= bit;
                }
            }
            assert_eq!(fixed, spec.fixed.len());
            assert_eq!(seen, mask);
        }
    }
    (result, oracle.costs)
}

fn compare_region(inst: &Instance, region: &Region, tag: u64) {
    let (first, oracle_a) = compare_table(inst, &region.routes[0], &region.movable, tag);
    let (second, oracle_b) = compare_table(inst, &region.routes[1], &region.movable, tag);
    let expected = oracle_a
        .iter()
        .zip(oracle_b.iter().rev())
        .filter_map(|(&left, &right)| Some(left? + right?))
        .min();
    let tables = [first, second];
    let partition = dp::partition(&tables, &mut Limits::default()).unwrap();
    assert_eq!(partition.map(|(cost, _)| cost), expected, "seed {tag}");
    if let Some((cost, [i, j])) = partition {
        let selected = [&tables[0][i], &tables[1][j]];
        let reconstructed: Vec<_> = selected
            .into_iter()
            .filter_map(|entry| {
                let route = &entry.as_ref().unwrap().route;
                (!route.is_empty()).then(|| route.clone())
            })
            .collect();
        if let Ok(representable) = i64::try_from(cost) {
            assert_eq!(inst.evaluate(&reconstructed).unwrap().cost, representable);
        } else {
            assert!(inst.evaluate(&reconstructed).is_err());
        }
    }
}

#[test]
fn seeded_regions_match_every_oracle_subset_and_combined_optimum() {
    const SEEDS: u64 = 1024;
    let mut feasible = 0;
    for seed in 0..SEEDS {
        let mut rng = Random(530 + seed * 3779);
        let n = 3 + rng.next(3);
        let capacity = 1 + rng.next(12);
        let demand_limit = if seed % 2 == 0 {
            capacity / n
        } else {
            capacity
        };
        let mut make_demands = || (0..n).map(|_| rng.next(demand_limit + 1) as i64).collect();
        let delivery = make_demands();
        let pickup = make_demands();
        let mut matrix = vec![vec![0; n + 1]; n + 1];
        for i in 0..=n {
            for j in 0..=i {
                let value = rng.next(10) as i64;
                matrix[i][j] = value;
                matrix[j][i] = value;
            }
        }
        let inst = Instance::new(capacity as i64, delivery, pickup, matrix).unwrap();
        let mut services: Vec<_> = (1..=2 * n).collect();
        for i in (1..services.len()).rev() {
            services.swap(i, rng.next(i + 1));
        }
        let movable_count = rng.next(7);
        let movable = services[..movable_count].to_vec();
        let second = services.split_off(rng.next(services.len() + 1));
        let routes = [services, second].map(|mut incumbent| {
            if seed % 2 == 0 {
                incumbent.sort_by_key(|&node| node > n);
            }
            let mut spec = GapRoute {
                fixed: vec![],
                open: vec![rng.next(4) > 0],
            };
            for node in incumbent {
                if movable.contains(&node) {
                    if seed % 2 == 0 {
                        *spec.open.last_mut().unwrap() = true;
                    }
                } else {
                    spec.fixed.push(node);
                    spec.open.push(rng.next(4) > 0);
                }
            }
            spec
        });
        let region = Region {
            pair: [0, 1],
            movable,
            routes,
        };
        compare_region(&inst, &region, seed);
        feasible += usize::from(dp::solve(&inst, &region, &mut Limits::default()).is_ok());
    }
    assert!(feasible >= SEEDS as usize / 2);
    println!("{SEEDS} completed seeded regions, {feasible} feasible partitions");
}

#[test]
fn two_disjoint_insertions_strictly_improve_every_single_gap() {
    let n = 5;
    let mut matrix = vec![vec![100; n + 1]; n + 1];
    for (i, j) in [(0, 1), (1, 4), (4, 2), (2, 5), (5, 3), (3, 0)] {
        matrix[i][j] = 1;
        matrix[j][i] = 1;
    }
    let inst = Instance::new(10, vec![0; n], vec![0; n], matrix).unwrap();
    let mut region = Region {
        pair: [0, 1],
        movable: vec![4, 5],
        routes: [
            GapRoute {
                fixed: vec![1, 2, 3],
                open: vec![false, true, true, false],
            },
            GapRoute {
                fixed: (6..=10).collect(),
                open: vec![false; 6],
            },
        ],
    };
    compare_region(&inst, &region, 1024);
    let (cost, _, routes) = dp::solve(&inst, &region, &mut Limits::default()).unwrap();
    assert_eq!(routes[0], vec![1, 4, 2, 5, 3]);
    for j in 0..=3 {
        region.routes[0].open = (0..=3).map(|k| k == j).collect();
        let (single, _, _) = dp::solve(&inst, &region, &mut Limits::default()).unwrap();
        assert!(single > cost, "single gap {j} ties the disjoint optimum");
    }
}

#[test]
fn wide_arithmetic_and_matrix_rejection() {
    let mut matrix = vec![vec![0; 4]; 4];
    for (i, j) in [(1, 2), (2, 3)] {
        matrix[i][j] = i64::MAX;
        matrix[j][i] = i64::MAX;
    }
    let inst = Instance::new(i64::MAX, vec![0; 3], vec![0; 3], matrix.clone()).unwrap();
    let region = Region {
        pair: [0, 1],
        movable: vec![],
        routes: [
            GapRoute {
                fixed: vec![1, 2, 3, 4, 5, 6],
                open: vec![false; 7],
            },
            GapRoute {
                fixed: vec![],
                open: vec![false],
            },
        ],
    };
    compare_region(&inst, &region, 1025);
    assert!(dp::solve(&inst, &region, &mut Limits::default()).unwrap().0 > i128::from(i64::MAX));
    let inst = Instance::new(
        i64::MAX,
        vec![i64::MAX; 3],
        vec![i64::MAX; 3],
        matrix.clone(),
    )
    .unwrap();
    compare_region(&inst, &region, 1026);
    assert_eq!(
        dp::solve(&inst, &region, &mut Limits::default()),
        Err(Stop::Invalid)
    );
    matrix[1][2] -= 1;
    assert!(Instance::new(1, vec![0; 3], vec![0; 3], matrix)
        .unwrap_err()
        .contains("asymmetric"));
}

#[test]
fn depot_gaps_split_sites_and_exact_prefix_caps() {
    let inst = Instance::new(
        5,
        vec![3, 0, 2],
        vec![1, 2, 1],
        vec![
            vec![0, 0, 2, 1],
            vec![0, 3, 2, 3],
            vec![2, 2, 4, 2],
            vec![1, 3, 2, 5],
        ],
    )
    .unwrap();
    assert!(walk(&inst, &[4, 1, 2]).is_none());
    assert!(walk(&inst, &[4, 5, 2, 1]).is_none());
    assert!(walk(&inst, &[3, 1, 4, 2, 5]).is_some());
    let incumbent = inst.evaluate(&[vec![4, 2, 1], vec![5, 3, 6]]).unwrap();
    assert_eq!(walk(&inst, &incumbent.routes[0]), Some(4));
    assert_eq!(walk(&inst, &incumbent.routes[1]), Some(10));
    let region = Region {
        pair: [0, 1],
        movable: vec![1, 4, 5, 6],
        routes: [
            GapRoute {
                fixed: vec![2],
                open: vec![true, true],
            },
            GapRoute {
                fixed: vec![3],
                open: vec![true, true],
            },
        ],
    };
    compare_region(&inst, &region, 1027);
}

#[test]
fn interruption_never_replaces_the_checked_incumbent_with_partial_work() {
    let inst = Instance::new(4, vec![1; 4], vec![1; 4], vec![vec![1; 5]; 5]).unwrap();
    let incumbent = inst
        .evaluate(&[vec![1, 5, 2, 6], vec![3, 7, 4, 8]])
        .unwrap();
    let (uninterrupted, _) =
        crate::operator(&inst, &incumbent, Arm::Multi, 530, &mut Limits::default());
    assert!(uninterrupted.cost < incumbent.cost);
    for stage in [
        Stage::Allocate,
        Stage::Expand,
        Stage::Partition,
        Stage::Commit,
    ] {
        let mut limits = Limits {
            inject: Some(stage),
            ..Limits::default()
        };
        let (result, record) = crate::operator(&inst, &incumbent, Arm::Multi, 530, &mut limits);
        assert_eq!(record.stop, Some(Stop::Injected), "{stage:?}");
        assert_eq!(result, incumbent, "{stage:?}");
    }
    for (mut limits, reason) in [
        (
            Limits {
                work: Some(1),
                ..Limits::default()
            },
            Stop::Work,
        ),
        (
            Limits {
                deadline: Some(Instant::now()),
                ..Limits::default()
            },
            Stop::Time,
        ),
    ] {
        let (result, record) = crate::operator(&inst, &incumbent, Arm::Multi, 530, &mut limits);
        assert_eq!(record.stop, Some(reason));
        assert_eq!(result, incumbent);
    }
}
