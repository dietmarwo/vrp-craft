use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_ails-rust");
const TIGHT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/benchmarks/public/data/X-n101-k25.vrp"
);
const SMALL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/vendor/ails-java/data/E-n22-k4.vrp"
);

fn solve(model: &str, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(["solve", model])
        .args(args)
        .output()
        .unwrap()
}

fn expect_status(output: &Output, code: i32) -> &str {
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(code), "{stderr}");
    stderr
}

fn packing_lines(stderr: &str) -> impl Iterator<Item = &str> {
    stderr.lines().filter(|line| line.starts_with("packing "))
}

#[test]
fn packing_fallback_recovers_the_tight_serial_fixture() {
    let args = [
        "--max-routes",
        "25",
        "--selector",
        "en",
        "--seed",
        "31001",
        "--iterations",
        "0",
    ];
    let baseline = solve(TIGHT, &args);
    assert!(packing_lines(expect_status(&baseline, 3)).next().is_none());
    assert!(baseline.stdout.is_empty());

    let packed = solve(TIGHT, &[args.as_slice(), &["--packing-fallback"]].concat());
    let stderr = expect_status(&packed, 0);
    assert!(stderr.contains("restarts=8 "), "{stderr}");
    let lines: Vec<_> = packing_lines(stderr).collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    assert!(lines[0].starts_with("packing worker=0 passes=1 transitions="));
    assert!(lines[0].contains(" other_work="));
    assert!(lines[0].contains(" peak_bytes="));
    assert!(lines[0].ends_with(" outcome=success"));
    assert!(packed.stdout.starts_with(b"AILS-ROUTES 1 external-ids\n"));
}

#[test]
fn parallel_reports_one_line_per_worker_without_changing_an_ordinary_start() {
    let args = ["--max-routes", "21", "--threads", "8", "--iterations", "0"];
    let baseline = solve(SMALL, &args);
    assert!(packing_lines(expect_status(&baseline, 0)).next().is_none());

    let packed = solve(SMALL, &[args.as_slice(), &["--packing-fallback"]].concat());
    let stderr = expect_status(&packed, 0);
    let lines: Vec<_> = packing_lines(stderr).collect();
    assert_eq!(lines.len(), 8, "{stderr}");
    for (worker, line) in lines.iter().enumerate() {
        assert_eq!(
            *line,
            format!("packing worker={worker} passes=0 transitions=0 other_work=0 peak_bytes=0 outcome=not_attempted")
        );
    }
    assert_eq!(packed.stdout, baseline.stdout);
}

#[test]
fn initial_publication_modes_preserve_fixed_iteration_routes() {
    let args = ["--exact-routes", "4", "--iterations", "10"];
    let baseline = solve(SMALL, &args);
    expect_status(&baseline, 0);

    for mode in ["off", "sweep", "moves", "routes"] {
        let configured = solve(
            SMALL,
            &[args.as_slice(), &["--initial-publication", mode]].concat(),
        );
        assert!(packing_lines(expect_status(&configured, 0))
            .next()
            .is_none());
        assert_eq!(configured.stdout, baseline.stdout, "mode={mode}");
    }
}

#[test]
fn dispatch_experiment_options_are_validated() {
    for (args, message) in [
        (&["--packing-fallback"][..], "require a fixed fleet"),
        (&["--initial-publication", "off"], "require a fixed fleet"),
        (
            &[
                "--max-routes",
                "4",
                "--packing-fallback",
                "--packing-fallback",
            ],
            "repeated option --packing-fallback",
        ),
        (
            &[
                "--max-routes",
                "4",
                "--initial-publication",
                "off",
                "--initial-publication",
                "moves",
            ],
            "repeated option --initial-publication",
        ),
        (
            &["--max-routes", "4", "--initial-publication", "unknown"],
            "unknown initial publication mode",
        ),
        (
            &["--max-routes", "4", "--initial-publication"],
            "missing value after --initial-publication",
        ),
        (
            &[
                "--max-routes",
                "4",
                "--packing-fallback",
                "--threads",
                "8",
                "--strategy",
                "diverse",
            ],
            "requires --strategy independent",
        ),
    ] {
        let output = solve(SMALL, args);
        let stderr = expect_status(&output, 2);
        assert!(stderr.contains(message), "{stderr}");
    }
    for flag in ["--packing-fallback", "--initial-publication"] {
        let output = Command::new(BIN)
            .args(["check", SMALL, "unused.routes", "--max-routes", "4", flag])
            .output()
            .unwrap();
        assert!(expect_status(&output, 2).contains("misplaced option"));
    }
}
