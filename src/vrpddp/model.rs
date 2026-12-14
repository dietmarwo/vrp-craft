use std::time::Instant;

/// A route of expanded service IDs without either depot endpoint.
pub type Route = Vec<usize>;

/// A complete routing and its total depot-to-depot cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    pub routes: Vec<Route>,
    pub cost: i64,
}

/// The delivery IDs are 1 through n, and pickup IDs are n+1 through 2n.
#[derive(Clone, Debug)]
pub struct Instance {
    pub(crate) n: usize,
    pub(crate) capacity: i64,
    pub(crate) q: Vec<i64>,
    distance: Vec<i64>,
    fallback_cost: i64,
}

impl Instance {
    /// The demand vectors are in customer order. Row and column zero of the
    /// distance matrix represent the depot.
    pub fn new(
        capacity: i64,
        delivery: Vec<i64>,
        pickup: Vec<i64>,
        distance: Vec<Vec<i64>>,
    ) -> Result<Self, String> {
        if capacity <= 0 {
            return Err("vehicle capacity must be positive".into());
        }

        let n = delivery.len();
        let size = n.checked_add(1).ok_or("customer count overflow")?;
        let expanded_size = n
            .checked_mul(2)
            .and_then(|size| size.checked_add(1))
            .ok_or("expanded customer count overflow")?;
        if pickup.len() != n || distance.len() != size || distance.iter().any(|r| r.len() != size) {
            return Err("demand vectors and distance matrix have inconsistent dimensions".into());
        }
        if delivery
            .iter()
            .chain(&pickup)
            .any(|&demand| demand < 0 || demand > capacity)
        {
            return Err("each demand must be between zero and vehicle capacity".into());
        }

        for (i, row) in distance.iter().enumerate() {
            for (j, &cost) in row.iter().enumerate() {
                if cost < 0 {
                    return Err(format!("negative distance from {i} to {j}"));
                }
                if j < i && cost != distance[j][i] {
                    return Err(format!("asymmetric distance between {i} and {j}"));
                }
            }
        }

        let mut fallback_cost = 0i64;
        for i in 1..=n {
            fallback_cost = fallback_cost
                .checked_add(distance[0][i])
                .and_then(|cost| cost.checked_add(distance[i][i]))
                .and_then(|cost| cost.checked_add(distance[i][0]))
                .ok_or("paired fallback cost overflows i64")?;
        }
        let mut q = Vec::with_capacity(expanded_size);
        q.push(0);
        q.extend(delivery);
        q.extend(pickup);
        Ok(Self {
            n,
            capacity,
            q,
            distance: distance.into_iter().flatten().collect(),
            fallback_cost,
        })
    }

    pub fn n(&self) -> usize {
        self.n
    }

    pub fn capacity(&self) -> i64 {
        self.capacity
    }

    /// Returns the nonnegative demand of an expanded service ID.
    pub fn demand(&self, node: usize) -> i64 {
        self.q[node]
    }

    /// Returns the supplied distance between two expanded IDs, including depot zero.
    #[inline]
    pub fn dist(&self, i: usize, j: usize) -> i64 {
        debug_assert!(i < self.q.len() && j < self.q.len());
        self.distance[self.location(i) * (self.n + 1) + self.location(j)]
    }

    #[inline]
    fn location(&self, node: usize) -> usize {
        if node > self.n {
            node - self.n
        } else {
            node
        }
    }

    #[inline]
    fn forbidden_arc(&self, from: usize, to: usize) -> bool {
        from > self.n && from - self.n == to
    }

    /// Calculates a feasible route's cost. Complete coverage is checked by evaluate.
    pub fn route_cost(&self, route: &[usize]) -> Option<i64> {
        if route.is_empty() {
            return None;
        }
        let mut load = LoadSummary::default();
        let mut cost = 0i64;
        let mut previous = 0;
        for &node in route {
            if node == 0 || node >= self.q.len() || self.forbidden_arc(previous, node) {
                return None;
            }
            load = load.concat(self.service_load(node), self.capacity)?;
            cost = cost.checked_add(self.dist(previous, node))?;
            previous = node;
        }
        if !load.feasible(self.capacity) {
            return None;
        }
        cost.checked_add(self.dist(previous, 0))
    }

