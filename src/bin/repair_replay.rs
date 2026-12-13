//! Untimed corpus validation and eight-worker repair throughput replay.

use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::Path;
use std::sync::Barrier;
use std::time::Instant;

use ails_rust::{
    improvement::make_feasible_until,
    instance::Instance,
    repair_profile::{file_sha256, fingerprint, read_corpus, replay, Capture},
};

const WORKERS: usize = 8;

fn fail(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn affinity() -> io::Result<String> {
    let status = fs::read_to_string("/proc/thread-self/status")?;
    let allowed = status
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))
        .ok_or_else(|| fail("could not inspect task affinity"))?
        .trim();
    let mut cpus = 0;
    for part in allowed.split(',') {
        let ends = part.split_once('-').unwrap_or((part, part));
        let lo: usize = ends
            .0
            .parse()
            .map_err(|_| fail("invalid CPU affinity range"))?;
        let hi: usize = ends
            .1
            .parse()
            .map_err(|_| fail("invalid CPU affinity range"))?;
        if hi < lo {
            return Err(fail("invalid CPU affinity range"));
        }
        cpus += hi - lo + 1;
    }
    if cpus != WORKERS {
        return Err(fail(format!(
            "expected eight CPUs in task affinity, got {allowed}"
        )));
    }
    Ok(allowed.into())
}

/// Check every accessible v2 ancestor. A nested group may impose a tighter quota.
fn quota() -> io::Result<()> {
    let cgroup_root = Path::new("/sys/fs/cgroup");
    let cgroups = fs::read_to_string("/proc/self/cgroup")?;
    let path = cgroups.lines().find_map(|line| line.strip_prefix("0::"));
    let mut observed = false;
    if let Some(path) = path {
        let group = cgroup_root.join(path.trim_start_matches('/'));
        for ancestor in group
            .ancestors()
            .take_while(|path| path.starts_with(cgroup_root))
        {
            if let Ok(value) = fs::read_to_string(ancestor.join("cpu.max")) {
                let fields: Vec<_> = value.split_whitespace().collect();
                if fields.len() != 2 {
                    return Err(fail("invalid cgroup cpu.max"));
                }
                observed = true;
                if fields[0] != "max" {
                    let quota: u64 = fields[0].parse().map_err(|_| fail("invalid CPU quota"))?;
                    let period: u64 = fields[1].parse().map_err(|_| fail("invalid CPU period"))?;
                    if quota < period.saturating_mul(WORKERS as u64) {
                        return Err(fail("CPU quota below eight workers"));
                    }
                }
            }
        }
    }
    if !observed {
        eprintln!("CPU quota unavailable");
    }
    Ok(())
}

fn verify(states: &[Capture], instance: &Instance) -> io::Result<()> {
    for (index, record) in states.iter().enumerate() {
        let (report, solution, trace) = replay(record, instance)?;
        let first_mismatch = trace
            .iter()
            .zip(&record.trace)
            .position(|(actual, expected)| actual != expected);
        if report.outcome != record.outcome
            || report.moves != record.moves
            || trace != record.trace
            || fingerprint(&solution) != record.post
        {
            return Err(fail(format!(
                "state {} worker {} site {:?}: repair mismatch at trace entry {:?}",
                index + 1,
                record.worker_id,
                record.site,
                first_mismatch
            )));
        }
    }
    println!("verified_states={}", states.len());
    Ok(())
}

#[derive(Debug)]
struct Timings {
    states: usize,
    repairs_ns: u128,
    wall_ns: u128,
    digest: u64,
}

