//! The HTML report, built entirely with `plantbench::report`.
//!
//! Findings first (stall, then slowed steps, then the sequence, then
//! irregular cycles, then the normal timing diagram), then the full tables,
//! the method, what could not be judged, and the glossary.

use std::path::Path;

use plantbench::report::{
    Bar, BarChart, Block, Cell, Chart, Finding, LineChart, LineSeries, Marker, Report, Section,
    Severity, StateSpan, StateTimeline, Table, TimelineRow, XAxis,
};
use plantbench::table::format_timestamp;

use crate::analyze::{fmt_s, Analysis, SlowedStep};

/// What the report needs to know about the input file.
pub struct InputInfo {
    pub file_name: String,
    pub sha256_12: String,
}

/// Findings shown at most; the report API keeps caller order within a severity.
const MAX_FINDINGS: usize = 8;
const MAX_SLOWED: usize = 4;

fn severity_of(a: &Analysis) -> Severity {
    match a.severity.as_str() {
        "critical" => Severity::Critical,
        "warning" => Severity::Warning,
        _ => Severity::Normal,
    }
}

/// Local time of the run, formatted by the kit's timestamp writer. This is the
/// only value allowed to differ between two runs.
fn generated_stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(f64::NAN, |d| d.as_secs_f64());
    format_timestamp(now)
}

/// "Signal" and true for "Signal+" out of a transition name.
fn signal_of(name: &str) -> (&str, bool) {
    match name.strip_suffix('+') {
        Some(s) => (s, true),
        None => (name.strip_suffix('-').unwrap_or(name), false),
    }
}

fn p_text(p: f64) -> String {
    if p < 0.001 {
        "< 0.001".to_string()
    } else {
        format!("{p:.3}")
    }
}

/// The change point shape, one phrase: abrupt at a cycle, or gradual.
fn shape_text(s: &SlowedStep) -> String {
    if s.abrupt {
        format!("abrupt, at cycle {}", s.change_cycle)
    } else {
        format!(
            "gradual, about {:+.0} ms per 100 cycles",
            s.slope_per_cycle * 100_000.0
        )
    }
}

/// One waiting interval on the signal row of a timing diagram.
fn wait_span(x0: f64, x1: f64, state: &str, emphasis: Severity) -> StateSpan {
    StateSpan {
        x0,
        x1,
        state: state.to_string(),
        emphasis,
    }
}

/// The finding for a stall: what the machine is waiting for, drawn against
/// the unfinished cycle.
fn stall_finding(a: &Analysis) -> Option<Finding> {
    let st = a.stall.as_ref().filter(|s| s.stalled)?;
    let wait_from = st
        .last_cycle
        .iter()
        .find(|(name, _)| *name == st.driver)
        .map_or_else(
            || st.last_cycle.last().map_or(0.0, |(_, t)| *t),
            |(_, t)| *t,
        );
    let last_t = st.last_cycle.last().map_or(0.0, |(_, t)| *t);
    // Draw the wait for as long as the limit allows plus half again; a longer
    // wait is said in the marker, not drawn to scale.
    let end = (wait_from + st.limit * 1.5)
        .max(last_t + 0.5)
        .min(wait_from + st.waited);
    let capped = wait_from + st.waited > end + 1e-9;
    // One row per signal seen in the unfinished cycle, plus the awaited one.
    let mut rows: Vec<TimelineRow> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (name, _) in &st.last_cycle {
        let (sig, _) = signal_of(name);
        if !seen.contains(&sig) {
            seen.push(sig);
        }
    }
    let awaited_sig = signal_of(&st.waiting_for).0;
    if !seen.contains(&awaited_sig) {
        seen.push(awaited_sig);
    }
    let markers = vec![
        Marker {
            x: end,
            label: if capped {
                "still waiting".to_string()
            } else {
                "the log ends here".to_string()
            },
            severity: Severity::Critical,
        },
        Marker {
            x: wait_from + st.limit,
            label: format!("limit {}", fmt_s(st.limit)),
            severity: Severity::Note,
        },
    ];
    for sig in seen {
        let mut spans = Vec::new();
        let events: Vec<(f64, bool)> = st
            .last_cycle
            .iter()
            .filter(|(n, _)| signal_of(n).0 == sig)
            .map(|(n, t)| (*t, signal_of(n).1))
            .collect();
        let mut cur = events.first().is_some_and(|e| !e.1);
        let mut cursor = 0.0;
        for &(t, up) in &events {
            spans.push(wait_span(cursor, t, state_word(cur), Severity::Normal));
            cursor = t;
            cur = up;
        }
        if sig == awaited_sig {
            let from = wait_from.max(cursor);
            if from > cursor {
                spans.push(wait_span(cursor, from, state_word(cur), Severity::Normal));
            }
            spans.push(wait_span(from, end, "waiting", Severity::Critical));
        } else {
            spans.push(wait_span(cursor, end, state_word(cur), Severity::Normal));
        }
        rows.push(TimelineRow {
            label: sig.to_string(),
            spans,
        });
    }
    let title = format!("The machine is waiting for {}", st.waiting_for);
    let meaning = format!(
        "The log ends with cycle {} unfinished. {} happened {} before the end of the log, and \
         {}, which normally follows it by about {} (limit {}), has not come. The last transition \
         seen is {}. Start with the signals {} and {}: the first started this step and the \
         second should have answered. The log alone cannot tell whether the cause is the \
         sensor, the actuator or the air or hydraulic supply.",
        st.cycle,
        st.driver,
        fmt_s(st.waited),
        st.waiting_for,
        fmt_s(st.typical_delay),
        fmt_s(st.limit),
        st.last_step,
        signal_of(&st.driver).0,
        signal_of(&st.waiting_for).0,
    );
    Some(Finding {
        severity: Severity::Critical,
        title,
        facts: vec![
            ("Normally".to_string(), fmt_s(st.typical_delay)),
            ("Limit".to_string(), fmt_s(st.limit)),
            ("Waiting so far".to_string(), fmt_s(st.waited)),
        ],
        meaning,
        charts: vec![Chart::Timeline(StateTimeline {
            title: format!("The unfinished cycle {}", st.cycle),
            x_axis: XAxis::Number("seconds since cycle start".to_string()),
            rows,
            markers,
        })],
    })
}

