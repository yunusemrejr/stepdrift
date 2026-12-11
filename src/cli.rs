//! Command line of stepdrift.

use std::path::PathBuf;

use clap::Parser;

/// Find which step of a machine's cycle got slower, or what a stopped machine waits for.
///
/// A file is either an EVENT LOG (one row per change: time, signal name, value
/// 0/1 or TRUE/FALSE or ON/OFF) or a SAMPLED TRACE (one row per scan: a time
/// column and one 0/1 column per signal).
#[derive(Parser, Debug)]
#[command(
    name = "stepdrift",
    version = concat!(env!("CARGO_PKG_VERSION"), "\nYunus Emre Vurgun & Fable 5.2"),
    after_help = "EXAMPLES:\n  stepdrift line3-events.csv                 analyse an event log, open the report\n  stepdrift trace.csv --anchor \"Clamp_Cmd+\"  say which transition starts a cycle\n  stepdrift events.csv --json > result.json  results as data, nothing else on screen\n  stepdrift demo                             make a sample file with a known answer and analyse it\n\nWith no arguments a window prompt asks you to drag a file in.\nExit codes: 0 ran, nothing to act on; 1 ran, found something; 2 could not run."
)]
pub struct Cli {
    /// The file to analyse, or the word `demo` to write and analyse a sample.
    pub input: Option<String>,

    /// The transition that starts a cycle, for example "Clamp_Cmd+" (rising)
    /// or "Clamp_Cmd-" (falling). Chosen automatically when left out.
    #[arg(long, value_name = "SIGNAL+")]
    pub anchor: Option<String>,

    /// Export one row per step with delays in seconds, change and p-value.
    #[arg(long, value_name = "CSV")]
    pub export: Option<PathBuf>,

    /// Where to write the HTML report (default: next to the input file).
    #[arg(long, value_name = "PATH")]
    pub out: Option<PathBuf>,

    /// Print the results as JSON on standard output and nothing else.
    #[arg(long)]
    pub json: bool,

    /// Do not open the report in the browser.
    #[arg(long)]
    pub no_open: bool,
}
