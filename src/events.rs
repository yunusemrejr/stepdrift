//! Turns a plant file into a list of transitions: which signal rose or fell,
//! and when. Two shapes are accepted, an event log and a sampled trace;
//! anything else gives an error that names the columns that were found.

use std::collections::HashMap;
use std::path::Path;

use plantbench::table::{self, parse_number, parse_timestamp, Raw, RawOptions};

/// What the file turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One row per change: a time, a signal name, a value.
    EventLog,
    /// One row per scan: a time and one column per digital signal.
    Trace,
}

/// The transitions of one file, sorted by time.
#[derive(Debug)]
pub struct Transitions {
    /// Type id to name, `"Signal+"` for a rise and `"Signal-"` for a fall.
    pub names: Vec<String>,
    pub types: Vec<i32>,
    /// Seconds since 1970-01-01, ascending.
    pub times: Vec<f64>,
    /// Largest timestamp over all rows, including rows that repeat a value.
    pub log_end: f64,
    /// Timestamp precision: the finest decimal step every timestamp is a multiple
    /// of (at least 0.0001 s); for a sampled trace also the typical sample period.
    pub resolution: f64,
    pub n_rows: usize,
    pub first_time: f64,
    pub last_time: f64,
    pub kind: Kind,
    /// Signal names in the order they first changed.
    pub signals: Vec<String>,
    /// Remarks from the reader and from detection.
    pub notes: Vec<String>,
}

/// A file that stepdrift cannot use, with what was expected and what arrived.
#[derive(Debug)]
pub struct ReadError(pub String);

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ReadError {}

fn lower(s: &str) -> String {
    s.trim().to_lowercase()
}

fn header_is(headers: &[String], col: usize, words: &[&str]) -> bool {
    let h = lower(headers.get(col).map_or("", |s| s));
    if h.is_empty() {
        return false;
    }
    words.iter().any(|w| h == *w || h.contains(w))
}

/// `true` for a rise, `false` for a fall, `None` when the cell is not a state.
fn state_of(cell: &str, comma_decimal: bool) -> Option<bool> {
    let t = cell.trim();
    if t.is_empty() {
        return None;
    }
    match lower(t).as_str() {
        "1" | "true" | "on" | "t" | "high" | "set" => return Some(true),
        "0" | "false" | "off" | "f" | "low" | "clear" => return Some(false),
        _ => {}
    }
    match parse_number(t, comma_decimal) {
        Some(1.0) => Some(true),
        Some(0.0) => Some(false),
        _ => None,
    }
}

fn looks_numeric(cell: &str, comma_decimal: bool) -> bool {
    parse_number(cell.trim(), comma_decimal).is_some()
}

/// Fraction of non-empty cells that read as a timestamp, and how many are filled.
/// A bare number counts as a time when it is large (a clock) or when the header
/// names the column as a time (seconds since the start of the recording).
fn time_score(raw: &Raw, col: usize, comma_decimal: bool, named_time: bool) -> (f64, usize) {
    let mut ok = 0usize;
    let mut filled = 0usize;
    for row in &raw.rows {
        let Some(cell) = row.get(col) else { continue };
        let t = cell.trim();
        if t.is_empty() {
            continue;
        }
        filled += 1;
        if looks_numeric(t, comma_decimal) {
            if let Some(v) = parse_number(t, comma_decimal) {
                if named_time || v >= 1_000.0 {
                    ok += 1;
                }
            }
        } else if parse_timestamp(t, true).is_some() {
            ok += 1;
        }
    }
    if filled == 0 {
        (0.0, 0)
    } else {
        (ok as f64 / filled as f64, filled)
    }
}

const TIME_WORDS: [&str; 6] = ["timestamp", "datetime", "date_time", "time", "date", "zeit"];

/// True when the header is a time word on its own or followed by a unit or a
/// note ("time", "Time [s]", "time_s"), so a column named "Timeout" does not count.
fn names_time(header: &str) -> bool {
    let h = lower(header.trim());
    TIME_WORDS.iter().any(|w| {
        h.strip_prefix(w)
            .is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_alphanumeric()))
    })
}