/// Milliseconds, whole numbers: the parts of the sequence change add up in this unit.
fn fmt_ms(seconds: f64) -> String {
    format!("{:.0} ms", seconds * 1000.0)
}

fn state_word(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

/// One finding per slowed step, most seconds added first, at most four.
fn slowed_finding(s: &SlowedStep) -> Finding {
    let mut facts = vec![
        ("Typical, first third".to_string(), fmt_s(s.early_median)),
        ("Typical, last third".to_string(), fmt_s(s.late_median)),
        (
            "Change".to_string(),
            format!("{} slower, {:.1} MAD", fmt_s(s.delta), s.effect_mads),
        ),
        ("Shape".to_string(), shape_text(s)),
    ];
    facts.truncate(4);
    let n = s.series.len();
    let mut charts = Vec::new();
    if n >= 2 {
        let first = s.series[0].0 as f64;
        let last = s.series[n - 1].0 as f64;
        let xs: Vec<f64> = s.series.iter().map(|(c, _)| *c as f64).collect();
        let ys: Vec<f64> = s.series.iter().map(|(_, d)| *d).collect();
        let (lx, ly): (Vec<f64>, Vec<f64>) = if s.abrupt {
            let c = s.change_cycle as f64;
            (
                vec![first, c, c, last],
                vec![s.level_before, s.level_before, s.level_after, s.level_after],
            )
        } else {
            let mid = (first + last) / 2.0;
            let at =
                |x: f64| (s.level_before + s.level_after) / 2.0 + s.slope_per_cycle * (x - mid);
            (vec![first, last], vec![at(first), at(last)])
        };
        let level_name = if s.abrupt {
            format!("level before and after cycle {}", s.change_cycle)
        } else {
            "trend line (Theil-Sen)".to_string()
        };
        let mut markers = Vec::new();
        if s.abrupt {
            markers.push(Marker {
                x: s.change_cycle as f64,
                label: format!("change at cycle {}", s.change_cycle),
                severity: Severity::Warning,
            });
        }
        if s.explained_seconds <= 0.0 {
            markers.push(Marker {
                x: last,
                label: "not on the cycle chain".to_string(),
                severity: Severity::Note,
            });
        }
        charts.push(Chart::Line(LineChart {
            title: format!("Delay from {} to {}, per cycle", s.from, s.to),
            y_label: "delay (s)".to_string(),
            x_axis: XAxis::Number("cycle".to_string()),
            series: vec![
                LineSeries {
                    name: "every cycle".to_string(),
                    x: xs,
                    y: ys,
                    ..Default::default()
                },
                LineSeries {
                    name: level_name,
                    x: lx,
                    y: ly,
                    step: s.abrupt,
                    ..Default::default()
                },
            ],
            markers,
            ..Default::default()
        }));
    }
    let cause_word = if s.abrupt {
        format!(
            "The change is abrupt at cycle {}, which fits an event rather than wear: a part \
             replaced, a setting changed, or something removed on that day. The cycle number \
             lets you look the event up.",
            s.change_cycle
        )
    } else {
        "The change is gradual, which fits wear: a seal, a filter, a sticky valve or a load \
         that crept up."
            .to_string()
    };
    let chain_word = if s.on_chain {
        format!(
            "It sits on the chain that sets the cycle time and explains {} of the growth.",
            fmt_s(s.explained_seconds)
        )
    } else {
        "It is not on the chain that sets the cycle time, so it is not lengthening the cycle \
         yet."
            .to_string()
    };
    let meaning = format!(
        "A step is one movement: {} should bring {} within about {}. Every cycle is measured. \
         {chain_word} {cause_word} The log does not show the cause. Check the sensor \
         mounting and the supply pressure for {} first; they are the fastest to rule out.",
        s.from,
        s.to,
        fmt_s(s.early_median),
        signal_of(&s.to).0
    );
    Finding {
        severity: Severity::Warning,
        title: format!("From {} to {} is {} slower", s.from, s.to, fmt_s(s.delta)),
        facts,
        meaning,
        charts,
    }
}

/// The sequence finding: the total growth, with bars that add up to it.
fn sequence_finding(a: &Analysis) -> Option<Finding> {
    if !a.slowed.iter().any(|s| s.on_chain) {
        return None;
    }
    let r = a.reconcile.as_ref().filter(|r| r.total_change > 0.0)?;
    let mut bars: Vec<Bar> = a
        .slowed
        .iter()
        .filter(|s| s.on_chain)
        .take(MAX_SLOWED)
        .map(|s| Bar {
            label: s.to.clone(),
            value: s.explained_seconds * 1000.0,
            emphasis: Severity::Warning,
        })
        .collect();
    let gap = r.median_gap;
    if r.other_chain_change.abs() > 1e-9 {
        bars.push(Bar {
            label: "other steps".to_string(),
            value: r.other_chain_change * 1000.0,
            ..Default::default()
        });
    }
    if gap.abs() > 1e-9 || bars.is_empty() {
        bars.push(Bar {
            label: "median gap".to_string(),
            value: gap * 1000.0,
            ..Default::default()
        });
    }
    let period = a
        .cycles
        .as_ref()
        .and_then(|c| c.anchor_period)
        .filter(|p| *p > 0.0);
    let slack = period
        .filter(|p| *p > r.sequence_time_late)
        .map_or_else(String::new, |p| {
            format!(
                " One cycle from anchor to anchor takes about {} and the sequence uses {} of it, \
                 so {} remain before the sequence would stop fitting.",
                fmt_s(p),
                fmt_s(r.sequence_time_late),
                fmt_s(p - r.sequence_time_late)
            )
        });
    let leftover = if r.remainder < 0.0 {
        " The leftover is negative: the steps that were not flagged got a little faster."
    } else {
        ""
    };
    let meaning = format!(
        "The sequence time is measured from the anchor {} to the last transition of the cycle. \
         It grew from {} to {}. The bars add these parts up to that total; a median gap is \
         listed because medians of the parts do not add exactly to the median of the whole.{leftover}{slack}",
        a.anchor.as_ref().map_or_else(|| "of the cycle".to_string(), |x| x.name.clone()),
        fmt_s(r.sequence_time_early),
        fmt_s(r.sequence_time_late),
    );
    Some(Finding {
        severity: Severity::Warning,
        title: format!("The sequence got {} longer", fmt_s(r.total_change)),
        facts: vec![
            (
                "Sequence, first third".to_string(),
                fmt_s(r.sequence_time_early),
            ),
            (
                "Sequence, last third".to_string(),
                fmt_s(r.sequence_time_late),
            ),
            ("Explained by slowed steps".to_string(), fmt_ms(r.explained)),
            ("Left over".to_string(), fmt_ms(r.remainder)),
        ],
        meaning,
        charts: vec![Chart::Bars(BarChart {
            title: "Milliseconds added per slowed step, then the leftover parts".to_string(),
            value_label: "milliseconds".to_string(),
            bars,
        })],
    })
}

/// The irregular cycles finding: bars of which transition went missing.
fn irregular_finding(a: &Analysis) -> Option<Finding> {
    if a.irregular.is_empty() {
        return None;
    }
    let mut counts: Vec<(&str, usize, &str)> = Vec::new();
    for c in &a.irregular {
        for m in c.missing.iter().chain(c.extra.iter()) {
            if let Some(e) = counts.iter_mut().find(|(n, _, _)| *n == m.as_str()) {
                e.1 += 1;
            } else {
                counts.push((m, 1, "gone from the cycle"));
            }
        }
    }
    for c in &a.irregular {
        if c.order_changed {
            counts.push(("(order changed)", 1, ""));
        }
    }
    counts.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(y.0)));
    let total = a.cycles.as_ref().map_or(0, |c| c.total);
    let missing_n = a.irregular.iter().filter(|c| !c.missing.is_empty()).count();
    let extra_n = a.irregular.iter().filter(|c| !c.extra.is_empty()).count();
    let order_n = a.irregular.iter().filter(|c| c.order_changed).count();
    Some(Finding {
        severity: Severity::Warning,
        title: format!(
            "{} {} did not follow the normal sequence",
            a.irregular.len(),
            if a.irregular.len() == 1 {
                "cycle"
            } else {
                "cycles"
            }
        ),
        facts: vec![
            (
                "Out of {total} cycles"
                    .to_string()
                    .replace("{total}", &total.to_string()),
                a.irregular.len().to_string(),
            ),
            (
                "With a missing transition".to_string(),
                missing_n.to_string(),
            ),
            ("With an extra transition".to_string(), extra_n.to_string()),
            ("Order changed only".to_string(), order_n.to_string()),
        ],
        meaning: "A cycle that does not follow the normal sequence is listed instead of \
             measured, so one skipped transition cannot corrupt the timing of the whole file. \
             A transition that never happened can mean the sensor never switched, a wiring \
             fault, or the machine genuinely skipping that step. The per-cycle list is under \
             \"Irregular cycles\" below; if these cluster on one shift or person, that is the \
             first thing to check."
            .to_string(),
        charts: vec![Chart::Bars(BarChart {
            title: "Transitions missing or extra, per name".to_string(),
            value_label: "cycles".to_string(),
            bars: counts
                .iter()
                .take(8)
                .map(|(name, n, _)| Bar {
                    label: (*name).to_string(),
                    value: *n as f64,
                    emphasis: Severity::Warning,
                })
                .collect(),
        })],
    })
}

