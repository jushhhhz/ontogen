use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::db::{
    check_schema_version_ro, find_operation, get_event, has_events_table, open_ro, record,
};
use crate::error::{OntogenError, Result};
use crate::recipe::{
    active_recipe, active_recipe_info, count_checklist_items, known_workflows, load_shared_active,
    recipe_text, unified_diff, write_shared_active,
};
use crate::workspace::{
    normalize_path, path_matches_any, read_file_limited, required_text, validate_operation_id,
    validate_workflow,
};
use crate::{
    BASELINE, BASELINE_ID, DEFAULT_WORKFLOW, MAX_CHECKLIST_ITEMS, MIN_CASES, SCHEMA_VERSION,
    SOFT_CHAR_WARN, SOFT_ITEM_WARN, VERSION,
};

pub fn cmd_status(
    db: &Connection,
    workspace: &Path,
    workflow: &str,
    all_workflows: bool,
    changed: Option<&[String]>,
) -> Result<Value> {
    if all_workflows {
        let mut items = Vec::new();
        for wf in known_workflows(db, workspace)? {
            let info = active_recipe_info(db, workspace, &wf)?;
            let mut obj = Map::new();
            obj.insert("workflow".into(), json!(wf));
            obj.insert("active".into(), json!(info.active_id));
            obj.insert("revision".into(), json!(info.revision_id));
            obj.insert("applies_to".into(), json!(info.applies_to));
            obj.insert("source".into(), json!(info.source));
            obj.insert("recipe".into(), json!(info.recipe));
            if let Some(ch) = changed {
                obj.insert("applicable".into(), json!(path_matches_any(ch, &info.applies_to)));
            }
            items.push(Value::Object(obj));
        }
        return Ok(json!({ "workflows": items }));
    }

    let wf = validate_workflow(workflow)?;
    let info = active_recipe_info(db, workspace, wf)?;
    let mut obj = Map::new();
    obj.insert("workflow".into(), json!(wf));
    obj.insert("active".into(), json!(info.active_id));
    obj.insert("revision".into(), json!(info.revision_id));
    obj.insert("applies_to".into(), json!(info.applies_to));
    obj.insert("source".into(), json!(info.source));
    obj.insert("recipe".into(), json!(info.recipe));
    if let Some(ch) = changed {
        obj.insert("applicable".into(), json!(path_matches_any(ch, &info.applies_to)));
    }
    Ok(Value::Object(obj))
}

pub fn cmd_doctor(
    workspace: &Path,
    workspace_source: &str,
    host: &str,
) -> Result<Value> {
    let db_file = workspace.join(".ontogen").join("registry.sqlite3");
    let shared_file = workspace.join(".ontogen").join("active.json");
    let mut schema_status = "absent";
    let mut schema_version: Option<u32> = None;
    let mut event_count: i64 = 0;
    let mut codes: Vec<&'static str> = Vec::new();

    if db_file.exists() {
        match open_ro(&db_file) {
            Ok(ro_db) => {
                match ro_db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)) {
                    Ok(uv) => {
                        schema_version = Some(uv);
                        if uv > SCHEMA_VERSION {
                            codes.push("UNSUPPORTED_SCHEMA_VERSION");
                        }
                        match has_events_table(&ro_db) {
                            Ok(true) => {
                                schema_status = "ok";
                                event_count = ro_db
                                    .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
                                    .unwrap_or(0);
                            }
                            Ok(false) => {
                                schema_status = "empty_file";
                                codes.push("EMPTY_REGISTRY");
                            }
                            Err(_) => {
                                schema_status = "corrupt_or_unreadable";
                                codes.push("CORRUPT_REGISTRY");
                            }
                        }
                    }
                    Err(_) => {
                        schema_status = "corrupt_or_unreadable";
                        codes.push("CORRUPT_REGISTRY");
                    }
                }
            }
            Err(_) => {
                schema_status = "corrupt_or_unreadable";
                codes.push("CORRUPT_REGISTRY");
            }
        }
    } else {
        codes.push("NO_LOCAL_REGISTRY");
    }

    if shared_file.exists() && load_shared_active(workspace).is_err() {
        codes.push("INVALID_SHARED_ACTIVE");
    }

    let probe_dir = db_file
        .parent()
        .filter(|p| p.exists())
        .unwrap_or(workspace);
    let writable = std::fs::metadata(probe_dir)
        .map(|m| !m.permissions().readonly())
        .unwrap_or(false);
    if !writable {
        codes.push("READ_ONLY_WORKSPACE");
    }
    if codes.is_empty() {
        codes.push("OK");
    }

    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let out = json!({
        "version": VERSION,
        "runtime": "rust",
        "executable": exe,
        "platform": if cfg!(windows) { "Windows" } else { std::env::consts::OS },
        "host": host,
        "workspace_root": workspace.to_string_lossy(),
        "workspace_source": workspace_source,
        "registry_path": db_file.to_string_lossy(),
        "registry_exists": db_file.exists(),
        "shared_active_path": shared_file.to_string_lossy(),
        "shared_active_exists": shared_file.exists(),
        "schema_status": schema_status,
        "schema_version": schema_version,
        "supported_schema_version": SCHEMA_VERSION,
        "event_count": event_count,
        "writable_estimate": writable,
        "codes": codes,
    });

    if schema_status == "corrupt_or_unreadable" {
        return Err(OntogenError::new(format!(
            "Corrupt or unreadable registry at {} ({})",
            db_file.display(),
            serde_json::to_string(&out)?
        )));
    }
    Ok(out)
}

