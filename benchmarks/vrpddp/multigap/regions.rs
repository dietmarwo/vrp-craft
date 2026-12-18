use crate::dp::{change, GapRoute, Limits, Region, Stop};
use crate::vrpddp::{Instance, Route};
use std::cmp::Reverse;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    Descent,
    Window,
    Multi,
    Random,
    NestedMulti,
}

impl Arm {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "R0" => Self::Descent,
            "R1" => Self::Window,
            "R2" => Self::Multi,
            "RR" => Self::Random,
            "R2N" => Self::NestedMulti,
            _ => return None,
        })
    }
}

struct Rng(u64);

impl Rng {
    fn shuffled(&mut self, values: &mut [usize]) {
        for i in (1..values.len()).rev() {
            self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
            let z = self.0;
            let z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            values.swap(i, ((z ^ (z >> 31)) % (i + 1) as u64) as usize);
        }
    }
}

pub struct Selector<'a> {
    inst: &'a Instance,
    routes: &'a [Route],
    pairs: Vec<[usize; 2]>,
    arm: Arm,
    rng: Rng,
    visited: HashSet<Region>,
}

impl<'a> Selector<'a> {
    pub fn new(
        inst: &'a Instance,
        routes: &'a [Route],
        arm: Arm,
        seed: u64,
        limits: &Limits,
    ) -> Result<Self, Stop> {
        let mut near = Vec::new();
        for (a, left) in routes.iter().enumerate() {
            for (b, right) in routes.iter().enumerate().skip(a + 1) {
                if left.len() + right.len() < 6 {
                    continue;
                }
                limits.check_time()?;
                let mut best = [i64::MAX; 3];
                for &first in left {
                    for &second in right {
                        let distance = inst.dist(first, second);
                        if distance < best[2] {
                            best[2] = distance;
                            best.sort_unstable();
                        }
                    }
                }
                near.push((best, [a, b]));
            }
        }
        near.sort_unstable();
        let mut rng = Rng(seed);
        let mut order: Vec<_> = (0..near.len()).collect();
        if arm == Arm::Random {
            rng.shuffled(&mut order);
        }
        let pairs = order.into_iter().map(|i| near[i].1).collect();
        Ok(Self {
            inst,
            routes,
            pairs,
            arm,
            rng,
            visited: HashSet::new(),
        })
    }

    pub fn count(&self) -> usize {
        self.pairs.len() * 10
    }

    pub fn select(&mut self, rank: usize) -> Option<Region> {
        let pair = self.pairs[rank % self.pairs.len()];
        let round = rank / self.pairs.len();
        let [left, right] = pair.map(|i| &self.routes[i]);
        let target = [3, 2, 4, 1, 5][round % 5];
        let first = target.clamp(1.max(6usize.saturating_sub(right.len())), 5.min(left.len()));
        let counts = [first, 6 - first];
        let mut movable = Route::new();
        let mut specs = [
            self.extract(left, right, counts[0], round, &mut movable),
            self.extract(right, left, counts[1], round, &mut movable),
        ];
        movable.sort_unstable();

        if self.arm != Arm::Window {
            for spec in &mut specs {
                let mut closed: Vec<_> = (0..spec.open.len()).filter(|&j| !spec.open[j]).collect();
                if self.arm == Arm::Random {
                    self.rng.shuffled(&mut closed);
                } else {
                    closed.sort_unstable_by_key(|&j| (self.insertion_score(spec, &movable, j), j));
                }
                for &j in closed.iter().take(2) {
                    spec.open[j] = true;
                }
            }
            if self.arm != Arm::NestedMulti
                && specs
                    .iter()
                    .all(|s| s.open.iter().filter(|&&g| g).count() < 2)
            {
                return None;
            }
        }
        let region = Region {
            pair,
            movable,
            routes: specs,
        };
        self.visited.insert(region.clone()).then_some(region)
    }