/// Median transition times within one typical cycle, from the learned drivers.
/// Returns (transition name, seconds from anchor, slowed?).
fn cycle_times(a: &Analysis) -> Vec<(String, f64, bool)> {
    let mut times: Vec<f64> = Vec::with_capacity(a.steps.len());
    let mut out: Vec<(String, f64, bool)> = Vec::with_capacity(a.steps.len());
    for st in &a.steps {
        let t = if st.index == 0 {
            0.0
        } else {
            match st.driver.as_deref().and_then(|d| {
                a.steps
                    .iter()
                    .position(|s| s.name == d)
                    .and_then(|p| times.get(p).copied())
            }) {
                Some(dt) => dt + st.typical_delay,
                None => times.last().copied().unwrap_or(0.0) + st.typical_delay,
            }
        };
        let slowed = a.slowed.iter().any(|s| s.step_index == st.index);
        times.push(t);
        out.push((st.name.clone(), t, slowed));
    }
    out
}

/// The learned timing diagram of one typical cycle.
fn timing_finding(a: &Analysis, severity: Severity, title: &str) -> Option<Finding> {
    let pts = cycle_times(a);
    if pts.len() < 2 {
        return None;
    }
    let end = pts.last().map_or(0.0, |(_, t, _)| *t);
    let mut rows: Vec<TimelineRow> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (name, _, _) in &pts {
        let (sig, _) = signal_of(name);
        if !seen.contains(&sig) {
            seen.push(sig);
        }
    }
    for sig in &seen {
        let events: Vec<(f64, bool, bool)> = pts
            .iter()
            .filter(|(n, _, _)| signal_of(n).0 == *sig)
            .map(|(n, t, slowed)| (*t, signal_of(n).1, *slowed))
            .collect();
        let Some(&(first_t, first_up, _)) = events.first() else {
            continue;
        };
        let mut spans = Vec::new();
        spans.push(wait_span(
            0.0,
            first_t,
            state_word(!first_up),
            Severity::Normal,
        ));
        let mut cursor = first_t;
        let mut cur = first_up;
        for &(t, up, slowed) in events.iter().skip(1) {
            if slowed {
                spans.push(wait_span(cursor, t, state_word(cur), Severity::Normal));
                spans.push(wait_span(cursor, t, "waiting", Severity::Warning));
            } else {
                spans.push(wait_span(cursor, t, state_word(cur), Severity::Normal));
            }
            cursor = t;
            cur = up;
        }
        spans.push(wait_span(cursor, end, state_word(cur), Severity::Normal));
        rows.push(TimelineRow {
            label: sig.to_string(),
            spans,
        });
    }
    let markers: Vec<Marker> = a
        .slowed
        .iter()
        .filter_map(|s| {
            pts.iter()
                .find(|(n, _, _)| n == &s.to)
                .map(|(_, t, _)| Marker {
                    x: *t,
                    label: format!("{} {} slower", s.to, fmt_s(s.delta)),
                    severity: Severity::Warning,
                })
        })
        .collect();
    let meaning = format!(
        "Each row is one signal across a typical cycle: a block says the signal is on, a gap \
         says it is off, and the times between edges are the median delays the machine learned \
         from its own log. The whole cycle here runs about {}. The amber lines mark \
         the steps found to have slowed: that movement now takes longer than the block shows. \
         Compare against the trend charts above to see how much and since when.",
        fmt_s(end)
    );
    Some(Finding {
        severity,
        title: title.to_string(),
        facts: vec![
            ("Transitions per cycle".to_string(), pts.len().to_string()),
            ("Anchor to last transition".to_string(), fmt_s(end)),
            (
                "Slowed steps drawn in colour".to_string(),
                a.slowed.len().to_string(),
            ),
        ],
        meaning,
        charts: vec![Chart::Timeline(StateTimeline {
            title: "One typical cycle, learned from the median delays".to_string(),
            x_axis: XAxis::Number("seconds from cycle start".to_string()),
            rows,
            markers,
        })],
    })
}

