//! The analysis pipeline: transitions in, findings out. Pure: no I/O, no clock.

use serde::Serialize;

use crate::events::{Kind, Transitions};
use crate::ffi::{self, Error, Params, StepSpec, Watcher};

/// Defaults shared with `sdml_default_params`; reported as parameters.
const MIN_CYCLES: i32 = 30;
const ALPHA: f64 = 0.01;
const MIN_EFFECT_MADS: f64 = 3.0;
const LATE_MADS: f64 = 6.0;
const COUNT_TOLERANCE: f64 = 0.2;
const LONG_LIST: usize = 10;

pub struct Options {
    pub anchor: Option<String>,
}

#[derive(Serialize)]
pub struct Analysis {
    pub verdict: String,
    pub severity: String,
    pub input: InputSummary,
    pub parameters: Parameters,
    pub anchor: Option<AnchorInfo>,
    pub cycles: Option<CycleSummary>,
    pub template: Vec<String>,
    pub steps: Vec<StepInfo>,
    pub slowed: Vec<SlowedStep>,
    pub faster: Vec<SlowedStep>,
    pub reconcile: Option<ReconcileInfo>,
    pub irregular: Vec<IrregularCycle>,
    pub stall: Option<Stall>,
    pub long_steps: Option<LongInfo>,
    pub notes: Vec<String>,
}

#[derive(Serialize)]
pub struct InputSummary {
    pub kind: String,
    pub rows: usize,
    pub signals: Vec<String>,
    pub transitions: usize,
    pub first_time: f64,
    pub last_time: f64,
    pub log_end: f64,
    pub resolution: f64,
}

#[derive(Serialize)]
pub struct Parameters {
    pub count_tolerance: f64,
    pub min_cycles: i32,
    pub alpha: f64,
    pub min_effect_mads: f64,
    pub late_mads: f64,
    pub mad_floor: f64,
}

#[derive(Serialize)]
pub struct Candidate {
    pub name: String,
    pub count: i64,
    pub period_median: f64,
    pub period_cv: f64,
}

#[derive(Serialize)]
pub struct AnchorInfo {
    pub name: String,
    pub chosen_automatically: bool,
    pub candidates: Vec<Candidate>,
}

#[derive(Serialize)]
pub struct CycleSummary {
    pub total: usize,
    pub regular: usize,
    pub irregular: usize,
    pub incomplete: bool,
    /// Median time from one anchor to the next, over all cycles.
    pub anchor_period: Option<f64>,
}

#[derive(Serialize)]
pub struct StepInfo {
    pub index: usize,
    pub name: String,
    pub driver: Option<String>,
    pub typical_delay: f64,
    pub mad: f64,
    pub mad_used: f64,
    /// "slower", "faster" or "no change"; "not tested" when there is too little data.
    pub change: String,
    pub p_value: Option<f64>,
    pub early_median: Option<f64>,
    pub late_median: Option<f64>,
}

#[derive(Serialize, Clone)]
pub struct SlowedStep {
    pub step_index: usize,
    pub from: String,
    pub to: String,
    pub early_median: f64,
    pub late_median: f64,
    pub delta: f64,
    pub effect_mads: f64,
    pub slope_per_cycle: f64,
    pub p_value: f64,
    pub abrupt: bool,
    /// First cycle (1-based) at the new level, from the CUSUM change point.
    pub change_cycle: usize,
    pub level_before: f64,
    pub level_after: f64,
    pub cycles_used: usize,
    pub on_chain: bool,
    pub explained_seconds: f64,
    /// (cycle number 1-based, delay) of every regular cycle; for the trend chart.
    #[serde(skip)]
    pub series: Vec<(usize, f64)>,
}

#[derive(Serialize)]
pub struct ReconcileInfo {
    pub sequence_time_early: f64,
    pub sequence_time_late: f64,
    pub total_change: f64,
    pub explained: f64,
    pub other_chain_change: f64,
    pub median_gap: f64,
    pub remainder: f64,
}

#[derive(Serialize)]
pub struct IrregularCycle {
    pub cycle: usize,
    pub start_time: f64,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub order_changed: bool,
    pub text: String,
}