fn pick_time_column(raw: &Raw, comma_decimal: bool) -> Option<usize> {
    for col in 0..raw.headers.len() {
        let named = names_time(&raw.headers[col]);
        let (score, filled) = time_score(raw, col, comma_decimal, named);
        if filled > 0 && score >= 0.5 && header_is(&raw.headers, col, &TIME_WORDS) {
            return Some(col);
        }
    }
    let mut best: Option<(f64, usize)> = None;
    for col in 0..raw.headers.len() {
        let (score, filled) = time_score(raw, col, comma_decimal, false);
        if filled > 0 && score >= 0.5 && best.is_none_or(|(s, _)| score > s) {
            best = Some((score, col));
        }
    }
    best.map(|(_, col)| col)
}

fn pick_column_by_name(raw: &Raw, words: &[&str], exclude: &[usize]) -> Option<usize> {
    (0..raw.headers.len())
        .find(|col| !exclude.contains(col) && header_is(&raw.headers, *col, words))
}

/// True when every non-empty cell of the column is a 0/1 state.
fn all_states(raw: &Raw, col: usize, comma_decimal: bool) -> (bool, usize) {
    let mut filled = 0usize;
    let mut ok = 0usize;
    for row in &raw.rows {
        let Some(cell) = row.get(col) else { continue };
        if cell.trim().is_empty() {
            continue;
        }
        filled += 1;
        if state_of(cell, comma_decimal).is_some() {
            ok += 1;
        }
    }
    (filled > 0 && ok == filled, filled)
}

/// True when the column holds names rather than numbers: few distinct values,
/// not numeric.
fn name_column(raw: &Raw, col: usize, comma_decimal: bool) -> (bool, usize, usize) {
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut filled = 0usize;
    let mut numeric = 0usize;
    for row in &raw.rows {
        let Some(cell) = row.get(col) else { continue };
        let t = cell.trim();
        if t.is_empty() {
            continue;
        }
        filled += 1;
        if looks_numeric(t, comma_decimal) {
            numeric += 1;
        }
        seen.entry(lower(t)).or_insert(());
        if seen.len() > 256 {
            return (false, filled, seen.len());
        }
    }
    let good = filled > 0 && numeric * 2 <= filled && seen.len() <= 64 && seen.len() < filled;
    (good, filled, seen.len())
}