pub fn cmd_feedback(
    db: &Connection,
    workflow: &str,
    host: &str,
    summary: &str,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(replay) = find_operation(db, operation_id, "feedback")? {
        return Ok(replay);
    }
    let wf = validate_workflow(workflow)?;
    let sum = required_text(summary, "Feedback", 4000)?;
    record(
        db,
        "feedback",
        json!({
            "workflow": wf,
            "host": host,
            "summary": sum,
        }),
        operation_id,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn cmd_propose(
    db: &Connection,
    workspace: &Path,
    workflow: &str,
    baseline: &str,
    feedback_id: &str,
    diagnosis: &str,
    recipe_path: &Path,
    applies_to: &[String],
    allow_long: bool,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(replay) = find_operation(db, operation_id, "candidate")? {
        return Ok(replay);
    }
    let wf = validate_workflow(workflow)?;
    let info = active_recipe_info(db, workspace, wf)?;
    if baseline != info.active_id {
        return Err(OntogenError::new(format!(
            "The active recipe for {wf} is now {}. Review it before proposing a change.",
            info.active_id
        )));
    }
    get_event(db, feedback_id, "feedback")?;
    let raw_recipe = read_file_limited(recipe_path, 16_000)?;
    let recipe = required_text(&raw_recipe, "Recipe", 4000)?;
    if recipe == info.recipe {
        return Err(OntogenError::new(
            "The candidate must change the baseline recipe.",
        ));
    }
    let items = count_checklist_items(&recipe);
    if items > MAX_CHECKLIST_ITEMS && !allow_long {
        return Err(OntogenError::new(format!(
            "Recipe has {items} checklist items (max {MAX_CHECKLIST_ITEMS}). Consolidate overlapping items or pass --allow-long."
        )));
    }
    let norm_applies: Vec<String> = if applies_to.is_empty() {
        vec!["*".to_string()]
    } else {
        applies_to.iter().map(|p| p.replace('\\', "/")).collect()
    };
    let diag = required_text(diagnosis, "Diagnosis", 4000)?;
    record(
        db,
        "candidate",
        json!({
            "workflow": wf,
            "baseline": baseline,
            "baseline_revision": info.revision_id,
            "feedback": feedback_id,
            "diagnosis": diag,
            "applies_to": norm_applies,
            "checklist_items": items,
            "recipe": recipe,
        }),
        operation_id,
    )
}

pub fn cmd_evaluate(
    db: &Connection,
    candidate_id: &str,
    report_path: &Path,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(replay) = find_operation(db, operation_id, "evaluation")? {
        return Ok(replay);
    }
    let candidate = get_event(db, candidate_id, "candidate")?;
    let wf = candidate
        .get("workflow")
        .and_then(|x| x.as_str())
        .unwrap_or(DEFAULT_WORKFLOW);
    let raw = read_file_limited(report_path, 262_144)?;
    let report: Value = serde_json::from_str(&raw)?;
    if !report.is_object() {
        return Err(OntogenError::new("The evaluation report must be a JSON object."));
    }
    if report.get("illustrative").and_then(|x| x.as_bool()) == Some(true) {
        return Err(OntogenError::new(
            "Use observed evaluation results before removing the illustrative marker.",
        ));
    }
    if report.get("candidate").and_then(|x| x.as_str()) != Some(candidate_id)
        || report.get("baseline").and_then(|x| x.as_str())
            != candidate.get("baseline").and_then(|x| x.as_str())
    {
        return Err(OntogenError::new(
            "The report must identify the exact candidate and its baseline.",
        ));
    }
    let host = report
        .get("host")
        .and_then(|x| x.as_str())
        .unwrap_or("antigravity");
    validate_workflow(host).map_err(|_| {
        OntogenError::new("Evaluation host must be a valid lowercase identifier.")
    })?;
    let setup = required_text(
        report.get("setup").and_then(|x| x.as_str()).unwrap_or(""),
        "Evaluation setup",
        4000,
    )?;
    let cases = report
        .get("cases")
        .and_then(|x| x.as_array())
        .ok_or_else(|| OntogenError::new(format!("Supply {MIN_CASES} to 100 paired held-out cases.")))?;
    if !(MIN_CASES..=100).contains(&cases.len()) {
        return Err(OntogenError::new(format!(
            "Supply {MIN_CASES} to 100 paired held-out cases."
        )));
    }

    let suite_id = report.get("suite").and_then(|x| x.as_str());
    let suite_case_ids: Option<BTreeSet<String>> = if let Some(sid) = suite_id {
        let suite_obj = get_event(db, sid, "suite")?;
        if suite_obj
            .get("workflow")
            .and_then(|x| x.as_str())
            .unwrap_or(DEFAULT_WORKFLOW)
            != wf
        {
            return Err(OntogenError::new(
                "Suite workflow does not match candidate workflow.",
            ));
        }
        let ids = suite_obj
            .get("cases")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|c| c.get("id").and_then(|i| i.as_str()).map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        Some(ids)
    } else {
        None
    };

    let mut results = Map::new();
    let mut seen = BTreeSet::new();
    if let Some(fb) = candidate.get("feedback").and_then(|x| x.as_str()) {
        seen.insert(fb.to_lowercase());
    }
    let mut improvements = 0usize;
    let mut candidate_failures = 0usize;
    let mut inconclusive = 0usize;

    for case in cases {
        if !case.is_object() {
            return Err(OntogenError::new("Each case must be a JSON object."));
        }
        let cid = required_text(
            case.get("id").and_then(|x| x.as_str()).unwrap_or(""),
            "Case ID",
            120,
        )?;
        if !seen.insert(cid.to_lowercase()) {
            return Err(OntogenError::new(
                "Case IDs must be distinct and independent of the recorded feedback.",
            ));
        }
        let criterion = required_text(
            case.get("criterion").and_then(|x| x.as_str()).unwrap_or(""),
            "Criterion",
            4000,
        )?;
        let evidence = required_text(
            case.get("evidence").and_then(|x| x.as_str()).unwrap_or(""),
            "Evidence",
            4000,
        )?;
        let bp = case.get("baseline_pass");
        let cp = case.get("candidate_pass");
        if case.get("outcome").and_then(|x| x.as_str()) == Some("inconclusive")
            || bp.is_none()
            || bp == Some(&Value::Null)
            || cp.is_none()
            || cp == Some(&Value::Null)
        {
            inconclusive += 1;
            results.insert(
                cid,
                json!({
                    "criterion": criterion,
                    "evidence": evidence,
                    "outcome": "inconclusive",
                }),
            );
            continue;
        }
        let b_ok = bp.and_then(|x| x.as_bool()).ok_or_else(|| {
            OntogenError::new(format!(
                "Case {cid} must have boolean baseline_pass and candidate_pass values."
            ))
        })?;
        let c_ok = cp.and_then(|x| x.as_bool()).ok_or_else(|| {
            OntogenError::new(format!(
                "Case {cid} must have boolean baseline_pass and candidate_pass values."
            ))
        })?;
        if c_ok && !b_ok {
            improvements += 1;
        }
        if !c_ok {
            candidate_failures += 1;
        }
        results.insert(
            cid,
            json!({
                "criterion": criterion,
                "evidence": evidence,
                "baseline_pass": b_ok,
                "candidate_pass": c_ok,
            }),
        );
    }

    if let Some(expected_ids) = suite_case_ids {
        let got_ids: BTreeSet<String> = results.keys().cloned().collect();
        if got_ids != expected_ids {
            return Err(OntogenError::new(
                "Report cases must match the registered suite case IDs.",
            ));
        }
    }

    let mut payload = Map::new();
    payload.insert("workflow".into(), json!(wf));
    payload.insert("candidate".into(), json!(candidate_id));
    payload.insert(
        "baseline".into(),
        candidate.get("baseline").cloned().unwrap_or(json!(BASELINE_ID)),
    );
    payload.insert("host".into(), json!(host));
    payload.insert("setup".into(), json!(setup));
    payload.insert("cases".into(), Value::Object(results));
    payload.insert("improvements".into(), json!(improvements));
    payload.insert("candidate_failures".into(), json!(candidate_failures));
    payload.insert("inconclusive_cases".into(), json!(inconclusive));
    payload.insert(
        "qualified".into(),
        json!(improvements > 0 && candidate_failures == 0 && inconclusive == 0),
    );
    if let Some(sid) = suite_id {
        payload.insert("suite".into(), json!(sid));
    }
    record(db, "evaluation", Value::Object(payload), operation_id)
}

pub fn cmd_suite_register(
    db: &Connection,
    workflow: &str,
    file_path: &Path,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(replay) = find_operation(db, operation_id, "suite")? {
        return Ok(replay);
    }
    let wf = validate_workflow(workflow)?;
    let raw_str = read_file_limited(file_path, 262_144)?;
    let raw: Value = serde_json::from_str(&raw_str)?;
    if !raw.is_object() {
        return Err(OntogenError::new("Suite file must be a JSON object."));
    }
    let cases = raw
        .get("cases")
        .and_then(|x| x.as_array())
        .ok_or_else(|| OntogenError::new(format!("Supply {MIN_CASES} to 100 cases in the suite.")))?;
    if !(MIN_CASES..=100).contains(&cases.len()) {
        return Err(OntogenError::new(format!(
            "Supply {MIN_CASES} to 100 cases in the suite."
        )));
    }
    let mut seen = BTreeSet::new();
    let mut norm_cases = Vec::new();
    for c in cases {
        if !c.is_object() {
            return Err(OntogenError::new("Each suite case must be a JSON object."));
        }
        let cid = required_text(
            c.get("id").and_then(|x| x.as_str()).unwrap_or(""),
            "Case ID",
            120,
        )?;
        if !seen.insert(cid.to_lowercase()) {
            return Err(OntogenError::new(format!("Duplicate suite case ID: {cid}")));
        }
        let crit = required_text(
            c.get("criterion").and_then(|x| x.as_str()).unwrap_or(""),
            "Criterion",
            4000,
        )?;
        let mut entry = BTreeMap::new();
        entry.insert("id".to_string(), json!(cid));
        entry.insert("criterion".to_string(), json!(crit));
        if let Some(pc) = c.get("python_check").and_then(|x| x.as_str()) {
            entry.insert(
                "python_check".to_string(),
                json!(required_text(pc, "python_check", 16_000)?),
            );
        }
        if let Some(cmd) = c.get("command").and_then(|x| x.as_array()) {
            if cmd.is_empty() {
                return Err(OntogenError::new(format!(
                    "Case {cid} command must be a non-empty list."
                )));
            }
            let strs: Vec<String> = cmd
                .iter()
                .map(|x| x.as_str().map(|s| s.to_string()).unwrap_or_else(|| x.to_string()))
                .collect();
            entry.insert("command".to_string(), json!(strs));
        }
        norm_cases.push(entry);
    }
    let canonical = serde_json::to_string(&norm_cases)?;
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        .chars()
        .take(16)
        .collect();

    let desc = required_text(
        raw.get("description")
            .and_then(|x| x.as_str())
            .unwrap_or("Verification suite"),
        "Description",
        4000,
    )?;
    let rubric = raw
        .get("rubric_version")
        .and_then(|x| x.as_str())
        .unwrap_or("v1");

    record(
        db,
        "suite",
        json!({
            "workflow": wf,
            "description": desc,
            "rubric_version": rubric,
            "digest": digest,
            "cases": norm_cases,
        }),
        operation_id,
    )
}

pub fn cmd_suite_show(db: &Connection, suite_id: &str) -> Result<Value> {
    let mut data = get_event(db, suite_id, "suite")?;
    if let Some(obj) = data.as_object_mut() {
        obj.insert("id".into(), json!(suite_id));
    }
    Ok(data)
}

fn run_arm_case(arm_dir: &Path, case: &Value, timeout_s: u64) -> Result<(Option<bool>, String)> {
    let cid = case
        .get("id")
        .and_then(|x| x.as_str())
        .unwrap_or("unknown");
    let sub_dir = arm_dir.join(cid);
    let case_dir = if sub_dir.is_dir() { sub_dir } else { arm_dir.to_path_buf() };

    let mut cmd = if let Some(pc) = case.get("python_check").and_then(|x| x.as_str()) {
        if cfg!(windows) {
            let mut c = Command::new("py");
            c.arg("-3").arg("-c").arg(pc);
            c
        } else {
            let mut c = Command::new("python3");
            c.arg("-c").arg(pc);
            c
        }
    } else if let Some(arr) = case.get("command").and_then(|x| x.as_array()) {
        let prog = arr
            .first()
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new(format!("Case {cid} command is empty.")))?;
        let mut c = Command::new(prog);
        for a in arr.iter().skip(1) {
            if let Some(s) = a.as_str() {
                c.arg(s);
            }
        }
        c
    } else {
        return Err(OntogenError::new(format!(
            "Case {cid} has neither python_check nor command."
        )));
    };

    cmd.current_dir(&case_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let t0 = Instant::now();
    let mut child = cmd.spawn()?;
    let stdout_handle = child.stdout.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut h = Sha256::new();
            let mut buf = [0u8; 8192];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            h.finalize()
        })
    });
    let stderr_handle = child.stderr.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut h = Sha256::new();
            let mut buf = [0u8; 8192];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            h.finalize()
        })
    });

    let timeout = Duration::from_secs(timeout_s);
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break Some(st);
        }
        if t0.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };

    let Some(st) = status else {
        if let Some(h) = stdout_handle {
            let _ = h.join();
        }
        if let Some(h) = stderr_handle {
            let _ = h.join();
        }
        return Ok((None, format!("timeout>{timeout_s}s")));
    };

    let elapsed_ms = t0.elapsed().as_millis();
    let mut hasher = Sha256::new();
    if let Some(h) = stdout_handle {
        if let Ok(d) = h.join() {
            hasher.update(d);
        }
    }
    if let Some(h) = stderr_handle {
        if let Ok(d) = h.join() {
            hasher.update(d);
        }
    }
    let out_hash: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        .chars()
        .take(12)
        .collect();
    let code = st.code().unwrap_or(-1);
    Ok((
        Some(st.success()),
        format!("exit={code} ({elapsed_ms}ms, sha256={out_hash})"),
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn cmd_run_eval(
    db: &Connection,
    candidate_id: &str,
    suite_arg: &str,
    baseline_dir: &Path,
    candidate_dir: &Path,
    host: &str,
    timeout_s: u64,
    setup: &str,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(replay) = find_operation(db, operation_id, "evaluation")? {
        return Ok(replay);
    }
    let candidate = get_event(db, candidate_id, "candidate")?;
    let wf = candidate
        .get("workflow")
        .and_then(|x| x.as_str())
        .unwrap_or(DEFAULT_WORKFLOW);
    let base_dir = normalize_path(&std::fs::canonicalize(baseline_dir)?);
    let cand_dir = normalize_path(&std::fs::canonicalize(candidate_dir)?);

    let (suite_id, suite_obj) = if suite_arg.starts_with("suite-") {
        (Some(suite_arg.to_string()), get_event(db, suite_arg, "suite")?)
    } else {
        let raw = read_file_limited(Path::new(suite_arg), 262_144)?;
        (None, serde_json::from_str(&raw)?)
    };

    let cases = suite_obj
        .get("cases")
        .and_then(|x| x.as_array())
        .ok_or_else(|| OntogenError::new(format!("Supply {MIN_CASES} to 100 cases in the suite.")))?;
    if !(MIN_CASES..=100).contains(&cases.len()) {
        return Err(OntogenError::new(format!(
            "Supply {MIN_CASES} to 100 cases in the suite."
        )));
    }

    let mut results = Map::new();
    let mut improvements = 0usize;
    let mut candidate_failures = 0usize;
    let mut inconclusive = 0usize;

    for c in cases {
        let cid = c
            .get("id")
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new("Suite case missing id."))?;
        let crit = c
            .get("criterion")
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let (b_ok, b_ev) = run_arm_case(&base_dir, c, timeout_s)?;
        let (c_ok, c_ev) = run_arm_case(&cand_dir, c, timeout_s)?;
        let ev_str = format!("Baseline: {b_ev} | Candidate: {c_ev}");
        match (b_ok, c_ok) {
            (Some(b), Some(cand_pass)) => {
                if cand_pass && !b {
                    improvements += 1;
                }
                if !cand_pass {
                    candidate_failures += 1;
                }
                results.insert(
                    cid.to_string(),
                    json!({
                        "criterion": crit,
                        "evidence": ev_str,
                        "baseline_pass": b,
                        "candidate_pass": cand_pass,
                    }),
                );
            }
            _ => {
                inconclusive += 1;
                results.insert(
                    cid.to_string(),
                    json!({
                        "criterion": crit,
                        "evidence": ev_str,
                        "outcome": "inconclusive",
                    }),
                );
            }
        }
    }

    let mut payload = Map::new();
    payload.insert("workflow".into(), json!(wf));
    payload.insert("candidate".into(), json!(candidate_id));
    payload.insert(
        "baseline".into(),
        candidate.get("baseline").cloned().unwrap_or(json!(BASELINE_ID)),
    );
    payload.insert("host".into(), json!(host));
    payload.insert("setup".into(), json!(setup));
    payload.insert("cases".into(), Value::Object(results));
    payload.insert("improvements".into(), json!(improvements));
    payload.insert("candidate_failures".into(), json!(candidate_failures));
    payload.insert("inconclusive_cases".into(), json!(inconclusive));
    payload.insert(
        "qualified".into(),
        json!(improvements > 0 && candidate_failures == 0 && inconclusive == 0),
    );
    if let Some(sid) = suite_id {
        payload.insert("suite".into(), json!(sid));
    }
    record(db, "evaluation", Value::Object(payload), operation_id)
}

fn evaluations_for(db: &Connection, candidate_id: &str) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut stmt = db.prepare(
        "SELECT id, recorded_at, data FROM events WHERE kind = 'evaluation' ORDER BY sequence",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let item_id: String = row.get(0)?;
        let ts: String = row.get(1)?;
        let raw: String = row.get(2)?;
        let mut ev: Map<String, Value> = serde_json::from_str(&raw)?;
        if ev.get("candidate").and_then(|x| x.as_str()) == Some(candidate_id) {
            ev.insert("id".into(), json!(item_id));
            ev.insert("recorded_at".into(), json!(ts));
            out.push(Value::Object(ev));
        }
    }
    Ok(out)
}

