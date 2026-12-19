//! Exact cover over the routes of validated parents.
use super::{Instance, Route, Solution};
use std::collections::HashMap;
use std::time::Instant;

struct Column<'a> {
    services: Vec<usize>,
    route: &'a Route,
    cost: i64,
}

struct Component {
    services: Vec<usize>,
    projections: Vec<Vec<usize>>,
}

struct Pool<'a> {
    columns: Vec<Column<'a>>,
    components: Vec<Component>,
}

fn root(links: &mut [usize], mut node: usize) -> usize {
    while node != links[node] {
        links[node] = links[links[node]];
        node = links[node];
    }
    node
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|end| Instant::now() >= end)
}

impl<'a> Pool<'a> {
    fn new(inst: &Instance, parents: &'a [Solution], end: Option<Instant>) -> Option<Self> {
        let size = inst.n() * 2 + 1;
        let mut links: Vec<_> = (0..size).collect();
        let mut index = HashMap::<Vec<usize>, usize>::new();
        let mut columns: Vec<Column<'_>> = Vec::new();
        let mut covers = Vec::with_capacity(parents.len());
        for parent in parents {
            if expired(end) {
                return None;
            }
            let mut cover = Vec::with_capacity(parent.routes.len());
            for route in &parent.routes {
                let mut services = route.clone();
                services.sort_unstable();
                let cost = inst.route_cost(route).expect("validated parent route");
                if let Some(&id) = index.get(&services) {
                    if cost < columns[id].cost {
                        columns[id].route = route;
                        columns[id].cost = cost;
                    }
                    cover.push(id);
                    continue;
                }
                let id = columns.len();
                for &service in &services[1..] {
                    let a = root(&mut links, services[0]);
                    let b = root(&mut links, service);
                    links[b] = a;
                }
                index.insert(services.clone(), id);
                columns.push(Column {
                    services,
                    route,
                    cost,
                });
                cover.push(id);
            }
            covers.push(cover);
        }

        let mut component_of = vec![usize::MAX; size];
        let mut components: Vec<Component> = Vec::new();
        for service in 1..size {
            let leader = root(&mut links, service);
            if component_of[leader] == usize::MAX {
                component_of[leader] = components.len();
                components.push(Component {
                    services: Vec::new(),
                    projections: vec![Vec::new(); parents.len()],
                });
            }
            components[component_of[leader]].services.push(service);
        }
        for (p, cover) in covers.into_iter().enumerate() {
            for id in cover {
                let leader = root(&mut links, columns[id].services[0]);
                components[component_of[leader]].projections[p].push(id);
            }
        }
        for component in &mut components {
            for projection in &mut component.projections {
                projection.sort_unstable();
            }
        }
        Some(Self {
            columns,
            components,
        })
    }

    fn cost(&self, cover: &[usize]) -> i128 {
        cover
            .iter()
            .map(|&id| i128::from(self.columns[id].cost))
            .sum()
    }

    fn check(
        &self,
        inst: &Instance,
        cover: impl IntoIterator<Item = usize>,
        incumbent: &mut Solution,
    ) {
        let routes: Vec<_> = cover
            .into_iter()
            .map(|id| self.columns[id].route.clone())
            .collect();
        assert!(routes.len() <= inst.n());
        let checked = inst.evaluate(&routes).expect("recombined exact cover");
        if checked.cost < incumbent.cost {
            *incumbent = checked;
        }
    }
}

struct Budget {
    end: Option<Instant>,
    limit: usize,
    nodes: usize,
}

impl Budget {
    fn step(&mut self) -> bool {
        if self.nodes == self.limit || expired(self.end) {
            return false;
        }
        self.nodes += 1;
        true
    }
}

// A fixed-point price uses i128 so bounds remain valid even for i64 route costs.
const SCALE: i128 = 128;