/// A plain text block, escaping handled by the report kit.
fn text(t: String) -> Block {
    Block::Text(t)
}

fn steps_section(a: &Analysis) -> Section {
    let mut table = Table {
        headers: vec![
            "Step (transition)".to_string(),
            "Driver".to_string(),
            "Typical delay (s)".to_string(),
            "Spread MAD (s)".to_string(),
            "Verdict".to_string(),
            "p-value".to_string(),
        ],
        rows: Vec::new(),
    };
    for st in &a.steps {
        let mark = match st.change.as_str() {
            "slower" => Cell::Mark(Severity::Warning, "slower".to_string()),
            "faster" => Cell::Mark(Severity::Note, "faster".to_string()),
            "no change" => Cell::Text("no change".to_string()),
            _ => Cell::Text("not tested".to_string()),
        };
        table.rows.push(vec![
            Cell::Text(st.name.clone()),
            Cell::Text(st.driver.clone().unwrap_or_else(|| "(anchor)".to_string())),
            Cell::Num(st.typical_delay, 3),
            Cell::Num(st.mad_used, 3),
            mark,
            Cell::Text(st.p_value.map_or_else(|| "n/a".to_string(), p_text)),
        ]);
    }
    Section {
        title: "Every step of the cycle".to_string(),
        blocks: vec![
            text(
                "The delay of each transition is measured from its driver: the earlier \
                 transition it most steadily waits on. Typical delay and spread are medians \
                 over the regular cycles only."
                    .to_string(),
            ),
            Block::Table(table),
        ],
    }
}