pub fn cmd_review(db: &Connection, workspace: &Path, candidate_id: &str) -> Result<Value> {
    if candidate_id == BASELINE_ID {
        return Ok(json!({
            "id": BASELINE_ID,
            "workflow": DEFAULT_WORKFLOW,
            "recipe": BASELINE,
            "evaluations": [],
        }));
    }
    let candidate = get_event(db, candidate_id, "candidate")?;
    let wf = candidate
        .get("workflow")
        .and_then(|x| x.as_str())
        .unwrap_or(DEFAULT_WORKFLOW);
    let base_id = candidate
        .get("baseline")
        .and_then(|x| x.as_str())
        .unwrap_or(BASELINE_ID);
    let parent_text = recipe_text(db, base_id)?;
    let cand_text = candidate
        .get("recipe")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let diff = unified_diff(base_id, candidate_id, &parent_text, &cand_text);
    let items = candidate
        .get("checklist_items")
        .and_then(|x| x.as_u64())
        .map(|n| n as usize)
        .unwrap_or_else(|| count_checklist_items(&cand_text));
    let evals = evaluations_for(db, candidate_id)?;
    let cur_info = active_recipe_info(db, workspace, wf)?;
    let base_rev = candidate
        .get("baseline_revision")
        .and_then(|x| x.as_str())
        .unwrap_or("");

    let blocked: Option<String> = if cur_info.revision_id != base_rev {
        Some(format!(
            "Stale: active revision for {wf} changed to {}.",
            cur_info.revision_id
        ))
    } else if evals
        .iter()
        .any(|e| e.get("candidate_failures").and_then(|x| x.as_u64()).unwrap_or(0) > 0)
    {
        Some("Blocked: a recorded evaluation found candidate failures.".to_string())
    } else if !evals
        .iter()
        .any(|e| e.get("qualified").and_then(|x| x.as_bool()) == Some(true))
    {
        Some("Needs qualifying evaluation (0 qualified evaluations recorded).".to_string())
    } else {
        None
    };

    let mut out = match candidate {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    out.insert("id".into(), json!(candidate_id));
    out.insert("diff".into(), json!(diff));
    out.insert(
        "metrics".into(),
        json!({
            "baseline_chars": parent_text.chars().count(),
            "candidate_chars": cand_text.chars().count(),
            "char_delta": cand_text.chars().count() as isize - parent_text.chars().count() as isize,
            "checklist_items": items,
            "bloat_warning": items > SOFT_ITEM_WARN || cand_text.chars().count() > SOFT_CHAR_WARN,
        }),
    );
    out.insert("approval_blocked_reason".into(), json!(blocked));
    out.insert("evaluations".into(), Value::Array(evals));
    Ok(Value::Object(out))
}

pub fn cmd_approve(
    db: &Connection,
    workspace: &Path,
    candidate_id: &str,
    evaluation_id: &str,
    export: bool,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(replay) = find_operation(db, operation_id, "approval")? {
        return Ok(replay);
    }
    let candidate = get_event(db, candidate_id, "candidate")?;
    let wf = candidate
        .get("workflow")
        .and_then(|x| x.as_str())
        .unwrap_or(DEFAULT_WORKFLOW);
    let evaluation = get_event(db, evaluation_id, "evaluation")?;
    if evaluation.get("candidate").and_then(|x| x.as_str()) != Some(candidate_id)
        || evaluation.get("qualified").and_then(|x| x.as_bool()) != Some(true)
    {
        return Err(OntogenError::new(
            "Approval requires a qualifying evaluation of this candidate.",
        ));
    }
    let (current, revision) = active_recipe(db, Some(workspace), wf)?;
    if revision != candidate.get("baseline_revision").and_then(|x| x.as_str()).unwrap_or("") {
        return Err(OntogenError::new(
            "The active recipe changed since proposal. Create a new candidate and evaluate it.",
        ));
    }
    if evaluations_for(db, candidate_id)?
        .iter()
        .any(|r| r.get("candidate_failures").and_then(|x| x.as_u64()).unwrap_or(0) > 0)
    {
        return Err(OntogenError::new(
            "A recorded evaluation found candidate failures. Revise and re-evaluate the recipe.",
        ));
    }
    let res = record(
        db,
        "approval",
        json!({
            "workflow": wf,
            "from": current,
            "to": candidate_id,
            "evaluation": evaluation_id,
        }),
        operation_id,
    )?;
    if export {
        write_shared_active(db, workspace, None)?;
    }
    Ok(res)
}

pub fn cmd_rollback(
    db: &Connection,
    workspace: &Path,
    workflow: &str,
    revision_arg: &str,
    to: &str,
    reason: &str,
    export: bool,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(replay) = find_operation(db, operation_id, "rollback")? {
        return Ok(replay);
    }
    let wf = validate_workflow(workflow)?;
    let (current, revision) = active_recipe(db, Some(workspace), wf)?;
    if revision != revision_arg {
        return Err(OntogenError::new(format!(
            "Active revision changed to {revision}. Review status before rolling back."
        )));
    }
    if current == to {
        return Err(OntogenError::new("That recipe is already active."));
    }
    let mut approved = false;
    {
        let mut stmt =
            db.prepare("SELECT data FROM events WHERE kind IN ('approval', 'import')")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let raw: String = row.get(0)?;
            let d: Value = serde_json::from_str(&raw)?;
            if d.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW) == wf
                && d.get("to").and_then(|x| x.as_str()) == Some(to)
            {
                approved = true;
                break;
            }
        }
    }
    if to != BASELINE_ID && !approved {
        return Err(OntogenError::new(
            "Rollback requires a previously approved recipe or the built-in baseline.",
        ));
    }
    let r = required_text(reason, "Rollback reason", 4000)?;
    let res = record(
        db,
        "rollback",
        json!({
            "workflow": wf,
            "from": current,
            "to": to,
            "reason": r,
        }),
        operation_id,
    )?;
    if export {
        write_shared_active(db, workspace, None)?;
    }
    Ok(res)
}