#[derive(Serialize)]
pub struct Stall {
    pub stalled: bool,
    pub waiting_for: String,
    pub driver: String,
    pub typical_delay: f64,
    pub limit: f64,
    pub waited: f64,
    pub last_step: String,
    pub last_step_time: f64,
    pub cycle: usize,
    /// Transitions of the unfinished cycle: (name, seconds since the anchor).
    pub last_cycle: Vec<(String, f64)>,
}

#[derive(Serialize)]
pub struct LongCount {
    pub from: String,
    pub to: String,
    pub count: usize,
}

#[derive(Serialize)]
pub struct LongTop {
    pub cycle: usize,
    pub from: String,
    pub to: String,
    pub delay: f64,
    pub limit: f64,
}

#[derive(Serialize)]
pub struct LongInfo {
    pub total: usize,
    pub per_step: Vec<LongCount>,
    pub top: Vec<LongTop>,
}

impl Analysis {
    /// True when there is something to act on (exit code 1).
    pub fn found_something(&self) -> bool {
        !self.slowed.is_empty()
            || !self.irregular.is_empty()
            || self.stall.as_ref().is_some_and(|s| s.stalled)
    }
}

/// Seconds with two decimals.
pub fn fmt_s(x: f64) -> String {
    format!("{x:.2} s")
}

fn number_word(n: usize) -> String {
    match n {
        1 => "One".to_string(),
        2 => "Two".to_string(),
        3 => "Three".to_string(),
        4 => "Four".to_string(),
        5 => "Five".to_string(),
        _ => n.to_string(),
    }
}

fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len();
    Some(if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    })
}

fn failed(e: Error) -> String {
    e.to_string()
}

/// The one-sentence verdict, shared by the terminal and the report.
pub fn verdict(a: &Analysis) -> String {
    let regular = a.cycles.as_ref().map_or(0, |c| c.regular);
    if a.template.is_empty() {
        return "Too little data to judge: no repeating cycle was found in this log.".to_string();
    }
    if a.reconcile.is_none() {
        return format!(
            "Too little data to judge: {regular} regular cycles, at least {MIN_CYCLES} are needed."
        );
    }
    let mut s = if a.slowed.is_empty() {
        format!("No step has slowed over {regular} regular cycles.")
    } else {
        let n = a.slowed.len();
        let head = if n == 1 {
            "One step has slowed".to_string()
        } else {
            format!("{} steps have slowed", number_word(n))
        };
        match &a.reconcile {
            Some(r) if r.total_change > 0.0 => format!(
                "{head} and the sequence now takes {} longer ({} to {}).",
                fmt_s(r.total_change),
                fmt_s(r.sequence_time_early),
                fmt_s(r.sequence_time_late)
            ),
            _ => format!(
                "{head}; {} is the largest change ({}).",
                a.slowed[0].to,
                fmt_s(a.slowed[0].delta)
            ),
        }
    };
    if !a.irregular.is_empty() {
        let k = a.irregular.len();
        s.push_str(&format!(
            " {k} cycle{} did not follow the normal sequence.",
            if k == 1 { "" } else { "s" }
        ));
    }
    if let Some(st) = a.stall.as_ref().filter(|st| st.stalled) {
        s.push_str(&format!(
            " The log ends waiting for {}, which normally follows {} by {}.",
            st.waiting_for,
            st.driver,
            fmt_s(st.typical_delay)
        ));
    }
    s
}

fn parameters(mad_floor: f64) -> Parameters {
    Parameters {
        count_tolerance: COUNT_TOLERANCE,
        min_cycles: MIN_CYCLES,
        alpha: ALPHA,
        min_effect_mads: MIN_EFFECT_MADS,
        late_mads: LATE_MADS,
        mad_floor,
    }
}

fn base(t: &Transitions) -> Analysis {
    Analysis {
        verdict: String::new(),
        severity: "normal".to_string(),
        input: InputSummary {
            kind: match t.kind {
                Kind::EventLog => "event log".to_string(),
                Kind::Trace => "sampled trace".to_string(),
            },
            rows: t.n_rows,
            signals: t.signals.clone(),
            transitions: t.types.len(),
            first_time: t.first_time,
            last_time: t.last_time,
            log_end: t.log_end,
            resolution: t.resolution,
        },
        parameters: parameters(t.resolution),
        anchor: None,
        cycles: None,
        template: Vec::new(),
        steps: Vec::new(),
        slowed: Vec::new(),
        faster: Vec::new(),
        reconcile: None,
        irregular: Vec::new(),
        stall: None,
        long_steps: None,
        notes: t.notes.clone(),
    }
}