fn columns_list(raw: &Raw) -> String {
    if raw.headers.is_empty() {
        return "no columns".to_string();
    }
    raw.headers
        .iter()
        .map(|h| format!("\"{h}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The precision of the timestamps: the coarsest decimal step (1 s, 0.1 s, ...,
/// 0.0001 s) of which every timestamp is a multiple. For a sampled trace the
/// typical gap between rows is a floor as well, because a delay cannot be known
/// more finely than one scan.
fn timestamp_resolution(stamps: &[f64], trace: bool) -> f64 {
    let mut resolution = 1e-4;
    for digits in 0..=4 {
        let scale = 10f64.powi(digits);
        let exact = stamps.iter().all(|t| {
            let x = (t - t.floor()) * scale;
            (x - x.round()).abs() < 0.01
        });
        if exact {
            resolution = 1.0 / scale;
            break;
        }
    }
    if trace {
        let mut gaps: Vec<f64> = stamps
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|g| *g > 0.0)
            .collect();
        if !gaps.is_empty() {
            gaps.sort_by(|a, b| a.total_cmp(b));
            resolution = resolution.max(gaps[gaps.len() / 2]);
        }
    }
    resolution
}

/// The error for an event log whose value column holds something other than a
/// state: names the column, the row of the file and the text found.
fn bad_value_error(raw: &Raw, time_col: usize, comma: bool) -> Option<ReadError> {
    const VALUE_WORDS: [&str; 3] = ["value", "state", "val"];
    let col = pick_column_by_name(raw, &VALUE_WORDS, &[time_col])?;
    let (row, cell) = raw.rows.iter().enumerate().find_map(|(i, r)| {
        let c = r.get(col)?.trim();
        (!c.is_empty() && state_of(c, comma).is_none()).then_some((i, c))
    })?;
    Some(ReadError(format!(
        "row {} of column \"{}\": expected 0 or 1 (or TRUE/FALSE, ON/OFF), but the text was \"{}\"",
        raw.row_lines.get(row).copied().unwrap_or(row + 1),
        raw.headers[col],
        cell
    )))
}

/// Read a file and reduce it to transitions.
pub fn read(path: &Path) -> Result<Transitions, ReadError> {
    let raw =
        table::read_raw(path, &RawOptions::default()).map_err(|e| ReadError(e.to_string()))?;
    from_raw(raw)
}

/// Reduce a table already read into memory to transitions.
pub fn from_raw(raw: Raw) -> Result<Transitions, ReadError> {
    let comma = raw.decimal == table::Decimal::Comma;
    let mut notes = raw.notes.clone();
    if raw.rows.is_empty() {
        return Err(ReadError(format!(
            "the file has no data rows. Expected an event log (a timestamp, a signal name and a \
             0/1 value per row) or a sampled trace (a timestamp and two or more 0/1 columns). \
             Columns found: {}.",
            columns_list(&raw)
        )));
    }
    let Some(time_col) = pick_time_column(&raw, comma) else {
        return Err(ReadError(format!(
            "no timestamp column was found. Expected a column of times such as \
             \"2026-03-02 06:00:00\" or 1772427600. Columns found: {}.",
            columns_list(&raw)
        )));
    };

    let value_words = ["value", "state", "val"];
    let signal_words = ["signal", "tag", "name", "point", "parameter"];

    // 1. Event log: time, a name column, a 0/1 value column.
    let mut event_log: Option<(usize, usize)> = None;
    let mut named_value = pick_column_by_name(&raw, &value_words, &[time_col]);
    if named_value.is_none_or(|c| !all_states(&raw, c, comma).0) {
        named_value = (0..raw.headers.len())
            .filter(|c| *c != time_col)
            .find(|c| all_states(&raw, *c, comma).0);
    }
    if let Some(value_col) = named_value {
        let mut name_col = pick_column_by_name(&raw, &signal_words, &[time_col, value_col]);
        if name_col.is_none_or(|c| !name_column(&raw, c, comma).0) {
            name_col = (0..raw.headers.len())
                .filter(|c| *c != time_col && *c != value_col)
                .find(|c| name_column(&raw, *c, comma).0);
        }
        if let Some(nc) = name_col {
            event_log = Some((nc, value_col));
        }
    }

    // 2. Sampled trace: time plus two or more 0/1 columns.
    let state_cols: Vec<usize> = (0..raw.headers.len())
        .filter(|c| *c != time_col && all_states(&raw, *c, comma).0)
        .collect();

    let mut parsed: Vec<(f64, usize)> = Vec::with_capacity(raw.rows.len());
    let mut skipped = 0usize;
    for (i, row) in raw.rows.iter().enumerate() {
        let Some(cell) = row.get(time_col) else {
            skipped += 1;
            continue;
        };
        match parse_timestamp(cell.trim(), true) {
            Some(t) => parsed.push((t, i)),
            None => skipped += 1,
        }
    }
    if parsed.is_empty() {
        return Err(ReadError(format!(
            "the timestamp column {} has no readable times. Expected formats like \
             \"2026-03-02 06:00:00\", \"02.03.2026 06:00:00\" or 1772427600.",
            raw.headers
                .get(time_col)
                .map_or("?".to_string(), |h| format!("\"{h}\""))
        )));
    }
    parsed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if skipped > 0 {
        notes.push(format!(
            "{skipped} rows had no readable timestamp and were skipped."
        ));
    }
    let relative = raw.rows[parsed[0].1]
        .get(time_col)
        .is_some_and(|c| looks_numeric(c, comma))
        && parsed[0].0 < 1.0e8;
    if relative {
        notes.push(
            "The time column holds plain numbers, read as seconds since the start of the \
             recording."
                .to_string(),
        );
    }

    let (kind, mut events) = match event_log {
        Some((name_col, value_col)) if state_cols.len() < 2 || name_col != value_col => (
            Kind::EventLog,
            collect_event_log(&raw, &parsed, name_col, value_col, comma)?,
        ),
        _ if state_cols.len() >= 2 => (
            Kind::Trace,
            collect_trace(&raw, &parsed, &state_cols, comma)?,
        ),
        Some((name_col, value_col)) => (
            Kind::EventLog,
            collect_event_log(&raw, &parsed, name_col, value_col, comma)?,
        ),
        None => {
            if let Some(e) = bad_value_error(&raw, time_col, comma) {
                return Err(e);
            }
            return Err(ReadError(format!(
                "this file is neither an event log nor a sampled trace. Expected a timestamp \
                 column with a signal-name column and a 0/1 value column, or a timestamp column \
                 with two or more 0/1 columns. Columns found: {}.",
                columns_list(&raw)
            )));
        }
    };
    if events.is_empty() {
        return Err(ReadError(
            "the file has rows but no signal changes: every value stayed the same throughout."
                .to_string(),
        ));
    }

    // Type ids in order of first appearance in the time-sorted stream.
    let mut ids: HashMap<String, usize> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut signals: Vec<String> = Vec::new();
    events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, signal, rising) in &events {
        let key = format!("{signal}{}", if *rising { "+" } else { "-" });
        if !ids.contains_key(&key) {
            ids.insert(key.clone(), names.len());
            names.push(key);
            if !signals.iter().any(|s| s == signal) {
                signals.push(signal.clone());
            }
        }
    }
    let types: Vec<i32> = events
        .iter()
        .map(|(_, s, r)| ids[&format!("{s}{}", if *r { "+" } else { "-" })] as i32)
        .collect();
    let times: Vec<f64> = events.iter().map(|e| e.0).collect();

    // Resolution and end from every row's timestamp, not only the changes.
    let log_end = parsed.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let first_time = parsed[0].0;
    let last_time = log_end;
    let resolution = timestamp_resolution(&parsed.iter().map(|p| p.0).collect::<Vec<f64>>(), false);

    Ok(Transitions {
        names,
        types,
        times,
        log_end,
        resolution,
        n_rows: raw.rows.len(),
        first_time,
        last_time,
        kind,
        signals,
        notes,
    })
}

/// (time, signal, rising) for an event log: the first value seen sets the state
/// and a value that repeats the current state creates no transition.
fn collect_event_log(
    raw: &Raw,
    parsed: &[(f64, usize)],
    name_col: usize,
    value_col: usize,
    comma: bool,
) -> Result<Vec<(f64, String, bool)>, ReadError> {
    let mut state: HashMap<String, bool> = HashMap::new();
    let mut out = Vec::new();
    for (t, row_index) in parsed {
        let row = &raw.rows[*row_index];
        let signal = row[name_col].trim().to_string();
        if signal.is_empty() {
            continue;
        }
        let cell = row.get(value_col).map_or("", |s| s.as_str());
        let Some(rising) = state_of(cell, comma) else {
            return Err(ReadError(format!(
                "row {} of column \"{}\": expected a digital value (0, 1, TRUE, FALSE, ON, OFF), \
                 but the text was \"{}\"",
                raw.row_lines
                    .get(*row_index)
                    .copied()
                    .unwrap_or(*row_index + 1),
                raw.headers.get(value_col).cloned().unwrap_or_default(),
                cell.trim()
            )));
        };
        match state.get(&signal) {
            None => {
                state.insert(signal, rising);
            }
            Some(&was) if was != rising => {
                out.push((*t, signal.clone(), rising));
                state.insert(signal, rising);
            }
            Some(_) => {}
        }
    }
    Ok(out)
}

/// (time, signal, rising) for a wide trace of digital columns.
fn collect_trace(
    raw: &Raw,
    parsed: &[(f64, usize)],
    cols: &[usize],
    comma: bool,
) -> Result<Vec<(f64, String, bool)>, ReadError> {
    let mut state: Vec<Option<bool>> = vec![None; cols.len()];
    let mut out = Vec::new();
    for (t, row_index) in parsed {
        let row = &raw.rows[*row_index];
        for (k, col) in cols.iter().enumerate() {
            let cell = row.get(*col).map_or("", |s| s.as_str());
            let name = raw
                .headers
                .get(*col)
                .cloned()
                .unwrap_or_else(|| format!("column {}", *col + 1));
            let Some(rising) = state_of(cell, comma) else {
                if cell.trim().is_empty() {
                    continue; // no reading here, the state carries
                }
                return Err(ReadError(format!(
                    "row {} of column \"{}\": expected 0 or 1, but the text was \"{}\"",
                    raw.row_lines
                        .get(*row_index)
                        .copied()
                        .unwrap_or(*row_index + 1),
                    name,
                    cell.trim()
                )));
            };
            match state[k] {
                None => state[k] = Some(rising),
                Some(was) if was != rising => {
                    out.push((*t, name, rising));
                    state[k] = Some(rising);
                }
                Some(_) => {}
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(headers: &[&str], rows: &[&[&str]]) -> Raw {
        Raw {
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: rows
                .iter()
                .map(|r| r.iter().map(|s| s.to_string()).collect())
                .collect(),
            row_lines: (1..=rows.len()).map(|i| i + 1).collect(),
            delimiter: table::Delimiter::Comma,
            encoding: table::Encoding::Utf8,
            decimal: table::Decimal::Dot,
            notes: Vec::new(),
        }
    }

    #[test]
    fn event_log_repeats_are_ignored() {
        let r = raw(
            &["timestamp", "signal", "value"],
            &[
                &["2026-03-02 06:00:00", "A", "0"],
                &["2026-03-02 06:00:01", "A", "0"],
                &["2026-03-02 06:00:02", "A", "TRUE"],
                &["2026-03-02 06:00:03", "B", "ON"],
                &["2026-03-02 06:00:04", "A", "off"],
                &["2026-03-02 06:00:05", "B", "0"],
            ],
        );
        let t = from_raw(r).unwrap();
        assert_eq!(t.kind, Kind::EventLog);
        assert_eq!(
            t.names,
            vec!["A+".to_string(), "A-".to_string(), "B-".to_string()]
        );
        assert_eq!(t.types, vec![0, 1, 2]);
        // The first value of a signal sets its state and creates no transition
        // (A's first 0, B's first ON), and the repeat at 06:00:01 creates none.
        assert_eq!(t.times.len(), 3);
    }

    #[test]
    fn trace_shape_is_detected() {
        let r = raw(
            &["time", "A", "B"],
            &[
                &["0", "0", "0"],
                &["1", "1", "0"],
                &["2", "1", "1"],
                &["3", "0", "1"],
            ],
        );
        let t = from_raw(r).unwrap();
        assert_eq!(t.kind, Kind::Trace);
        assert_eq!(
            t.names,
            vec!["A+".to_string(), "B+".to_string(), "A-".to_string()]
        );
        // A level that stays high is one transition, not one per sample.
        assert_eq!(t.types, vec![0, 1, 2]);
        assert_eq!(t.times, vec![1.0, 2.0, 3.0]);
        assert!(
            t.notes.iter().any(|n| n.contains("seconds")),
            "{:?}",
            t.notes
        );
    }

    #[test]
    fn bad_value_names_the_row_and_the_text() {
        let r = raw(
            &["timestamp", "signal", "value"],
            &[
                &["2026-03-02 06:00:00", "A", "0"],
                &["2026-03-02 06:00:01", "A", "maybe"],
            ],
        );
        let e = from_raw(r).unwrap_err().to_string();
        assert!(e.contains("maybe"), "{e}");
        assert!(e.contains("row"), "{e}");
    }

    #[test]
    fn state_of_covers_the_documented_words() {
        for ok in [
            "0", "1", "true", "FALSE", "ON", "off", "T", "f", "1.0", "0.0",
        ] {
            assert!(state_of(ok, false).is_some(), "{ok}");
        }
        for bad in ["", "2", "-1", "yes", "abc", "nan"] {
            assert!(state_of(bad, false).is_none(), "{bad}");
        }
    }

    #[test]
    fn no_time_column_is_a_clear_error() {
        let r = raw(&["a", "b"], &[&["1", "2"], &["3", "4"]]);
        let e = from_raw(r).unwrap_err().to_string();
        assert!(e.contains("timestamp"), "{e}");
    }
}
