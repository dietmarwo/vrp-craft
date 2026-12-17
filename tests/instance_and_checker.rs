use ails_rust::checker::{
    check_external_routes, check_routes, check_vehicle_routes, exhaustive_optimum, CheckError,
    Cost, Fleet,
};
use ails_rust::instance::Instance;
use std::fs;
use std::path::{Path, PathBuf};

fn project_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

#[test]
fn java_distance_bits_and_order_of_every_knn_row() {
    let fixtures = [
        (
            "vendor/ails-java/data/E-n22-k4.vrp",
            "E-n22-k4-rounded",
            true,
        ),
        ("vendor/ails-java/data/X-n10.vrp", "X-n10-rounded", true),
        ("vendor/ails-java/data/X-n10.vrp", "X-n10-unrounded", false),
        (
            "vendor/ails-java/data/X-n101-k25.vrp",
            "X-n101-k25-rounded",
            true,
        ),
        (
            "fixtures/duplicate-and-tie.vrp",
            "duplicate-and-tie-rounded",
            true,
        ),
        (
            "fixtures/duplicate-and-tie.vrp",
            "duplicate-and-tie-unrounded",
            false,
        ),
        ("fixtures/lower-row.vrp", "lower-row-rounded", true),
    ];
    for (path, expected, rounded) in fixtures {
        let instance = Instance::read(project_path(path), rounded, 100).unwrap();
        let data = fs::read_to_string(project_path(&format!(
            "validation/instances/{expected}.tsv"
        )))
        .unwrap();
        let mut distances = Vec::new();
        let mut neighbors = Vec::new();
        for row in data.lines() {
            if let Some(fields) = row.strip_prefix("dist\t") {
                let (index, values) = fields.split_once('\t').unwrap();
                let index = index.parse::<usize>().unwrap();
                assert_eq!(index, distances.len());
                let expected: Vec<_> = values
                    .split(',')
                    .map(|key| u32::from_str_radix(key, 16).unwrap())
                    .collect();
                let actual: Vec<_> = (0..instance.size())
                    .map(|column| (instance.dist(index, column) as f32).to_bits())
                    .collect();
                assert_eq!(actual, expected, "{path} row {index} distances");
                distances.push(index);
            } else if let Some(fields) = row.strip_prefix("knn\t") {
                let (index, values) = fields.split_once('\t').unwrap();
                let index = index.parse::<usize>().unwrap();
                assert_eq!(index, neighbors.len());
                let expected: Vec<_> = values
                    .split(',')
                    .map(|node| node.parse::<usize>().unwrap())
                    .collect();
                assert_eq!(instance.knn[index], expected, "{path} row {index} KNN");
                neighbors.push(index);
            }
        }
        assert_eq!(distances.len(), instance.size());
        assert_eq!(neighbors.len(), instance.size());
    }
}

#[test]
fn rounded_java_overflow_is_exposed_and_rejected() {
    let java = include_str!("../validation/instances/wide-euclidean-rounded.tsv");
    let (_, weight) = java
        .lines()
        .find(|line| line.starts_with("dist\t0\t"))
        .unwrap()
        .split_once(',')
        .unwrap();
    assert_eq!(
        f32::from_bits(u32::from_str_radix(weight, 16).unwrap()),
        -25_536.0
    );
    let path = project_path("fixtures/wide-euclidean.vrp");
    let error = Instance::read(&path, true, 100).unwrap_err();
    assert!(error.to_string().contains("32767"));
    assert_eq!(
        Instance::read(path, false, 100).unwrap().dist(0, 1),
        40_000.0
    );
}

#[test]
fn folded_explicit_is_read_without_display_coords() {
    let instance = Instance::read(
        project_path("vendor/ails-java/data/E-n13-k4.vrp"),
        true,
        100,
    )
    .unwrap();
    assert_eq!(instance.size(), 13);
    assert_eq!(instance.dist(0, 1), 9.0);
    assert_eq!(instance.dist(0, 12), 18.0);
    assert!(instance.has_integer_costs());
}

