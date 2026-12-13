use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

const BIN: &str = env!("CARGO_BIN_EXE_ails-rust");
const MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/vendor/ails-java/data/E-n22-k4.vrp"
);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ails-parallel-cli-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn solve(model: &str) -> Command {
    let mut command = Command::new(BIN);
    command.args(["solve", model]);
    command
}

fn parallel(model: &str) -> Command {
    let mut command = solve(model);
    command.args(["--exact-routes", "4", "--threads", "8", "--seed", "41"]);
    command
}

fn status(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn check(model: &str, route_path: &Path, fleet: [&str; 2], unrounded: bool) {
    let mut command = Command::new(BIN);
    command.args(["check", model]).arg(route_path).args(fleet);
    if unrounded {
        command.arg("--unrounded");
    }
    let output = command.output().unwrap();
    status(&output, 0);
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("verified cost="));
}

#[test]
fn parallel_cli_round_trip_and_configuration() {
    let scratch = Scratch::new();
    let previous = scratch.file("previous.routes");
    let today = scratch.file("today.routes");
    let stats = scratch.file("stats.json");
    let projection = scratch.file("projection.txt");
    let incumbents = scratch.file("incumbents.txt");

    let cold = parallel(MODEL)
        .args(["--iterations", "0"])
        .output()
        .unwrap();
    status(&cold, 0);
    assert!(String::from_utf8_lossy(&cold.stderr).contains("strategy=independent"));
    fs::write(&previous, cold.stdout).unwrap();
    check(MODEL, &previous, ["--exact-routes", "4"], false);

    let warm = parallel(MODEL)
        .args([
            "--strategy",
            "portfolio",
            "--iterations",
            "2",
            "--portfolio-rotation",
            "1",
        ])
        .arg("--previous")
        .arg(&previous)
        .arg("--write-projection")
        .arg(&projection)
        .arg("--incumbents")
        .arg(&incumbents)
        .arg("--parallel-stats")
        .arg(&stats)
        .arg("--parallel-profile")
        .output()
        .unwrap();
    status(&warm, 0);
    fs::write(&today, warm.stdout).unwrap();
    check(MODEL, &today, ["--exact-routes", "4"], false);

    let stats = fs::read_to_string(stats).unwrap();
    assert_eq!(stats.lines().count(), 1);
    for field in [
        "\"schema\":1",
        "\"status\":\"feasible\"",
        "\"strategy\":\"portfolio\"",
        "\"threads\":8",
        "\"master_seed\":41",
        "\"portfolio_rotation\":1",
        "\"profile\":true",
        "\"iterations_per_worker\":2",
        "\"warm_start\":\"accepted\"",
        "\"worker_id\":7",
        "\"selector\":\"baseline\"",
        "\"best_route_hash\":",
    ] {
        assert!(stats.contains(field), "missing {field} in {stats}");
    }
    assert_eq!(stats.matches("\"best_route_hash\":").count(), 8);
    let projection = fs::read_to_string(projection).unwrap();
    assert!(projection.starts_with("AILS-PROJECTION 1 external-ids\n"));
    assert!(projection.ends_with("\nunassigned\n"));

    let stream = fs::read_to_string(incumbents).unwrap();
    let mut costs = Vec::new();
    for (index, event) in stream.split("incumbent ").skip(1).enumerate() {
        let (header, routes) = event.split_once('\n').unwrap();
        assert!(header.contains("worker_id="));
        assert!(header.contains("checked_ms="));
        let cost = routes
            .lines()
            .last()
            .unwrap()
            .strip_prefix("cost ")
            .unwrap();
        costs.push(cost.parse::<u128>().unwrap());
        let incumbent = scratch.file(&format!("event-{index}.routes"));
        fs::write(&incumbent, routes).unwrap();
        check(MODEL, &incumbent, ["--exact-routes", "4"], false);
    }
    assert!(!costs.is_empty());
    assert!(costs.windows(2).all(|costs| costs[0] > costs[1]));
}