struct Search<'a> {
    adjacency: Vec<Vec<usize>>,
    incidences: Vec<Vec<(usize, u16)>>,
    price: Vec<i128>,
    available: Vec<u16>,
    blocked: Vec<usize>,
    covered: Vec<bool>,
    chosen: Vec<usize>,
    pool: &'a Pool<'a>,
}

struct Cover {
    ids: Vec<usize>,
    cost: i128,
}

impl<'a> Search<'a> {
    fn new(pool: &'a Pool<'a>, size: usize) -> Self {
        let price: Vec<_> = pool
            .columns
            .iter()
            .map(|c| i128::from(c.cost) * SCALE / c.services.len() as i128)
            .collect();
        let mut adjacency = vec![Vec::new(); size];
        for (id, column) in pool.columns.iter().enumerate() {
            for &service in &column.services {
                adjacency[service].push(id);
            }
        }
        let mut incidences = vec![Vec::new(); pool.columns.len()];
        let mut available = vec![0; size];
        for (service, ids) in adjacency.iter_mut().enumerate() {
            ids.sort_unstable_by_key(|&id| (price[id], id));
            assert!(ids.len() <= u16::BITS as usize);
            for (slot, &id) in ids.iter().enumerate() {
                let bit = 1 << slot;
                incidences[id].push((service, bit));
                available[service] |= bit;
            }
        }
        Self {
            adjacency,
            incidences,
            price,
            available,
            blocked: vec![0; pool.columns.len()],
            covered: vec![false; size],
            chosen: Vec::new(),
            pool,
        }
    }

    fn toggle(&mut self, id: usize, insert: bool) {
        for &service in &self.pool.columns[id].services {
            self.covered[service] = insert;
            for &other in &self.adjacency[service] {
                let previous = self.blocked[other];
                self.blocked[other] = if insert { previous + 1 } else { previous - 1 };
                if (insert && previous == 0) || (!insert && previous == 1) {
                    for &(service, bit) in &self.incidences[other] {
                        self.available[service] ^= bit;
                    }
                }
            }
        }
    }

    fn visit(
        &mut self,
        services: &[usize],
        cap: usize,
        cost: i128,
        incumbent: &mut Cover,
        budget: &mut Budget,
    ) -> bool {
        if !budget.step() {
            return false;
        }
        let mut bound = 0;
        let mut pivot = 0;
        let mut degree = u32::MAX;
        let mut pivot_price = 0;
        for &service in services {
            if self.covered[service] {
                continue;
            }
            let choices = self.available[service];
            if choices == 0 {
                return true;
            }
            let count = choices.count_ones();
            let min_price = self.price[self.adjacency[service][choices.trailing_zeros() as usize]];
            bound += min_price;
            if count < degree || (count == degree && min_price > pivot_price) {
                pivot = service;
                degree = count;
                pivot_price = min_price;
            }
        }
        if pivot == 0 {
            if (cost, self.chosen.len()) < (incumbent.cost, incumbent.ids.len()) {
                incumbent.cost = cost;
                incumbent.ids.clone_from(&self.chosen);
            }
            return true;
        }
        let lower = cost + (bound + SCALE - 1) / SCALE;
        if self.chosen.len() == cap
            || lower > incumbent.cost
            || (lower == incumbent.cost && self.chosen.len() + 1 >= incumbent.ids.len())
        {
            return true;
        }

        let mut choices = self.available[pivot];
        while choices != 0 {
            let id = self.adjacency[pivot][choices.trailing_zeros() as usize];
            choices &= choices - 1;
            let next = cost + i128::from(self.pool.columns[id].cost);
            if next > incumbent.cost {
                continue;
            }
            self.chosen.push(id);
            self.toggle(id, true);
            let complete = self.visit(services, cap, next, incumbent, budget);
            self.toggle(id, false);
            self.chosen.pop();
            if !complete {
                return false;
            }
        }
        true
    }
}

