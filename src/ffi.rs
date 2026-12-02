//! Safe wrappers around the C core and C++ learning code. Every `unsafe` block
//! in stepdrift lives in this file; the wrappers check slice lengths and
//! ranges before calling, and map integer status codes to `Result`.
//!
//! Contracts: `core/stepdrift_core.h` (watcher) and `ml/stepdrift_ml.h`
//! (learning code).

use std::fmt;

pub const SD_MAX_STEPS: usize = 64;
pub const SDML_MAX_TEMPLATE: usize = 64;

// Watcher event kinds (sd_event_kind). Only STALLED reaches the Rust side:
// the other kinds are produced while replaying a finished cycle, which
// stepdrift only inspects through `Watcher::poll`.
pub const EV_STALLED: i32 = 6;

extern "C" {
    fn sdml_default_params(p: *mut SdmlParams);
    fn sdml_choose_anchor(
        type_: *const i32,
        t: *const f64,
        n: usize,
        n_types: i32,
        p: *const SdmlParams,
        stats: *mut SdmlTypeStat,
        chosen: *mut i32,
    ) -> i32;
    fn sdml_cut_cycles(
        type_: *const i32,
        n: usize,
        anchor: i32,
        bounds: *mut usize,
        bounds_cap: usize,
        n_cycles: *mut usize,
    ) -> i32;
    fn sdml_learn_template(
        type_: *const i32,
        n: usize,
        bounds: *const usize,
        n_cycles: usize,
        tmpl: *mut i32,
        tmpl_cap: usize,
        tmpl_len: *mut usize,
        support: *mut usize,
        status: *mut u8,
    ) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn sdml_learn_steps(
        t: *const f64,
        bounds: *const usize,
        n_cycles: usize,
        status: *const u8,
        tmpl_len: usize,
        p: *const SdmlParams,
        steps: *mut SdmlStep,
        delays: *mut f64,
        durations: *mut f64,
        row_cycle: *mut usize,
        row_cap: usize,
        n_rows: *mut usize,
    ) -> i32;
    fn sdml_drift(
        y: *const f64,
        n: usize,
        stride: usize,
        p: *const SdmlParams,
        out: *mut SdmlDriftResult,
    ) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn sdml_reconcile(
        delays: *const f64,
        durations: *const f64,
        n_rows: usize,
        tmpl_len: usize,
        steps: *const SdmlStep,
        slowed: *const u8,
        on_chain: *mut u8,
        step_change: *mut f64,
        out: *mut SdmlReconcileResult,
    ) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn sdml_long_steps(
        delays: *const f64,
        n_rows: usize,
        tmpl_len: usize,
        steps: *const SdmlStep,
        p: *const SdmlParams,
        out: *mut SdmlLong,
        cap: usize,
        n_written: *mut usize,
        n_total: *mut usize,
        per_step_counts: *mut usize,
    ) -> i32;

    fn sd_watcher_init(w: *mut SdWatcherRaw, steps: *const SdStep, count: i32) -> i32;
    fn sd_watcher_feed(
        w: *mut SdWatcherRaw,
        transition: i32,
        t: f64,
        out: *mut SdEvent,
        cap: i32,
    ) -> i32;
    fn sd_watcher_poll(w: *mut SdWatcherRaw, now: f64, out: *mut SdEvent, cap: i32) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdmlParams {
    count_tolerance: f64,
    alpha: f64,
    min_effect_mads: f64,
    late_mads: f64,
    mad_floor: f64,
    min_cycles: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdmlTypeStat {
    count: i64,
    period_median: f64,
    period_cv: f64,
    candidate: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdmlStep {
    driver: i32,
    median_delay: f64,
    mad: f64,
    mad_used: f64,
    mad_diff: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdmlDriftResult {
    slope: f64,
    intercept: f64,
    mk_z: f64,
    mk_p: f64,
    mk_tau: f64,
    change_row: usize,
    level_before: f64,
    level_after: f64,
    early_median: f64,
    late_median: f64,
    early_mad: f64,
    delta: f64,
    effect_mads: f64,
    direction: i32,
    abrupt: i32,
    sampled: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdmlReconcileResult {
    early_median: f64,
    late_median: f64,
    total_change: f64,
    chain_change: f64,
    explained: f64,
    other_chain_change: f64,
    median_gap: f64,
    remainder: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdmlLong {
    row: usize,
    step: usize,
    delay: f64,
    limit: f64,
    score: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdStep {
    transition: i32,
    driver: i32,
    delay: f64,
    tolerance: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdEvent {
    kind: i32,
    step: i32,
    transition: i32,
    expected_step: i32,
    measured: f64,
    typical: f64,
    limit: f64,
}

#[repr(C)]
struct SdWatcherRaw {
    steps: *const SdStep,
    count: i32,
    in_cycle: i32,
    n_seen: i32,
    first_unseen: i32,
    stall_reported: i32,
    cycles_done: i64,
    dropped: i64,
    last_time: f64,
    last_step_time: f64,
    has_time: i32,
    seen: [u8; SD_MAX_STEPS],
    time: [f64; SD_MAX_STEPS],
}

/// Errors from the learning code and the watcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The data is well formed but too small or too flat for this step.
    TooLittleData,
    /// Anything else: a rejected argument, a stats kernel refusal, no memory.
    Failed(String),
}

impl Error {
    fn status(func: &str, code: i32) -> Self {
        match code {
            2 => Error::TooLittleData,
            1 => Error::Failed(format!("{func}: the learning code rejected the input")),
            3 => Error::Failed(format!("{func}: an internal buffer was too small")),
            4 => Error::Failed(format!("{func}: a statistics kernel refused the data")),
            5 => Error::Failed(format!("{func}: out of memory")),
            other => Error::Failed(format!("{func}: unexpected status {other}")),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooLittleData => write!(f, "too little data"),
            Error::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

fn check_ok(func: &str, code: i32) -> Result<(), Error> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::status(func, code))
    }
}

/// Tuning knobs passed to most calls. Defaults come from `sdml_default_params`.
#[derive(Clone, Copy)]
pub struct Params(SdmlParams);

impl Params {
    /// Kit defaults with `mad_floor` set to the log's timestamp resolution and
    /// `min_cycles` as given.
    pub fn with(mad_floor: f64, min_cycles: i32) -> Self {
        let mut raw = SdmlParams::default();
        unsafe { sdml_default_params(&mut raw) };
        raw.mad_floor = mad_floor;
        raw.min_cycles = min_cycles;
        Self(raw)
    }

    pub fn late_mads(&self) -> f64 {
        self.0.late_mads
    }
}

/// Statistics for one transition type, from `choose_anchor`.
#[derive(Clone, Copy, Debug)]
pub struct TypeStat {
    pub count: i64,
    pub period_median: f64,
    pub period_cv: f64,
    pub candidate: bool,
}

/// Result of anchor selection.
#[derive(Debug)]
pub struct Anchor {
    pub stats: Vec<TypeStat>,
    pub chosen: usize,
}

/// Anchor selection. `n_types` is the number of transition names.
pub fn choose_anchor(
    types: &[i32],
    times: &[f64],
    n_types: usize,
    p: &Params,
) -> Result<Anchor, Error> {
    if types.len() != times.len() {
        return Err(Error::Failed(format!(
            "choose_anchor: {} types but {} timestamps",
            types.len(),
            times.len()
        )));
    }
    if n_types == 0 || n_types > i32::MAX as usize {
        return Err(Error::Failed(format!(
            "choose_anchor: bad type count {n_types}"
        )));
    }
    if types.iter().any(|&v| v < 0 || v as usize >= n_types) {
        return Err(Error::Failed(
            "choose_anchor: a type id is outside 0..n_types".to_string(),
        ));
    }
    let mut stats = vec![SdmlTypeStat::default(); n_types];
    let mut chosen: i32 = -1;
    check_ok("choose_anchor", unsafe {
        sdml_choose_anchor(
            types.as_ptr(),
            times.as_ptr(),
            times.len(),
            n_types as i32,
            &p.0,
            stats.as_mut_ptr(),
            &mut chosen,
        )
    })?;
    if chosen < 0 || chosen as usize >= n_types {
        return Err(Error::Failed(
            "choose_anchor: no anchor was chosen".to_string(),
        ));
    }
    Ok(Anchor {
        stats: stats
            .iter()
            .map(|s| TypeStat {
                count: s.count,
                period_median: s.period_median,
                period_cv: s.period_cv,
                candidate: s.candidate != 0,
            })
            .collect(),
        chosen: chosen as usize,
    })
}

/// Cycle bounds: index of each cycle's first transition plus the end.
pub struct Cycles {
    pub bounds: Vec<usize>,
    pub n_cycles: usize,
}

/// Cut the log at every occurrence of `anchor`. The bounds buffer is sized
/// anchor count plus 2: the kernel needs one entry per cycle plus the end,
/// and reports "too small" when `cycles + 1` reaches the capacity.
pub fn cut_cycles(types: &[i32], anchor: usize) -> Result<Cycles, Error> {
    if types.iter().any(|&v| v < 0) {
        return Err(Error::Failed("cut_cycles: negative type id".to_string()));
    }
    let a = i32::try_from(anchor)
        .map_err(|_| Error::Failed(format!("cut_cycles: bad anchor {anchor}")))?;
    let occurrences = types.iter().filter(|&&v| v == a).count();
    let mut bounds = vec![0usize; occurrences + 2];
    let mut n_cycles = 0usize;
    check_ok("cut_cycles", unsafe {
        sdml_cut_cycles(
            types.as_ptr(),
            types.len(),
            a,
            bounds.as_mut_ptr(),
            bounds.len(),
            &mut n_cycles,
        )
    })?;
    bounds.truncate(n_cycles + 1);
    Ok(Cycles { bounds, n_cycles })
}

/// Cycle classes written by `learn_template`.
pub const CYCLE_REGULAR: u8 = 0;
pub const CYCLE_IRREGULAR: u8 = 1;
pub const CYCLE_INCOMPLETE: u8 = 2;

/// The learned template and per-cycle classes.
pub struct Template {
    pub tmpl: Vec<i32>,
    pub status: Vec<u8>,
}

impl Template {
    pub fn len(&self) -> usize {
        self.tmpl.len()
    }
}

/// Learn the template by majority vote over the cycles.
pub fn learn_template(types: &[i32], cycles: &Cycles) -> Result<Template, Error> {
    if cycles.n_cycles == 0 {
        return Err(Error::TooLittleData);
    }
    if cycles.bounds.len() != cycles.n_cycles + 1 {
        return Err(Error::Failed(format!(
            "learn_template: {} bounds for {} cycles",
            cycles.bounds.len(),
            cycles.n_cycles
        )));
    }
    let mut tmpl = vec![0i32; SDML_MAX_TEMPLATE];
    let mut tmpl_len = 0usize;
    let mut support = 0usize;
    let mut status = vec![0u8; cycles.n_cycles];
    let code = unsafe {
        sdml_learn_template(
            types.as_ptr(),
            types.len(),
            cycles.bounds.as_ptr(),
            cycles.n_cycles,
            tmpl.as_mut_ptr(),
            SDML_MAX_TEMPLATE,
            &mut tmpl_len,
            &mut support,
            status.as_mut_ptr(),
        )
    };
    if code == 3 {
        return Err(Error::Failed(format!(
            "the machine cycle has more than {SDML_MAX_TEMPLATE} steps, which stepdrift cannot watch"
        )));
    }
    check_ok("learn_template", code)?;
    let _ = support; // out value of the C call; the ratio is not reported
    tmpl.truncate(tmpl_len);
    Ok(Template { tmpl, status })
}

/// One template step with its learned driver and timing.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    /// Template index of the step it waits on, `None` for the anchor.
    pub driver: Option<usize>,
    pub median_delay: f64,
    pub mad: f64,
    pub mad_used: f64,
    pub mad_diff: f64,
}

/// The timing diagram: steps, the delay matrix, durations and row map.
pub struct StepTable {
    pub steps: Vec<Step>,
    /// delays[row * tmpl_len + step], column 0 is 0.
    pub delays: Vec<f64>,
    pub durations: Vec<f64>,
    /// Cycle index (0-based) of each row.
    pub row_cycle: Vec<usize>,
    pub n_rows: usize,
}

impl StepTable {
    pub fn delay(&self, row: usize, step: usize) -> f64 {
        self.delays[row * self.steps.len() + step]
    }
}

/// Learn drivers and per-cycle delays from the regular cycles.
pub fn learn_steps(
    times: &[f64],
    cycles: &Cycles,
    tmpl_len: usize,
    status: &[u8],
    p: &Params,
) -> Result<StepTable, Error> {
    if times.is_empty() {
        return Err(Error::Failed("learn_steps: no transitions".to_string()));
    }
    if !(2..=SDML_MAX_TEMPLATE).contains(&tmpl_len) {
        return Err(Error::Failed(format!(
            "learn_steps: bad template length {tmpl_len}"
        )));
    }
    if status.len() != cycles.n_cycles {
        return Err(Error::Failed(format!(
            "learn_steps: {} status entries for {} cycles",
            status.len(),
            cycles.n_cycles
        )));
    }
    let rows_max = cycles.n_cycles; // regular cycles cannot exceed all cycles
    let mut steps = vec![SdmlStep::default(); tmpl_len];
    let mut delays = vec![0f64; rows_max * tmpl_len];
    let mut durations = vec![0f64; rows_max];
    let mut row_cycle = vec![0usize; rows_max];
    let mut n_rows = 0usize;
    check_ok("learn_steps", unsafe {
        sdml_learn_steps(
            times.as_ptr(),
            cycles.bounds.as_ptr(),
            cycles.n_cycles,
            status.as_ptr(),
            tmpl_len,
            &p.0,
            steps.as_mut_ptr(),
            delays.as_mut_ptr(),
            durations.as_mut_ptr(),
            row_cycle.as_mut_ptr(),
            rows_max,
            &mut n_rows,
        )
    })?;
    delays.truncate(n_rows * tmpl_len);
    durations.truncate(n_rows);
    row_cycle.truncate(n_rows);
    Ok(StepTable {
        steps: steps
            .iter()
            .map(|s| Step {
                driver: if s.driver < 0 {
                    None
                } else {
                    Some(s.driver as usize)
                },
                median_delay: s.median_delay,
                mad: s.mad,
                mad_used: s.mad_used,
                mad_diff: s.mad_diff,
            })
            .collect(),
        delays,
        durations,
        row_cycle,
        n_rows,
    })
}

/// Drift statistics for one step column.
#[derive(Clone, Copy, Debug)]
pub struct Drift {
    pub slope: f64,
    pub mk_p: f64,
    pub change_row: usize,
    pub level_before: f64,
    pub level_after: f64,
    pub early_median: f64,
    pub late_median: f64,
    pub delta: f64,
    pub effect_mads: f64,
    /// +1 slower, -1 faster, 0 no significant change.
    pub direction: i32,
    pub abrupt: bool,
    pub sampled: bool,
}

/// Drift of one template step over the regular cycles, read from the delay
/// matrix at column `step` with stride `tmpl_len`.
pub fn drift_column(
    delays: &[f64],
    n_rows: usize,
    tmpl_len: usize,
    step: usize,
    p: &Params,
) -> Result<Drift, Error> {
    if tmpl_len == 0 || step >= tmpl_len {
        return Err(Error::Failed(format!(
            "drift: step {step} outside a template of length {tmpl_len}"
        )));
    }
    if delays.len() < n_rows * tmpl_len {
        return Err(Error::Failed(format!(
            "drift: delay matrix has {} entries, needs {}",
            delays.len(),
            n_rows * tmpl_len
        )));
    }
    let mut out = SdmlDriftResult::default();
    check_ok("drift", unsafe {
        sdml_drift(delays.as_ptr().add(step), n_rows, tmpl_len, &p.0, &mut out)
    })?;
    Ok(Drift {
        slope: out.slope,
        mk_p: out.mk_p,
        change_row: out.change_row,
        level_before: out.level_before,
        level_after: out.level_after,
        early_median: out.early_median,
        late_median: out.late_median,
        delta: out.delta,
        effect_mads: out.effect_mads,
        direction: out.direction,
        abrupt: out.abrupt != 0,
        sampled: out.sampled != 0,
    })
}

/// Reconciliation: how the slowed steps account for the sequence change.
pub struct Reconcile {
    pub on_chain: Vec<bool>,
    pub step_change: Vec<f64>,
    pub early_median: f64,
    pub late_median: f64,
    pub total_change: f64,
    pub explained: f64,
    pub other_chain_change: f64,
    pub median_gap: f64,
    pub remainder: f64,
}

/// Reconcile the sequence duration change against the step changes.
pub fn reconcile(table: &StepTable, tmpl_len: usize, slowed: &[bool]) -> Result<Reconcile, Error> {
    if slowed.len() != tmpl_len {
        return Err(Error::Failed(format!(
            "reconcile: {} slowed flags for {} steps",
            slowed.len(),
            tmpl_len
        )));
    }
    let flags: Vec<u8> = slowed.iter().map(|&b| u8::from(b)).collect();
    let mut on_chain = vec![0u8; tmpl_len];
    let mut step_change = vec![0f64; tmpl_len];
    let mut out = SdmlReconcileResult::default();
    let raw_steps: Vec<SdmlStep> = table
        .steps
        .iter()
        .map(|s| SdmlStep {
            driver: s.driver.map_or(-1, |d| d as i32),
            median_delay: s.median_delay,
            mad: s.mad,
            mad_used: s.mad_used,
            mad_diff: s.mad_diff,
        })
        .collect();
    check_ok("reconcile", unsafe {
        sdml_reconcile(
            table.delays.as_ptr(),
            table.durations.as_ptr(),
            table.n_rows,
            tmpl_len,
            raw_steps.as_ptr(),
            flags.as_ptr(),
            on_chain.as_mut_ptr(),
            step_change.as_mut_ptr(),
            &mut out,
        )
    })?;
    Ok(Reconcile {
        on_chain: on_chain.iter().map(|&v| v != 0).collect(),
        step_change,
        early_median: out.early_median,
        late_median: out.late_median,
        total_change: out.total_change,
        explained: out.explained,
        other_chain_change: out.other_chain_change,
        median_gap: out.median_gap,
        remainder: out.remainder,
    })
}

/// One unusually long step occurrence.
#[derive(Clone, Copy, Debug)]
pub struct LongOccurrence {
    pub row: usize,
    pub step: usize,
    pub delay: f64,
    pub limit: f64,
}

/// Long-step listing: counts per step and the worst occurrences.
pub struct LongSteps {
    pub total: usize,
    pub per_step: Vec<usize>,
    pub top: Vec<LongOccurrence>,
}

/// List steps whose delay exceeded median + late_mads * MAD, worst first.
pub fn long_steps(
    table: &StepTable,
    tmpl_len: usize,
    p: &Params,
    cap: usize,
) -> Result<LongSteps, Error> {
    let mut out = vec![SdmlLong::default(); cap];
    let mut per_step = vec![0usize; tmpl_len];
    let mut n_written = 0usize;
    let mut n_total = 0usize;
    let raw_steps: Vec<SdmlStep> = table
        .steps
        .iter()
        .map(|s| SdmlStep {
            driver: s.driver.map_or(-1, |d| d as i32),
            median_delay: s.median_delay,
            mad: s.mad,
            mad_used: s.mad_used,
            mad_diff: s.mad_diff,
        })
        .collect();
    check_ok("long_steps", unsafe {
        sdml_long_steps(
            table.delays.as_ptr(),
            table.n_rows,
            tmpl_len,
            raw_steps.as_ptr(),
            &p.0,
            out.as_mut_ptr(),
            cap,
            &mut n_written,
            &mut n_total,
            per_step.as_mut_ptr(),
        )
    })?;
    out.truncate(n_written);
    Ok(LongSteps {
        total: n_total,
        per_step,
        top: out
            .iter()
            .map(|o| LongOccurrence {
                row: o.row,
                step: o.step,
                delay: o.delay,
                limit: o.limit,
            })
            .collect(),
    })
}

/// One template step for [`Watcher::new`].
#[derive(Clone, Copy, Debug)]
pub struct StepSpec {
    pub transition: i32,
    pub driver: Option<usize>,
    pub delay: f64,
    pub tolerance: f64,
}

/// A watcher event.
#[derive(Clone, Copy, Debug)]
pub struct WatchEvent {
    pub kind: i32,
    pub measured: f64,
    pub typical: f64,
    pub limit: f64,
}

/// The C sequence watcher with a learned template, boxed so the steps pointer
/// the watcher holds stays valid for its whole life.
pub struct Watcher {
    // Owned so the pointer inside the watcher stays valid; never read directly.
    _steps: Box<[SdStep]>,
    raw: Box<SdWatcherRaw>,
}

impl Watcher {
    pub fn new(spec: &[StepSpec]) -> Result<Self, Error> {
        if spec.len() < 2 || spec.len() > SD_MAX_STEPS {
            return Err(Error::Failed(format!(
                "watcher: needs 2 to {SD_MAX_STEPS} steps, got {}",
                spec.len()
            )));
        }
        if spec[0].driver.is_some() {
            return Err(Error::Failed(
                "watcher: the first step must have no driver".to_string(),
            ));
        }
        for (i, s) in spec.iter().enumerate() {
            if let Some(d) = s.driver {
                if d >= i {
                    return Err(Error::Failed(format!(
                        "watcher: step {i} waits on step {d}, which is not earlier"
                    )));
                }
            }
            if !s.delay.is_finite()
                || !s.tolerance.is_finite()
                || s.delay < 0.0
                || s.tolerance < 0.0
            {
                return Err(Error::Failed(format!(
                    "watcher: step {i} has a bad delay or tolerance"
                )));
            }
        }
        let steps: Box<[SdStep]> = spec
            .iter()
            .map(|s| SdStep {
                transition: s.transition,
                driver: s.driver.map_or(-1, |d| d as i32),
                delay: s.delay,
                tolerance: s.tolerance,
            })
            .collect();
        let mut raw = Box::new(SdWatcherRaw {
            steps: std::ptr::null(),
            count: 0,
            in_cycle: 0,
            n_seen: 0,
            first_unseen: 0,
            stall_reported: 0,
            cycles_done: 0,
            dropped: 0,
            last_time: 0.0,
            last_step_time: 0.0,
            has_time: 0,
            seen: [0; SD_MAX_STEPS],
            time: [0.0; SD_MAX_STEPS],
        });
        let code = unsafe { sd_watcher_init(raw.as_mut(), steps.as_ptr(), spec.len() as i32) };
        if code != 0 {
            return Err(Error::Failed(format!(
                "watcher: the template was rejected (code {code})"
            )));
        }
        Ok(Self { _steps: steps, raw })
    }

    /// Feed one transition; returns the events it produced.
    pub fn feed(&mut self, transition: i32, t: f64) -> Result<Vec<WatchEvent>, Error> {
        let mut out = [SdEvent::default(); 32];
        let code =
            unsafe { sd_watcher_feed(self.raw.as_mut(), transition, t, out.as_mut_ptr(), 32) };
        if code < 0 {
            return Err(watcher_error("feed", code));
        }
        Ok(out[..code as usize].iter().map(to_event).collect())
    }

    /// Ask whether the cycle in progress is stalled at `now`.
    pub fn poll(&mut self, now: f64) -> Result<Option<WatchEvent>, Error> {
        let mut out = [SdEvent::default(); 1];
        let code = unsafe { sd_watcher_poll(self.raw.as_mut(), now, out.as_mut_ptr(), 1) };
        if code < 0 {
            return Err(watcher_error("poll", code));
        }
        Ok((code == 1).then(|| to_event(&out[0])))
    }
}

fn to_event(e: &SdEvent) -> WatchEvent {
    WatchEvent {
        kind: e.kind,
        measured: e.measured,
        typical: e.typical,
        limit: e.limit,
    }
}

fn watcher_error(func: &str, code: i32) -> Error {
    match code {
        -1 => Error::Failed(format!("watcher {func}: bad argument")),
        -2 => Error::Failed(format!(
            "watcher {func}: a timestamp went backwards or was not a number"
        )),
        other => Error::Failed(format!("watcher {func}: unexpected code {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structs_match_the_c_layout() {
        assert_eq!(std::mem::size_of::<SdmlParams>(), 48);
        assert_eq!(std::mem::size_of::<SdmlStep>(), 40);
        assert_eq!(std::mem::size_of::<SdStep>(), 24);
        assert_eq!(std::mem::size_of::<SdEvent>(), 40);
    }

    #[test]
    fn length_mismatch_is_an_error_not_ub() {
        let types = [0i32, 1, 0, 1];
        let times = [0f64, 1.0, 2.0]; // one short
        let p = Params::with(0.001, 30);
        let e = choose_anchor(&types, &times, 2, &p).unwrap_err();
        assert!(matches!(e, Error::Failed(_)));
    }

    #[test]
    fn out_of_range_type_is_an_error() {
        let types = [0i32, 7, 0];
        let times = [0f64, 1.0, 2.0];
        let p = Params::with(0.001, 30);
        assert!(matches!(
            choose_anchor(&types, &times, 2, &p),
            Err(Error::Failed(_))
        ));
        // And the C code agrees: a bad call returns a status, never crashes.
    }

    #[test]
    fn anchor_and_cycles_on_two_signals() {
        // Both signals once per cycle every 10 s. Equal counts keep both
        // candidates within the count tolerance (a 40/80 split does not:
        // sdml_choose_anchor drops anything outside +-20 % of the median).
        let mut types = Vec::new();
        let mut times = Vec::new();
        for k in 0..40 {
            types.extend_from_slice(&[0, 1]);
            times.extend_from_slice(&[(k as f64) * 10.0, k as f64 * 10.0 + 1.0]);
        }
        let p = Params::with(0.001, 30);
        let a = choose_anchor(&types, &times, 2, &p).unwrap();
        assert_eq!(a.chosen, 0);
        assert_eq!(a.stats.len(), 2);
        let c = cut_cycles(&types, a.chosen).unwrap();
        // One interval per anchor; cut_cycles closes the last at end of input.
        assert_eq!(c.n_cycles, 40);
        assert_eq!(c.bounds.len(), 41);
        assert_eq!(c.bounds[40], types.len());
    }

    #[test]
    fn nodata_maps_to_too_little_data() {
        // No transition occurs three times, so nothing can start a cycle.
        let types = [0i32, 1];
        let times = [0f64, 1.0];
        let p = Params::with(0.001, 30);
        let e = choose_anchor(&types, &times, 2, &p).unwrap_err();
        assert_eq!(e, Error::TooLittleData);
    }

    #[test]
    fn drift_on_too_few_rows_is_nodata() {
        let delays = [0f64, 1.0, 2.0, 3.0];
        let p = Params::with(0.001, 30);
        let e = drift_column(&delays, 2, 2, 1, &p).unwrap_err();
        assert_eq!(e, Error::TooLittleData);
    }

    #[test]
    fn watcher_flags_a_stall_on_poll() {
        let spec = vec![
            StepSpec {
                transition: 0,
                driver: None,
                delay: 0.0,
                tolerance: 1.0,
            },
            StepSpec {
                transition: 1,
                driver: Some(0),
                delay: 2.0,
                tolerance: 0.5,
            },
        ];
        let mut w = Watcher::new(&spec).unwrap();
        assert!(w.feed(0, 0.0).unwrap().is_empty());
        // Nothing waits past its limit at 1.0.
        assert!(w.poll(1.0).unwrap().is_none());
        // Step 1 is due at 2.0 with limit 2.5; at 3.0 the wait is over.
        let ev = w.poll(3.0).unwrap().expect("stalled");
        assert_eq!(ev.kind, EV_STALLED);
        // A timestamp earlier than the last one fed is refused.
        assert!(matches!(w.feed(1, -1.0), Err(Error::Failed(_))));
    }

    #[test]
    fn watcher_rejects_a_bad_template() {
        let spec = vec![StepSpec {
            transition: 0,
            driver: Some(0),
            delay: 1.0,
            tolerance: 0.0,
        }];
        assert!(Watcher::new(&spec).is_err()); // one step: needs two
    }
}
