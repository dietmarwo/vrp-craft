use ails_rust::{
    checker::{check_routes, Fleet},
    improvement::{local_search, make_feasible},
    instance::Instance,
    solution::Solution,
};

use std::io::{stdin, BufRead};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let limit = args[2].parse::<usize>().unwrap();
    let i = Instance::read(&args[1], args[3] == "true", 100).unwrap();
    for line in stdin().lock().lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split(' ').collect();
        let routes: Vec<Vec<usize>> = fields[2]
            .split(';')
            .map(|r| {
                r.split(',')
                    .filter(|v| !v.is_empty())
                    .map(|v| v.parse().unwrap())
                    .collect()
            })
            .collect();
        let mut s = Solution::from_routes(i.size(), routes, &i);
        for (flag, bit) in s.node_modified.iter_mut().zip(fields[1].bytes()) {
            *flag = bit == b'1';
        }
        if fields[0] == "R" {
            assert!(make_feasible(
                &mut s,
                &i,
                limit,
                i.max_number_routes(),
                0.01
            ));
        } else {
            local_search(&mut s, &i, limit, 0.01, true);
        }
        let checked = check_routes(&i, &s.routes, Fleet::AtMost(i.max_number_routes()), None)
            .expect("post-phase solution must pass the independent checker");
        let objective_error = (checked.cost.as_f64() - s.f).abs();
        let tolerance = if i.has_integer_costs() { 0.0 } else { 1e-9 };
        assert!(objective_error <= tolerance);
        println!(
            "result\t{:?}\t{}",
            s.f,
            s.routes
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|n| n.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect::<Vec<_>>()
                .join(";")
        );
    }
}
