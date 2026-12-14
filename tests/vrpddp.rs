use ails_rust::vrpddp::{solve, Instance, Options, Route, Solution};
use std::time::Duration;

struct Tiny {
    capacity: i64,
    delivery: Vec<i64>,
    pickup: Vec<i64>,
    distances: Vec<Vec<i64>>,
}

impl Tiny {
    fn instance(&self) -> Instance {
        Instance::new(
            self.capacity,
            self.delivery.clone(),
            self.pickup.clone(),
            self.distances.clone(),
        )
        .unwrap()
    }

    fn customer(&self, node: usize) -> usize {
        if node > self.delivery.len() {
            node - self.delivery.len()
        } else {
            node
        }
    }

    // Uses original customer IDs and subtracts deliveries from still-unserved cargo.
    // No instance methods are used to decide feasibility or objective.
    fn route_cost(&self, route: &[usize]) -> Option<i64> {
        let n = self.delivery.len();
        let mut remaining: i128 = route
            .iter()
            .filter(|&&node| node <= n)
            .map(|&node| i128::from(self.delivery[node - 1]))
            .sum();
        let mut collected = 0;
        let mut previous = 0;
        let mut objective = 0i128;
        if remaining > i128::from(self.capacity) {
            return None;
        }
        for &node in route {
            if previous > n && node == previous - n {
                return None;
            }
            let customer = self.customer(node);
            if node <= n {
                remaining -= i128::from(self.delivery[customer - 1]);
            } else {
                collected += i128::from(self.pickup[customer - 1]);
            }
            if remaining + collected > i128::from(self.capacity) {
                return None;
            }
            objective += i128::from(self.distances[self.customer(previous)][customer]);
            previous = node;
        }
        objective += i128::from(self.distances[self.customer(previous)][0]);
        i64::try_from(objective).ok()
    }

    fn assert_solution(&self, solution: &Solution) {
        let mut visits = vec![0; 2 * self.delivery.len() + 1];
        let cost: i64 = solution
            .routes
            .iter()
            .map(|route| {
                assert!(!route.is_empty());
                for &node in route {
                    assert_ne!(node, 0);
                    visits[node] += 1;
                }
                self.route_cost(route).expect("feasible load and order")
            })
            .sum();
        assert!(visits[1..].iter().all(|&count| count == 1));
        assert_eq!(solution.cost, cost);
    }
}

fn enumerate_routes(
    tiny: &Tiny,
    inst: &Instance,
    route: &mut Route,
    mask: usize,
    best_by_set: &mut [Option<i64>],
) {
    for service in 0..2 * tiny.delivery.len() {
        let bit = 1 << service;
        if mask & bit != 0 {
            continue;
        }
        let extended_mask = mask | bit;
        route.push(service + 1);
        let route_cost = tiny.route_cost(route);
        assert_eq!(inst.route_cost(route), route_cost, "route {route:?}");
        if let Some(cost) = route_cost {
            let best = &mut best_by_set[extended_mask];
            *best = Some(best.map_or(cost, |old| old.min(cost)));
        }
        // Even an infeasible partial permutation is checked when extended.
        enumerate_routes(tiny, inst, route, extended_mask, best_by_set);
        route.pop();
    }
}

fn exact_cost(tiny: &Tiny, inst: &Instance) -> i64 {
    let count = 1 << (2 * tiny.delivery.len());
    let mut route_cost = vec![None; count];
    enumerate_routes(tiny, inst, &mut Vec::new(), 0, &mut route_cost);
    let mut cover_cost = vec![i64::MAX; count];
    cover_cost[0] = 0;
    for mask in 1..count {
        let pivot = 1 << mask.trailing_zeros();
        let mut subset = mask;
        while subset != 0 {
            if subset & pivot != 0 {
                if let Some(cost) = route_cost[subset] {
                    cover_cost[mask] = cover_cost[mask].min(cover_cost[mask ^ subset] + cost);
                }
            }
            subset = (subset - 1) & mask;
        }
    }
    cover_cost[count - 1]
}

fn split_heavy() -> Tiny {
    Tiny {
        capacity: 10,
        delivery: vec![8, 2, 9],
        pickup: vec![8, 9, 2],
        distances: vec![
            vec![0, 50, 50, 50],
            vec![50, 0, 1, 1],
            vec![50, 1, 0, 1],
            vec![50, 1, 1, 0],
        ],
    }
}

