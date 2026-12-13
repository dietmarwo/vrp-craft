use super::{new_output, SOLVE_KNN_LIMIT};
use ails_rust::{
    engine::Budget,
    parallel::ParallelResult,
    repair_profile::{self, ProfileMode},
};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
};

pub(super) const HELP: &str = "\
Parallel repair diagnostics (requires --threads 8):
    [--repair-stats FILE [--repair-profile counters|timers]]
    [--capture-repairs FILE] [--repair-sample-every N]
Use fixed iterations when capturing replay inputs.";

#[derive(Default)]
pub(super) struct Arguments {
    pub stats_path: Option<String>,
    pub capture_path: Option<String>,
    pub mode: Option<ProfileMode>,
    pub sample_every: Option<u64>,
}

pub(super) fn mode(value: &str) -> Result<ProfileMode, String> {
    match value {
        "counters" => Ok(ProfileMode::Counters),
        "timers" => Ok(ProfileMode::Timers),
        _ => Err("--repair-profile requires counters or timers".into()),
    }
}

impl Arguments {
    pub(super) fn validate(
        self,
        parallel: bool,
        budget: Budget,
    ) -> Result<Option<Request>, String> {
        let (path, mode) = match (self.stats_path, self.capture_path) {
            (Some(path), None) => (path, self.mode.unwrap_or(ProfileMode::Counters)),
            (None, Some(path)) => {
                if self.mode.is_some() {
                    return Err("--repair-profile requires --repair-stats".into());
                }
                if !matches!(budget, Budget::Iterations(_)) {
                    return Err("--capture-repairs requires a fixed iteration budget".into());
                }
                (path, ProfileMode::Capture)
            }
            (Some(_), Some(_)) => {
                return Err("--repair-stats and --capture-repairs are mutually exclusive".into());
            }
            (None, None) => {
                if self.mode.is_some() || self.sample_every.is_some() {
                    return Err("repair options require --repair-stats or --capture-repairs".into());
                }
                return Ok(None);
            }
        };
        if !parallel {
            return Err("repair diagnostics require --threads 8".into());
        }
        let sample_every = self.sample_every.unwrap_or(1);
        if sample_every == 0 {
            return Err("--repair-sample-every must be positive".into());
        }
        Ok(Some(Request {
            path,
            mode,
            sample_every,
        }))
    }
}

pub(super) struct Request {
    path: String,
    mode: ProfileMode,
    sample_every: u64,
}

impl Request {
    pub(super) fn open(&self, model: &str) -> Result<Output<'_>, String> {
        let instance_hash = if matches!(self.mode, ProfileMode::Capture) {
            Some(
                repair_profile::file_sha256(Path::new(model))
                    .map_err(|e| format!("{model}: {e}"))?,
            )
        } else {
            None
        };
        repair_profile::configure(self.mode, self.sample_every).map_err(str::to_owned)?;
        Ok(Output {
            path: &self.path,
            writer: BufWriter::new(new_output(&self.path)?),
            instance_hash,
        })
    }
}

pub(super) struct Output<'a> {
    path: &'a str,
    writer: BufWriter<File>,
    instance_hash: Option<String>,
}

impl Output<'_> {
    pub(super) fn write(&mut self, result: &ParallelResult, rounded: bool) -> Result<(), String> {
        self.write_inner(result, rounded)
            .map_err(|error| format!("{}: {error}", self.path))
    }

    fn write_inner(&mut self, result: &ParallelResult, rounded: bool) -> io::Result<()> {
        let workers = result
            .workers
            .iter()
            .filter_map(|worker| worker.repair_profile.as_ref());
        if let Some(hash) = &self.instance_hash {
            // Capture is untimed. Preserve the per-stratum frequencies before
            // reservoir sampling separately from the portable replay file.
            let mut metadata = Vec::new();
            repair_profile::write_diagnostics(&mut metadata, workers.clone())?;
            eprint!("repair_capture={}", String::from_utf8_lossy(&metadata));
            repair_profile::write_corpus(
                &mut self.writer,
                workers,
                hash,
                rounded,
                SOLVE_KNN_LIMIT,
            )?;
        } else {
            repair_profile::write_diagnostics(&mut self.writer, workers)?;
        }
        self.writer.flush()
    }
}
