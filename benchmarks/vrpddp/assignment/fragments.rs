use std::collections::BTreeMap;

pub struct Data<'a> {
    pub n: usize,
    pub cap: i64,
    pub del: &'a [i64],
    pub pick: &'a [i64],
    pub dist: &'a [Vec<i64>],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Summary {
    pub first: usize,
    pub last: usize,
    pub deliveries: i64,
    pub pickups: i64,
    pub internal: i64,
    pub delta: i64,
    pub min_prefix: i64,
    pub max_prefix: i64,
}

impl Summary {
    pub fn exit(self, entry: i64, cap: i64) -> Option<i64> {
        if entry.checked_add(self.min_prefix)? < 0 || entry.checked_add(self.max_prefix)? > cap {
            return None;
        }
        entry.checked_add(self.delta)
    }
}

impl Data<'_> {
    fn site(&self, service: usize) -> usize {
        if service > self.n {
            service - self.n
        } else {
            service
        }
    }

    pub fn arc(&self, from: usize, to: usize) -> i64 {
        self.dist[self.site(from)][self.site(to)]
    }

    fn singleton(&self, service: usize) -> Option<Summary> {
        let site = self.site(service);
        if site == 0 || site > self.n {
            return None;
        }
        let (deliveries, pickups) = if service > self.n {
            (0, self.pick[site])
        } else {
            (self.del[site], 0)
        };
        let delta = pickups.checked_sub(deliveries)?;
        Some(Summary {
            first: service,
            last: service,
            deliveries,
            pickups,
            internal: 0,
            delta,
            min_prefix: delta.min(0),
            max_prefix: delta.max(0),
        })
    }

    pub fn join(&self, left: Summary, right: Summary) -> Option<Summary> {
        if left.last > self.n && left.last - self.n == right.first {
            return None;
        }
        Some(Summary {
            first: left.first,
            last: right.last,
            deliveries: left.deliveries.checked_add(right.deliveries)?,
            pickups: left.pickups.checked_add(right.pickups)?,
            internal: left
                .internal
                .checked_add(self.arc(left.last, right.first))?
                .checked_add(right.internal)?,
            delta: left.delta.checked_add(right.delta)?,
            min_prefix: left
                .min_prefix
                .min(left.delta.checked_add(right.min_prefix)?),
            max_prefix: left
                .max_prefix
                .max(left.delta.checked_add(right.max_prefix)?),
        })
    }

    pub fn summary(&self, route: &[usize]) -> Option<Summary> {
        let (&first, tail) = route.split_first()?;
        tail.iter()
            .try_fold(self.singleton(first)?, |left, &service| {
                self.join(left, self.singleton(service)?)
            })
    }

    pub fn cost(&self, route: &[usize]) -> Option<i64> {
        if route.is_empty() {
            return Some(0);
        }
        let piece = self.summary(route)?;
        piece.exit(piece.deliveries, self.cap)?;
        self.arc(0, piece.first)
            .checked_add(piece.internal)?
            .checked_add(self.arc(piece.last, 0))
    }

    pub fn distance(&self, route: &[usize]) -> i64 {
        let mut previous = 0;
        let mut distance: i128 = 0;
        for &service in route {
            distance += i128::from(self.arc(previous, service));
            previous = service;
        }
        if previous != 0 {
            distance += i128::from(self.arc(previous, 0));
        }
        distance.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
    }

    fn qualifies(&self, piece: &[usize]) -> bool {
        piece[0] != 0
            && piece.iter().all(|&service| service != 0)
            && piece[1..]
                .iter()
                .any(|&service| self.site(service) != self.site(piece[0]))
    }

    #[cfg(test)]
    pub fn rank(
        &self,
        route: &[usize],
        early: &[Vec<usize>],
        late: &[Vec<usize>],
        arm: &str,
        seed: u64,
    ) -> Vec<Vec<usize>> {
        self.rank_until(route, early, late, arm, seed, || false)
    }

    pub fn rank_until(
        &self,
        route: &[usize],
        early: &[Vec<usize>],
        late: &[Vec<usize>],
        arm: &str,
        seed: u64,
        mut expired: impl FnMut() -> bool,
    ) -> Vec<Vec<usize>> {
        if arm == "f" || expired() {
            return Vec::new();
        }
        let mut support = BTreeMap::new();
        if matches!(arm, "r" | "g" | "u") {
            for (snapshot, bit) in [(early, 1_u8), (late, 2_u8)] {
                for path in snapshot {
                    if expired() {
                        return Vec::new();
                    }
                    for len in 2..=4 {
                        for piece in path.windows(len) {
                            if expired() {
                                return Vec::new();
                            }
                            if self.qualifies(piece) {
                                *support.entry(piece).or_insert(0) |= bit;
                            }
                        }
                    }
                }
            }
        }
        let mut candidates = Vec::new();
        for len in 2..=4 {
            for piece in route.windows(len) {
                if expired() {
                    return Vec::new();
                }
                if !self.qualifies(piece) {
                    continue;
                }
                let history = support.get(piece).copied().unwrap_or(0).count_ones();
                let savings = piece
                    .windows(2)
                    .map(|pair| {
                        i128::from(self.arc(pair[0], 0)) + i128::from(self.arc(0, pair[1]))
                            - i128::from(self.arc(pair[0], pair[1]))
                    })
                    .sum::<i128>();
                candidates.push((
                    std::cmp::Reverse(history),
                    std::cmp::Reverse(savings),
                    len,
                    piece,
                ));
            }
        }
        candidates.sort_unstable();
        if expired() {
            return Vec::new();
        }
        candidates.dedup();
        if arm == "r" {
            return candidates
                .into_iter()
                .take(8)
                .map(|(_, _, _, piece)| piece.to_vec())
                .collect();
        }
        // Keep R's length slots. G ranks by savings and U shuffles within lengths.
        let lengths: Vec<_> = candidates.iter().take(8).map(|item| item.2).collect();
        if arm == "g" {
            candidates.sort_unstable_by_key(|x| (x.1, x.2, x.3));
            let mut by_length = [Vec::new(), Vec::new(), Vec::new()];
            for (_, _, len, piece) in candidates.into_iter().rev() {
                by_length[len - 2].push(piece);
            }
            return lengths
                .into_iter()
                .map(|l| by_length[l - 2].pop().unwrap().to_vec())
                .collect();
        }
        let mut groups = [Vec::new(), Vec::new(), Vec::new()];
        for (_, _, len, piece) in candidates {
            if expired() {
                return Vec::new();
            }
            let key = piece
                .iter()
                .fold(mix(seed ^ len as u64), |state, &service| {
                    mix(state ^ service as u64)
                });
            groups[len - 2].push((key, piece));
        }
        for group in &mut groups {
            group.sort_unstable_by(|a, b| b.cmp(a));
        }
        if expired() {
            return Vec::new();
        }
        lengths
            .into_iter()
            .map(|len| groups[len - 2].pop().unwrap().1.to_vec())
            .collect()
    }
}

fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(data: &Data<'_>, route: &[usize], mut load: i64) -> Option<i64> {
        if !(0..=data.cap).contains(&load) {
            return None;
        }
        for (index, &service) in route.iter().enumerate() {
            if service > data.n {
                load += data.pick[service - data.n];
            } else {
                if index > 0 && route[index - 1] == data.n + service {
                    return None;
                }
                load -= data.del[service];
            }
            if !(0..=data.cap).contains(&load) {
                return None;
            }
        }
        Some(load)
    }

    #[test]
    fn fragment_algebra_matches_complete_walk() {
        let mut state = 530;
        let mut next = |limit| {
            state = mix(state);
            (state % limit) as usize
        };
        let mut entry_checks = 0;
        let mut illegal = 0;
        for _ in 0..2048 {
            let n = 4;
            let cap = 1 + next(10) as i64;
            let mut del = vec![0];
            let mut pick = vec![0];
            for _ in 0..n {
                del.push(next(cap as u64 + 1) as i64);
                pick.push(next(cap as u64 + 1) as i64);
            }
            let dist = (0..=n)
                .map(|_| (0..=n).map(|_| 1 + next(30) as i64).collect())
                .collect::<Vec<_>>();
            let data = Data {
                n,
                cap,
                del: &del,
                pick: &pick,
                dist: &dist,
            };
            let mut route: Vec<_> = (1..=2 * n).collect();
            for i in (1..route.len()).rev() {
                route.swap(i, next(i as u64 + 1));
            }
            route.truncate(2 + next(7));
            for _ in 0..2 {
                let start = route
                    .iter()
                    .filter(|&&service| service <= n)
                    .map(|&service| del[service])
                    .sum::<i64>();
                let mut raw_distance = 0;
                let mut previous = 0;
                for &service in route.iter().chain(std::iter::once(&0)) {
                    let customer = if service <= n { service } else { service - n };
                    raw_distance += dist[previous][customer];
                    previous = customer;
                }
                assert_eq!(data.distance(&route), raw_distance);
                assert_eq!(
                    data.cost(&route),
                    walk(&data, &route, start).map(|_| raw_distance)
                );
                for split in 1..route.len() {
                    let joined = data.summary(&route[..split]).and_then(|left| {
                        data.summary(&route[split..])
                            .and_then(|right| data.join(left, right))
                    });
                    assert_eq!(joined, data.summary(&route));
                    let forbidden = route.windows(2).any(|w| w[1] <= n && w[0] == n + w[1]);
                    assert_eq!(joined.is_none(), forbidden);
                    illegal += usize::from(forbidden);
                    for entry in 0..=cap {
                        assert_eq!(
                            joined.and_then(|s| s.exit(entry, cap)),
                            walk(&data, &route, entry)
                        );
                        entry_checks += 1;
                    }
                }
                route.reverse();
            }
        }
        assert!(illegal > 0);
        eprintln!("2048 fixtures, {entry_checks} entry checks, {illegal} illegal concatenations");
    }

    #[test]
    fn boundaries_and_overflow() {
        let dist = vec![vec![99, 2], vec![3, 5]];
        let data = Data {
            n: 1,
            cap: 7,
            del: &[0, 7],
            pick: &[0, 7],
            dist: &dist,
        };
        assert_eq!(data.cost(&[1, 2]), Some(10));
        assert_eq!(data.cost(&[2, 1]), None);
        let zero = Data {
            n: 1,
            cap: 0,
            del: &[0, 0],
            pick: &[0, 0],
            dist: &dist,
        };
        assert_eq!(zero.cost(&[1, 2]), Some(10));
        assert_eq!(zero.cost(&[]), Some(0));
        let overflow = Data {
            n: 1,
            cap: i64::MAX,
            del: &[0, i64::MAX],
            ..data
        };
        assert!(overflow.summary(&[1, 1]).is_none());
        assert_eq!(
            overflow.summary(&[2]).unwrap().exit(i64::MAX, i64::MAX),
            None
        );
        let huge = vec![vec![0, i64::MAX], vec![1, i64::MAX]];
        let distance_overflow = Data {
            dist: &huge,
            ..zero
        };
        assert!(distance_overflow.cost(&[1, 2]).is_none());
    }

    #[test]
    fn ranking_and_interruptions() {
        let dist = vec![vec![1; 5]; 5];
        let data = Data {
            n: 4,
            cap: 4,
            del: &[0; 5],
            pick: &[0; 5],
            dist: &dist,
        };
        let route = vec![0, 1, 5, 2, 3, 4, 6, 7, 8, 0];
        let early = vec![vec![2, 3], vec![2, 3], vec![1, 5, 2]];
        let late = vec![vec![2, 3]];
        assert_eq!(data.rank(&route, &early, &late, "r", 530)[0], vec![2, 3]);
        let geometry = data.rank(&route, &early, &late, "g", 530);
        assert_eq!(geometry.len(), 8);
        assert!(geometry.iter().all(|piece| !piece.contains(&0)));
        assert!(data.rank(&[1, 5], &early, &late, "g", 530).is_empty());
        assert!(data.rank(&route, &early, &late, "f", 530).is_empty());
        let shuffled = data.rank(&route, &early, &late, "u", 530);
        assert_eq!(shuffled, data.rank(&route, &early, &late, "u", 530));
        assert_eq!(
            shuffled.iter().map(Vec::len).collect::<Vec<_>>(),
            data.rank(&route, &early, &late, "r", 530)
                .iter()
                .map(Vec::len)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            shuffled.iter().map(Vec::len).collect::<Vec<_>>(),
            geometry.iter().map(Vec::len).collect::<Vec<_>>()
        );
        for arm in ["r", "g", "u"] {
            let mut total = 0;
            let expected = data.rank_until(&route, &early, &late, arm, 530, || {
                total += 1;
                false
            });
            assert_eq!(expected, data.rank(&route, &early, &late, arm, 530));
            for stop in 1..=total {
                let mut checks = 0;
                assert!(data
                    .rank_until(&route, &early, &late, arm, 530, || {
                        checks += 1;
                        checks >= stop
                    })
                    .is_empty());
            }
        }
    }
}
