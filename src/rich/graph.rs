use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// A directed traversal, with an optional traversal of the same length in reverse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub length: i64,
    pub both: bool,
}

/// An original graph traversal as `(edge_id, from, to, task_id)`.
///
/// Point service has no edge ID, and deadheading has no task ID.
pub type Traversal = (Option<usize>, usize, usize, Option<usize>);

/// A shortest-path closure with edge witnesses for route expansion.
///
/// Edge IDs are the indices in the original list. Two parallel edges retain
/// separate IDs even when they have identical endpoints and lengths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    edges: Vec<Edge>,
    matrix: Vec<Vec<i64>>,
    predecessor: Vec<Vec<usize>>,
}

// Together, the closure and its witnesses use at most 64 MiB in matrix entries.
const MAX_MATRIX_CELLS: usize = 4_194_304;
const NO_EDGE: usize = usize::MAX;

impl Network {
    /// Compute shortest directed deadhead paths for a graph of up to 2,048 vertices.
    ///
    /// Lengths must be nonnegative. A finite shortest distance must fit in an
    /// `i64`. Paths of equal length are selected deterministically by visiting
    /// vertices in order of distance then vertex index and scanning edges in input
    /// order.
    pub fn new(vertices: usize, edges: Vec<Edge>) -> Result<Self, String> {
        if vertices == 0 {
            return Err("a network must have at least one vertex".into());
        }
        if vertices
            .checked_mul(vertices)
            .is_none_or(|cells| cells > MAX_MATRIX_CELLS)
        {
            return Err("a network supports at most 2048 vertices".into());
        }

        let mut outgoing = vec![Vec::new(); vertices];
        for (id, edge) in edges.iter().enumerate() {
            if edge.from >= vertices || edge.to >= vertices {
                return Err(format!("edge {id} has an invalid endpoint"));
            }
            if edge.length < 0 {
                return Err(format!("edge {id} has a negative length"));
            }
            outgoing[edge.from].push((edge.to, id));
            if edge.both && edge.from != edge.to {
                outgoing[edge.to].push((edge.from, id));
            }
        }

        let mut matrix = Vec::with_capacity(vertices);
        let mut predecessor = Vec::with_capacity(vertices);
        let mut queue = BinaryHeap::new();
        let mut tentative = vec![i128::MAX; vertices];
        for source in 0..vertices {
            let mut distances = vec![-1; vertices];
            let mut previous_edges = vec![NO_EDGE; vertices];
            tentative.fill(i128::MAX);
            tentative[source] = 0;
            queue.push(Reverse((0, source)));
            while let Some(Reverse((distance, vertex))) = queue.pop() {
                if distance != tentative[vertex] {
                    continue;
                }
                distances[vertex] = i64::try_from(distance).map_err(|_| {
                    format!("shortest distance from {source} to {vertex} exceeds i64")
                })?;
                for &(next, edge) in &outgoing[vertex] {
                    let next_distance = distance
                        .checked_add(i128::from(edges[edge].length))
                        .ok_or_else(|| "network distance overflow".to_owned())?;
                    // Strict improvements keep the witness acyclic on zero-length links.
                    if next_distance < tentative[next] {
                        tentative[next] = next_distance;
                        previous_edges[next] = edge;
                        queue.push(Reverse((next_distance, next)));
                    }
                }
            }
            matrix.push(distances);
            predecessor.push(previous_edges);
        }

        Ok(Self {
            edges,
            matrix,
            predecessor,
        })
    }

    /// Return the deadhead cost and time matrix, with `-1` for unreachable pairs.
    pub fn matrix(&self) -> &[Vec<i64>] {
        &self.matrix
    }

    /// Create the service modes for one required edge.
    ///
    /// The first mode follows the edge's input direction. A bidirectional edge
    /// with distinct endpoints also has a reverse mode.
    pub fn modes(&self, edge: usize, cost: i64, duration: i64) -> Result<Vec<Mode>, String> {
        let edge = self
            .edges
            .get(edge)
            .ok_or_else(|| format!("unknown edge {edge}"))?;
        if cost < 0 || duration < 0 {
            return Err("service cost and duration must be nonnegative".into());
        }
        let mut modes = vec![Mode {
            entry: edge.from,
            exit: edge.to,
            cost,
            duration,
        }];
        if edge.both && edge.from != edge.to {
            modes.push(Mode {
                entry: edge.to,
                exit: edge.from,
                cost,
                duration,
            });
        }
        Ok(modes)
    }

    /// Return the shortest deadhead path as `(edge_id, from, to)` traversals.
    ///
    /// A vertex has an empty path to itself. An unreachable pair returns an error.
    pub fn path(&self, from: usize, to: usize) -> Result<Vec<(usize, usize, usize)>, String> {
        let distance = self
            .matrix
            .get(from)
            .and_then(|row| row.get(to))
            .ok_or_else(|| format!("invalid path endpoints {from} and {to}"))?;
        if *distance == -1 {
            return Err(format!("no path from {from} to {to}"));
        }

        let mut path = Vec::new();
        let mut current = to;
        while current != from {
            let id = self.predecessor[from][current];
            let edge = &self.edges[id];
            let previous = if edge.to == current {
                edge.from
            } else {
                edge.to
            };
            path.push((id, previous, current));
            current = previous;
        }
        path.reverse();
        Ok(path)
    }