// With two distinct parent projections, the route intersection graph is
// bipartite. Selecting one column excludes its neighbors and forces their
// other neighbors. Connectivity makes the two original sides exhaustive.
fn sides(component: &Component) -> Option<Vec<&[usize]>> {
    let first = component.projections[0].as_slice();
    let mut second = None;
    for projection in &component.projections[1..] {
        let projection = projection.as_slice();
        if projection == first || second == Some(projection) {
            continue;
        }
        if second.is_some() {
            return None;
        }
        second = Some(projection);
    }
    Some(std::iter::once(first).chain(second).collect())
}

fn capped_sides(
    pool: &Pool<'_>,
    sides: &[Vec<&[usize]>],
    cap: usize,
    end: Option<Instant>,
) -> Option<Vec<usize>> {
    let mut costs = vec![i128::MAX; cap + 1];
    costs[0] = 0;
    let mut trace = Vec::with_capacity(sides.len());
    for choices in sides {
        if expired(end) {
            return None;
        }
        let mut next = vec![i128::MAX; cap + 1];
        let mut row = vec![u8::MAX; cap + 1];
        for (variant, ids) in choices.iter().enumerate() {
            let cost = pool.cost(ids);
            for count in ids.len()..=cap {
                let prior = costs[count - ids.len()];
                if prior != i128::MAX && prior + cost < next[count] {
                    next[count] = prior + cost;
                    row[count] = variant as u8;
                }
            }
        }
        trace.push(row);
        costs = next;
    }
    let mut count = (0..=cap).min_by_key(|&count| costs[count]).unwrap();
    let mut cover = Vec::with_capacity(count);
    for (row, choices) in trace.iter().zip(sides).rev() {
        let ids = choices[row[count] as usize];
        cover.extend_from_slice(ids);
        count -= ids.len();
    }
    Some(cover)
}