fn irregular_section(a: &Analysis) -> Option<Section> {
    if a.irregular.is_empty() {
        return None;
    }
    let table = Table {
        headers: vec![
            "Cycle".to_string(),
            "Start".to_string(),
            "What is different".to_string(),
        ],
        rows: a
            .irregular
            .iter()
            .map(|c| {
                vec![
                    Cell::Text(c.cycle.to_string()),
                    Cell::Text(format_timestamp(c.start_time)),
                    Cell::Text(c.text.clone()),
                ]
            })
            .collect(),
    };
    Some(Section {
        title: "Irregular cycles".to_string(),
        blocks: vec![Block::Table(table)],
    })
}

fn long_section(a: &Analysis) -> Option<Section> {
    let l = a.long_steps.as_ref()?;
    let mut blocks = vec![text(format!(
        "A long cycle is one completed cycle in which a single step took more than its limit \
         (the median delay plus 6 MADs). These are one-cycle events, not a trend: {} of them \
         over the log.",
        l.total
    ))];
    let table = Table {
        headers: vec![
            "Cycle".to_string(),
            "Step".to_string(),
            "Delay (s)".to_string(),
            "Limit (s)".to_string(),
        ],
        rows: l
            .top
            .iter()
            .map(|t| {
                vec![
                    Cell::Text(t.cycle.to_string()),
                    Cell::Text(format!("{} to {}", t.from, t.to)),
                    Cell::Num(t.delay, 3),
                    Cell::Num(t.limit, 3),
                ]
            })
            .collect(),
    };
    blocks.push(Block::Table(table));
    Some(Section {
        title: "Rarely long single cycles".to_string(),
        blocks,
    })
}

fn method_section(a: &Analysis) -> Section {
    let anchor = a.anchor.as_ref();
    let anchor_text = anchor.map_or_else(
        || "No anchor could be chosen, so no cycle was cut.".to_string(),
        |x| {
            format!(
                "The anchor {} was chosen automatically as the transition that repeats once \
                 per cycle with the steadiest timing.",
                x.name
            )
        },
    );
    let p = &a.parameters;
    Section {
        title: "How this was worked out".to_string(),
        blocks: vec![
            text(format!(
                "The log was cut into cycles at the anchor, and the order most cycles share \
                 became the normal sequence. Each transition was measured against every \
                 earlier one; the pairing whose delay stays steadiest from one cycle to the next (smallest MAD of the cycle-to-cycle differences) is its driver. Every step \
                 then gets one delay per regular cycle, and that series is tested for a \
                 trend with Mann-Kendall and for a level jump with CUSUM, on medians so a \
                 few freak cycles cannot move the verdict. {anchor_text} The parts of any \
                 cycle growth are added back up so they reconcile to the total.")),
            text(
                "Nothing here is a cause: the log shows which movement to look at first.".to_string(),
            ),
            Block::Facts(vec![
                (
                    "Anchor".to_string(),
                    anchor.map_or_else(|| "none".to_string(), |x| x.name.clone()),
                ),
                ("Minimum regular cycles".to_string(), p.min_cycles.to_string()),
                ("Significance level".to_string(), format!("{}", p.alpha)),
                ("Effect size".to_string(), format!("{} MAD", p.min_effect_mads)),
                (
                    "Long step limit".to_string(),
                    format!("median + {} MAD", p.late_mads),
                ),
                (
                    "MAD floor".to_string(),
                    format!("{:.4} s", p.mad_floor),
                ),
            ]),
        ],
    }
}

fn caveats_section(a: &Analysis) -> Section {
    let mut blocks = Vec::new();
    if a.notes.is_empty() {
        blocks.push(text(
            "Nothing was skipped in this run. The tool still cannot see the machine itself: \
             a slower step names where to look, not why it is slow."
                .to_string(),
        ));
    } else {
        for n in &a.notes {
            blocks.push(text(n.clone()));
        }
    }
    blocks.push(text(
        "One clock only: signals timestamped by different clocks that disagree by seconds \
         would give nonsense delays. Parallel branches that wait for two movements at once \
         can be attributed to either driver."
            .to_string(),
    ));
    Section {
        title: "What this report could not judge".to_string(),
        blocks,
    }
}

