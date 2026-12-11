#![allow(dead_code)]

#[path = "../../src/instance.rs"]
mod instance;

use instance::{CoordinateStorage, Instance};
use std::env;
use std::error::Error;
use std::time::Instant;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    if !(2..=3).contains(&args.len()) {
        return Err("Usage: instance-profile INSTANCE {auto|dense|on-demand} [--all-arcs]".into());
    }
    let storage = match args[1].as_str() {
        "auto" => CoordinateStorage::Auto,
        "dense" => CoordinateStorage::Dense,
        "on-demand" => CoordinateStorage::OnDemand,
        _ => return Err("unknown coordinate storage".into()),
    };
    let start = Instant::now();
    let instance = Instance::read_with_storage(&args[0], true, 100, storage)?;
    let seconds = start.elapsed().as_secs_f64();
    let knn_hash = fingerprint(instance.knn.iter().flatten().map(|&node| node as u64));
    let arcs = match args.get(2).map(String::as_str) {
        Some("--all-arcs") => format!(
            "{:016x}",
            fingerprint((0..instance.size()).flat_map(|i| {
                (0..instance.size()).map({
                    let instance = &instance;
                    move |j| instance.dist(i, j).to_bits()
                })
            }))
        ),
        None => "-".to_owned(),
        _ => return Err("unknown option".into()),
    };
    println!(
        "{}\t{}\t{}\t{seconds:.6}\t{}\t{}\t{knn_hash:016x}\t{arcs}",
        instance.name,
        instance.size(),
        if instance.uses_on_demand_distances() {
            "on-demand"
        } else {
            "dense"
        },
        instance.min_dist,
        instance.largest_dist,
    );
    Ok(())
}

fn fingerprint(values: impl Iterator<Item = u64>) -> u64 {
    values.fold(0xcbf29ce484222325, |hash, value| {
        (hash ^ value).wrapping_mul(0x100000001b3)
    })
}
