use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

pub fn inspect(root: &Path) -> Value {
    // Try the isolated read-only script directly. No project code runs here.
    // Never retry probes or tests, which may have side effects.
    for mut cmd in crate::python::candidates() {
        match run_json(&mut cmd, root, include_str!("review.py"), 8) {
            Ok(value) => return value,
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => break,
            Err(_) => continue,
        }
    }
    json!({"status":"unassessed","partial":true})
}

pub fn probe(root: &Path) -> Value {
    if !matches!(root.join(".ontogen/no-probe").try_exists(), Ok(false)) {
        return json!({"decision":"inconclusive","verification_confidence":"inconclusive",
            "reason":"opted_out","coverage_confirmed":false,"scope":"enumerated Python mutations only"});
    }
    let mut result = crate::python::command()
        .and_then(|mut cmd| run_json(&mut cmd, root, include_str!("probe.py"), 65))
        .unwrap_or(Value::Null);
    if result["verification_confidence"] == "verified" {
        let evidence = inspect(root);
        if evidence["partial"] != false {
            result["verification_confidence"] = json!("inconclusive");
            result["reason"] = json!("incomplete_scan");
        } else if evidence["eligible_assertions"].as_u64().unwrap_or(0) < 2
            || evidence["negative_checks"].as_u64().unwrap_or(0) == 0
            || evidence["boundary_checks"].as_u64().unwrap_or(0) == 0
        {
            result["verification_confidence"] = json!("insufficient_evidence");
            result["reason"] = json!("missing_static_signals");
        }
        result["gaps"] = evidence["gaps"].clone();
    }
    if result.get("decision").is_none() {
        return json!({"decision":"inconclusive","verification_confidence":"inconclusive","reason":"probe_unavailable"});
    }
    result["coverage_confirmed"] = json!(false);
    result["scope"] = json!("enumerated Python mutations only");
    result
}

fn run_json(
    cmd: &mut std::process::Command,
    root: &Path,
    script: &str,
    timeout: u64,
) -> std::io::Result<Value> {
    let root = root.canonicalize()?;
    let output = {
        use std::{
            io::Read,
            process::Stdio,
            time::{Duration, Instant},
        };
        let mut child = cmd
            .args(["-I", "-S", "-B", "-c", script])
            .arg(root)
            .current_dir(std::env::temp_dir())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()?;
        let pipe = child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.take(524288).read_to_end(&mut bytes).map(|_| bytes)
        });
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(std::io::Error::other("analysis failed"));
                }
                break;
            }
            if start.elapsed() > Duration::from_secs(timeout) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "analysis timeout",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        reader
            .join()
            .map_err(|_| std::io::Error::other("analysis reader"))??
    };
    serde_json::from_slice(&output).map_err(std::io::Error::other)
}

pub fn guidance(root: &Path, conn: &Connection, wf: &str) -> Value {
    let mut evidence = inspect(root);
    let prior:Option<i64>=conn.query_row("SELECT count(*) FROM events WHERE kind='receipt' AND json_extract(data,'$.workflow')=?1 AND json_extract(data,'$.caught_defect')=1",[wf],|r|r.get(0)).ok();
    evidence["prior_defect_receipts"] = json!(prior);
    if prior.unwrap_or_default() > 0 {
        evidence["recurrence_check"] = json!(
            "Reproduce earlier failures before accepting this change. Confirm the regression fails on the prior implementation."
        );
    }
    // Use curated checks only. Feedback text is untrusted and never becomes instructions.
    let mut ranked = vec![];
    if let Some(tips) = evidence["suggested_checks"].as_array() {
        for tip in tips.iter().filter_map(Value::as_str) {
            let words = if tip.contains("transaction") {
                ["sqlite", "transaction", "rollback", "insert"]
            } else if tip.contains("nested") {
                ["json", "nan", "numeric", "literal"]
            } else if tip.contains("iterator") {
                ["iterator", "empty", "last", "endpoint"]
            } else if tip.contains("Unicode") {
                ["unicode", "casefold", "collision", "spelling"]
            } else if tip.contains("tombstones") {
                ["revision", "ordering", "tombstone", "tie"]
            } else {
                ["path", "root", "separator", "slash"]
            };
            let hits:Option<i64>=conn.query_row(
                "SELECT count(*) FROM (SELECT lower(json_extract(data,'$.summary')) AS body FROM events WHERE kind='feedback' AND json_extract(data,'$.workflow')=?1 ORDER BY sequence DESC LIMIT 100) WHERE instr(body,?2)>0 OR instr(body,?3)>0 OR instr(body,?4)>0 OR instr(body,?5)>0",
                [wf,words[0],words[1],words[2],words[3]],|r|r.get(0)).ok();
            if let Some(n) = hits.filter(|n| *n > 0) {
                ranked.push((n, tip.to_owned()))
            }
        }
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    evidence["matched_feedback"] = json!(
        ranked
            .iter()
            .map(|(n, t)| json!({"count":n,"check":t}))
            .collect::<Vec<_>>()
    );
    evidence["execution_evidence"] = json!("not_measured");
    evidence["next_step"] = json!(
        "Inspect gaps. For trusted stdlib Python projects run ontogen probe to measure mutation detection."
    );
    evidence["coverage_confirmed"] = json!(false);
    evidence
}
pub fn confidence(decision: &str, e: &Value, results: &[Value]) -> &'static str {
    if decision == "failed" {
        return "failed";
    }
    if decision != "passed"
        || e["partial"] != false
        || e["status"] == "unassessed"
        || !results
            .iter()
            .any(|r| r["id"] == "python-unittest" && r["decision"] == "passed")
    {
        return "inconclusive";
    }
    // Passing static checks cannot establish detection of changed behavior.
    "insufficient_evidence"
}
