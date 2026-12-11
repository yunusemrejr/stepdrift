//! The terminal text: the verdict sentence, then what to look at.

use crate::analyze::{fmt_s, Analysis};

pub fn terminal(a: &Analysis) -> String {
    let mut out = String::new();
    out.push_str(&a.verdict);
    out.push('\n');
    for s in &a.slowed {
        let shape = if s.abrupt {
            format!("abrupt, at cycle {}", s.change_cycle)
        } else {
            "gradual".to_string()
        };
        out.push_str(&format!(
            "  {} to {}: {}{} ({} to {}), {}\n",
            s.from,
            s.to,
            if s.delta >= 0.0 { "+" } else { "" },
            fmt_s(s.delta),
            fmt_s(s.early_median),
            fmt_s(s.late_median),
            shape
        ));
    }
    if let Some(st) = &a.stall {
        if st.stalled {
            out.push_str(&format!(
                "  Waiting for {} for {} (it follows {} and normally takes {}, limit {}).\n",
                st.waiting_for,
                fmt_s(st.waited),
                st.driver,
                fmt_s(st.typical_delay),
                fmt_s(st.limit)
            ));
        } else {
            out.push_str(&format!(
                "  The log ends {} after {}, too soon to call it a stall (limit {}).\n",
                fmt_s(st.waited),
                st.driver,
                fmt_s(st.limit)
            ));
        }
    }
    for i in a.irregular.iter().take(5) {
        out.push_str(&format!("  Cycle {}: {}\n", i.cycle, i.text));
    }
    if a.irregular.len() > 5 {
        out.push_str(&format!(
            "  and {} more irregular cycles\n",
            a.irregular.len() - 5
        ));
    }
    for n in &a.notes {
        out.push_str(&format!("  Note: {n}\n"));
    }
    out
}

/// Quoting alone does not stop spreadsheet formula evaluation.
fn field(text: &str) -> String {
    let prefix = if text.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", text.replace('"', "\"\""))
}

/// Export every tested and untested step, preserving the template order.
pub fn steps_csv(a: &Analysis) -> String {
    use std::fmt::Write;
    let mut csv =
        String::from("index,step,driver,typical_s,mad_s,early_s,late_s,delta_s,change,p_value\r\n");
    let number = |v: Option<f64>| {
        v.filter(|x| x.is_finite())
            .map(|x| x.to_string())
            .unwrap_or_default()
    };
    for step in &a.steps {
        let delta = step
            .early_median
            .zip(step.late_median)
            .map(|(early, late)| late - early);
        let _ = write!(
            csv,
            "{},{},{},{},{},{},{},{},{},{}\r\n",
            step.index,
            field(&step.name),
            field(step.driver.as_deref().unwrap_or("")),
            number(Some(step.typical_delay)),
            number(Some(step.mad)),
            number(step.early_median),
            number(step.late_median),
            number(delta),
            field(&step.change),
            number(step.p_value)
        );
    }
    csv
}

#[test]
fn quotes_untrusted_names() {
    assert_eq!(field("=a,\"b\""), "\"'=a,\"\"b\"\"\"");
}