    fn insertion_score(&self, spec: &GapRoute, movable: &[usize], j: usize) -> i128 {
        let previous = if j == 0 { 0 } else { spec.fixed[j - 1] };
        let next = spec.fixed.get(j).copied().unwrap_or(0);
        let dist = |x, y| i128::from(self.inst.dist(x, y));
        movable
            .iter()
            .map(|&node| dist(previous, node) + dist(node, next) - dist(previous, next))
            .min()
            .unwrap()
    }

    fn extract(
        &mut self,
        route: &[usize],
        other: &[usize],
        count: usize,
        round: usize,
        movable: &mut Route,
    ) -> GapRoute {
        let mut positions: Vec<_> = (0..route.len()).collect();
        if self.arm == Arm::Random {
            self.rng.shuffled(&mut positions);
            positions.truncate(count);
        } else {
            let scores = self.scores(route, other);
            if matches!(self.arm, Arm::Window | Arm::NestedMulti) {
                let mut starts: Vec<_> = (0..=route.len() - count).collect();
                starts.sort_unstable_by_key(|&i| {
                    let nodes = &route[i..i + count];
                    let previous = if i == 0 { 0 } else { route[i - 1] };
                    let next = route.get(i + count).copied().unwrap_or(0);
                    let dist = |x, y| i128::from(self.inst.dist(x, y));
                    let score = dist(previous, nodes[0])
                        + dist(nodes[count - 1], next)
                        + nodes.windows(2).map(|w| dist(w[0], w[1])).sum::<i128>()
                        - dist(previous, next);
                    let secondary = scores[i..i + count].iter().sum::<i128>();
                    (Reverse(8 * score + secondary), i)
                });
                let start = starts[(round / 5).min(starts.len() - 1)];
                positions = (start..start + count).collect();
            } else {
                positions.sort_unstable_by_key(|&i| (Reverse(scores[i]), i));
                let mut selected = vec![positions.remove((round / 5).min(positions.len() - 1))];
                while selected.len() < count {
                    let best = positions
                        .iter()
                        .enumerate()
                        .max_by_key(|&(_, &i)| {
                            let neighbors =
                                selected.iter().filter(|&&j| i.abs_diff(j) == 1).count() as i128;
                            (scores[i] - 20 * neighbors, Reverse(i))
                        })
                        .unwrap()
                        .0;
                    selected.push(positions.remove(best));
                }
                positions = selected;
            }
        }

        let mut spec = GapRoute {
            fixed: Route::new(),
            open: vec![false],
        };
        for (i, &node) in route.iter().enumerate() {
            if positions.contains(&i) {
                movable.push(node);
                *spec.open.last_mut().unwrap() = true;
            } else {
                spec.fixed.push(node);
                spec.open.push(false);
            }
        }
        spec
    }

    fn scores(&self, route: &[usize], other: &[usize]) -> Vec<i128> {
        let n = self.inst.n();
        let capacity = i128::from(self.inst.capacity());
        let dist = |x, y| i128::from(self.inst.dist(x, y));
        let mut load = route
            .iter()
            .map(|&node| (-change(self.inst, node)).max(0))
            .sum::<i128>();
        route
            .iter()
            .enumerate()
            .map(|(i, &node)| {
                let previous = if i == 0 { 0 } else { route[i - 1] };
                let next = route.get(i + 1).copied().unwrap_or(0);
                let removal = dist(previous, node) + dist(node, next) - dist(previous, next);
                let proximity = other.iter().map(|&x| dist(node, x)).min().unwrap();
                let after = load + change(self.inst, node);
                let peak = 16 * load.max(after) / capacity;
                load = after;
                let mate = if node <= n { node + n } else { node - n };
                let separation = match route.iter().position(|&x| x == mate) {
                    Some(j) => i.abs_diff(j).min(5) as i128,
                    None if other.contains(&mate) => 8,
                    None => 0,
                };
                8 * removal - 2 * proximity + peak + separation
            })
            .collect()
    }
}
