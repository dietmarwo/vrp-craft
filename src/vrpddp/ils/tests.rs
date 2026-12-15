use crate::vrpddp::{Instance, Route};

use super::rng::Rng;
use super::state::{Model, Profile, RouteScore, State};
use super::IlsMode;

fn positive_diagonal_instance(capacity: i64) -> Instance {
    Instance::new(
        capacity,
        vec![0, 2, 5, 1, 4, 6],
        vec![4, 1, 0, 6, 5, 2],
        (0usize..=6)
            .map(|i| {
                (0usize..=6)
                    .map(|j| ((i * j + i.abs_diff(j) * 3 + i + j) % 9) as i64)
                    .collect()
            })
            .collect(),
    )
    .unwrap()
}

pub(super) fn replay(instance: &Instance, mode: IlsMode, route: &[usize]) -> RouteScore {
    if route.is_empty() {
        return RouteScore::default();
    }
    let n = instance.n();
    let services: Route = match mode {
        IlsMode::Joint => route.iter().flat_map(|&id| [id, id + n]).collect(),
        IlsMode::Separate => route.to_vec(),
    };
    let mut load: i128 = services
        .iter()
        .filter(|&&id| id <= n)
        .map(|&id| i128::from(instance.demand(id)))
        .sum();
    let mut peak = load;
    let (mut previous, mut distance) = (0, 0i128);
    for id in services {
        let quantity = i128::from(instance.demand(id));
        load += if id <= n { -quantity } else { quantity };
        peak = peak.max(load);
        distance += i128::from(instance.dist(previous, id));
        previous = id;
    }
    distance += i128::from(instance.dist(previous, 0));
    RouteScore {
        distance,
        excess: (peak - i128::from(instance.capacity())).max(0),
    }
}

#[test]
fn conversion_matches_physical_load_and_cost() {
    let instance = positive_diagonal_instance(100);
    let mut rng = Rng::new(737);
    for mode in [IlsMode::Joint, IlsMode::Separate] {
        let model = Model::new(&instance, mode);
        let mut ids: Route = (1..=model.activities).collect();
        for _ in 0..5_000 {
            rng.shuffle(&mut ids);
            let route_size = 2 + rng.index(model.activities - 1);
            let routes = ids
                .chunks(route_size)
                .map(<[usize]>::to_vec)
                .collect::<Vec<_>>();
            let state = State::new(&model, routes.clone());
            let checked = state.export(&model).unwrap();
            assert_eq!(
                checked.cost as i128,
                routes
                    .iter()
                    .map(|route| replay(&instance, mode, route).distance)
                    .sum()
            );
            for (raw, expanded) in routes.iter().zip(&checked.routes) {
                let restored = match mode {
                    IlsMode::Joint => {
                        assert!(expanded
                            .chunks_exact(2)
                            .all(|pair| pair[0] + instance.n() == pair[1]));
                        expanded.iter().step_by(2).copied().collect::<Route>()
                    }
                    IlsMode::Separate => {
                        let valid = raw.windows(2).all(|p| p[0] != p[1] + instance.n());
                        if !valid {
                            let location = |id: &usize| (id - 1) % instance.n();
                            assert!(raw.iter().map(location).eq(expanded.iter().map(location)));
                            let original = replay(&instance, mode, raw);
                            let normalized = replay(&instance, mode, expanded);
                            assert_eq!(original.distance, normalized.distance);
                            assert!(original.excess >= normalized.excess);
                            continue;
                        }
                        expanded.clone()
                    }
                };
                assert_eq!(raw, &restored);
            }
        }
    }
}

#[test]
fn reverse_and_boundary_fragments_match_direct_replay() {
    let instance = positive_diagonal_instance(6);
    let mut rng = Rng::new(529);
    for mode in [IlsMode::Joint, IlsMode::Separate] {
        let model = Model::new(&instance, mode);
        let mut nodes = (1..=model.activities).collect::<Vec<_>>();
        for _ in 0..50 {
            rng.shuffle(&mut nodes);
            for orientation in [nodes.clone(), nodes.iter().rev().copied().collect()] {
                let profile = Profile::new(orientation.clone(), &model);
                for start in 0..=orientation.len() {
                    for end in start..=orientation.len() {
                        let fragment = profile.segment(start, end, &model);
                        assert_eq!(
                            fragment.score(&model),
                            replay(&instance, mode, &orientation[start..end])
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn wide_costs_and_excesses_never_export_an_invalid_cover() {
    let high = i64::MAX;
    let instance = Instance::new(
        high,
        vec![high, high],
        vec![0, high],
        vec![vec![0, 0, 0], vec![0, 0, high], vec![0, high, 0]],
    )
    .unwrap();
    let joint = Model::new(&instance, IlsMode::Joint);
    let overloaded = State::new(&joint, vec![vec![1, 2]]);
    assert!(!overloaded.score().feasible());
    assert!(overloaded.score().penalized(100_000.0) > high.into());
    assert!(overloaded.export(&joint).is_err());
    assert!(State::new(&joint, vec![vec![1]]).export(&joint).is_err());
    assert!(State::new(&joint, vec![vec![1], vec![1]])
        .export(&joint)
        .is_err());
    assert_eq!(
        State::new(&joint, vec![vec![1], vec![2]]).export(&joint),
        Ok(instance.fallback())
    );

    let separate = Model::new(&instance, IlsMode::Separate);
    let too_costly = State::new(&separate, vec![vec![1, 4, 3], vec![2]]);
    assert!(too_costly.score().distance > high.into());
    assert!(too_costly.score().feasible());
    assert!(too_costly.export(&separate).is_err());

    let coeff = 0.5 - f64::EPSILON;
    let score = super::state::Score::for_test(100, &[2, 2]);
    assert_eq!(score.penalized(coeff), 100);
    assert_eq!(score.penalized(0.5), 102);
}

#[test]
fn tiny_exhaustive_joint_optimum_is_restricted() {
    let instance = Instance::new(
        7,
        vec![4, 7, 6],
        vec![3, 2, 5],
        vec![
            vec![0, 9, 2, 12],
            vec![9, 0, 7, 1],
            vec![2, 7, 0, 9],
            vec![12, 1, 9, 0],
        ],
    )
    .unwrap();

    fn enumerate(
        order: &mut [usize],
        depth: usize,
        instance: &Instance,
        mode: IlsMode,
        best: &mut i128,
    ) {
        if depth != order.len() {
            for i in depth..order.len() {
                order.swap(i, depth);
                enumerate(order, depth + 1, instance, mode, best);
                order.swap(i, depth);
            }
            return;
        }
        for mask in 0usize..(1 << (order.len() - 1)) {
            if mask.count_ones() as usize >= instance.n() {
                continue;
            }
            let mut start = 0;
            let mut cost = 0;
            let mut feasible = true;
            for end in 1..=order.len() {
                if end == order.len() || mask & (1 << (end - 1)) != 0 {
                    let score = replay(instance, mode, &order[start..end]);
                    if score.excess != 0 {
                        feasible = false;
                        break;
                    }
                    start = end;
                    cost += score.distance;
                }
            }
            if feasible {
                *best = (*best).min(cost);
            }
        }
    }

    for (mode, optimum) in [(IlsMode::Joint, 46), (IlsMode::Separate, 45)] {
        let model = Model::new(&instance, mode);
        let mut order = (1..=model.activities).collect::<Vec<_>>();
        let mut best = i128::MAX;
        enumerate(&mut order, 0, &instance, mode, &mut best);
        assert_eq!(best, optimum);
    }
}
