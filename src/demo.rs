//! Deterministic demo CSV for StepDrift: one station cycle log with a slow
//! ramp (CylB_Extended reach time), a step jump (Vacuum_OK from cycle 400),
//! four cycles with missing edges, and a truncated final cycle.
//!
//! The generator mirrors `make_log` in `tests/kernel_test.cpp` (same
//! xorshift64* + Box-Muller rng, same per-step delays and draw order), with
//! the parameters in the constants below.

use std::path::PathBuf;

use plantbench::table::format_timestamp;

/// Seed of the xorshift64* generator.
pub const SEED: u64 = 20261202;
/// Number of station cycles in the log.
pub const CYCLES: usize = 600;
/// First cycle (0-based) where Vacuum_OK gets its +0.12 s jump.
pub const JUMP_CYCLE: usize = 400;
/// Cycles (0-based) where the Vacuum_OK edges are missing.
pub const MISSING_CYCLES: [usize; 4] = [57, 151, 233, 478];
/// Signals written, in output order.
pub const SIGNALS: [&str; 8] = [
    "Conveyor_Run",
    "PartPresent",
    "Clamp_Cmd",
    "Clamp_Closed",
    "CylB_Extend_Cmd",
    "CylB_Extended",
    "Vacuum_On",
    "Vacuum_OK",
];
/// Name of the file `write_demo` creates.
pub const FILE_NAME: &str = "stepdrift-demo.csv";

/// Absolute time of cycle 0: 2026-03-02 06:00:00 UTC.
const T0: f64 = 1772431200.0;
/// The first scheduled cycle start sits this far after T0.
const CYCLE_OFFSET: f64 = 10.0;
/// Initial-state rows are written this far after T0.
const INITIAL_OFFSET: f64 = 5.0;
/// The final snapshot is written this far after the last event.
const SNAPSHOT_GAP: f64 = 25.0;
/// Nominal cycle period; each cycle start jitters around it.
const PERIOD: f64 = 12.0;
/// Jitter (1 sigma) of the cycle start.
const CYCLE_START_SIGMA: f64 = 0.004;
/// The slow ramp: CylB_Extended+ delay grows from this over `CYCLES - 2` cycles...
const RAMP_FROM: f64 = 0.80;
/// ...to this.
const RAMP_TO: f64 = 1.15;

/// One template transition: `driver` is the template index it is measured
/// from (unused for index 0, the scheduled cycle start), then the mean and
/// 1 sigma delay. `signal` and `value` are the edge this transition writes.
struct Spec {
    driver: usize,
    mean: f64,
    sd: f64,
    signal: usize,
    value: i32,
}

/// Template position == transition id; the driver chain and base delays are
/// the kSpec table of the kernel test.
const SPEC: [Spec; 16] = [
    Spec {
        driver: 0,
        mean: 0.0,
        sd: 0.0,
        signal: 0,
        value: 1,
    }, // 0  Conveyor_Run+
    Spec {
        driver: 0,
        mean: 3.50,
        sd: 0.08,
        signal: 1,
        value: 1,
    }, // 1  PartPresent+
    Spec {
        driver: 1,
        mean: 0.15,
        sd: 0.01,
        signal: 0,
        value: 0,
    }, // 2  Conveyor_Run-
    Spec {
        driver: 1,
        mean: 0.30,
        sd: 0.02,
        signal: 2,
        value: 1,
    }, // 3  Clamp_Cmd+
    Spec {
        driver: 3,
        mean: 0.25,
        sd: 0.02,
        signal: 4,
        value: 1,
    }, // 4  CylB_Extend_Cmd+
    Spec {
        driver: 3,
        mean: 0.70,
        sd: 0.03,
        signal: 3,
        value: 1,
    }, // 5  Clamp_Closed+
    Spec {
        driver: 4,
        mean: 0.80,
        sd: 0.03,
        signal: 5,
        value: 1,
    }, // 6  CylB_Extended+ (ramp)
    Spec {
        driver: 6,
        mean: 0.30,
        sd: 0.02,
        signal: 6,
        value: 1,
    }, // 7  Vacuum_On+
    Spec {
        driver: 7,
        mean: 0.50,
        sd: 0.02,
        signal: 7,
        value: 1,
    }, // 8  Vacuum_OK+ (jump)
    Spec {
        driver: 8,
        mean: 0.25,
        sd: 0.02,
        signal: 4,
        value: 0,
    }, // 9  CylB_Extend_Cmd-
    Spec {
        driver: 9,
        mean: 0.70,
        sd: 0.03,
        signal: 5,
        value: 0,
    }, // 10 CylB_Extended-
    Spec {
        driver: 10,
        mean: 0.30,
        sd: 0.02,
        signal: 6,
        value: 0,
    }, // 11 Vacuum_On-
    Spec {
        driver: 11,
        mean: 0.20,
        sd: 0.02,
        signal: 2,
        value: 0,
    }, // 12 Clamp_Cmd-
    Spec {
        driver: 11,
        mean: 0.40,
        sd: 0.03,
        signal: 7,
        value: 0,
    }, // 13 Vacuum_OK-
    Spec {
        driver: 12,
        mean: 0.45,
        sd: 0.03,
        signal: 3,
        value: 0,
    }, // 14 Clamp_Closed-
    Spec {
        driver: 14,
        mean: 0.60,
        sd: 0.05,
        signal: 1,
        value: 0,
    }, // 15 PartPresent-
];

