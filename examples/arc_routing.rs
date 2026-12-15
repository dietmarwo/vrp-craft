use ails_rust::rich::{solve, Edge, Mode, Network, Options, Problem, Task, Uncertainty, Vehicle};

fn main() -> Result<(), String> {
    let network = Network::new(
        4,
        vec![
            Edge {
                from: 0,
                to: 2,
                length: 1,
                both: false,
            },
            Edge {
                from: 1,
                to: 2,
                length: 4,
                both: true,
            },
            Edge {
                from: 1,
                to: 3,
                length: 1,
                both: false,
            },
            Edge {
                from: 3,
                to: 0,
                length: 1,
                both: false,
            },
        ],
    )?;
    let required_edge = 1;
    // Index this mapping by task ID to expand service separately from deadheading.
    let service_edges = [Some(required_edge), None];
    let problem = Problem {
        cost: network.matrix().to_vec(),
        time: network.matrix().to_vec(),
        tasks: vec![
            Task {
                modes: network.modes(required_edge, 5, 2)?,
                demand: 1,
                open: 0,
                close: 9,
                eligible: vec![],
            },
            Task {
                modes: vec![Mode {
                    entry: 3,
                    exit: 3,
                    cost: 1,
                    duration: 1,
                }],
                demand: 1,
                open: 0,
                close: 9,
                eligible: vec![],
            },
        ],
        vehicles: vec![Vehicle {
            depot: 0,
            capacity: 2,
            fixed: 0,
            rate: 1,
            start: 0,
            end: 9,
        }],
        uncertainty: Uncertainty::Nominal,
    };
    let outcome = solve(
        &problem,
        &Options {
            seed: 0,
            max_work: 10_000,
            time_limit: None,
            exact: true,
            until_limit: false,
        },
        None,
    )?;
    let (Some(plan), Some(cost)) = (outcome.plan, outcome.cost) else {
        return Err(format!("No route found ({})", outcome.status));
    };
    let expanded = network.expand(&problem, &plan, &service_edges)?;
    println!("Total cost {cost}");
    for route in expanded {
        for (edge, from, to, task) in route {
            match (edge, task) {
                (Some(edge), Some(task)) => {
                    println!("Service task {task} on edge {edge} from {from} to {to}");
                }
                (Some(edge), None) => println!("Deadhead edge {edge} from {from} to {to}"),
                (None, Some(task)) => println!("Service task {task} at vertex {from}"),
                (None, None) => unreachable!("every traversal has an edge or a task"),
            }
        }
    }
    Ok(())
}
