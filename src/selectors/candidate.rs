use super::{
    replay, DrawSource, FeatureView, RawFailure, Replay, ReplayOptions, RouteFeatures, Selector,
    SelectorParameters, SelectorRandom,
};
use crate::{checker::check_routes, checker::Fleet, instance::Instance, solution::Solution};
use std::cmp::Ordering;

const DEMAND: u16 = 1 << 0;
const DEPOT: u16 = 1 << 1;
const ANCHOR: u16 = 1 << 2;
const LAST: u16 = 1 << 3;
const SAVING: u16 = 1 << 4;
const SUCCESSOR: u16 = 1 << 5;
const SAME_ROUTE: u16 = 1 << 6;
const STEP: u16 = 1 << 7;
const NOISE: u16 = 1 << 8;

#[derive(Default)]
#[allow(dead_code)]
struct ScoreFeatures {
    demand: f64,
    depot: f64,
    anchor: f64,
    last: f64,
    saving: f64,
    successor: f64,
    same_route: f64,
    step: f64,
    noise: f64,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum Strategy {
    Rank,
    Greedy,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum Anchor {
    Random,
    Demand,
    Depot,
}

#[derive(Clone, Copy)]
struct Design {
    digest: &'static str,
    strategy: Strategy,
    anchor: Anchor,
    features: u16,
    score: fn(ScoreFeatures) -> Option<f64>,
}

#[allow(dead_code)]
fn checked(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

include!(concat!(env!("OUT_DIR"), "/ails_candidate.rs"));
include!(concat!(env!("OUT_DIR"), "/ails_tuned.rs"));

pub fn default_selector() -> Selector {
    match env!("AILS_DEFAULT_CANDIDATE_KIND") {
        "tuned" => Selector::Tuned,
        _ => Selector::Designed,
    }
}

pub fn digest(selector: Selector) -> Option<&'static str> {
    match selector {
        Selector::Designed => DESIGNED.map(|candidate| candidate.digest),
        Selector::Tuned => TUNED_DIGEST,
        _ => None,
    }
}

pub fn rust_source(selector: Selector) -> Option<&'static str> {
    digest(selector)?;
    match selector {
        Selector::Designed => Some(include_str!(concat!(env!("OUT_DIR"), "/ails_candidate.rs"))),
        Selector::Tuned => Some(include_str!(concat!(env!("OUT_DIR"), "/ails_tuned.rs"))),
        _ => None,
    }
}

pub(crate) fn tuned_parameters() -> Option<SelectorParameters> {
    TUNED_PARAMS
}

pub fn tuned_base() -> Option<&'static str> {
    TUNED_PARAMS.map(|parameters| parameters.base())
}

#[derive(Clone, Copy)]
struct Center {
    anchor: usize,
    last: usize,
    route: Option<usize>,
    step: usize,
}

impl<V: FeatureView, R: DrawSource> Replay<'_, V, R> {
    pub(super) fn designed(
        &mut self,
        quota: usize,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<i32>, RawFailure> {
        let design = DESIGNED.ok_or(RawFailure::CandidateUnavailable)?;
        if quota == 0 {
            return Ok(Vec::new());
        }
        let mut eligible = Vec::new();
        for id in 1..self.view.size() {
            self.spend(1)?;
            if stop() {
                return Err(RawFailure::Interrupted);
            }
            if self.mask[id] {
                eligible.push(id);
            }
        }
        if eligible.len() < quota {
            return Err(RawFailure::InsufficientEligible);
        }
        let anchor = match design.anchor {
            Anchor::Depot => 0,
            Anchor::Random => {
                self.spend(1)?;
                if eligible.len() > i32::MAX as usize {
                    return Err(RawFailure::InvalidAnchorRange);
                }
                eligible[self.rng.next_int(0, eligible.len())]
            }
            Anchor::Demand => {
                self.spend(eligible.len())?;
                let mut best = eligible[0];
                for &id in &eligible[1..] {
                    if stop() {
                        return Err(RawFailure::Interrupted);
                    }
                    if self.view.demand(id) > self.view.demand(best) {
                        best = id;
                    }
                }
                best
            }
        };
        let route = if anchor != 0 && design.features & SAME_ROUTE != 0 {
            Some(self.view.route(anchor).ok_or(RawFailure::InvalidFeature)?)
        } else {
            None
        };
        let mut center = Center {
            anchor,
            last: anchor,
            route,
            step: 0,
        };
        let mut order = Vec::with_capacity(quota);
        match design.strategy {
            Strategy::Rank => {
                let mut rated = Vec::with_capacity(eligible.len());
                for id in eligible {
                    if stop() {
                        return Err(RawFailure::Interrupted);
                    }
                    rated.push((id, self.rate(design, center, id)?));
                }
                rated.select_nth_unstable_by(quota - 1, score_order);
                rated.truncate(quota);
                rated.sort_unstable_by(score_order);
                if stop() {
                    return Err(RawFailure::Interrupted);
                }
                for (id, _) in rated {
                    order.push(id as i32);
                    self.mark(id);
                }
            }
            Strategy::Greedy => {
                for step in 0..quota {
                    center.step = step;
                    let mut best = None;
                    for &id in &eligible {
                        self.spend(1)?;
                        if stop() {
                            return Err(RawFailure::Interrupted);
                        }
                        if self.mask[id] {
                            let rated = (id, self.rate(design, center, id)?);
                            if best.is_none_or(|value| score_order(&rated, &value).is_lt()) {
                                best = Some(rated);
                            }
                        }
                    }
                    let (id, _) = best.ok_or(RawFailure::InsufficientEligible)?;
                    center.last = id;
                    order.push(id as i32);
                    self.mark(id);
                }
            }
        }
        Ok(order)
    }

    fn rate(&mut self, design: Design, center: Center, id: usize) -> Result<f64, RawFailure> {
        self.spend(1)?;
        let mut input = ScoreFeatures::default();
        let features = design.features;
        if features & DEMAND != 0 {
            input.demand = f64::from(self.view.demand(id));
        }
        if features & DEPOT != 0 {
            input.depot = f64::from(self.view.distance(id, 0));
        }
        if features & ANCHOR != 0 {
            input.anchor = f64::from(self.view.distance(id, center.anchor));
        }
        if features & LAST != 0 {
            input.last = f64::from(self.view.distance(id, center.last));
        }
        if features & (SAVING | SUCCESSOR) != 0 {
            let (before, after) = self
                .view
                .route_neighbors(id)
                .filter(|&(before, after)| before < self.view.size() && after < self.view.size())
                .ok_or(RawFailure::InvalidFeature)?;
            input.successor = f64::from(self.view.distance(id, after));
            if features & SAVING != 0 {
                input.saving = f64::from(self.view.distance(before, id)) + input.successor
                    - f64::from(self.view.distance(before, after));
            }
        }
        if features & SAME_ROUTE != 0 {
            if let Some(route) = center.route {
                let current = self.view.route(id).ok_or(RawFailure::InvalidFeature)?;
                input.same_route = f64::from(u8::from(route == current));
            }
        }
        if features & STEP != 0 {
            input.step = center.step as f64;
        }
        if features & NOISE != 0 {
            input.noise = self.rng.next_double();
        }
        (design.score)(input).ok_or(RawFailure::NonfiniteScore)
    }
}