/// Recombines feasible parents obeying the benchmark import route cap.
/// A proof refers only to the union of the supplied whole routes.
pub(super) fn combine(
    inst: &Instance,
    parents: &[Solution],
    end: Option<Instant>,
    node_limit: usize,
) -> (Solution, bool, usize) {
    assert!((2..=16).contains(&parents.len()));
    let cap = inst.n();
    assert!(parents.iter().all(|p| p.routes.len() <= cap));
    let (best_parent, best) = parents
        .iter()
        .enumerate()
        .min_by_key(|(_, p)| p.cost)
        .unwrap();
    let mut best = best.clone();
    if cap == 0 {
        return (best, true, 0);
    }
    if node_limit == 0 || expired(end) {
        return (best, false, 0);
    }
    let Some(pool) = Pool::new(inst, parents, end) else {
        return (best, false, 0);
    };
    let mut budget = Budget {
        end,
        limit: node_limit,
        nodes: 0,
    };
    let mut exact = true;
    let mut search = None;
    let mut found = Vec::with_capacity(pool.components.len());
    let mut parent_cover = Vec::with_capacity(pool.components.len());
    let mut local_sides = Vec::with_capacity(pool.components.len());
    for component in &pool.components {
        let base = &component.projections[best_parent];
        parent_cover.push(base.as_slice());
        // Every parent covers each component independently.
        let ids = component
            .projections
            .iter()
            .min_by_key(|ids| (pool.cost(ids), ids.len()))
            .unwrap()
            .clone();
        let mut local = Cover {
            cost: pool.cost(&ids),
            ids,
        };
        let alternatives = sides(component);
        if alternatives.is_none() && exact && !expired(end) && budget.nodes < budget.limit {
            let solver = search.get_or_insert_with(|| Search::new(&pool, cap * 2 + 1));
            exact = solver.visit(&component.services, cap * 2, 0, &mut local, &mut budget);
        } else if alternatives.is_none() {
            exact = false;
        }
        local_sides.push(alternatives);
        found.push(local);
    }

    let route_count = found.iter().map(|local| local.ids.len()).sum::<usize>();
    if route_count <= cap {
        pool.check(
            inst,
            found.into_iter().flat_map(|local| local.ids),
            &mut best,
        );
        return (best, exact, budget.nodes);
    }

    // Start from an admissible parent, then take improvements that release
    // vehicles before considering improvements that need extra vehicles.
    let mut cover = parent_cover;
    let mut count = parents[best_parent].routes.len();
    let mut changes: Vec<_> = (0..found.len()).collect();
    changes.sort_unstable_by_key(|&i| {
        (
            found[i].ids.len() > cover[i].len(),
            found[i].cost - pool.cost(cover[i]),
            i,
        )
    });
    for i in changes {
        let next = count - cover[i].len() + found[i].ids.len();
        if next <= cap && found[i].cost <= pool.cost(cover[i]) {
            count = next;
            cover[i] = &found[i].ids;
        }
    }
    let mut capped = Cover {
        cost: cover.iter().map(|ids| pool.cost(ids)).sum(),
        ids: cover.into_iter().flatten().copied().collect(),
    };
    if let Some(local_sides) = local_sides.into_iter().collect::<Option<Vec<_>>>() {
        exact = false;
        if let Some(ids) = capped_sides(&pool, &local_sides, cap, end) {
            capped.ids = ids;
            exact = true;
        }
    } else if !expired(end) && budget.nodes < budget.limit {
        let solver = search.get_or_insert_with(|| Search::new(&pool, cap * 2 + 1));
        let services: Vec<_> = (1..=cap * 2).collect();
        exact = solver.visit(&services, cap, 0, &mut capped, &mut budget);
    } else {
        exact = false;
    }
    pool.check(inst, capped.ids, &mut best);
    (best, exact, budget.nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix(n: usize, distances: &[i64]) -> Vec<Vec<i64>> {
        let mut matrix = vec![vec![0; n + 1]; n + 1];
        for i in 1..=n {
            matrix[0][i] = 1;
            matrix[i][0] = 1;
            for j in 1..i {
                let distance = distances[(i + j) % distances.len()];
                matrix[i][j] = distance;
                matrix[j][i] = distance;
            }
        }
        matrix
    }

    fn brute(inst: &Instance, parents: &[Solution]) -> i64 {
        fn visit(columns: &[(u64, i64)], pending: u64, slots: usize, cost: i64, best: &mut i64) {
            if pending == 0 {
                *best = (*best).min(cost);
                return;
            }
            if slots == 0 || cost >= *best {
                return;
            }
            let least = 1 << pending.trailing_zeros();
            for &(mask, price) in columns {
                if mask & least != 0 && mask & pending == mask {
                    visit(columns, pending ^ mask, slots - 1, cost + price, best);
                }
            }
        }
        let columns: Vec<_> = parents
            .iter()
            .flat_map(|parent| &parent.routes)
            .map(|route| {
                let mask = route.iter().fold(0, |mask, &node| mask | (1 << (node - 1)));
                (mask, inst.route_cost(route).unwrap())
            })
            .collect();
        let mut best = parents.iter().map(|p| p.cost).min().unwrap();
        visit(&columns, (1 << (inst.n() * 2)) - 1, inst.n(), 0, &mut best);
        best
    }

    #[test]
    fn two_parents_recombine_independent_components() {
        let inst = Instance::new(1, vec![0; 4], vec![0; 4], matrix(4, &[20])).unwrap();
        let a = inst
            .evaluate(&[vec![1, 5], vec![2, 6], vec![3, 4, 7, 8]])
            .unwrap();
        let b = inst
            .evaluate(&[vec![1, 2, 5, 6], vec![3, 7], vec![4, 8]])
            .unwrap();
        let (best, complete, _) = combine(&inst, &[a, b], None, 1);
        assert!(complete);
        assert_eq!(best, inst.fallback());
    }

    #[test]
    fn equivalent_service_sets_keep_the_cheapest_route_order() {
        let inst = Instance::new(1, vec![0; 4], vec![0; 4], matrix(4, &[20])).unwrap();
        let a = inst
            .evaluate(&[vec![1, 5, 2, 6], vec![3, 4, 7, 8]])
            .unwrap();
        let b = inst
            .evaluate(&[vec![1, 2, 5, 6], vec![3, 7, 4, 8]])
            .unwrap();
        let (best, complete, _) = combine(&inst, &[a, b], None, 1);
        assert!(complete);
        assert_eq!(best.routes, vec![vec![1, 5, 2, 6], vec![3, 7, 4, 8]]);
        assert_eq!(best.cost, 44);
    }

    #[test]
    fn route_cap_couples_components() {
        let n = 8;
        let mut distances = matrix(n, &[4]);
        for (group, cost) in [60, 30, 50, 20].into_iter().enumerate() {
            let a = 1 + group * 2;
            distances[a][a + 1] = cost;
            distances[a + 1][a] = cost;
        }
        let inst = Instance::new(1, vec![0; n], vec![0; n], distances).unwrap();
        let make = |cheap: [bool; 4], third: bool| {
            let mut routes = Vec::new();
            for (i, cheap) in cheap.into_iter().enumerate() {
                let a = i * 2 + 1;
                let b = a + 1;
                if third && i == 0 {
                    routes.extend([vec![a, b], vec![a + n, b + n]]);
                } else if cheap {
                    routes.extend([vec![a], vec![b], vec![a + n, b + n]]);
                } else {
                    routes.push(vec![a, b, a + n, b + n]);
                }
            }
            inst.evaluate(&routes).unwrap()
        };
        let a = make([true, true, false, false], false);
        let b = make([false, false, true, true], false);
        let c = make([false, true, false, false], true);
        for parents in [vec![a.clone(), b.clone()], vec![a, b, c]] {
            let (best, complete, _) = combine(&inst, &parents, None, 50_000);
            assert!(complete);
            assert_eq!(best.routes.len(), n);
            assert_eq!(best.cost, brute(&inst, &parents));
            assert!(best.cost < parents.iter().map(|p| p.cost).min().unwrap());
        }
    }

    #[test]
    fn multi_parent_search_matches_enumeration_and_respects_budgets() {
        let n = 4;
        let inst = Instance::new(1, vec![0; n], vec![0; n], matrix(n, &[2, 11, 17, 31])).unwrap();
        let mut rng = 82671u64;
        let mut next = || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            rng >> 32
        };
        for _ in 0..32 {
            let mut parents = Vec::new();
            for _ in 0..16 {
                let mut permutation: Vec<_> = (1..=n * 2).collect();
                for i in (1..permutation.len()).rev() {
                    permutation.swap(i, next() as usize % (i + 1));
                }
                let len = 2 + (next() % 3) as usize;
                let mut routes = vec![Vec::new(); len];
                for (i, service) in permutation.into_iter().enumerate() {
                    routes[i % len].push(service);
                }
                for route in &mut routes {
                    route.sort_unstable();
                }
                parents.push(inst.evaluate(&routes).unwrap());
            }
            let (best, complete, nodes) = combine(&inst, &parents, None, 50_000);
            assert!(complete);
            assert!(nodes > 0);
            assert_eq!(best.cost, brute(&inst, &parents));
            assert_eq!(inst.evaluate(&best.routes).unwrap(), best);
            assert!(best.routes.len() <= n);
            assert_eq!(
                combine(&inst, &parents, None, 50_000),
                (best, complete, nodes)
            );

            let incumbent = parents.iter().min_by_key(|p| p.cost).unwrap();
            let (bounded, complete, nodes) = combine(&inst, &parents, None, 1);
            assert!(!complete);
            assert_eq!(nodes, 1);
            assert!(bounded.cost <= incumbent.cost);
            assert_eq!(inst.evaluate(&bounded.routes).unwrap(), bounded);
            assert_eq!(
                combine(&inst, &parents, None, 0),
                (incumbent.clone(), false, 0)
            );
            assert_eq!(
                combine(&inst, &parents, Some(Instant::now()), 50_000),
                (incumbent.clone(), false, 0)
            );
        }
    }
}
