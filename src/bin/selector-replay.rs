use std::{env, fs};

use ails_rust::selectors::{
    replay_raw, Anomaly, DrawSource, FeatureView, RawFailure, Selector, SelectorRandom,
};

struct Fixture {
    distances: Vec<Vec<f32>>,
    knn: Vec<Vec<i32>>,
    successors: Vec<usize>,
    demands: Vec<f32>,
}

impl FeatureView for Fixture {
    fn size(&self) -> usize {
        self.demands.len()
    }
    fn distance(&self, from: usize, to: usize) -> f32 {
        self.distances[from][to]
    }
    fn demand(&self, id: usize) -> f32 {
        self.demands[id]
    }
    fn neighbor(&self, anchor: usize, rank: usize) -> Option<i32> {
        self.knn[anchor].get(rank).copied()
    }
    fn successor(&self, id: usize) -> usize {
        self.successors[id]
    }
}

fn ids<T: std::str::FromStr>(field: &str) -> Vec<T>
where
    T::Err: std::fmt::Debug,
{
    if field == "-" {
        Vec::new()
    } else {
        field
            .split(',')
            .map(|value| value.parse().unwrap())
            .collect()
    }
}

fn float(field: &str) -> f32 {
    // Decimal fixtures use Java spellings, including signed infinities.
    field.parse().unwrap()
}

fn values(field: &str) -> Vec<f32> {
    field.split(',').map(float).collect()
}

fn fixture(fields: &[&str]) -> Fixture {
    let distances: Vec<_> = fields[5].split(';').map(values).collect();
    let knn = if fields[6] == "auto" {
        (0..distances.len())
            .map(|from| {
                let mut row: Vec<_> = (0..distances.len()).filter(|&to| to != from).collect();
                row.sort_by(|&a, &b| {
                    let row = &distances[from];
                    row[a]
                        .partial_cmp(&row[b])
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                row.into_iter().take(100).map(|id| id as i32).collect()
            })
            .collect()
    } else {
        fields[6].split(';').map(ids).collect()
    };
    let demands = values(fields[8]);
    let mut successors = vec![0; demands.len()];
    for route in fields[7].split(';') {
        let stops = ids::<usize>(route);
        for (&node, &next) in stops.iter().zip(stops.iter().cycle().skip(1)) {
            successors[node] = next;
        }
    }
    Fixture {
        distances,
        knn,
        successors,
        demands,
    }
}

enum Random<'a> {
    Seeded(SelectorRandom),
    Scripted(std::vec::IntoIter<&'a str>),
}

struct Recorder<'a> {
    random: Random<'a>,
    draws: Vec<String>,
}

impl<'a> Recorder<'a> {
    fn new(field: &'a str) -> Self {
        let random = if let Some(seed) = field.strip_prefix("seed:") {
            Random::Seeded(SelectorRandom::new(seed.parse::<i64>().unwrap() as u64))
        } else {
            let script = field
                .strip_prefix("draws:")
                .expect("expected seed or script");
            let tokens = script
                .split(',')
                .filter(|token| !token.is_empty())
                .collect::<Vec<_>>();
            Random::Scripted(tokens.into_iter())
        };
        Self {
            random,
            draws: Vec::new(),
        }
    }

    fn token(script: &mut std::vec::IntoIter<&'a str>, kind: &str) -> &'a str {
        let (actual, value) = script
            .next()
            .expect("script exhausted")
            .split_once(':')
            .unwrap();
        assert_eq!(actual, kind);
        value
    }
}

impl DrawSource for Recorder<'_> {
    fn next_int(&mut self, origin: usize, bound: usize) -> usize {
        let value = match &mut self.random {
            Random::Seeded(rng) => rng.next_int(origin, bound),
            Random::Scripted(script) => Self::token(script, "i").parse().unwrap(),
        };
        assert!((origin..bound).contains(&value));
        self.draws.push(format!("i:{origin}:{bound}:{value}"));
        value
    }

    fn next_float(&mut self) -> f32 {
        let value = match &mut self.random {
            Random::Seeded(rng) => rng.next_float(),
            Random::Scripted(script) => float(Self::token(script, "f")),
        };
        assert!((0.0..1.0).contains(&value));
        self.draws.push(format!("f:{:08x}", value.to_bits()));
        value
    }

    fn next_double(&mut self) -> f64 {
        let value = match &mut self.random {
            Random::Seeded(rng) => rng.next_double(),
            Random::Scripted(script) => Self::token(script, "d").parse().unwrap(),
        };
        assert!((0.0..1.0).contains(&value));
        self.draws.push(format!("d:{:016x}", value.to_bits()));
        value
    }
}

fn verify_row(fields: &[&str]) {
    let fixture = fixture(fields);
    let mut mask = vec![true; fixture.size()];
    for id in ids::<usize>(fields[9]) {
        mask[id] = false;
    }
    let selector = fields[1].parse::<Selector>().unwrap();
    let mut random = Recorder::new(fields[4]);
    let result = replay_raw(
        selector,
        &fixture,
        &mask,
        fields[2].parse().unwrap(),
        fields[3].parse().unwrap(),
        &mut random,
    );
    if let Random::Scripted(script) = &random.random {
        assert_eq!(script.len(), 0, "unused draw in {}", fields[0]);
    }

    let (status, exception) = match result.order {
        Ok(_) if result.anomalies.is_empty() => ("sequence", None),
        Ok(_) => ("invalid_output", None),
        Err(RawFailure::WorkLimit) => ("work_limit", None),
        Err(RawFailure::NegativeQuota) => ("exception", Some("NegativeArraySizeException")),
        Err(RawFailure::InvalidAnchorRange) => {
            random.draws.push(format!("i:1:{}:error", fixture.size()));
            ("exception", Some("IllegalArgumentException"))
        }
        Err(RawFailure::KnnIndex) => ("exception", Some("ArrayIndexOutOfBoundsException")),
        Err(failure) => (failure.name(), None),
    };
    let anomalies = result
        .anomalies
        .iter()
        .map(|anomaly| match anomaly {
            Anomaly::OutOfRange(id) => format!("out_of_range:{id}"),
            Anomaly::Depot => "depot".to_string(),
            Anomaly::Ineligible(id) => format!("ineligible:{id}"),
            Anomaly::Duplicate(id) => format!("duplicate:{id}"),
            Anomaly::WrongCount { actual, quota } => format!("wrong_count:{actual}:{quota}"),
            Anomaly::MaskMismatch(id) => format!("mask_mismatch:{id}"),
        })
        .collect::<Vec<_>>();
    let order = result
        .order
        .map_or("null".to_string(), |ids| format!("{ids:?}"));
    let exception = exception.map_or("null".to_string(), |name| format!("{name:?}"));
    println!(
        "{{\"case\":{:?},\"selector\":{:?},\"status\":{status:?},\"order\":{order},\"mask_before\":{mask:?},\"mask_after\":{:?},\"mask_writes\":{:?},\"draws\":{:?},\"work\":{},\"anomalies\":{anomalies:?},\"exception\":{exception}}}",
        fields[0], selector.name(), result.mask_after, result.mask_writes, random.draws, result.work
    );
}

fn main() {
    let path = env::args()
        .nth(1)
        .expect("usage: selector-replay fixture.tsv");
    let text = fs::read_to_string(path).unwrap();
    for line in text
        .lines()
        .skip(1)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        verify_row(&line.split('\t').collect::<Vec<_>>());
    }
}