#[test]
fn validates_load_coverage_order_and_zero_distance() {
    let tiny = Tiny {
        capacity: 10,
        delivery: vec![3, 5],
        pickup: vec![7, 1],
        distances: vec![vec![0, 9, 10], vec![9, 0, 0], vec![10, 0, 0]],
    };
    let inst = tiny.instance();
    assert_eq!(inst.n(), 2);
    assert_eq!(inst.capacity(), 10);
    assert_eq!(inst.demand(1), 3);
    assert_eq!(inst.demand(3), 7);
    assert_eq!(inst.dist(3, 4), 0);
    assert_eq!(inst.dist(3, 0), 9);
    assert_eq!(inst.route_cost(&[2, 1, 3, 4]), Some(20));
    assert_eq!(inst.route_cost(&[1, 3, 2, 4]), None);

    for routes in [
        vec![vec![1, 3, 2, 4]],
        vec![vec![3, 1], vec![2, 4]],
        vec![vec![1, 3], vec![2, 4, 4]],
        vec![vec![1, 3], vec![2]],
        vec![vec![0, 1, 3], vec![2, 4]],
        vec![vec![1, 3], vec![2, 5]],
    ] {
        assert!(inst.evaluate(&routes).is_err(), "routes {routes:?}");
    }
    let separated = inst.evaluate(&[vec![1, 2, 4], vec![3]]).unwrap();
    tiny.assert_solution(&separated);

    let full = Instance::new(10, vec![10], vec![10], vec![vec![0, 4], vec![4, 0]]).unwrap();
    assert_eq!(full.route_cost(&[1, 2]), Some(8));
    assert_eq!(full.evaluate(&[vec![1], vec![2]]).unwrap().cost, 16);
    assert!(full.evaluate(&[vec![2, 1]]).is_err());

    let zero_load = Instance::new(10, vec![0], vec![0], vec![vec![0, 4], vec![4, 3]]).unwrap();
    assert_eq!(zero_load.evaluate(&[vec![1, 2]]).unwrap().cost, 11);
    assert!(zero_load.evaluate(&[vec![1]]).is_err());
}

#[test]
fn rejects_malformed_instances_and_cost_overflow() {
    let matrix = vec![vec![0, 4], vec![4, 0]];
    assert!(Instance::new(0, vec![1], vec![1], matrix.clone()).is_err());
    assert!(Instance::new(1, vec![1], vec![], matrix.clone()).is_err());
    assert!(Instance::new(1, vec![-1], vec![1], matrix.clone()).is_err());
    assert!(Instance::new(1, vec![1], vec![2], matrix).is_err());
    for distances in [
        vec![vec![0]],
        vec![vec![0, 4], vec![4]],
        vec![vec![0, 4], vec![5, 0]],
        vec![vec![0, -1], vec![-1, 0]],
        vec![vec![0, i64::MAX], vec![i64::MAX, 0]],
    ] {
        assert!(Instance::new(1, vec![1], vec![1], distances).is_err());
    }
}

#[test]
fn exact_tiny_oracle_covers_pairing_and_selective_splitting() {
    let fixtures = [
        (
            Tiny {
                capacity: 10,
                delivery: vec![2, 3, 2],
                pickup: vec![3, 1, 2],
                distances: vec![
                    vec![0, 10, 12, 14],
                    vec![10, 0, 2, 4],
                    vec![12, 2, 0, 2],
                    vec![14, 4, 2, 0],
                ],
            },
            28,
        ),
        (split_heavy(), 202),
    ];
    let options = Options {
        seed: 4,
        time_limit: None,
        iterations: 800,
        ..Options::default()
    };
    for (tiny, expected) in fixtures {
        let inst = tiny.instance();
        let optimum = exact_cost(&tiny, &inst);
        assert_eq!(optimum, expected);

        let outcome = solve(&inst, &options, None).unwrap();
        tiny.assert_solution(&outcome.best);
        assert_eq!(outcome.best.cost, optimum);
        assert!(outcome.pool.len() <= options.pool_limit + outcome.best.routes.len());
        for route in &outcome.pool {
            assert!(!route.is_empty());
            assert!(tiny.route_cost(route).is_some());
        }
        assert!(outcome
            .best
            .routes
            .iter()
            .all(|route| outcome.pool.contains(route)));
    }
}

#[test]
fn fixed_serial_work_repeats_and_zero_budget_keeps_the_incumbent() {
    let tiny = split_heavy();
    let inst = tiny.instance();
    let options = Options {
        seed: 1729,
        workers: 1,
        time_limit: None,
        iterations: 100,
        pool_limit: 0,
        cooperate: false,
    };
    let first = solve(&inst, &options, None).unwrap();
    let second = solve(&inst, &options, None).unwrap();
    tiny.assert_solution(&first.best);
    assert_eq!(first.best, second.best);
    assert_eq!(first.pool, second.pool);
    assert_eq!(first.iterations, second.iterations);
    assert_eq!(first.accepted, second.accepted);
    assert_eq!(first.improvements, second.improvements);
    assert_eq!(first.pool, first.best.routes);

    let warm = inst.evaluate(&[vec![2, 1, 5], vec![3, 6, 4]]).unwrap();
    assert!(warm.cost < inst.fallback().cost);
    for stopped in [
        Options {
            iterations: 0,
            ..options.clone()
        },
        Options {
            time_limit: Some(Duration::ZERO),
            ..options.clone()
        },
    ] {
        let cold = solve(&inst, &stopped, None).unwrap();
        assert_eq!(cold.best, inst.fallback());
        let resumed = solve(&inst, &stopped, Some(&warm)).unwrap();
        assert_eq!(resumed.best, warm);
        assert_eq!(resumed.iterations, 0);
        let inconsistent = Solution {
            cost: warm.cost - 1,
            ..warm.clone()
        };
        assert!(solve(&inst, &stopped, Some(&inconsistent)).is_err());
    }
}