    /// Expand a checked plan into ordered graph traversals for each vehicle.
    ///
    /// Both problem matrices must match this network's closure. The `required`
    /// mapping specifies one edge ID per arc task and `None` per point task.
    pub fn expand(
        &self,
        problem: &Problem,
        plan: &[Route],
        required: &[Option<usize>],
    ) -> Result<Vec<Vec<Traversal>>, String> {
        if problem.cost != self.matrix || problem.time != self.matrix {
            return Err("problem cost and time must match the network matrix".into());
        }
        if required.len() != problem.tasks.len() {
            return Err("required edge mapping must have one entry per task".into());
        }
        check(problem, plan)?;

        let mut expanded = Vec::with_capacity(plan.len());
        for (vehicle, route) in problem.vehicles.iter().zip(plan) {
            let mut traversals = Vec::new();
            let mut current = vehicle.depot;
            for visit in route {
                let mode = &problem.tasks[visit.task].modes[visit.mode];
                let service_edge = required[visit.task];
                match service_edge {
                    Some(id) => {
                        let edge = self.edges.get(id).ok_or_else(|| {
                            format!("task {} refers to unknown edge {id}", visit.task)
                        })?;
                        let direction = (mode.entry, mode.exit);
                        if direction != (edge.from, edge.to)
                            && !(edge.both && direction == (edge.to, edge.from))
                        {
                            return Err(format!(
                                "task {} uses an invalid direction for edge {id}",
                                visit.task
                            ));
                        }
                    }
                    None if mode.entry != mode.exit => {
                        return Err(format!("task {} requires an edge ID", visit.task));
                    }
                    None => {}
                }
                traversals.extend(
                    self.path(current, mode.entry)?
                        .into_iter()
                        .map(|(id, from, to)| (Some(id), from, to, None)),
                );
                traversals.push((service_edge, mode.entry, mode.exit, Some(visit.task)));
                current = mode.exit;
            }
            traversals.extend(
                self.path(current, vehicle.depot)?
                    .into_iter()
                    .map(|(id, from, to)| (Some(id), from, to, None)),
            );
            expanded.push(traversals);
        }
        Ok(expanded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: usize, to: usize, length: i64, both: bool) -> Edge {
        Edge {
            from,
            to,
            length,
            both,
        }
    }

    fn arc_task(graph: &Network, edge: usize) -> Task {
        Task {
            modes: graph.modes(edge, 5, 2).unwrap(),
            demand: 1,
            open: 0,
            close: 9,
            eligible: vec![],
        }
    }

    fn point(vertex: usize) -> Task {
        Task {
            modes: vec![Mode {
                entry: vertex,
                exit: vertex,
                cost: 1,
                duration: 1,
            }],
            demand: 1,
            open: 0,
            close: 9,
            eligible: vec![],
        }
    }

    fn problem(graph: &Network, tasks: Vec<Task>) -> Problem {
        Problem {
            cost: graph.matrix().to_vec(),
            time: graph.matrix().to_vec(),
            tasks,
            vehicles: vec![Vehicle {
                depot: 0,
                capacity: 2,
                fixed: 0,
                rate: 1,
                start: 0,
                end: 9,
            }],
            uncertainty: Uncertainty::Nominal,
        }
    }

    #[test]
    fn paths_preserve_parallel_edge_ids_and_direction() {
        let graph = Network::new(
            5,
            vec![
                edge(0, 1, 7, false),
                edge(0, 1, 1, false),
                edge(0, 1, 1, false),
                edge(1, 2, 0, true),
                edge(2, 3, 2, false),
            ],
        )
        .unwrap();

        assert_eq!(graph.path(0, 3).unwrap(), [(1, 0, 1), (3, 1, 2), (4, 2, 3)]);
        assert_eq!(graph.matrix()[0][3], 3);
        assert_eq!(graph.path(2, 1).unwrap(), [(3, 2, 1)]);
        assert_eq!(graph.matrix()[2][1], 0);
        assert!(graph.path(2, 2).unwrap().is_empty());
        assert_eq!(graph.matrix()[2][2], 0);
        assert!(graph.path(1, 0).is_err());
        assert!(graph.path(0, 4).is_err());
        assert_eq!(graph.matrix()[0][4], -1);
        assert!(graph.path(0, 5).is_err());
    }

    #[test]
    fn rejects_invalid_inputs_and_only_unrepresentable_shortest_distances() {
        assert!(Network::new(0, vec![]).is_err());
        assert!(Network::new(usize::MAX, vec![]).is_err());
        assert!(Network::new(2_049, vec![]).is_err());
        assert!(Network::new(2, vec![edge(0, 2, 1, false)]).is_err());
        assert!(Network::new(2, vec![edge(0, 1, -1, false)]).is_err());
        let mut edges = vec![edge(0, 1, i64::MAX, false), edge(1, 2, 1, false)];
        assert!(Network::new(3, edges.clone()).is_err());
        edges.push(edge(0, 2, 2, false));
        let graph = Network::new(3, edges).unwrap();
        assert_eq!(graph.matrix()[0][1], i64::MAX);
        assert_eq!(graph.path(0, 2).unwrap(), [(2, 0, 2)]);
        assert!(graph.modes(3, 1, 1).is_err());
        assert!(graph.modes(0, 1, -1).is_err());
        assert!(graph.modes(0, -1, 1).is_err());
    }

    #[test]
    fn exact_search_selects_reverse_service_in_a_mixed_route() {
        let graph = Network::new(
            4,
            vec![
                edge(0, 2, 1, false),
                edge(1, 2, 4, true),
                edge(1, 3, 1, false),
                edge(3, 0, 1, false),
            ],
        )
        .unwrap();
        let instance = problem(&graph, vec![arc_task(&graph, 1), point(3)]);
        let outcome = solve(
            &instance,
            &Options {
                seed: 0,
                max_work: 10_000,
                time_limit: None,
                exact: true,
                until_limit: false,
            },
            None,
        )
        .unwrap();
        let plan = outcome.plan.unwrap();

        assert_eq!(outcome.status, "optimal");
        assert_eq!(outcome.cost, Some(9));
        assert_eq!(
            plan,
            vec![vec![Visit { task: 0, mode: 1 }, Visit { task: 1, mode: 0 }]]
        );
        let audit = check(&instance, &plan).unwrap();
        assert_eq!(audit.routes[0].finish, 6);
        assert_eq!(
            graph.expand(&instance, &plan, &[Some(1), None]).unwrap(),
            vec![vec![
                (Some(0), 0, 2, None),
                (Some(1), 2, 1, Some(0)),
                (Some(2), 1, 3, None),
                (None, 3, 3, Some(1)),
                (Some(3), 3, 0, None),
            ]],
        );
    }

    #[test]
    fn traversing_required_edges_leaves_service_outstanding() {
        let graph = Network::new(3, vec![edge(0, 1, 1, true), edge(1, 2, 1, true)]).unwrap();
        let mixed = problem(&graph, vec![arc_task(&graph, 0), point(2)]);
        let mut plan = vec![vec![Visit { task: 1, mode: 0 }]];
        assert_eq!(evaluate_route(&mixed, 0, &plan[0]).unwrap().cost, 5);
        assert!(check(&mixed, &plan).is_err());
        plan[0].push(Visit { task: 0, mode: 1 });
        assert_eq!(
            graph.expand(&mixed, &plan, &[Some(0), None]).unwrap(),
            vec![vec![
                (Some(0), 0, 1, None),
                (Some(1), 1, 2, None),
                (None, 2, 2, Some(1)),
                (Some(1), 2, 1, None),
                (Some(0), 1, 0, Some(0)),
            ]],
        );
    }

    #[test]
    fn expand_checks_the_mapping_and_preserves_parallel_service_edges() {
        let graph = Network::new(2, vec![edge(0, 1, 1, true), edge(0, 1, 1, false)]).unwrap();
        let parallel = problem(&graph, vec![arc_task(&graph, 0), arc_task(&graph, 1)]);
        let full_plan = vec![vec![Visit { task: 1, mode: 0 }, Visit { task: 0, mode: 1 }]];
        assert_eq!(check(&parallel, &full_plan).unwrap().cost, 10);
        assert_eq!(
            graph
                .expand(&parallel, &full_plan, &[Some(0), Some(1)])
                .unwrap(),
            vec![vec![(Some(1), 0, 1, Some(1)), (Some(0), 1, 0, Some(0))]],
        );
        assert!(graph
            .expand(&parallel, &full_plan, &[Some(1), Some(0)])
            .is_err());
        assert!(graph
            .expand(&parallel, &full_plan, &[None, Some(1)])
            .is_err());
        assert!(graph
            .expand(&parallel, &full_plan, &[Some(3), Some(1)])
            .is_err());
        assert!(graph.expand(&parallel, &full_plan, &[Some(0)]).is_err());
        assert!(graph
            .expand(&parallel, &[vec![]], &[Some(0), Some(1)])
            .is_err());
        let mut mismatch = parallel;
        mismatch.time[0][1] += 1;
        assert!(graph
            .expand(&mismatch, &full_plan, &[Some(0), Some(1)])
            .is_err());
    }

    #[test]
    fn a_required_directed_arc_can_lack_a_return_path() {
        let graph = Network::new(3, vec![edge(0, 1, 1, false), edge(1, 2, 1, false)]).unwrap();
        let instance = problem(&graph, vec![arc_task(&graph, 1)]);
        assert_eq!(instance.tasks[0].modes.len(), 1);
        assert!(graph.path(2, 0).is_err());
        assert!(check(&instance, &[vec![Visit { task: 0, mode: 0 }]]).is_err());
    }
}