pub fn cmd_export_active(
    db: &Connection,
    workspace: &Path,
    output: Option<&Path>,
) -> Result<Value> {
    write_shared_active(db, workspace, output)
}

pub fn cmd_import_active(
    db: &Connection,
    workspace: &Path,
    source: Option<&Path>,
    operation_id: Option<&str>,
) -> Result<Value> {
    if let Some(op_id) = validate_operation_id(operation_id)? {
        let mut stmt = db.prepare(
            "SELECT kind FROM events WHERE operation_id = ?1 AND kind != 'import'",
        )?;
        if let Some(row) = stmt.query([op_id])?.next()? {
            let k: String = row.get(0)?;
            return Err(OntogenError::new(format!(
                "Operation ID {op_id} was already used for '{k}', cannot reuse for 'import'."
            )));
        }
        let pattern = format!("{op_id}:%");
        let mut existing_stmt = db.prepare(
            "SELECT id, data FROM events WHERE kind = 'import' AND (operation_id = ?1 OR operation_id LIKE ?2) ORDER BY sequence",
        )?;
        let mut rows = existing_stmt.query(rusqlite::params![op_id, pattern])?;
        let mut replayed = Vec::new();
        while let Some(row) = rows.next()? {
            let r_id: String = row.get(0)?;
            let r_data: String = row.get(1)?;
            let mut obj: Map<String, Value> = serde_json::from_str(&r_data)?;
            obj.insert("id".into(), json!(r_id));
            replayed.push(Value::Object(obj));
        }
        if !replayed.is_empty() {
            return Ok(json!({
                "imported": replayed,
                "count": replayed.len(),
                "idempotent_replay": true,
            }));
        }
    }

    let src_path = source
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| workspace.join(".ontogen").join("active.json"));
    let raw = read_file_limited(&src_path, 262_144)?;
    let data: Value = serde_json::from_str(&raw)?;
    let workflows = data
        .get("workflows")
        .and_then(|x| x.as_object())
        .ok_or_else(|| OntogenError::new("Invalid active.json: missing 'workflows' object."))?;

    let mut keys: Vec<&String> = workflows.keys().collect();
    keys.sort();
    let mut imported = Vec::new();
    for wf in keys {
        validate_workflow(wf)?;
        let entry = &workflows[wf];
        let info = active_recipe_info(db, workspace, wf)?;
        let target_active = entry
            .get("active")
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new("Invalid active.json entry: missing 'active'."))?;
        if info.source == "registry" && info.active_id == target_active {
            continue;
        }
        let rec_text = required_text(
            entry.get("recipe").and_then(|x| x.as_str()).unwrap_or(""),
            "Imported recipe",
            16_000,
        )?;
        let op_str = operation_id.map(|id| format!("{id}:{wf}"));
        let mut import_payload = Map::new();
        import_payload.insert("workflow".into(), json!(wf));
        import_payload.insert("from".into(), json!(info.active_id));
        import_payload.insert("to".into(), json!(target_active));
        import_payload.insert(
            "source_revision".into(),
            json!(entry.get("revision").and_then(|x| x.as_str()).unwrap_or("")),
        );
        import_payload.insert(
            "applies_to".into(),
            entry.get("applies_to").cloned().unwrap_or_else(|| json!(["*"])),
        );
        import_payload.insert("recipe".into(), json!(rec_text));
        if let Some(chks) = entry.get("checks").and_then(|x| x.as_array()) {
            import_payload.insert("checks".into(), Value::Array(chks.clone()));
        }
        let ev = record(
            db,
            "import",
            Value::Object(import_payload),
            op_str.as_deref(),
        )?;
        imported.push(ev);
    }
    Ok(json!({
        "imported": imported,
        "count": imported.len(),
    }))
}