fn add_glossary(r: Report) -> Report {
    r.glossary("signal", "One on/off wire or tag in the log, such as Vacuum_On.")
        .glossary("transition", "A signal changing state: Vacuum_On+ goes off to on, Vacuum_On- on to off.")
        .glossary("cycle", "One run of the machine routine, from one anchor transition to the next.")
        .glossary("anchor", "The transition stepdrift uses as the start of every cycle; the steadiest one-per-cycle signal.")
        .glossary("template", "The normal order of transitions inside a cycle, learned as the order most cycles share.")
        .glossary("driver", "The earlier transition a step waits on: the command, or the sensor before it.")
        .glossary("step", "One movement: a driver, the transition that confirms it, and the typical delay between them.")
        .glossary("median", "The middle of the sorted values; one freak reading cannot move it.")
        .glossary("MAD", "Median absolute deviation: the typical size of the gaps from the median, a spread measure that ignores freak values.")
        .glossary("Theil-Sen slope", "The trend size: the median of the slopes between every pair of points, so wild cycles cannot tilt it.")
        .glossary("Mann-Kendall test", "A check for a trend using only the order of values; its p-value says how unlikely the run of increases is by chance.")
        .glossary("CUSUM", "A running total of the departures from the mean; where it strays farthest is where the level changed.")
        .glossary("sequence time", "From the anchor of a cycle to its last transition; the part of the cycle the steps build.")
        .glossary("stall", "The log ends inside a cycle whose next transition has not arrived within its limit.")
}

/// Build the report structure from an analysis. Public for tests.
pub fn build(a: &Analysis, input: &InputInfo) -> Report {
    let period = format!(
        "{} to {}",
        format_timestamp(a.input.first_time),
        format_timestamp(a.input.last_time)
    );
    let mut r = Report::new("stepdrift", env!("CARGO_PKG_VERSION"))
        .title(&format!("Cycle timing analysis of {}", input.file_name))
        .meta("Input", &input.file_name)
        .meta("Period", &period)
        .meta("Rows", &a.input.rows.to_string())
        .meta("Generated", &generated_stamp())
        .meta(
            "SHA-256",
            if input.sha256_12.is_empty() {
                "not available"
            } else {
                &input.sha256_12
            },
        )
        .verdict(severity_of(a), &a.verdict);

    r = r.check("Confirm the cycle boundary and compare runs of the same product and recipe.");
    if let Some(stall) = a.stall.as_ref().filter(|s| s.stalled) {
        r = r.check(&format!(
            "Check whether {} arrived after the recording ended, following {}.",
            stall.waiting_for, stall.driver
        ));
    }
    if let Some(step) = a.slowed.iter().max_by(|x, y| x.delta.total_cmp(&y.delta)) {
        r = r.check(&format!("Compare early and late cycles for the largest delay increase, from {} to {} ({:+.3} s).", step.from, step.to, step.delta));
    }
    let has_data = a.reconcile.is_some() && !a.template.is_empty();
    let mut findings: Vec<Finding> = Vec::new();
    if has_data {
        let others = usize::from(a.stall.as_ref().is_some_and(|s| s.stalled))
            + usize::from(
                a.slowed.iter().any(|s| s.on_chain)
                    && a.reconcile.as_ref().is_some_and(|x| x.total_change > 0.0),
            )
            + usize::from(!a.irregular.is_empty())
            + 1;
        let budget = MAX_FINDINGS.saturating_sub(others).min(MAX_SLOWED);
        if let Some(f) = stall_finding(a) {
            findings.push(f);
        }
        for s in a.slowed.iter().take(budget) {
            findings.push(slowed_finding(s));
        }
        if let Some(f) = sequence_finding(a) {
            findings.push(f);
        }
        if let Some(f) = irregular_finding(a) {
            findings.push(f);
        }
        let quiet = a.slowed.is_empty()
            && a.irregular.is_empty()
            && !a.stall.as_ref().is_some_and(|s| s.stalled);
        if quiet {
            let mut f =
                timing_finding(a, Severity::Normal, "No step has slowed").unwrap_or_else(|| {
                    Finding {
                        severity: Severity::Normal,
                        title: "No step has slowed".to_string(),
                        facts: Vec::new(),
                        meaning: "Every step kept its normal timing over the regular cycles."
                            .to_string(),
                        charts: Vec::new(),
                    }
                });
            if f.charts.is_empty() {
                if let Some(t) =
                    timing_finding(a, Severity::Normal, "The normal timing of one cycle")
                {
                    f.charts = t.charts;
                    f.title = "No step has slowed".to_string();
                }
            }
            findings.push(f);
        } else if let Some(f) =
            timing_finding(a, Severity::Normal, "The normal timing of one cycle")
        {
            findings.push(f);
        }
    }

    let mut sections = Vec::new();
    if !a.steps.is_empty() {
        sections.push(steps_section(a));
    }
    if let Some(s) = irregular_section(a) {
        sections.push(s);
    }
    if let Some(s) = long_section(a) {
        sections.push(s);
    }
    sections.push(method_section(a));
    sections.push(caveats_section(a));

    for f in findings {
        r = r.finding(f);
    }
    for s in sections {
        r = r.section(s);
    }
    add_glossary(r)
}