    #[inline]
    fn service_load(&self, node: usize) -> LoadSummary {
        let demand = self.q[node];
        if node <= self.n {
            LoadSummary {
                delivery: demand,
                ..LoadSummary::default()
            }
        } else {
            LoadSummary {
                pickup: demand,
                peak: demand,
                ..LoadSummary::default()
            }
        }
    }

    /// Validates coverage and capacities with a direct load walk and recomputes cost.
    pub fn evaluate(&self, routes: &[Route]) -> Result<Solution, String> {
        let mut seen = vec![false; self.q.len()];
        let mut total = 0i64;
        for (route_index, route) in routes.iter().enumerate() {
            if route.is_empty() {
                return Err(format!("route {route_index} is empty"));
            }
            let mut load = 0i64;
            for &node in route {
                if node == 0 || node >= seen.len() {
                    return Err(format!(
                        "service {node} in route {route_index} is out of range"
                    ));
                }
                if seen[node] {
                    return Err(format!("duplicate service {node}"));
                }
                seen[node] = true;
                if node <= self.n {
                    load = load
                        .checked_add(self.q[node])
                        .filter(|&value| value <= self.capacity)
                        .ok_or_else(|| format!("route {route_index} starts above capacity"))?;
                }
            }
            let mut previous = 0;
            for &node in route {
                if node <= self.n {
                    if previous == node + self.n {
                        return Err(format!(
                            "pickup immediately precedes its own delivery {node}"
                        ));
                    }
                    load -= self.q[node];
                } else {
                    load = load
                        .checked_add(self.q[node])
                        .filter(|&value| value <= self.capacity)
                        .ok_or_else(|| format!("capacity exceeded after service {node}"))?;
                }
                total = total
                    .checked_add(self.dist(previous, node))
                    .ok_or("solution cost overflows i64")?;
                previous = node;
            }
            total = total
                .checked_add(self.dist(previous, 0))
                .ok_or("solution cost overflows i64")?;
        }
        if let Some(node) = seen.iter().skip(1).position(|&visited| !visited) {
            return Err(format!("missing service {}", node + 1));
        }
        Ok(Solution {
            routes: routes.to_vec(),
            cost: total,
        })
    }

    /// Gives every customer its own vehicle.
    pub fn fallback(&self) -> Solution {
        Solution {
            routes: (1..=self.n).map(|i| vec![i, i + self.n]).collect(),
            cost: self.fallback_cost,
        }
    }

