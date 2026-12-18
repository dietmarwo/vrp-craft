//! Standalone ordered proposals. State changes only after a complete cover passes validation.
use super::{columns, fragments::Data, partition, valid, Instance, Route, Solution};
use std::time::Instant;

pub struct Report {
    pub pool: columns::Pool,
    pub selection: partition::Selection,
    pub result: Solution,
    pub generated_us: u128,
    pub selected_us: u128,
    pub checked_us: u128,
    pub committed: bool,
}

fn stage(
    inst: &Instance,
    base: &Solution,
    routes: &[Route],
    selected: &partition::Selection,
    stop: &mut impl FnMut() -> bool,
) -> Option<Solution> {
    if selected.cost >= base.cost || selected.indices.len() > base.routes.len() || stop() {
        return None;
    }
    let mut ordered = Vec::with_capacity(selected.indices.len());
    for &i in &selected.indices {
        if stop() {
            return None;
        }
        ordered.push(routes.get(i)?.clone());
    }
    if stop() {
        return None;
    }
    let checked = inst.evaluate(&ordered).ok()?;
    if checked.cost != selected.cost || stop() {
        return None;
    }
    Some(checked)
}

pub fn run(
    inst: &Instance,
    base: &Solution,
    early: &Solution,
    late: &Solution,
    arm: &str,
    seed: u64,
    end: Option<Instant>,
    limit: u64,
) -> Report {
    assert!(matches!(arm, "r" | "g" | "u" | "f"));
    let t = Instant::now();
    let cap = |fraction: f64| end.map(|x| t + x.saturating_duration_since(t).mul_f64(fraction));
    let n = inst.n();
    let mut del = vec![0; n + 1];
    let mut pick = vec![0; n + 1];
    for i in 1..=n {
        del[i] = inst.demand(i);
        pick[i] = inst.demand(i + n);
    }
    let matrix: Vec<Vec<i64>> = (0..=n)
        .map(|i| (0..=n).map(|j| inst.dist(i, j)).collect())
        .collect();
    let d = Data {
        n,
        cap: inst.capacity(),
        del: &del,
        pick: &pick,
        dist: &matrix,
    };
    let pool = columns::generate(
        &d,
        &base.routes,
        &early.routes,
        &late.routes,
        arm,
        seed,
        limit,
        cap(0.65),
    );
    let generated_us = t.elapsed().as_micros();
    let k = base.routes.len();
    let mut all = base.routes.clone();
    let mut costs: Vec<_> = all.iter().map(|r| inst.route_cost(r).unwrap()).collect();
    for (_, r, c, _) in &pool.columns {
        // A mismatch is a generator bug. Never silently score a normalized route.
        assert_eq!(inst.route_cost(r), Some(*c));
        all.push(r.clone());
        costs.push(*c);
    }
    let selection = partition::select(&all, &costs, k, 100_000, cap(0.95));
    let selected_us = t.elapsed().as_micros() - generated_us;
    let next = stage(inst, base, &all, &selection, &mut || !valid(end));
    let committed = next.is_some();
    let result = next.unwrap_or_else(|| base.clone());
    let checked_us = t.elapsed().as_micros() - generated_us - selected_us;
    Report {
        pool,
        selection,
        result,
        generated_us,
        selected_us,
        checked_us,
        committed,
    }
}
impl Report {
    // Serialize diagnostic columns only after the measured native operation.
    pub fn log(&self) -> String {
        let p = &self.pool;
        let s = &self.selection;
        let rows = p
            .columns
            .iter()
            .map(|(w, r, c, b)| format!("[{w},{r:?},{c},{b}]"))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            r#"{{"windows":{:?},"columns":[{}],"proposals":{},"truncated":{},"selected":{:?},"nodes":{},"complete":{},"selected_cost":{},"committed":{},"generated_us":{},"selected_us":{},"checked_us":{},"stats":{:?},"mining_us":{},"witnesses":{:?},"streams":{:?}}}"#,
            p.windows,
            rows,
            p.proposals,
            p.truncated,
            s.indices,
            s.nodes,
            s.complete,
            s.cost,
            self.committed,
            self.generated_us,
            self.selected_us,
            self.checked_us,
            p.stats,
            p.mining_us,
            p.witnesses,
            p.streams
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_staging_is_atomic() {
        let inst = Instance::new(
            10,
            vec![1, 2],
            vec![2, 1],
            vec![vec![0, 5, 5], vec![5, 0, 1], vec![5, 1, 0]],
        )
        .unwrap();
        let before = inst.evaluate(&[vec![1, 3], vec![2, 4]]).unwrap();
        let mut pool = before.routes.clone();
        pool.push(vec![1, 3, 2, 4]);
        pool.push(vec![3, 1, 2, 4]);
        let mut sel = partition::Selection {
            indices: vec![2],
            cost: 11,
            nodes: 1,
            complete: true,
        };
        let mut polls = 0;
        assert_eq!(
            stage(&inst, &before, &pool, &sel, &mut || {
                polls += 1;
                false
            })
            .unwrap()
            .cost,
            11
        );
        for i in 1..=polls {
            let mut j = 0;
            assert!(stage(&inst, &before, &pool, &sel, &mut || {
                j += 1;
                j == i
            })
            .is_none());
            assert_eq!(before.cost, 20);
        }
        for (index, cost) in [(3, 11), (5, 11), (2, 10), (2, 21)] {
            sel.indices[0] = index;
            sel.cost = cost;
            assert!(stage(&inst, &before, &pool, &sel, &mut || false).is_none());
        }
        for arm in ["f", "r", "g", "u"] {
            let x = run(
                &inst,
                &before,
                &before,
                &before,
                arm,
                530,
                Some(Instant::now()),
                0,
            );
            assert!(!x.committed);
            assert_eq!(x.result, before);
        }
    }
}