fn timed_shard(
    shard: &[&Capture],
    instance: &Instance,
    repeats: usize,
    expected_mask: &str,
    barrier: &Barrier,
) -> io::Result<Timings> {
    let mask = affinity();
    let matching_mask = mask.as_ref().is_ok_and(|actual| actual == expected_mask);
    // Join the barrier even when failing preflight so peers can terminate.
    barrier.wait();
    if !matching_mask {
        return Err(fail(format!(
            "replay worker has unexpected affinity {mask:?}"
        )));
    }
    let wall = Instant::now();
    let mut repairs_ns = 0;
    let mut digest = 0_u64;
    for _ in 0..repeats {
        for record in shard {
            let mut solution = record.state.restore_prevalidated(instance);
            let start = Instant::now();
            let report = make_feasible_until(
                &mut solution,
                instance,
                record.limit_adj,
                record.fleet,
                record.epsilon,
                &mut || false,
            );
            repairs_ns += start.elapsed().as_nanos();
            let post = fingerprint(&solution);
            if report.outcome != record.outcome
                || report.moves != record.moves
                || post != record.post
            {
                return Err(fail(format!(
                    "timed replay diverged on worker {} site {:?}",
                    record.worker_id, record.site
                )));
            }
            digest = digest.rotate_left(5) ^ post;
        }
    }
    Ok(Timings {
        states: repeats * shard.len(),
        repairs_ns,
        wall_ns: wall.elapsed().as_nanos(),
        digest,
    })
}

fn bench(states: &[Capture], instance: &Instance, repeats: usize) -> io::Result<()> {
    let cpus = affinity()?;
    quota()?;
    if states.len() < WORKERS {
        return Err(fail(
            "a timed replay requires at least one state per worker",
        ));
    }
    let mut shards: [Vec<&Capture>; WORKERS] = Default::default();
    for (index, record) in states.iter().enumerate() {
        record.state.restore(instance)?;
        shards[index % WORKERS].push(record);
    }
    let barrier = Barrier::new(WORKERS);
    let timings = std::thread::scope(|scope| {
        let run = |shard: &[&Capture]| timed_shard(shard, instance, repeats, &cpus, &barrier);
        let peers: Vec<_> = shards[1..]
            .iter()
            .map(|shard| scope.spawn(move || run(shard)))
            .collect();
        let mut timings = vec![run(&shards[0])];
        for handle in peers {
            timings.push(
                handle
                    .join()
                    .unwrap_or_else(|_| Err(fail("replay worker panicked"))),
            );
        }
        timings.into_iter().collect::<io::Result<Vec<_>>>()
    })?;
    println!("cpus={cpus} workers={WORKERS} repeats={repeats} states={} slowest_shard_wall_ns={} slowest_shard_repair_ns={}",
             states.len(), timings.iter().map(|row| row.wall_ns).max().unwrap(),
             timings.iter().map(|row| row.repairs_ns).max().unwrap());
    for (worker, row) in timings.iter().enumerate() {
        println!(
            "worker={worker} states={} repair_ns={} wall_ns={} digest={:016x}",
            row.states, row.repairs_ns, row.wall_ns, row.digest
        );
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let usage = || {
        fail("usage: repair_replay verify CORPUS INSTANCE | repair_replay bench CORPUS INSTANCE [--repeats N]")
    };
    let (action, corpus_path, instance_path) = match args.as_slice() {
        [action, corpus, instance, ..] => (
            action.to_str().ok_or_else(usage)?,
            corpus,
            Path::new(instance),
        ),
        _ => return Err(usage()),
    };
    let repeats = match (action, &args[3..]) {
        ("verify" | "bench", []) => 1,
        ("bench", [option, value]) if option == "--repeats" => value
            .to_str()
            .and_then(|value| value.parse().ok())
            .filter(|&number| number > 0 && number <= 1_000_000)
            .ok_or_else(usage)?,
        _ => return Err(usage()),
    };
    let corpus = read_corpus(BufReader::new(File::open(corpus_path)?))?;
    if file_sha256(instance_path)? != corpus.instance_sha256 {
        return Err(fail("repair corpus instance hash differs"));
    }
    let instance = Instance::read(instance_path, corpus.rounded, corpus.knn_limit)
        .map_err(io::Error::other)?;
    if action == "verify" {
        verify(&corpus.states, &instance)
    } else {
        bench(&corpus.states, &instance, repeats)
    }
}