pub fn write_report(a: &Analysis, input: &InputInfo, out: &Path) -> Result<(), String> {
    let report = build(a, input);
    report
        .write(out)
        .map_err(|e| format!("could not write {}: {e}", out.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::{
        AnchorInfo, Candidate, CycleSummary, InputSummary, IrregularCycle, LongCount, LongInfo,
        LongTop, Parameters, ReconcileInfo, Stall, StepInfo,
    };

    fn series(n: usize, f: impl Fn(usize) -> f64) -> Vec<(usize, f64)> {
        (1..=n).map(|i| (i, f(i))).collect()
    }

    fn sample() -> Analysis {
        let template = vec![
            "Conveyor_Run+".to_string(),
            "CylB_Extend_Cmd+".to_string(),
            "CylB_Extended+".to_string(),
            "Vacuum_OK+".to_string(),
        ];
        let steps = vec![
            StepInfo {
                index: 0,
                name: template[0].clone(),
                driver: None,
                typical_delay: 0.0,
                mad: 0.0,
                mad_used: 0.001,
                change: "no change".into(),
                p_value: Some(0.9),
                early_median: None,
                late_median: None,
            },
            StepInfo {
                index: 1,
                name: template[1].clone(),
                driver: Some(template[0].clone()),
                typical_delay: 0.15,
                mad: 0.01,
                mad_used: 0.01,
                change: "no change".into(),
                p_value: Some(0.4),
                early_median: Some(0.15),
                late_median: Some(0.15),
            },
            StepInfo {
                index: 2,
                name: template[2].clone(),
                driver: Some(template[1].clone()),
                typical_delay: 0.8,
                mad: 0.03,
                mad_used: 0.03,
                change: "slower".into(),
                p_value: Some(1e-40),
                early_median: Some(0.8),
                late_median: Some(1.03),
            },
            StepInfo {
                index: 3,
                name: template[3].clone(),
                driver: Some(template[2].clone()),
                typical_delay: 0.5,
                mad: 0.02,
                mad_used: 0.02,
                change: "slower".into(),
                p_value: Some(1e-12),
                early_median: Some(0.5),
                late_median: Some(0.6),
            },
        ];
        let slowed = vec![
            SlowedStep {
                step_index: 2,
                from: template[1].clone(),
                to: template[2].clone(),
                early_median: 0.8,
                late_median: 1.03,
                delta: 0.23,
                effect_mads: 7.7,
                slope_per_cycle: 0.00046,
                p_value: 1e-40,
                abrupt: false,
                change_cycle: 251,
                level_before: 0.91,
                level_after: 0.93,
                cycles_used: 500,
                on_chain: true,
                explained_seconds: 0.23,
                series: series(500, |i| 0.8 + 0.00046 * i as f64),
            },
            SlowedStep {
                step_index: 3,
                from: template[2].clone(),
                to: template[3].clone(),
                early_median: 0.5,
                late_median: 0.62,
                delta: 0.12,
                effect_mads: 6.0,
                slope_per_cycle: 0.0,
                p_value: 1e-12,
                abrupt: true,
                change_cycle: 400,
                level_before: 0.5,
                level_after: 0.62,
                cycles_used: 500,
                on_chain: true,
                explained_seconds: 0.10,
                series: series(500, |i| if i < 400 { 0.5 } else { 0.62 }),
            },
        ];
        Analysis {
            verdict:
                "Two steps have slowed and the sequence now takes 0.35 s longer (1.45 s to 1.80 s)."
                    .into(),
            severity: "warning".into(),
            input: InputSummary {
                kind: "event log".into(),
                rows: 8005,
                signals: vec![
                    "Conveyor_Run".into(),
                    "CylB_Extend_Cmd".into(),
                    "CylB_Extended".into(),
                    "Vacuum_OK".into(),
                ],
                transitions: 4002,
                first_time: 1_772_431_210.0,
                last_time: 1_772_437_210.0,
                log_end: 1_772_437_235.0,
                resolution: 0.001,
            },
            parameters: Parameters {
                count_tolerance: 0.2,
                min_cycles: 30,
                alpha: 0.01,
                min_effect_mads: 3.0,
                late_mads: 6.0,
                mad_floor: 0.001,
            },
            anchor: Some(AnchorInfo {
                name: "Conveyor_Run+".into(),
                chosen_automatically: true,
                candidates: vec![Candidate {
                    name: "Conveyor_Run+".into(),
                    count: 501,
                    period_median: 12.0,
                    period_cv: 0.01,
                }],
            }),
            cycles: Some(CycleSummary {
                total: 501,
                regular: 496,
                irregular: 4,
                incomplete: true,
                anchor_period: Some(12.0),
            }),
            template: template.clone(),
            steps,
            slowed,
            faster: Vec::new(),
            reconcile: Some(ReconcileInfo {
                sequence_time_early: 1.45,
                sequence_time_late: 1.80,
                total_change: 0.35,
                explained: 0.33,
                other_chain_change: 0.0,
                median_gap: 0.02,
                remainder: 0.02,
            }),
            irregular: vec![IrregularCycle {
                cycle: 57,
                start_time: 1_772_431_894.0,
                missing: vec!["Vacuum_OK+".into()],
                extra: vec![],
                order_changed: false,
                text: "Vacuum_OK+ did not happen".into(),
            }],
            stall: Some(Stall {
                stalled: true,
                waiting_for: "Vacuum_OK+".into(),
                driver: "CylB_Extended+".into(),
                typical_delay: 0.5,
                limit: 0.74,
                waited: 12.3,
                last_step: "CylB_Extended+".into(),
                last_step_time: 1_772_437_222.7,
                cycle: 501,
                last_cycle: vec![
                    ("Conveyor_Run+".into(), 0.0),
                    ("CylB_Extend_Cmd+".into(), 0.15),
                    ("CylB_Extended+".into(), 1.03),
                ],
            }),
            long_steps: Some(LongInfo {
                total: 7,
                per_step: vec![LongCount {
                    from: template[1].clone(),
                    to: template[2].clone(),
                    count: 7,
                }],
                top: vec![LongTop {
                    cycle: 120,
                    from: template[1].clone(),
                    to: template[2].clone(),
                    delay: 1.4,
                    limit: 1.2,
                }],
            }),
            notes: vec![
                "The trend tests used 2000 evenly spaced cycles because the log is long.".into(),
            ],
        }
    }

    #[test]
    fn report_carries_verdict_titles_and_credit() {
        let html = build(
            &sample(),
            &InputInfo {
                file_name: "m.csv".into(),
                sha256_12: "abcd0123ef45".into(),
            },
        )
        .render();
        assert!(html.contains("Two steps have slowed and the sequence now takes 0.35 s longer"));
        assert!(html.contains("From CylB_Extend_Cmd+ to CylB_Extended+ is 0.23 s slower"));
        assert!(html.contains("From CylB_Extended+ to Vacuum_OK+ is 0.12 s slower"));
        assert!(html.contains("The machine is waiting for Vacuum_OK+"));
        assert!(html.contains("The sequence got 0.35 s longer"));
        assert!(html.contains("1 cycle did not follow the normal sequence"));
        assert!(html.contains("Yunus Emre Vurgun &amp; Fable 5.2"));
        assert!(html.contains("Theil-Sen slope"));
        assert!(html.contains(">MAD<"));
        assert!(html.contains("Cycle timing analysis of m.csv"));
        assert!(html.contains("abcd0123ef45"));
        assert!(html.contains("One typical cycle, learned from the median delays"));
    }

    #[test]
    fn findings_capped_and_ordered() {
        let html = build(
            &sample(),
            &InputInfo {
                file_name: "m.csv".into(),
                sha256_12: String::new(),
            },
        )
        .render();
        assert!(html.contains("not available"));
        assert!(
            html.find("The machine is waiting for").unwrap()
                < html.find("is 0.23 s slower").unwrap()
        );
        // Two slowed steps, the stall, the sequence, the irregular cycles and
        // the normal cycle: six findings.
        let n = html.matches("class='finding ").count();
        assert_eq!(n, 6);
    }

    #[test]
    fn quiet_log_is_one_normal_finding() {
        let mut a = sample();
        a.slowed.clear();
        a.irregular.clear();
        a.stall = None;
        a.severity = "normal".into();
        a.verdict = "No step has slowed over 496 regular cycles.".into();
        a.long_steps = None;
        let html = build(
            &a,
            &InputInfo {
                file_name: "q.csv".into(),
                sha256_12: "x".into(),
            },
        )
        .render();
        assert!(html.contains("No step has slowed"));
        assert_eq!(html.matches("class='finding ").count(), 1);
        assert!(html.contains("One typical cycle, learned from the median delays"));
    }

    #[test]
    fn two_runs_differ_only_in_generated() {
        let a = sample();
        let input = InputInfo {
            file_name: "m.csv".into(),
            sha256_12: "abcd0123ef45".into(),
        };
        let dir = std::env::temp_dir();
        let p1 = dir.join("stepdrift-render-test-1.html");
        let p2 = dir.join("stepdrift-render-test-2.html");
        write_report(&a, &input, &p1).expect("write 1");
        write_report(&a, &input, &p2).expect("write 2");
        let h1 = std::fs::read_to_string(&p1).unwrap();
        let h2 = std::fs::read_to_string(&p2).unwrap();
        let strip = |h: &str| {
            let stamp = h
                .split_once("<dt>Generated</dt><dd>")
                .unwrap()
                .1
                .split_once("</dd>")
                .unwrap()
                .0;
            // The downloadable handover must carry the same timestamp as the sheet.
            let encoded = stamp.replace(' ', "%20").replace(':', "%3A");
            let field = format!("Generated%3A%20{encoded}%0A");
            assert!(h.contains(&field));
            h.replace(&field, "Generated%3A%20%0A").replace(
                &format!("<dt>Generated</dt><dd>{stamp}</dd>"),
                "<dt>Generated</dt><dd></dd>",
            )
        };
        assert_eq!(
            strip(&h1),
            strip(&h2),
            "the two runs differ outside Generated"
        );
        let _ = std::fs::remove_file(&p1);
        let _ = std::fs::remove_file(&p2);
    }
}