#[test]
fn parallel_cli_rejects_conflicting_and_misplaced_options() {
    let cases: &[&[&str]] = &[
        &["solve", MODEL, "--threads", "8"],
        &["solve", MODEL, "--max-routes", "4", "--threads", "1"],
        &["solve", MODEL, "--max-routes", "4", "--strategy", "diverse"],
        &[
            "solve",
            MODEL,
            "--max-routes",
            "4",
            "--parallel-stats",
            "unused",
        ],
        &[
            "solve",
            MODEL,
            "--max-routes",
            "4",
            "--threads",
            "8",
            "--strategy",
            "portfolio",
            "--selector",
            "baseline",
        ],
        &[
            "solve",
            MODEL,
            "--max-routes",
            "4",
            "--threads",
            "8",
            "--strategy",
            "portfolio",
            "--portfolio-rotation",
            "7",
        ],
        &[
            "solve",
            MODEL,
            "--max-routes",
            "4",
            "--threads",
            "8",
            "--strategy",
            "independent",
            "--portfolio-rotation",
            "0",
        ],
        &[
            "solve",
            MODEL,
            "--max-routes",
            "4",
            "--threads",
            "8",
            "--strategy",
            "cooperative",
            "--iterations",
            "5",
        ],
        &[
            "solve",
            MODEL,
            "--max-routes",
            "4",
            "--threads",
            "8",
            "--cooperation-base",
            "portfolio",
        ],
        &["check", MODEL, "unused", "--threads", "8"],
        &["check", MODEL, "unused", "--parallel-profile"],
    ];
    for args in cases {
        let output = Command::new(BIN).args(*args).output().unwrap();
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{args:?}");
    }

    let explicit_baseline = parallel(MODEL)
        .args(["--selector", "baseline", "--iterations", "0"])
        .output()
        .unwrap();
    status(&explicit_baseline, 0);
}

#[test]
fn projection_rejection_and_exclusive_outputs() {
    let scratch = Scratch::new();
    let previous = scratch.file("duplicate.routes");
    let projection = scratch.file("projection.txt");
    let original = "AILS-ROUTES 1 external-ids\nroute 1 2 2\ncost 0\n";
    fs::write(&previous, original).unwrap();
    let rejected = parallel(MODEL)
        .args(["--iterations", "0"])
        .arg("--previous")
        .arg(&previous)
        .arg("--write-projection")
        .arg(&projection)
        .output()
        .unwrap();
    status(&rejected, 0);
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("warm_start=rejected"));
    assert!(!projection.exists());

    for flag in ["--incumbents", "--parallel-stats"] {
        let refused = parallel(MODEL)
            .args(["--iterations", "0", flag])
            .arg(&previous)
            .output()
            .unwrap();
        status(&refused, 2);
        assert!(refused.stdout.is_empty());
        assert_eq!(fs::read_to_string(&previous).unwrap(), original);
    }

    let valid = parallel(MODEL)
        .args(["--iterations", "0"])
        .output()
        .unwrap();
    status(&valid, 0);
    fs::write(&previous, &valid.stdout).unwrap();
    fs::write(&projection, "preserved").unwrap();
    let refused = parallel(MODEL)
        .args(["--iterations", "0"])
        .arg("--previous")
        .arg(&previous)
        .arg("--write-projection")
        .arg(&projection)
        .output()
        .unwrap();
    status(&refused, 2);
    assert!(refused.stdout.is_empty());
    assert_eq!(fs::read_to_string(&projection).unwrap(), "preserved");
}