fn finish(mut a: Analysis) -> Analysis {
    a.verdict = verdict(&a);
    a.severity = if a.stall.as_ref().is_some_and(|s| s.stalled) {
        "critical"
    } else if !a.slowed.is_empty() || !a.irregular.is_empty() {
        "warning"
    } else {
        "normal"
    }
    .to_string();
    a
}

/// Run the whole pipeline. `Err` means the request could not be served (for
/// example an unknown anchor name); too little data is an `Ok` with a note.
pub fn analyze(t: &Transitions, opts: &Options) -> Result<Analysis, String> {
    let mut a = base(t);
    let p = Params::with(t.resolution, MIN_CYCLES);
    let n_types = t.names.len();

    // 1. anchor
    let found = match ffi::choose_anchor(&t.types, &t.times, n_types, &p) {
        Ok(f) => Some(f),
        Err(Error::TooLittleData) => None,
        Err(e) => return Err(failed(e)),
    };
    let anchor_idx = match (&opts.anchor, &found) {
        (Some(name), _) => match t.names.iter().position(|n| n == name) {
            Some(i) => i,
            None => {
                return Err(format!(
                    "the anchor \"{name}\" does not occur in this file. Expected one of: {}",
                    t.names.join(", ")
                ))
            }
        },
        (None, Some(f)) => f.chosen,
        (None, None) => {
            a.notes.push(
                "No transition repeats about once per cycle (at least 3 times, with a similar count to the others), so no cycle could be found. Name one with --anchor."
                    .to_string(),
            );
            return Ok(finish(a));
        }
    };
    let candidates = match &found {
        Some(f) => {
            let mut c: Vec<(usize, &ffi::TypeStat)> = f
                .stats
                .iter()
                .enumerate()
                .filter(|(_, s)| s.candidate)
                .collect();
            c.sort_by(|x, y| x.1.period_cv.total_cmp(&y.1.period_cv).then(x.0.cmp(&y.0)));
            c.into_iter()
                .take(5)
                .map(|(i, s)| Candidate {
                    name: t.names[i].clone(),
                    count: s.count,
                    period_median: s.period_median,
                    period_cv: s.period_cv,
                })
                .collect()
        }
        None => Vec::new(),
    };
    a.anchor = Some(AnchorInfo {
        name: t.names[anchor_idx].clone(),
        chosen_automatically: opts.anchor.is_none(),
        candidates,
    });

    // 2. cycles and template
    let cycles = match ffi::cut_cycles(&t.types, anchor_idx) {
        Ok(c) => c,
        Err(Error::TooLittleData) => {
            a.notes.push(format!(
                "The anchor {} never occurs in this log.",
                t.names[anchor_idx]
            ));
            return Ok(finish(a));
        }
        Err(e) => return Err(failed(e)),
    };
    let template = match ffi::learn_template(&t.types, &cycles) {
        Ok(x) => x,
        Err(Error::TooLittleData) => {
            a.notes.push(
                "No repeating sequence of transitions was found between the anchors.".to_string(),
            );
            return Ok(finish(a));
        }
        Err(e) => return Err(failed(e)),
    };
    let tl = template.len();
    a.template = template
        .tmpl
        .iter()
        .map(|&i| t.names[i as usize].clone())
        .collect();
    let n_cycles = cycles.n_cycles;
    let regular = template
        .status
        .iter()
        .filter(|&&s| s == ffi::CYCLE_REGULAR)
        .count();
    let incomplete = template.status.last() == Some(&ffi::CYCLE_INCOMPLETE);

    // Irregular cycles.
    for k in 0..n_cycles {
        if template.status[k] != ffi::CYCLE_IRREGULAR {
            continue;
        }
        let seg = &t.types[cycles.bounds[k]..cycles.bounds[k + 1]];
        let mut left: Vec<i32> = seg.to_vec();
        let mut missing = Vec::new();
        for &ty in &template.tmpl {
            if let Some(pos) = left.iter().position(|&x| x == ty) {
                left.remove(pos);
            } else {
                missing.push(t.names[ty as usize].clone());
            }
        }
        let extra: Vec<String> = left
            .iter()
            .map(|&ty| t.names[ty as usize].clone())
            .collect();
        let order_changed = missing.is_empty() && extra.is_empty();
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("{} did not happen", missing.join(" and ")));
        }
        if !extra.is_empty() {
            parts.push(format!("{} happened in addition", extra.join(" and ")));
        }
        if order_changed {
            parts.push("the transitions came in a different order".to_string());
        }
        a.irregular.push(IrregularCycle {
            cycle: k + 1,
            start_time: t.times[cycles.bounds[k]],
            missing,
            extra,
            order_changed,
            text: parts.join("; "),
        });
    }

    let mut periods: Vec<f64> = (1..n_cycles)
        .map(|k| t.times[cycles.bounds[k]] - t.times[cycles.bounds[k - 1]])
        .collect();
    a.cycles = Some(CycleSummary {
        total: n_cycles,
        regular,
        irregular: a.irregular.len(),
        incomplete,
        anchor_period: median(&mut periods),
    });

    // 3. timing diagram
    let table = match ffi::learn_steps(&t.times, &cycles, tl, &template.status, &p) {
        Ok(x) => x,
        Err(Error::TooLittleData) => {
            a.notes.push(format!(
                "Too little data: {regular} regular cycles, at least {MIN_CYCLES} are needed to learn timing."
            ));
            return Ok(finish(a));
        }
        Err(e) => return Err(failed(e)),
    };

    // 4. drift per step
    let mut drifts: Vec<Option<ffi::Drift>> = vec![None; tl];
    let mut tested = true;
    for (i, slot) in drifts.iter_mut().enumerate().skip(1) {
        match ffi::drift_column(&table.delays, table.n_rows, tl, i, &p) {
            Ok(d) => *slot = Some(d),
            Err(Error::TooLittleData) => {
                tested = false;
                break;
            }
            Err(e) => return Err(failed(e)),
        }
    }
    if !tested {
        drifts = vec![None; tl];
        a.notes.push(format!(
            "Too little data to test for slow change: {} regular cycles, at least {} are needed.",
            table.n_rows, MIN_CYCLES
        ));
    }
    if drifts.iter().flatten().any(|d| d.sampled) {
        a.notes.push(
            "The trend tests used 2000 evenly spaced cycles because the log is long.".to_string(),
        );
    }
    let slowed_flags: Vec<bool> = drifts
        .iter()
        .map(|d| d.as_ref().is_some_and(|d| d.direction == 1))
        .collect();

    // 5. reconcile
    let rec = if tested {
        Some(ffi::reconcile(&table, tl, &slowed_flags).map_err(failed)?)
    } else {
        None
    };

    let step_name = |i: usize| t.names[template.tmpl[i] as usize].clone();
    let driver_name = |i: usize| table.steps[i].driver.map(&step_name);
    let make = |i: usize, d: &ffi::Drift| -> SlowedStep {
        let on_chain = rec.as_ref().is_some_and(|r| r.on_chain[i]);
        let series = (0..table.n_rows)
            .map(|r| (table.row_cycle[r] + 1, table.delay(r, i)))
            .collect();
        SlowedStep {
            step_index: i,
            from: driver_name(i).unwrap_or_default(),
            to: step_name(i),
            early_median: d.early_median,
            late_median: d.late_median,
            delta: d.delta,
            effect_mads: d.effect_mads,
            slope_per_cycle: d.slope,
            p_value: d.mk_p,
            abrupt: d.abrupt,
            change_cycle: table.row_cycle[d.change_row.min(table.n_rows - 1)] + 1,
            level_before: d.level_before,
            level_after: d.level_after,
            cycles_used: table.n_rows,
            on_chain,
            explained_seconds: if on_chain {
                rec.as_ref().map_or(0.0, |r| r.step_change[i])
            } else {
                0.0
            },
            series,
        }
    };
    for (i, d) in drifts.iter().enumerate().skip(1) {
        if let Some(d) = d {
            match d.direction {
                1 => a.slowed.push(make(i, d)),
                -1 => a.faster.push(make(i, d)),
                _ => {}
            }
        }
    }
    a.slowed.sort_by(|x, y| {
        y.explained_seconds
            .total_cmp(&x.explained_seconds)
            .then(y.delta.total_cmp(&x.delta))
    });
    a.faster.sort_by(|x, y| x.delta.total_cmp(&y.delta));
    a.reconcile = rec.map(|r| ReconcileInfo {
        sequence_time_early: r.early_median,
        sequence_time_late: r.late_median,
        total_change: r.total_change,
        explained: r.explained,
        other_chain_change: r.other_chain_change,
        median_gap: r.median_gap,
        remainder: r.remainder,
    });

    a.steps = (0..tl)
        .map(|i| {
            let d = drifts[i].as_ref();
            StepInfo {
                index: i,
                name: step_name(i),
                driver: driver_name(i),
                typical_delay: table.steps[i].median_delay,
                mad: table.steps[i].mad,
                mad_used: table.steps[i].mad_used,
                change: match d {
                    Some(d) if d.direction == 1 => "slower",
                    Some(d) if d.direction == -1 => "faster",
                    Some(_) => "no change",
                    None => "not tested",
                }
                .to_string(),
                p_value: d.map(|d| d.mk_p),
                early_median: d.map(|d| d.early_median),
                late_median: d.map(|d| d.late_median),
            }
        })
        .collect();

    // 6. stall: replay the unfinished cycle through the watcher.
    if incomplete {
        let spec: Vec<StepSpec> = (0..tl)
            .map(|i| StepSpec {
                transition: template.tmpl[i],
                driver: table.steps[i].driver,
                delay: table.steps[i].median_delay,
                tolerance: p.late_mads() * table.steps[i].mad_used,
            })
            .collect();
        let mut w = Watcher::new(&spec).map_err(failed)?;
        let k = n_cycles - 1;
        let (lo, hi) = (cycles.bounds[k], cycles.bounds[k + 1]);
        for i in lo..hi {
            w.feed(t.types[i], t.times[i]).map_err(failed)?;
        }
        let event = w
            .poll(t.log_end)
            .map_err(failed)?
            .filter(|e| e.kind == ffi::EV_STALLED);
        let seen = hi - lo;
        let next = seen.min(tl - 1);
        let driver_idx = table.steps[next].driver.unwrap_or(0);
        let (ref_idx, _) = if driver_idx < seen {
            (driver_idx, ())
        } else {
            (seen - 1, ())
        };
        let ref_time = t.times[lo + ref_idx];
        // The watcher is the judge of a stall: when it reports one, its own
        // numbers are the ones shown.
        let (typical_delay, limit, waited) = match &event {
            Some(e) => (e.typical, e.limit, e.measured),
            None => (
                table.steps[next].median_delay,
                table.steps[next].median_delay + p.late_mads() * table.steps[next].mad_used,
                t.log_end - ref_time,
            ),
        };
        a.stall = Some(Stall {
            stalled: event.is_some(),
            waiting_for: step_name(next),
            driver: step_name(driver_idx),
            typical_delay,
            limit,
            waited,
            last_step: step_name(seen - 1),
            last_step_time: t.times[hi - 1],
            cycle: k + 1,
            last_cycle: (lo..hi)
                .map(|i| {
                    (
                        t.names[t.types[i] as usize].clone(),
                        t.times[i] - t.times[lo],
                    )
                })
                .collect(),
        });
    }

    // 7. long steps
    let long = ffi::long_steps(&table, tl, &p, LONG_LIST).map_err(failed)?;
    if long.total > 0 {
        a.long_steps = Some(LongInfo {
            total: long.total,
            per_step: (1..tl)
                .filter(|&i| long.per_step[i] > 0)
                .map(|i| LongCount {
                    from: driver_name(i).unwrap_or_default(),
                    to: step_name(i),
                    count: long.per_step[i],
                })
                .collect(),
            top: long
                .top
                .iter()
                .map(|o| LongTop {
                    cycle: table.row_cycle[o.row] + 1,
                    from: driver_name(o.step).unwrap_or_default(),
                    to: step_name(o.step),
                    delay: o.delay,
                    limit: o.limit,
                })
                .collect(),
        });
    }

    Ok(finish(a))
}