pub fn cmd_history(db: &Connection, workflow: Option<&str>, limit: usize) -> Result<Value> {
    let wf_filter = match workflow {
        Some(w) => Some(validate_workflow(w)?),
        None => None,
    };
    let mut out = Vec::new();
    let mut stmt =
        db.prepare("SELECT id, kind, recorded_at, data FROM events ORDER BY sequence DESC")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let item_id: String = row.get(0)?;
        let kind: String = row.get(1)?;
        let recorded_at: String = row.get(2)?;
        let raw: String = row.get(3)?;
        let parsed: Map<String, Value> = serde_json::from_str(&raw)?;
        if let Some(wf) = wf_filter {
            let row_wf = parsed
                .get("workflow")
                .and_then(|x| x.as_str())
                .unwrap_or(DEFAULT_WORKFLOW);
            if row_wf != wf {
                continue;
            }
        }
        let mut obj = parsed;
        obj.insert("id".into(), json!(item_id));
        obj.insert("kind".into(), json!(kind));
        obj.insert("recorded_at".into(), json!(recorded_at));
        out.push(Value::Object(obj));
        if out.len() >= limit {
            break;
        }
    }
    Ok(Value::Array(out))
}

pub fn check_ro_db_valid(db: &Connection) -> Result<bool> {
    check_schema_version_ro(db)?;
    has_events_table(db)
}
