//! stepdrift: find which step of a machine cycle has slowed down.
//!
//! Yunus Emre Vurgun & Fable 5.2. MIT licence.

mod analyze;
mod cli;
mod demo;
mod events;
mod ffi;
mod render;
mod summary;

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use clap::Parser;
use plantbench::launch::{self, LaunchMode};

use cli::Cli;

const SUMMARY: &str = "Finds which step of a repeating machine sequence got slower, and what a stopped machine is waiting for.";

fn main() {
    let code = run();
    if std::env::args_os().len() == 1 {
        launch::pause_if_own_console();
    }
    std::process::exit(code);
}

enum Target {
    Demo,
    File(PathBuf),
}

fn run() -> i32 {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let guided = args.len() == 1;
    let cli = if guided {
        Cli::parse_from(["stepdrift"])
    } else {
        match Cli::try_parse_from(&args) {
            Ok(c) => c,
            Err(e) => {
                let code = if e.use_stderr() { 2 } else { 0 };
                let _ = e.print();
                return code;
            }
        }
    };
    let target = if guided {
        let intro = launch::about("stepdrift", env!("CARGO_PKG_VERSION"), SUMMARY);
        match launch::resolve_input(&args, &intro) {
            LaunchMode::Demo => Target::Demo,
            LaunchMode::Path(p) | LaunchMode::Guided(Some(p)) => Target::File(p),
            LaunchMode::Guided(None) => return 0,
            LaunchMode::Error(e) => {
                eprintln!("stepdrift: could not read your answer: {e}");
                return 2;
            }
        }
    } else {
        match cli.input.as_deref() {
            Some("demo") => Target::Demo,
            Some(p) => Target::File(PathBuf::from(p)),
            None => {
                eprintln!("stepdrift: expected a file to analyse or the word demo; nothing was given. Try: stepdrift --help");
                return 2;
            }
        }
    };
    match execute(target, &cli) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("stepdrift: {message}");
            2
        }
    }
}

fn execute(target: Target, cli: &Cli) -> Result<i32, String> {
    let path = match target {
        Target::Demo => {
            let dir = std::env::current_dir()
                .map_err(|e| format!("could not find the current folder: {e}"))?;
            let written = demo::write_demo(&dir)?;
            eprintln!("Wrote {}", written.display());
            written
        }
        Target::File(p) => p,
    };
    let report_path = cli
        .out
        .clone()
        .or_else(|| (!cli.json).then(|| default_out(&path)));
    let outputs: Vec<_> = report_path
        .as_deref()
        .into_iter()
        .chain(cli.export.as_deref())
        .collect();
    plantbench::output::check_paths(&[&path], &outputs)?;
    let transitions = events::read(&path).map_err(|e| e.0)?;
    let analysis = analyze::analyze(
        &transitions,
        &analyze::Options {
            anchor: cli.anchor.clone(),
        },
    )?;
    let code = i32::from(analysis.found_something());
    if let Some(dest) = &cli.export {
        std::fs::write(dest, summary::steps_csv(&analysis))
            .map_err(|err| format!("cannot write {}: {err}", dest.display()))?;
    }
    if cli.json {
        let text = serde_json::to_string_pretty(&analysis)
            .map_err(|e| format!("could not write JSON: {e}"))?;
        emit(&format!("{text}\n"))?;
        if let Some(out) = &cli.out {
            write_report(&analysis, &path, out)?;
        }
        return Ok(code);
    }
    emit(&summary::terminal(&analysis))?;
    let out = report_path.expect("non-JSON runs always have a report");
    write_report(&analysis, &path, &out)?;
    emit(&format!("Report: {}\n", out.display()))?;
    if launch::should_open_browser(cli.no_open) {
        if let Err(e) = launch::open_in_browser(&out) {
            eprintln!("The report was written but could not be opened ({e}); open the file above yourself.");
        }
    }
    Ok(code)
}

/// Write to standard output. A closed pipe (`stepdrift file | head`) ends the
/// output quietly; any other write error is reported.
fn emit(text: &str) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            Err(format!("could not write to the terminal: {e}"))
        }
        _ => Ok(()),
    }
}

fn default_out(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map_or_else(|| "report".into(), |s| s.to_string_lossy().into_owned());
    input.with_file_name(format!("{stem}.stepdrift.html"))
}

fn write_report(a: &analyze::Analysis, input: &Path, out: &Path) -> Result<(), String> {
    let info = render::InputInfo {
        file_name: input
            .file_name()
            .map_or_else(|| "input".into(), |n| n.to_string_lossy().into_owned()),
        sha256_12: launch::sha256_hex(input)
            .map(|h| h.chars().take(12).collect())
            .unwrap_or_default(),
    };
    render::write_report(a, &info, out)
}