#[test]
fn directed_dispatch_costs_and_external_id_mapping() {
    let fixture = "\
NAME : wide
EDGE_WEIGHT_UNIT : meters
DIMENSION : 3
CAPACITY : 10
EDGE_WEIGHT_TYPE : EXPLICIT
EDGE_WEIGHT_FORMAT : FULL_MATRIX
EDGE_WEIGHT_SECTION
0.0 3.00 18446744073709551615
6 0 7
9007199254740993 9 0
DEMAND_SECTION
40 3
10 2
30 0
DEPOT_SECTION
30
-1
EOF";
    let instance = Instance::parse(fixture, true, 100).unwrap();
    assert_eq!(instance.external_id(0), Some(30));
    assert_eq!(instance.internal_id(10), Some(1));
    assert_eq!(instance.internal_id(40), Some(2));
    assert!(!instance.is_symmetric());
    assert_eq!(instance.cost_unit.as_deref(), Some("meters"));
    let first = check_external_routes(&instance, &[vec![10, 40]], Fleet::Exactly(1), None).unwrap();
    assert_eq!(first.cost, Cost::Integer(18_446_744_073_709_551_630));
    let reverse =
        check_external_routes(&instance, &[vec![40, 10]], Fleet::Exactly(1), None).unwrap();
    assert_eq!(reverse.cost, Cost::Integer(9_007_199_254_741_003));
    assert_eq!(
        exhaustive_optimum(&instance, Fleet::AtMost(1))
            .unwrap()
            .unwrap()
            .cost,
        reverse.cost
    );
    assert!(matches!(
        check_external_routes(&instance, &[vec![40, 99]], Fleet::Exactly(1), None),
        Err(CheckError::UnknownExternalId(99))
    ));
}

#[test]
fn validates_java_known_routes_independently() {
    let instance = Instance::read(
        project_path("vendor/ails-java/data/E-n22-k4.vrp"),
        true,
        100,
    )
    .unwrap();
    let java = include_str!("../validation/java/fixtures/pristine-E-n22-k4.txt");
    let result = java
        .lines()
        .find(|line| line.starts_with("result\t"))
        .unwrap();
    let mut fields = result.split('\t').skip(2);
    let claim = fields.next().unwrap().parse().unwrap();
    let routes: Vec<Vec<usize>> = fields
        .next()
        .unwrap()
        .split(';')
        .map(|csv| {
            let nodes: Vec<usize> = csv.split(',').map(|node| node.parse().unwrap()).collect();
            assert_eq!(nodes[0], 0);
            assert_eq!(nodes[nodes.len() - 1], 0);
            nodes[1..nodes.len() - 1].to_vec()
        })
        .collect();
    let checked = check_routes(
        &instance,
        &routes,
        Fleet::Exactly(4),
        Some(Cost::Integer(claim)),
    )
    .unwrap();
    assert_eq!(checked.nonempty_routes, 4);
    assert_eq!(checked.cost, Cost::Integer(375));
}

#[test]
fn rejects_corrupted_routes_and_validates_idle_vehicles() {
    let instance = Instance::read(project_path("fixtures/lower-row.vrp"), true, 100).unwrap();
    let valid = vec![vec![1, 2], vec![], vec![3]];
    let checked =
        check_routes(&instance, &valid, Fleet::AtMost(3), Some(Cost::Integer(95))).unwrap();
    assert_eq!(checked.loads, vec![2, 0, 1]);
    assert!(matches!(
        check_routes(&instance, &valid, Fleet::Exactly(3), None),
        Err(CheckError::FleetMismatch { .. })
    ));
    assert!(matches!(
        check_routes(&instance, &valid, Fleet::AtMost(1), None),
        Err(CheckError::FleetMismatch { .. })
    ));
    assert!(matches!(
        check_routes(&instance, &valid, Fleet::AtMost(3), Some(Cost::Integer(94))),
        Err(CheckError::ObjectiveMismatch { .. })
    ));
    for (routes, error) in [
        (
            vec![vec![1, 2, 3]],
            CheckError::OverCapacity {
                route: 0,
                load: 3,
                capacity: 2,
            },
        ),
        (
            vec![vec![1], vec![1, 2], vec![3]],
            CheckError::DuplicateCustomer(1),
        ),
        (vec![vec![1], vec![3]], CheckError::MissingCustomer(2)),
        (
            vec![vec![1], vec![0, 2], vec![3]],
            CheckError::InvalidCustomer {
                route: 1,
                customer: 0,
            },
        ),
        (
            vec![vec![1], vec![4, 2], vec![3]],
            CheckError::InvalidCustomer {
                route: 1,
                customer: 4,
            },
        ),
    ] {
        assert_eq!(
            check_routes(&instance, &routes, Fleet::AtMost(3), None),
            Err(error)
        );
    }
    assert_eq!(
        check_vehicle_routes(
            &instance,
            &[(11, vec![1, 2]), (11, vec![3])],
            Fleet::AtMost(3),
            None
        ),
        Err(CheckError::DuplicateVehicle(11))
    );
}