fn score_order(left: &(usize, f64), right: &(usize, f64)) -> Ordering {
    // Both values are finite and signed zero represents the same score.
    right
        .1
        .partial_cmp(&left.1)
        .unwrap()
        .then(left.0.cmp(&right.0))
}

/// Exercise the linked selector on a fixed, checked route state with full
/// and sparse masks, small and large quotas and reproducible random streams.
pub fn qualify(selector: Selector) -> Result<usize, RawFailure> {
    digest(selector).ok_or(RawFailure::CandidateUnavailable)?;
    let points = [
        (0_i64, 0_i64),
        (1, 0),
        (1, 1),
        (2, 0),
        (2, 0),
        (9, 0),
        (9, 7),
    ];
    let costs = points
        .iter()
        .map(|&(x, y)| {
            points
                .iter()
                .map(|&(a, b)| x.abs_diff(a) + y.abs_diff(b))
                .collect()
        })
        .collect();
    let instance = Instance::from_matrix(9, vec![0, 1, 3, 5, 0, 8, 1], costs, 6).unwrap();
    let solution = Solution::from_routes(7, vec![vec![1, 2, 3], vec![4, 5, 6]], &instance);
    check_routes(&instance, &solution.routes, Fleet::AtMost(2), None)
        .expect("qualification fixture is feasible");
    let view = RouteFeatures(&instance, &solution);
    let mut cases = 0;
    for seed in 0..32 {
        for mask in [[true; 7], [false, true, false, false, true, false, true]] {
            let max_quota = mask[1..].iter().filter(|&&id| id).count() as i32;
            for quota in [0, 1, max_quota - 1, max_quota] {
                let mut rng = SelectorRandom::new(seed);
                let options = ReplayOptions {
                    budget: 1024,
                    parameters: None,
                    capture_writes: true,
                };
                let result = replay(
                    selector,
                    &view,
                    &mask,
                    quota,
                    &mut rng,
                    options,
                    &mut || false,
                );
                if selector == Selector::Designed {
                    let order = result.order?;
                    if order.len() != quota as usize || !result.anomalies.is_empty() {
                        return Err(RawFailure::InvalidOutput);
                    }
                    let writes: Vec<_> = order.iter().map(|&id| id as usize).collect();
                    if result.mask_writes != writes {
                        return Err(RawFailure::InvalidOutput);
                    }
                } else {
                    let parameters = TUNED_PARAMS.ok_or(RawFailure::CandidateUnavailable)?;
                    let base = Selector::from_name(parameters.base()).unwrap();
                    let mut direct_rng = SelectorRandom::new(seed);
                    let direct = replay(
                        base,
                        &view,
                        &mask,
                        quota,
                        &mut direct_rng,
                        ReplayOptions {
                            parameters: Some(parameters),
                            ..options
                        },
                        &mut || false,
                    );
                    if result.order != direct.order
                        || result.mask_after != direct.mask_after
                        || result.mask_writes != direct.mask_writes
                        || result.anomalies != direct.anomalies
                        || rng.draw_count() != direct_rng.draw_count()
                    {
                        return Err(RawFailure::InvalidOutput);
                    }
                }
                cases += 1;
            }
        }
    }
    Ok(cases)
}
