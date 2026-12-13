# Calling the Rust library

The Cargo package is `ails-rust` and the library crate is `ails_rust`. Add it as a Git or path dependency; it is not published on crates.io.

```toml
[dependencies]
ails-rust = { git = "https://github.com/dietmarwo/vrp-craft" }
```

Use `Instance::read(path, rounded, knn_limit)` for CVRPLIB input or construct an instance from an explicit matrix. Use the same distance convention for solving and checking. Internal ID 0 is the depot. Internal customer IDs run from 1 through dimension minus one. Translate external file IDs with `internal_id` and `external_id`.

```rust
use ails_rust::checker::Fleet;
use ails_rust::dispatch::{solve_dispatch, DispatchConfig};
use ails_rust::engine::{Budget, EngineConfig};
use ails_rust::instance::Instance;
use ails_rust::selectors::Selector;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let model = Instance::read("vendor/ails-java/data/E-n22-k4.vrp", true, 100)?;
    let config = DispatchConfig {
        engine: EngineConfig {
            seed: 41,
            budget: Budget::Iterations(30),
            selector: Some(Selector::Seed),
            ..Default::default()
        },
        fleet: Fleet::AtMost(4),
        max_restarts: 8,
    };
    let run = solve_dispatch(&model, &config, None, |inc| {
        println!("cost {} at iteration {}", inc.cost, inc.iteration);
    })?;
    println!("status {:?}", run.status);
    Ok(())
}
```

## Model and search entry points

