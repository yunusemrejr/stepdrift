//! End-to-end tests: run the built binary on the demo and on bad input.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// A scratch folder that is removed when the test ends, pass or fail.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("stepdrift-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch folder");
    Scratch(dir)
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_stepdrift"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run stepdrift")
}

fn demo_json(dir: &Path) -> (Output, Value) {
    let out = run(dir, &["demo", "--json", "--no-open"]);
    let json: Value = serde_json::from_slice(&out.stdout).expect("stdout is one JSON document");
    (out, json)
}

fn s(v: &Value) -> &str {
    v.as_str().expect("a string")
}

fn f(v: &Value) -> f64 {
    v.as_f64().expect("a number")
}

#[test]
fn demo_finds_the_planted_truth() {
    let dir = scratch("demo");
    let (out, j) = demo_json(&dir);
    assert_eq!(out.status.code(), Some(1), "the demo finds things");
    assert!(dir.join("stepdrift-demo.csv").exists());

    assert_eq!(s(&j["anchor"]["name"]), "Conveyor_Run+");
    assert_eq!(j["anchor"]["chosen_automatically"], true);

    // The two slowed steps, cylinder B first, with the right drivers; nothing else.
    let slowed = j["slowed"].as_array().expect("slowed list");
    assert_eq!(slowed.len(), 2, "exactly two slowed steps: {slowed:?}");
    assert_eq!(s(&slowed[0]["from"]), "CylB_Extend_Cmd+");
    assert_eq!(s(&slowed[0]["to"]), "CylB_Extended+");
    assert_eq!(slowed[0]["abrupt"], false);
    assert_eq!(s(&slowed[1]["from"]), "Vacuum_On+");
    assert_eq!(s(&slowed[1]["to"]), "Vacuum_OK+");
    assert_eq!(slowed[1]["abrupt"], true);
    let change = slowed[1]["change_cycle"].as_i64().unwrap();
    assert!((change - 400).abs() <= 10, "jump located at cycle {change}");
    assert!((f(&slowed[1]["delta"]) - 0.12).abs() < 0.03);
    assert!((f(&slowed[0]["delta"]) - 0.23).abs() < 0.05);

    // The four cycles without Vacuum_OK+.
    let cycles: Vec<i64> = j["irregular"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["cycle"].as_i64().unwrap())
        .collect();
    assert_eq!(cycles, vec![58, 152, 234, 479]);
    for c in j["irregular"].as_array().unwrap() {
        assert!(c["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "Vacuum_OK+"));
    }

    // The stall.
    let stall = &j["stall"];
    assert_eq!(stall["stalled"], true);
    assert_eq!(s(&stall["waiting_for"]), "CylB_Extended+");
    assert_eq!(s(&stall["driver"]), "CylB_Extend_Cmd+");
    assert_eq!(s(&stall["last_step"]), "Clamp_Closed+");

    // The parts add up to the total.
    let r = &j["reconcile"];
    let total = f(&r["total_change"]);
    assert!((f(&r["explained"]) + f(&r["remainder"]) - total).abs() < 1e-9);
    assert!((f(&r["other_chain_change"]) + f(&r["median_gap"]) - f(&r["remainder"])).abs() < 1e-9);
    assert!(
        total > 0.25 && f(&r["remainder"]).abs() < 0.25 * total,
        "reconcile {r}"
    );

    assert_eq!(s(&j["severity"]), "critical");
    assert!(s(&j["verdict"]).contains("CylB_Extended+"));
}

#[test]
fn json_is_byte_identical_between_runs() {
    let a = demo_json(&scratch("det-a")).0.stdout;
    let b = demo_json(&scratch("det-b")).0.stdout;
    assert_eq!(a, b);
}

#[test]
fn terminal_summary_says_the_verdict_and_writes_the_report() {
    let dir = scratch("terminal");
    let out = run(&dir, &["demo", "--no-open"]);
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8_lossy(&out.stdout);
    let json = demo_json(&scratch("terminal-json")).1;
    assert!(
        text.starts_with(s(&json["verdict"])),
        "terminal starts with the verdict:\n{text}"
    );
    let report = dir.join("stepdrift-demo.stepdrift.html");
    let html = fs::read_to_string(&report).expect("report next to the input");
    assert!(html.contains("Fable 5.2"));
    assert!(html.contains("CylB_Extended+"));
}

#[test]
fn version_and_help_work() {
    let dir = scratch("help");
    let v = run(&dir, &["--version"]);
    assert_eq!(v.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&v.stdout).contains("Yunus Emre Vurgun & Fable 5.2"));
    let h = run(&dir, &["--help"]);
    assert_eq!(h.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&h.stdout).contains("EXAMPLES"));
    let bad = run(&dir, &["--bogus"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(bad.stdout.is_empty());
}

fn expect_failure(name: &str, bytes: &[u8]) {
    let dir = scratch(name);
    let path = dir.join("input.csv");
    fs::write(&path, bytes).unwrap();
    let out = run(&dir, &["input.csv", "--no-open"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "{name}: nothing on stdout");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("stepdrift: "), "{name}: {err}");
    assert!(!err.contains("panicked"), "{name}: {err}");
}

#[test]
fn bad_input_is_refused_with_a_message() {
    expect_failure("empty", b"");
    expect_failure("header-only", b"timestamp,signal,value\n");
    expect_failure("wrong-columns", b"alpha,beta\nx,y\n");
    expect_failure(
        "binary",
        &(0..=255u8).cycle().take(5000).collect::<Vec<u8>>(),
    );
    expect_failure(
        "not-utf8",
        b"timestamp,signal,value\n2026-01-01 00:00:00,\xff\xfe,1\n",
    );
    expect_failure(
        "one-row",
        b"timestamp,signal,value\n2026-01-01 00:00:00,A,1\n",
    );
}

#[test]
fn missing_file_and_unknown_anchor_are_usage_errors() {
    let dir = scratch("anchor");
    let missing = run(&dir, &["no-such-file.csv", "--no-open"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&missing.stderr).is_empty());

    demo_json(&dir);
    let out = run(&dir, &["stepdrift-demo.csv", "--anchor", "Nope+", "--json"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("Nope+") && err.contains("Conveyor_Run+"),
        "{err}"
    );

    let named = run(
        &dir,
        &["stepdrift-demo.csv", "--anchor", "Conveyor_Run+", "--json"],
    );
    let j: Value = serde_json::from_slice(&named.stdout).unwrap();
    assert_eq!(j["anchor"]["chosen_automatically"], false);
}

#[test]
fn a_sampled_trace_is_analysed() {
    // 80 cycles of 10 s sampled every 0.02 s; Sense rises a little later each cycle.
    let mut text = String::from("time,Start,Cmd,Sense\n");
    let step = 0.02;
    let rows = (80.0 * 10.0 / step) as usize;
    for i in 0..rows {
        let t = i as f64 * step;
        let k = (t / 10.0).floor();
        let u = t - k * 10.0;
        let sense_on = 2.5 + 0.01 * k;
        let on = |from: f64, to: f64| u64::from(u >= from && u < to);
        text.push_str(&format!(
            "{t:.2},{},{},{}\n",
            on(1.0, 7.0),
            on(2.0, 6.0),
            on(sense_on, 6.5)
        ));
    }
    let dir = scratch("trace");
    fs::write(dir.join("trace.csv"), text).unwrap();
    let out = run(&dir, &["trace.csv", "--json", "--no-open"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let j: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(s(&j["input"]["kind"]), "sampled trace");
    let slowed = j["slowed"].as_array().unwrap();
    assert!(slowed.iter().any(|x| s(&x["to"]) == "Sense+"), "{slowed:?}");
}

#[test]
fn a_steady_machine_reports_nothing_to_act_on() {
    // 60 identical cycles, no change: exit 0 and no slowed step.
    let mut text = String::from("timestamp,signal,value\n");
    for k in 0..60 {
        let base = f64::from(k) * 10.0;
        for (dt, sig, v) in [
            (0.0, "Go", 1),
            (1.0, "Done", 1),
            (5.0, "Go", 0),
            (6.0, "Done", 0),
        ] {
            let jitter = 0.01 * f64::from((k * 7 + (dt as i32)) % 5);
            text.push_str(&format!("{:.3},{sig},{v}\n", base + dt + jitter));
        }
    }
    let dir = scratch("steady");
    fs::write(dir.join("steady.csv"), text).unwrap();
    let out = run(&dir, &["steady.csv", "--json", "--no-open"]);
    let j: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "{j}");
    assert!(j["slowed"].as_array().unwrap().is_empty());
    assert_eq!(s(&j["severity"]), "normal");
}

#[test]
fn step_export_matches_json_and_protects_input() {
    let dir = scratch("steps-csv");
    let out = run(&dir, &["demo", "--export", "steps.csv", "--json"]);
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    let csv = fs::read_to_string(dir.join("steps.csv")).unwrap();
    assert_eq!(
        csv.lines().count(),
        data["steps"].as_array().unwrap().len() + 1
    );
    assert!(csv.contains("slower"));
    let path = dir.join("stepdrift-demo.csv");
    let before = fs::read(&path).unwrap();
    let bad = run(
        &dir,
        &["stepdrift-demo.csv", "--out", "./stepdrift-demo.csv"],
    );
    assert_eq!(bad.status.code(), Some(2));
    assert_eq!(before, fs::read(path).unwrap());
}
