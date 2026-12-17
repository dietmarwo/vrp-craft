//! Distance, load, and coverage for the two independent PyVRP model encodings.

use std::rc::Rc;

use super::rng::Rng;
use super::{IlsMode, Route, Solution};
use crate::vrpddp::Instance;

pub(super) struct Model<'a> {
    pub inst: &'a Instance,
    pub activities: usize,
    mode: IlsMode,
    pub atoms: Vec<Fragment>,
    /// Arc lengths for the batched move screen. Absent when an eight-term
    /// sum could leave the i64 range, or when the table would be too large.
    pub arcs: Option<Arcs>,
}

/// A compact copy of the distance matrix addressed by activity IDs. The
/// depot-to-depot entry is zero, so an empty route needs no special case.
pub(super) struct Arcs {
    table: Vec<i64>,
    row: Vec<u32>,
    column: Vec<u32>,
}

impl Arcs {
    /// Each search worker owns one table. Larger instances keep the
    /// operator loop without the screen, at 32 MiB per table at most.
    pub const MAX_CELLS: usize = 1 << 22;

    fn new(inst: &Instance, activities: usize) -> Option<Self> {
        let size = inst.n() + 1;
        let cells = size.checked_mul(size)?;
        if cells > Self::MAX_CELLS {
            return None;
        }
        let mut table = Vec::with_capacity(cells);
        for from in 0..size {
            for to in 0..size {
                let distance = inst.dist(from, to);
                if distance >= 1 << 58 {
                    return None;
                }
                table.push(distance);
            }
        }
        table[0] = 0;
        let location = |activity: usize| {
            if activity > inst.n() {
                activity - inst.n()
            } else {
                activity
            }
        };
        Some(Self {
            table,
            row: (0..=activities)
                .map(|activity| (location(activity) * size) as u32)
                .collect(),
            column: (0..=activities)
                .map(|activity| location(activity) as u32)
                .collect(),
        })
    }

    #[inline(always)]
    pub fn get(&self, from: u32, to: u32) -> i64 {
        self.table[(self.row[from as usize] + self.column[to as usize]) as usize]
    }
}

impl<'a> Model<'a> {
    pub fn new(inst: &'a Instance, mode: IlsMode) -> Self {
        let mut model = Self {
            inst,
            activities: match mode {
                IlsMode::Joint => inst.n(),
                IlsMode::Separate => 2 * inst.n(),
            },
            mode,
            atoms: Vec::new(),
            arcs: None,
        };

        // Every distance/load term has an i64 bound, and each activity
        // can appear only once. Include depot arcs and the max coefficient.
        // The matrix allocation bound guarantees that the product fits i128.
        assert!((model.activities as i128 + 1)
            .checked_mul(i128::from(i64::MAX))
            .and_then(|v| v.checked_mul(1_000_000))
            .is_some());
        model.atoms = std::iter::once(Fragment::default())
            .chain((1..=model.activities).map(|node| model.atom(node)))
            .collect();
        model.arcs = Arcs::new(inst, model.activities);
        model
    }

    fn atom(&self, node: usize) -> Fragment {
        let n = self.inst.n();
        let (delivery, pickup, distance) = match self.mode {
            IlsMode::Joint => (
                self.inst.demand(node),
                self.inst.demand(node + n),
                self.inst.dist(node, node),
            ),
            IlsMode::Separate if node <= n => (self.inst.demand(node), 0, 0),
            IlsMode::Separate => (0, self.inst.demand(node), 0),
        };
        let change = i128::from(pickup) - i128::from(delivery);
        Fragment {
            first: node,
            last: node,
            delivery: i128::from(delivery),
            change,
            peak: change.max(0),
            distance: i128::from(distance),
        }
    }

    pub fn expand(&self, nodes: &[usize]) -> Route {
        let n = self.inst.n();
        match self.mode {
            IlsMode::Joint => nodes.iter().flat_map(|&node| [node, node + n]).collect(),
            IlsMode::Separate => {
                let mut expanded = nodes.to_vec();
                for pos in 1..expanded.len() {
                    let next = expanded[pos];
                    if next <= n && expanded[pos - 1] == next + n {
                        expanded.swap(pos - 1, pos);
                    }
                }
                expanded
            }
        }
    }
}