#[test]
fn oracle_agrees_with_checker_and_proves_bin_packing_infeasibility() {
    let instance = Instance::read(project_path("fixtures/lower-row.vrp"), true, 100).unwrap();
    let optimum = exhaustive_optimum(&instance, Fleet::Exactly(2))
        .unwrap()
        .unwrap();
    assert_eq!(optimum.cost, Cost::Integer(95));
    assert!(check_routes(
        &instance,
        &optimum.routes,
        Fleet::Exactly(2),
        Some(optimum.cost)
    )
    .is_ok());
    let instance = Instance::from_matrix(5, vec![0, 3, 3, 3], vec![vec![0; 4]; 4], 0).unwrap();
    assert_eq!(instance.min_number_routes(), 2);
    assert!(exhaustive_optimum(&instance, Fleet::AtMost(2))
        .unwrap()
        .is_none());
    assert_eq!(
        exhaustive_optimum(&instance, Fleet::Exactly(3))
            .unwrap()
            .unwrap()
            .routes
            .len(),
        3
    );
}

#[test]
fn one_zero_demand_customer_is_still_mandatory_and_empty_depot_works() {
    let instance = Instance::from_euclidean(1, vec![0, 0], vec![(0.0, 0.0); 2], true, 3).unwrap();
    assert_eq!(instance.knn, [vec![1], vec![0]]);
    assert!(matches!(
        check_routes(&instance, &[vec![]], Fleet::AtMost(1), None),
        Err(CheckError::MissingCustomer(1))
    ));
    let optimum = exhaustive_optimum(&instance, Fleet::AtMost(1))
        .unwrap()
        .unwrap();
    assert_eq!(optimum.routes, [vec![1]]);
    assert_eq!(optimum.cost, Cost::Integer(0));
    let empty = Instance::from_euclidean(1, vec![0], vec![(0.0, 0.0)], true, 100).unwrap();
    assert!(empty.knn[0].is_empty());
    assert_eq!(
        check_routes(&empty, &[vec![]], Fleet::Exactly(0), None)
            .unwrap()
            .cost,
        Cost::Integer(0)
    );
    assert!(exhaustive_optimum(&empty, Fleet::Exactly(1))
        .unwrap()
        .is_none());
}

#[test]
fn floating_claims_use_tolerance_and_require_finite_nonnegative_values() {
    let instance =
        Instance::from_euclidean(1, vec![0, 1], vec![(0.0, 0.0), (1.0, 1.0)], false, 1).unwrap();
    let routes = vec![vec![1]];
    let policy = Fleet::Exactly(1);
    let cost = check_routes(&instance, &routes, policy, None)
        .unwrap()
        .cost
        .as_f64();
    assert!(check_routes(
        &instance,
        &routes,
        policy,
        Some(Cost::Floating(cost + 1e-8))
    )
    .is_ok());
    for corrupt in [f64::NAN, f64::INFINITY, -1.0, cost + 1e-2] {
        assert!(matches!(
            check_routes(&instance, &routes, policy, Some(Cost::Floating(corrupt))),
            Err(CheckError::ObjectiveMismatch { .. })
        ));
    }
}

