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