#[test]
fn timed_cli_distinguishes_setup_deadline_and_exclusive_streams() {
    let scratch = Scratch::new();
    let stats = scratch.file("deadline.json");
    let events = scratch.file("deadline.events");
    let exhausted = parallel(MODEL)
        .args(["--time-ms", "0"])
        .arg("--parallel-stats")
        .arg(&stats)
        .arg("--incumbents")
        .arg(&events)
        .output()
        .unwrap();
    status(&exhausted, 3);
    assert!(exhausted.stdout.is_empty());
    assert_eq!(fs::read(&events).unwrap(), []);
    let diagnostics = fs::read_to_string(stats).unwrap();
    assert!(diagnostics.contains("\"termination\":\"deadline\""));
    assert!(diagnostics.contains("\"iterations\":0"));
    assert_eq!(diagnostics.matches("\"best_route_hash\":null").count(), 8);

    let final_routes = scratch.file("floating.routes");
    let unrounded = solve(MODEL)
        .args([
            "--max-routes",
            "5",
            "--threads",
            "8",
            "--unrounded",
            "--strategy",
            "cooperative",
            "--cooperation-base",
            "diverse",
            "--time-ms",
            "1000",
        ])
        .output()
        .unwrap();
    status(&unrounded, 0);
    fs::write(&final_routes, unrounded.stdout).unwrap();
    check(MODEL, &final_routes, ["--max-routes", "5"], true);
}

#[cfg(unix)]
#[test]
fn broken_final_output_is_fatal_after_verifiable_incumbents() {
    let scratch = Scratch::new();
    let stats = scratch.file("broken.json");
    let events = scratch.file("events.txt");
    let mut child = parallel(MODEL)
        .args(["--iterations", "0"])
        .arg("--parallel-stats")
        .arg(&stats)
        .arg("--incumbents")
        .arg(&events)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    status(&child.wait_with_output().unwrap(), 2);
    assert!(fs::read_to_string(stats)
        .unwrap()
        .contains("\"status\":\"error\""));
    assert!(fs::read_to_string(events).unwrap().contains("\ncost "));
}

#[cfg(feature = "repair-profile")]
#[test]
fn repair_diagnostic_outputs_are_exclusive_and_preserve_fixed_work() {
    use ails_rust::repair_profile::{file_sha256, read_corpus};

    let scratch = Scratch::new();
    let profile = scratch.file("repair.json");
    let corpus = scratch.file("replay.txt");
    let baseline = parallel(MODEL)
        .args(["--iterations", "12"])
        .output()
        .unwrap();
    status(&baseline, 0);

    for mode in ["counters", "timers"] {
        let path = scratch.file(&format!("{mode}.json"));
        let measured = parallel(MODEL)
            .args([
                "--iterations",
                "12",
                "--repair-profile",
                mode,
                "--repair-sample-every",
                "2",
            ])
            .arg("--repair-stats")
            .arg(&path)
            .output()
            .unwrap();
        status(&measured, 0);
        assert_eq!(measured.stdout, baseline.stdout);
        let report = fs::read_to_string(path).unwrap();
        assert!(report.contains(&format!("\"mode\":\"{mode}\"")));
        assert!(report.contains("\"sample_every\":2"));
        assert_eq!(report.matches("\"worker_id\":").count(), 8);
    }

    let capture = parallel(MODEL)
        .args(["--iterations", "12", "--capture-repairs"])
        .arg(&corpus)
        .output()
        .unwrap();
    status(&capture, 0);
    assert_eq!(capture.stdout, baseline.stdout);
    let captured = fs::read(&corpus).unwrap();
    let records = read_corpus(captured.as_slice()).unwrap();
    assert_eq!(
        records.instance_sha256,
        file_sha256(Path::new(MODEL)).unwrap()
    );
    assert!(records.rounded);
    assert_eq!(records.knn_limit, 100);

    let refused = parallel(MODEL)
        .args(["--time-ms", "1", "--capture-repairs"])
        .arg(&profile)
        .output()
        .unwrap();
    status(&refused, 2);
    assert!(!profile.exists());
    let refused = parallel(MODEL)
        .args(["--iterations", "12", "--repair-stats"])
        .arg(&corpus)
        .output()
        .unwrap();
    status(&refused, 2);
    assert!(refused.stdout.is_empty());
    assert_eq!(fs::read(&corpus).unwrap(), captured);
}