/// xorshift64* with the Box-Muller normal of the kernel test; identical to
/// `Rng` there, so the log is reproducible across platforms.
struct Rng {
    s: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self { s: seed }
    }
    fn uniform(&mut self) -> f64 {
        let mut s = self.s;
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        self.s = s;
        (s.wrapping_mul(2685821657736338717) >> 11) as f64 * (1.0 / 9007199254740992.0)
    }
    fn normal(&mut self) -> f64 {
        let mut u = self.uniform();
        if u < 1e-12 {
            u = 1e-12;
        }
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * self.uniform()).cos()
    }
}

/// The whole demo CSV text: header, initial-state rows, cycle events, final
/// snapshot. Same call, same bytes, every time.
pub fn demo_csv() -> String {
    let mut values = [0i32; 8];
    let mut rows: Vec<(f64, usize, i32)> = Vec::new();

    // Initial state: every signal still 0.
    let initial_t = T0 + INITIAL_OFFSET;
    for (index, value) in values.iter().enumerate() {
        rows.push((initial_t, index, *value));
    }

    let mut rng = Rng::new(SEED);
    let mut when = [0.0f64; 16];
    let mut last_event_t = initial_t;

    for cycle in 0..CYCLES {
        when[0] = T0 + CYCLE_OFFSET + (cycle as f64) * PERIOD + CYCLE_START_SIGMA * rng.normal();
        let ramp = RAMP_FROM + (RAMP_TO - RAMP_FROM) * (cycle as f64) / (CYCLES as f64 - 2.0);
        let jump = if cycle >= JUMP_CYCLE { 0.12 } else { 0.0 };
        for i in 1..16 {
            let spec = &SPEC[i];
            let mut mean = spec.mean;
            if i == 6 {
                mean = ramp;
            }
            if i == 8 {
                mean += jump;
            }
            when[i] = when[spec.driver] + mean + spec.sd * rng.normal();
        }

        let truncated = cycle == CYCLES - 1;
        let missing = MISSING_CYCLES.contains(&cycle);
        for i in 0..16 {
            if truncated && i > 5 {
                continue;
            }
            if missing && (i == 8 || i == 13) {
                continue;
            }
            let spec = &SPEC[i];
            values[spec.signal] = spec.value;
            rows.push((when[i], spec.signal, spec.value));
            if when[i] > last_event_t {
                last_event_t = when[i];
            }
        }
    }

    // Final snapshot: current value of every signal, one gap after the last edge.
    let snapshot_t = last_event_t + SNAPSHOT_GAP;
    for (index, value) in values.iter().enumerate() {
        rows.push((snapshot_t, index, *value));
    }

    // Stable sort on raw time: equal times keep insertion order, which within
    // a cycle is the template index order the kernel test sorts by.
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut out = String::from("timestamp,signal,value\n");
    for (t, signal, value) in &rows {
        // Round to milliseconds before formatting; a whole second prints
        // without a fraction, per format_timestamp.
        let t_ms = (t * 1000.0).round() / 1000.0;
        out.push_str(&format_timestamp(t_ms));
        out.push(',');
        out.push_str(SIGNALS[*signal]);
        out.push(',');
        out.push_str(if *value == 0 { "0" } else { "1" });
        out.push('\n');
    }
    out
}

/// Writes the demo CSV into `dir`, returns the file path.
pub fn write_demo(dir: &std::path::Path) -> Result<PathBuf, String> {
    let path = dir.join(FILE_NAME);
    plantbench::output::write_sample(&path, demo_csv())
        .map_err(|e| format!("{}: {}", path.display(), e))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Events written: every cycle has all 16 transitions except the four
    /// missing-edge cycles (2 fewer each) and the truncated last cycle
    /// (6 instead of 16).
    fn event_count() -> usize {
        CYCLES * 16 - 2 * MISSING_CYCLES.len() - (16 - 6)
    }

    fn rows() -> Vec<String> {
        demo_csv().lines().map(str::to_string).collect()
    }

    #[test]
    fn deterministic() {
        assert_eq!(demo_csv(), demo_csv());
    }

    #[test]
    fn row_count() {
        let lines = rows();
        assert_eq!(
            lines.len(),
            1 + SIGNALS.len() + event_count() + SIGNALS.len()
        );
    }

    #[test]
    fn header() {
        assert_eq!(rows()[0], "timestamp,signal,value");
    }

    #[test]
    fn initial_state_rows_first() {
        let lines = rows();
        let expected = format_timestamp(T0 + INITIAL_OFFSET);
        for i in 0..SIGNALS.len() {
            let fields: Vec<&str> = lines[1 + i].split(',').collect();
            assert_eq!(fields[0], expected);
            assert_eq!(fields[1], SIGNALS[i]);
            assert_eq!(fields[2], "0");
        }
    }
}