    /// Builds a feasible start with seeded savings under an optional deadline.
    pub fn construct(&self, seed: u64, end: Option<Instant>) -> Solution {
        let mut best = self.fallback();
        for paired in [true, false] {
            if let Some(candidate) = self.savings(paired, seed, end) {
                if candidate.cost < best.cost {
                    best = candidate;
                }
            }
        }
        best
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LoadSummary {
    delivery: i64,
    pickup: i64,
    peak: i64,
}

impl LoadSummary {
    #[inline]
    fn concat(self, next: Self, capacity: i64) -> Option<Self> {
        let delivery = self.delivery.checked_add(next.delivery)?;
        let pickup = self.pickup.checked_add(next.pickup)?;
        if delivery > capacity || pickup > capacity {
            return None;
        }
        Some(Self {
            delivery,
            pickup,
            peak: self.peak.max(self.pickup - self.delivery + next.peak),
        })
    }

    #[inline]
    fn feasible(self, capacity: i64) -> bool {
        self.peak <= capacity - self.delivery
    }
}

#[derive(Clone, Copy)]
struct Direction {
    first: usize,
    last: usize,
    load: LoadSummary,
    inner_cost: i64,
}

impl Direction {
    fn join(self, next: Self, instance: &Instance) -> Option<Self> {
        let load = self.load.concat(next.load, instance.capacity)?;
        if !load.feasible(instance.capacity) || instance.forbidden_arc(self.last, next.first) {
            return None;
        }
        let inner_cost = self
            .inner_cost
            .checked_add(instance.dist(self.last, next.first))?
            .checked_add(next.inner_cost)?;
        inner_cost
            .checked_add(instance.dist(0, self.first))?
            .checked_add(instance.dist(next.last, 0))?;
        Some(Self {
            first: self.first,
            last: next.last,
            load,
            inner_cost,
        })
    }
}

struct SavingsPath {
    atoms: Vec<usize>,
    directions: [Option<Direction>; 2],
}

impl SavingsPath {
    fn direction_at(&self, atom: usize, at_end: bool) -> Option<usize> {
        if self.atoms[0] == atom {
            Some(usize::from(at_end && self.atoms.len() > 1))
        } else if self.atoms.last() == Some(&atom) {
            Some(usize::from(!at_end))
        } else {
            None
        }
    }
}

impl Instance {
    fn savings(&self, paired: bool, seed: u64, end: Option<Instant>) -> Option<Solution> {
        if expired(end) || self.n == 0 {
            return None;
        }
        let count = if paired { self.n } else { 2 * self.n };
        let mut paths = Vec::with_capacity(count + 1);
        paths.push(None);
        let mut depot_cost = Vec::with_capacity(count + 1);
        depot_cost.push(0);
        for atom in 1..=count {
            let (last, load, inner_cost) = if paired {
                let pickup = atom + self.n;
                (
                    pickup,
                    self.service_load(atom)
                        .concat(self.service_load(pickup), self.capacity)?,
                    self.dist(atom, pickup),
                )
            } else {
                (atom, self.service_load(atom), 0)
            };
            let direction = Direction {
                first: atom,
                last,
                load,
                inner_cost,
            };
            paths.push(Some(SavingsPath {
                atoms: vec![atom],
                directions: [Some(direction); 2],
            }));
            depot_cost.push(self.dist(0, atom));
        }

        let edges = self.savings_edges(count, &depot_cost, seed, end)?;
        let mut owner: Vec<_> = (0..=count).collect();
        for (index, (_, left, right)) in edges.into_iter().enumerate() {
            if index % 256 == 0 && expired(end) {
                break;
            }
            let left_owner = owner[left];
            let right_owner = owner[right];
            if left_owner == right_owner {
                continue;
            }
            let (Some(left_path), Some(right_path)) = (&paths[left_owner], &paths[right_owner])
            else {
                continue;
            };
            let (Some(left_direction), Some(right_direction)) = (
                left_path.direction_at(left, true),
                right_path.direction_at(right, false),
            ) else {
                continue;
            };
            let forward = left_path.directions[left_direction]
                .zip(right_path.directions[right_direction])
                .and_then(|(a, b)| a.join(b, self));
            let backward = right_path.directions[1 - right_direction]
                .zip(left_path.directions[1 - left_direction])
                .and_then(|(a, b)| a.join(b, self));
            if forward.is_none() && backward.is_none() {
                continue;
            }

            let mut left_path = paths[left_owner].take().unwrap();
            let mut right_path = paths[right_owner].take().unwrap();
            if left_direction == 1 {
                left_path.atoms.reverse();
            }
            if right_direction == 1 {
                right_path.atoms.reverse();
            }
            left_path.atoms.append(&mut right_path.atoms);
            left_path.directions = [forward, backward];
            owner[left_path.atoms[0]] = left_owner;
            owner[*left_path.atoms.last().unwrap()] = left_owner;
            paths[left_owner] = Some(left_path);
        }

        let routes: Vec<Route> = paths
            .into_iter()
            .flatten()
            .map(|mut path| {
                if path.directions[0].is_none() {
                    path.atoms.reverse();
                }
                if paired {
                    path.atoms
                        .into_iter()
                        .flat_map(|atom| [atom, atom + self.n])
                        .collect()
                } else {
                    path.atoms
                }
            })
            .collect();
        self.evaluate(&routes).ok()
    }

    fn savings_edges(
        &self,
        count: usize,
        depot_cost: &[i64],
        seed: u64,
        end: Option<Instant>,
    ) -> Option<Vec<(i128, usize, usize)>> {
        // Keeping a short list for each service bounds the amount of sorting
        // and still lets every service propose a strong connection.
        const NEIGHBORS: usize = 32;
        let mut seed = seed;
        let mut edges = Vec::new();
        let mut row = Vec::with_capacity(count);
        for left in 1..count {
            if expired(end) {
                return None;
            }
            for right in left + 1..=count {
                if right % 256 == 0 && expired(end) {
                    return None;
                }
                let saving = i128::from(depot_cost[left]) + i128::from(depot_cost[right])
                    - i128::from(self.dist(left, right));
                if saving > 0 {
                    let weight = 90 + next_random(&mut seed) % 21;
                    row.push((saving * i128::from(weight), left, right));
                }
            }
            if row.len() > NEIGHBORS {
                row.select_nth_unstable_by(NEIGHBORS, |a, b| b.cmp(a));
                row.truncate(NEIGHBORS);
            }
            edges.append(&mut row);
        }
        if expired(end) {
            return None;
        }
        edges.sort_unstable_by(|a, b| b.cmp(a));
        Some(edges)
    }
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let value = (*state ^ (*state >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summarize(instance: &Instance, route: &[usize]) -> LoadSummary {
        route.iter().fold(LoadSummary::default(), |summary, &node| {
            summary
                .concat(instance.service_load(node), instance.capacity())
                .unwrap()
        })
    }

    #[test]
    fn segment_concatenation_matches_walk_at_every_cut() {
        let instance =
            Instance::new(10, vec![0, 5, 5], vec![5, 0, 0], vec![vec![0; 4]; 4]).unwrap();
        let route = [1, 4, 2, 3, 5, 6];
        let initial = 10;
        let mut load = initial;
        let mut maximum = load;
        for &node in &route {
            if node <= instance.n() {
                load -= instance.demand(node);
            } else {
                load += instance.demand(node);
            }
            maximum = maximum.max(load);
        }
        for cut in 0..=route.len() {
            let prefix = summarize(&instance, &route[..cut]);
            let suffix = summarize(&instance, &route[cut..]);
            let joined = prefix.concat(suffix, instance.capacity()).unwrap();
            assert_eq!(joined, summarize(&instance, &route));
            assert_eq!(joined.peak, maximum - initial);
            assert!(!joined.feasible(instance.capacity()));
        }
        assert_eq!(instance.route_cost(&route), None);
        assert!(instance.evaluate(&[route.to_vec()]).is_err());
    }

    #[test]
    fn capacity_and_cost_are_checked_at_arithmetic_limits() {
        let instance = Instance::new(
            i64::MAX,
            vec![i64::MAX, 0],
            vec![0, i64::MAX],
            vec![vec![0; 3]; 3],
        )
        .unwrap();
        assert_eq!(instance.route_cost(&[1, 4, 3, 2]), Some(0));
        assert_eq!(instance.route_cost(&[4, 1, 3, 2]), None);
        assert!(instance.evaluate(&[vec![1, 4, 3, 2]]).is_ok());

        let instance = Instance::new(
            1,
            vec![0, 0],
            vec![0, 0],
            vec![vec![0, 1, 1], vec![1, 0, i64::MAX], vec![1, i64::MAX, 0]],
        )
        .unwrap();
        assert_eq!(instance.fallback().cost, 4);
        assert_eq!(instance.route_cost(&[1, 3, 2, 4]), None);
        assert!(instance.evaluate(&[vec![1, 3, 2, 4]]).is_err());
        assert!(Instance::new(
            1,
            vec![0],
            vec![0],
            vec![vec![0, i64::MAX], vec![i64::MAX, 0]]
        )
        .is_err());
    }

    #[test]
    fn savings_improves_the_fallback_and_honors_an_expired_deadline() {
        let n = 6;
        let mut distance = vec![vec![1; n + 1]; n + 1];
        for (i, row) in distance.iter_mut().enumerate() {
            row[i] = 0;
        }
        let instance = Instance::new(10, vec![1; n], vec![1; n], distance).unwrap();
        let solution = instance.construct(42, None);
        assert_eq!(instance.evaluate(&solution.routes).unwrap(), solution);
        assert!(solution.cost < instance.fallback().cost);
        assert_eq!(solution, instance.construct(42, None));
        assert_eq!(
            instance.construct(42, Some(Instant::now())),
            instance.fallback()
        );
    }
}