| Entry point | Contract |
|---|---|
| `engine::solve` | Flexible AILS-II fleet. `EngineConfig.selector = None` uses the native baseline; `Some(Selector::Seed/Pfd/Ddd/En)` uses that AHD removal policy. `Selector::Designed` and `Selector::Tuned` use the candidates compiled into the build, described in the [candidate guide](../candidates/README.md). |
| `engine::solve_traced` | Adds named random draws, ordered route states, perturbation, and acceptance events. The baseline trace retains Java's incumbent comparison convention. The result retains the best feasible candidate including initialization. |
| `dispatch::solve_dispatch` | Runs the chosen policy with `Fleet::AtMost(K)` or `Fleet::Exactly(K)`. Accepts optional previous routes as a slice of external-ID vectors and a callback for independently checked incumbents. |
| `dispatch::project_previous` | Builds a projected start from stable external customer IDs. Preserves prior route order and empty slots, drops customers absent from the model and lists current unassigned customers. Rejects duplicate customer IDs and the depot in customer lists. |
| `checker::check_routes` | Independently validates an internal-ID route set under the supplied fleet policy and can verify a claimed cost. `check_external_routes` translates external IDs. `check_vehicle_routes` also rejects a vehicle ID that appears twice. |
| `checker::exhaustive_optimum` | Enumerates every customer order and route cut for instances of up to eight customers and returns the optimum under the fleet policy, or `None` when no plan exists. |
| `parallel::solve_dispatch_parallel` | Runs eight fixed-fleet searches on one borrowed instance under one deadline and returns the best checked plan with per-worker summaries. Described [below](#eight-workers-on-one-fixed-fleet-problem). |
| `Instance::read_with_storage` | Exposes dense and on-demand coordinate distances for validation. Automatic storage uses on-demand access above 2,048 nodes and preserves exact top-K neighbor ordering. Explicit weights retain their matrix. |

`DispatchResult.best` is optional and its cost comes from the checker. A completed run reports feasible, no feasible plan found, or a specific infeasibility proof. `WarmStartStatus` reports absent, accepted, repaired or rejected. The result also includes the frozen projection when available, the number of construction restarts, work counters and durations. An iteration budget bounds AILS outer iterations separately from initialization and the configured number of additional constructions. Timed dispatch uses one monotonic clock for projection, construction, repair, local search and candidate publication. Time to first feasible is measured through the independent check. Dispatch search time includes work after setup. Callback time counts towards the wall budget. Flexible engine calls with a zero time budget retain their initialization behavior; dispatch with a zero budget can return no feasible plan.

`SearchStats` records iterations, accepted local/repair moves, repair calls and failed repairs, selector calls and fallbacks, selector time and incumbent timing. The production selector requires exactly the requested number of distinct eligible customers before mutating live routes. If raw selection fails, a counted deterministic fallback fills the complete quota. The separate raw replay preserves the appendix order, mask writes, draws and failure behavior.

Within `Solution`, each active route has its own physical depot handle. Use `depot(route)` to obtain it and `id(handle)` to map it to an instance node. Ordered customer vectors and indexed links allow trace comparison and constant-time successor/predecessor access. Use route mutation methods to keep route lists, loads, costs, links and dirty flags consistent.

## Eight workers on one fixed-fleet problem

`solve_dispatch_parallel` takes the same instance, dispatch configuration and optional previous routes as `solve_dispatch`, and borrows all of them. `solve_dispatch` itself is unchanged. Its fallible callback runs on the calling thread, so it can write one incumbent stream without an extra thread. Keep the callback short. A slow callback takes time from worker 0 and can delay publication of other workers' improvements.

```rust
use ails_rust::checker::Fleet;
use ails_rust::dispatch::DispatchConfig;
use ails_rust::engine::{Budget, EngineConfig};
use ails_rust::instance::Instance;
use ails_rust::parallel::{solve_dispatch_parallel, ParallelOptions};
use ails_rust::selectors::Selector;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let instance = Instance::read("vendor/ails-java/data/E-n22-k4.vrp", true, 100)?;
    let config = DispatchConfig {
        engine: EngineConfig {
            selector: Some(Selector::En),
            seed: 41,
            budget: Budget::Time(Duration::from_secs(1)),
            ..Default::default()
        },
        fleet: Fleet::Exactly(4),
        max_restarts: 8,
    };
    let options = ParallelOptions {
        started_at: Some(start),
        ..Default::default()
    };
    let result = solve_dispatch_parallel(&instance, &config, None, &options, |event| {
        eprintln!("worker {} checked cost {}", event.worker_id, event.incumbent.cost);
        Ok(())
    })?;
    if let Some(best) = result.best {
        println!("cost {} from worker {}", best.incumbent.cost, best.worker_id);
    } else {
        println!("{:?}", result.status);
    }
    Ok(())
}
```

Use `started_at` to charge earlier work, including input loading. Omitting it starts the clock at function entry. Iteration and restart limits apply separately to all eight workers. With `ParallelStrategy::Independent` and `Diverse`, the Rust API uses the supplied selector, including `None` for baseline. The CLI selects EN when the parallel selector is omitted. Leave both selector fields empty for either predefined portfolio.

Each worker owns a search and keeps a private checked best. Publication buffers can replace an intermediate improvement with a newer one. The global sink sees strictly lower costs and may see a different sequence across runs. Final ties prefer smaller worker ID, local iteration and emission index in that order. A fixed-work winner may therefore have different route bytes from the last event at the same cost. Use `result.best` for the final answer. A sink failure, invalid incumbent, fatal selector error or worker failure invalidates the whole attempt.

The optional time-only cooperative strategy lets workers 4–7 import a checked plan after a stall. Imported routes are rebuilt and checked within the same fleet. Workers 0–3 remain independent. Use `profile: true` to examine initial-route duplication, search phases, stall counts and import overhead. Search time and independent verification time use different clocks in the external benchmark. See the [runner guide](../benchmarks/parallel8/README.md).

## Python

The `vrp_craft` package wraps `solve`, `solve_dispatch`, `solve_dispatch_parallel`, the checker and the oracle. It lives in `bindings/python/` as a crate of its own and uses only the public items described on this page. See the [Python API](python-api.md).

## Build features

The default build has no optional features. It contains the serial solver and eight-worker dispatch with the original repair scan.

| Feature | Effect on the library |
|---|---|
| `repair-candidate` | Compiles in the selected repair changes (`repair_flags::CANDIDATE_MASK`, decimal 524690). No environment variable is read. At equal work the plans are byte-identical to the default build; only the time differs. |
| `repair-experiments` | Research build. Each worker reads the decimal `REPAIR_MASK` environment variable once, before it enters repair. Experiment N is bit N−1. |
| `repair-profile` | Adds the `repair_profile` module with counters, timers and state capture, and the `repair_replay` binary. Includes `repair-experiments`. The diagnostics add overhead. |
| `move-replay` | Records applied moves for the Java parity harness. |

```toml
[dependencies]
ails-rust = { git = "https://github.com/dietmarwo/vrp-craft", features = ["repair-candidate"] }
```

`repair_flags` is hidden from the generated documentation and is not a stable interface. The [repair guide](../benchmarks/repair8/README.md) lists the 20 experiments and the commands for capture and replay. The [repair log](../evidence/repair8/README.md) records what was measured with eight workers.