// Empty prefixes are included in peak. Internal travel omits the depot
// arcs and includes all joint delivery-to-pickup diagonal arcs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fragment {
    first: usize,
    last: usize,
    delivery: i128,
    change: i128,
    peak: i128,
    distance: i128,
}

impl Fragment {
    #[inline]
    pub fn then(self, rhs: Self, model: &Model) -> Self {
        if self.first == 0 {
            return rhs;
        }
        if rhs.first == 0 {
            return self;
        }
        Self {
            first: self.first,
            last: rhs.last,
            delivery: self.delivery + rhs.delivery,
            change: self.change + rhs.change,
            peak: self.peak.max(self.change + rhs.peak),
            distance: self.distance
                + rhs.distance
                + i128::from(model.inst.dist(self.last, rhs.first)),
        }
    }

    #[inline]
    pub fn score(self, model: &Model) -> RouteScore {
        if self.first == 0 {
            return RouteScore::default();
        }
        let distance = self.distance
            + i128::from(model.inst.dist(0, self.first))
            + i128::from(model.inst.dist(self.last, 0));
        let excess = self.loads().excess(model);
        RouteScore { distance, excess }
    }

    #[inline]
    fn loads(self) -> Loads {
        Loads {
            delivery: self.delivery,
            change: self.change,
            peak: self.peak,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Loads {
    delivery: i128,
    change: i128,
    peak: i128,
}

impl Loads {
    #[inline]
    pub fn then(self, rhs: Self) -> Self {
        Self {
            delivery: self.delivery + rhs.delivery,
            change: self.change + rhs.change,
            peak: self.peak.max(self.change + rhs.peak),
        }
    }

    #[inline]
    pub fn excess(self, model: &Model) -> i128 {
        (self.delivery + self.peak - i128::from(model.inst.capacity())).max(0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RouteScore {
    pub distance: i128,
    pub excess: i128,
}

impl RouteScore {
    #[inline]
    pub fn penalized(self, coefficient: f64) -> i128 {
        self.distance + trunc_penalty(self.excess, coefficient)
    }
}

#[inline]
pub(super) fn trunc_penalty(excess: i128, coefficient: f64) -> i128 {
    // The pinned reference converts the floating-point product to an integer
    // for each route before summing the route costs.
    if excess == 0 {
        0
    } else {
        (excess as f64 * coefficient) as i128
    }
}

#[derive(Clone, Default)]
pub(super) struct Score {
    pub distance: i128,
    route_count: usize,
    excess_load: i128,
    excesses: Vec<i128>,
}

impl Score {
    pub fn feasible(&self) -> bool {
        self.excess_load == 0
    }

    pub fn penalized(&self, penalty: f64) -> i128 {
        self.distance
            + self
                .excesses
                .iter()
                .map(|&x| trunc_penalty(x, penalty))
                .sum::<i128>()
    }

    #[cfg(test)]
    pub fn for_test(distance: i128, excesses: &[i128]) -> Self {
        Self {
            distance,
            route_count: excesses.len(),
            excess_load: excesses.iter().sum(),
            excesses: excesses.iter().copied().filter(|&v| v != 0).collect(),
        }
    }
}

#[derive(Default)]
pub(super) struct Profile {
    pub nodes: Vec<usize>,
    /// The nodes between two leading and three trailing depot sentinels, so
    /// that the move screen reads neighbours without testing positions.
    pub padded: Vec<u32>,
    pub score: RouteScore,
    pub prefix: Vec<Fragment>,
    pub suffix: Vec<Fragment>,
    // Sparse table of net pickup prefix maxima. The level for a fragment
    // permits a constant-time query of any interior range.
    max_net: Vec<Vec<i128>>,
}

impl Profile {
    pub fn new(nodes: Vec<usize>, model: &Model) -> Self {
        let len = nodes.len();
        let mut prefix = Vec::with_capacity(len + 1);
        prefix.push(Fragment::default());
        let mut suffix = vec![Fragment::default(); len + 1];
        for (pos, &node) in nodes.iter().enumerate() {
            prefix.push(prefix[pos].then(model.atoms[node], model));
        }
        for (pos, &node) in nodes.iter().enumerate().rev() {
            suffix[pos] = model.atoms[node].then(suffix[pos + 1], model);
        }

        let mut max_net = vec![prefix
            .iter()
            .map(|fragment| fragment.change)
            .collect::<Vec<_>>()];
        let mut half = 1;
        while 2 * half <= len + 1 {
            let prev = max_net.last().unwrap();
            let next = (0..=len + 1 - 2 * half)
                .map(|pos| prev[pos].max(prev[pos + half]))
                .collect();
            max_net.push(next);
            half *= 2;
        }
        let score = prefix[len].score(model);
        let mut padded = Vec::with_capacity(len + 5);
        padded.extend([0, 0]);
        padded.extend(nodes.iter().map(|&node| node as u32));
        padded.extend([0, 0, 0]);
        Self {
            padded,
            nodes,
            score,
            prefix,
            suffix,
            max_net,
        }
    }

    #[inline]
    pub fn loads(&self, start: usize, end: usize, model: &Model) -> Loads {
        if start == end {
            return Loads::default();
        }
        if end == start + 1 {
            return model.atoms[self.nodes[start]].loads();
        }
        if start == 0 {
            return self.prefix[end].loads();
        }
        if end == self.nodes.len() {
            return self.suffix[start].loads();
        }
        let first = self.prefix[start];
        let last = self.prefix[end];
        let level = (end - start + 1).ilog2() as usize;
        let values = &self.max_net[level];
        let high = values[start].max(values[end + 1 - (1 << level)]);
        Loads {
            delivery: last.delivery - first.delivery,
            change: last.change - first.change,
            peak: high - first.change,
        }
    }

    #[cfg(test)]
    pub fn segment(&self, start: usize, end: usize, model: &Model) -> Fragment {
        if start == end {
            return Fragment::default();
        }
        let loads = self.loads(start, end, model);
        Fragment {
            first: self.nodes[start],
            last: self.nodes[end - 1],
            delivery: loads.delivery,
            change: loads.change,
            peak: loads.peak,
            distance: self.prefix[end].distance - self.prefix[start + 1].distance
                + model.atoms[self.nodes[start]].distance,
        }
    }
}

pub(super) type Position = (usize, usize);

#[derive(Clone)]
pub(super) struct State {
    pub routes: Vec<Rc<Profile>>,
    pub positions: Vec<Option<Position>>,
    pub empty: Option<usize>,
}

impl State {
    /// Decode a checked cover only if it fits this worker's activity and
    /// vehicle model. A split visit cannot be represented by a joint node.
    pub fn from_solution(model: &Model, solution: &Solution) -> Result<Option<Self>, String> {
        let checked = model.inst.evaluate(&solution.routes)?;
        if checked.cost != solution.cost {
            return Err("ILS elite objective mismatch".into());
        }
        let n = model.inst.n();
        if checked.routes.len() > n {
            return Ok(None);
        }
        let routes = match model.mode {
            IlsMode::Separate => checked.routes,
            IlsMode::Joint => {
                let mut routes = Vec::with_capacity(checked.routes.len());
                for route in checked.routes {
                    if route.len() & 1 != 0 {
                        return Ok(None);
                    }
                    let mut nodes = Vec::with_capacity(route.len() / 2);
                    for pair in route.chunks(2) {
                        if pair[0] > n || pair[1] != pair[0] + n {
                            return Ok(None);
                        }
                        nodes.push(pair[0]);
                    }
                    routes.push(nodes);
                }
                routes
            }
        };
        let state = Self::new(model, routes);
        let score = state.score();
        if !score.feasible() || score.distance != i128::from(checked.cost) {
            return Err("ILS elite differs from the checked cover".into());
        }
        Ok(Some(state))
    }

    pub fn random(model: &Model, rng: &mut Rng) -> Self {
        let mut activities: Vec<_> = (1..=model.activities).collect();
        rng.shuffle(&mut activities);
        let vehicles = model.inst.n();
        let per_route = model.activities.div_ceil(vehicles.max(1)).max(1);
        let routes = activities
            .chunks(per_route)
            .map(|chunk| chunk.to_vec())
            .collect();
        Self::new(model, routes)
    }

    pub fn new(model: &Model, routes: Vec<Route>) -> Self {
        let empty_route = Rc::new(Profile::new(Vec::new(), model));
        let mut state = Self {
            routes: routes
                .into_iter()
                .map(|route| Rc::new(Profile::new(route, model)))
                .collect(),
            positions: vec![None; model.activities + 1],
            empty: None,
        };
        state.routes.resize(model.inst.n(), empty_route);
        state.reindex();
        state
    }

    pub fn compact(&mut self) {
        // The reference unloads nonempty routes and loads them into consecutive
        // vehicle slots at the start of the next local search invocation.
        let Some(empty) = self.empty else { return };
        let mut cursor = empty;
        for pos in empty + 1..self.routes.len() {
            if !self.routes[pos].nodes.is_empty() {
                self.routes.swap(cursor, pos);
                for (index, &node) in self.routes[cursor].nodes.iter().enumerate() {
                    self.positions[node] = Some((cursor, index));
                }
                cursor += 1;
            }
        }
        self.empty = Some(cursor);
    }

    fn reindex(&mut self) {
        self.empty = self.routes.iter().position(|route| route.nodes.is_empty());
        for (index, route) in self.routes.iter().enumerate() {
            for (position, &node) in route.nodes.iter().enumerate() {
                self.positions[node] = Some((index, position));
            }
        }
    }

    pub fn set(&mut self, index: usize, nodes: Vec<usize>, model: &Model) {
        self.set_routes(index, nodes, None, model);
    }

    pub fn set_routes(
        &mut self,
        first: usize,
        first_nodes: Vec<usize>,
        second: Option<(usize, Vec<usize>)>,
        model: &Model,
    ) {
        for &node in &self.routes[first].nodes {
            self.positions[node] = None;
        }
        if let Some((other, _)) = &second {
            for &node in &self.routes[*other].nodes {
                self.positions[node] = None;
            }
        }
        self.replace(first, first_nodes, model);
        if let Some((other, nodes)) = second {
            self.replace(other, nodes, model);
        }

        // Only search for a new empty route if the known first one filled.
        if self
            .empty
            .is_some_and(|index| !self.routes[index].nodes.is_empty())
        {
            self.empty = self.routes.iter().position(|route| route.nodes.is_empty());
        }
    }

    fn replace(&mut self, index: usize, nodes: Vec<usize>, model: &Model) {
        if nodes.is_empty() {
            self.empty = Some(self.empty.map_or(index, |prev| prev.min(index)));
        }
        for (pos, &node) in nodes.iter().enumerate() {
            self.positions[node] = Some((index, pos));
        }
        self.routes[index] = Rc::new(Profile::new(nodes, model));
    }

    pub fn score(&self) -> Score {
        let mut score = Score::default();
        for route in self.routes.iter().filter(|route| !route.nodes.is_empty()) {
            score.route_count += 1;
            score.distance += route.score.distance;
            if route.score.excess != 0 {
                score.excess_load += route.score.excess;
                score.excesses.push(route.score.excess);
            }
        }
        score
    }

    pub fn export(&self, model: &Model) -> Result<Solution, String> {
        let mut seen = vec![false; model.activities + 1];
        let score = self.score();
        if !score.feasible() {
            return Err("cannot export a load-infeasible ILS solution".into());
        }
        if score.route_count > model.inst.n() {
            return Err("ILS solution has too many routes".into());
        }
        let mut routes = Vec::with_capacity(score.route_count);
        for profile in &self.routes {
            if profile.nodes.is_empty() {
                continue;
            }
            for &node in &profile.nodes {
                if node == 0 || node > model.activities || std::mem::replace(&mut seen[node], true)
                {
                    return Err("ILS solution contains an invalid or duplicate activity".into());
                }
            }
            routes.push(model.expand(&profile.nodes));
        }
        if seen.iter().skip(1).any(|&present| !present) {
            return Err("ILS solution has missing activities".into());
        }
        let checked = model.inst.evaluate(&routes)?;
        if i128::from(checked.cost) != score.distance {
            return Err("ILS distance differs from expanded objective".into());
        }
        Ok(checked)
    }
}