#[test]
fn rejects_mismatched_malformed_and_unsupported_input() {
    let coordinate = include_str!("../fixtures/duplicate-and-tie.vrp");
    for (old, new) in [
        ("DIMENSION : 6", "DIMENSION : 7"),
        ("4 1 0", "7 1 0"),
        ("4 1 0", "4 NaN 0"),
        ("4 1 0", "4 inf 0"),
        ("1 0\n2 2", "1 1\n2 2"),
        ("4 0\n5 3", "4 -1\n5 3"),
        ("4 0\n5 3", "5 0\n5 3"),
        ("1\n-1", "1\n2\n-1"),
        ("1\n-1", "99\n-1"),
        ("EOF", ""),
        ("EDGE_WEIGHT_TYPE : EUC_2D", "EDGE_WEIGHT_TYPE : MAN_2D"),
    ] {
        assert!(
            Instance::parse(&coordinate.replace(old, new), true, 100).is_err(),
            "{old:?} -> {new:?}"
        );
    }
    let explicit = include_str!("../fixtures/lower-row.vrp");
    for weight in ["-3", "inf", "NaN", "bogus"] {
        assert!(Instance::parse(
            &explicit.replace("\n23\n", &format!("\n{weight}\n")),
            true,
            100
        )
        .is_err());
    }
    assert!(Instance::parse(&explicit.replace("\n23\n", "\n23 24\n"), true, 100).is_err());
    assert!(Instance::from_matrix(5, vec![0, i64::MAX, 1], vec![vec![0; 3]; 3], 0).is_err());
}

#[test]
fn coordinate_storage_modes_agree_on_distances_and_exact_top_k() {
    use ails_rust::instance::CoordinateStorage::{Dense, OnDemand};

    let euclidean = include_str!("../fixtures/duplicate-and-tie.vrp");
    let polar = euclidean.replace("EUC_2D", "COORD_POLAR");
    let rounded_integer = include_str!("../vendor/ails-java/data/X-n101-k25.vrp");
    let wide = include_str!("../fixtures/wide-euclidean.vrp");
    for (input, rounded) in [
        (euclidean, true),
        (euclidean, false),
        (polar.as_str(), true),
        (rounded_integer, true),
        (rounded_integer, false),
        (wide, false),
    ] {
        for limit in [0, 1, 5, 23, 100] {
            let dense = Instance::parse_with_storage(input, rounded, limit, Dense).unwrap();
            let online = Instance::parse_with_storage(input, rounded, limit, OnDemand).unwrap();
            assert!(online.uses_on_demand_distances());
            assert!(!dense.uses_on_demand_distances());
            assert_eq!(dense.knn, online.knn);
            assert_eq!(dense.has_integer_costs(), online.has_integer_costs());
            assert_eq!(dense.min_dist.to_bits(), online.min_dist.to_bits());
            assert_eq!(dense.largest_dist.to_bits(), online.largest_dist.to_bits());
            for i in 0..dense.size() {
                for j in 0..dense.size() {
                    assert_eq!(dense.dist(i, j).to_bits(), online.dist(i, j).to_bits());
                    assert_eq!(dense.integer_dist(i, j), online.integer_dist(i, j));
                }
            }
        }
    }
    assert!(Instance::parse_with_storage(wide, true, 0, OnDemand)
        .unwrap_err()
        .to_string()
        .contains("32767"));
}

#[test]
fn reads_ags_style_bare_name_and_latin1_comment() {
    let instance = Instance::read(project_path("fixtures/ags-text.vrp"), true, 100).unwrap();
    assert_eq!(instance.name, "ags-text");
    assert_eq!(instance.size(), 6);
    assert_eq!(instance.dist(1, 3), 0.0);
}

#[test]
fn dense_neighbor_prefix_preserves_ties_and_matrix_statistics() {
    use ails_rust::instance::Instance;
    let n = 90;
    let matrix: Vec<Vec<u64>> = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| {
                    if i == j {
                        0
                    } else {
                        1 + ((3 * i + 7 * j) % 11) as u64
                    }
                })
                .collect()
        })
        .collect();
    let mut demand = vec![1; n];
    demand[0] = 0;
    let points: Vec<_> = (0..n).map(|i| ((i % 5) as f64, (i % 7) as f64)).collect();
    for kind in 0..3 {
        let build = |k| match kind {
            0 => Instance::from_matrix(20, demand.clone(), matrix.clone(), k).unwrap(),
            _ => {
                Instance::from_euclidean(20, demand.clone(), points.clone(), kind == 1, k).unwrap()
            }
        };
        let full = build(n);
        for k in [0, 1, 16, 64, n - 1, n] {
            let reduced = build(k);
            for (a, b) in full.knn.iter().zip(&reduced.knn) {
                assert_eq!(&a[..k.min(n - 1)], b);
            }
            assert_eq!(full.min_dist, reduced.min_dist);
            assert_eq!(full.largest_dist, reduced.largest_dist);
            assert_eq!(full.is_symmetric(), reduced.is_symmetric());
        }
    }
}
