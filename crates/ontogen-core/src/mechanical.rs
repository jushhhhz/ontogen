use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use globset::Glob;
use regex::Regex;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::db::{open_ro_registry, open_rw_registry, record};
use crate::error::{OntogenError, Result};
use crate::recipe::{active_recipe_info, count_checklist_items, write_shared_active};
use crate::workspace::{path_matches_any, validate_workflow};
use crate::{BASELINE_ID, DEFAULT_WORKFLOW, SOFT_CHAR_WARN, SOFT_ITEM_WARN};

fn walk_files_matching(dir: &Path, root: &Path, matcher: &globset::GlobMatcher, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_symlink() { continue; }
        let p = entry.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if matches!(name, ".git" | ".ontogen" | "target" | "node_modules" | "__pycache__") {
                continue;
            }
            walk_files_matching(&p, root, matcher, out)?;
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                let norm = rel.to_string_lossy().replace('\\', "/");
                if matcher.is_match(&norm) {
                    out.push(p);
                }
            }
        }
    }
    Ok(())
}

pub fn run_mechanical_check(ws: &Path, check: &Value) -> Value {
    let cid = check.get("id").and_then(|x| x.as_str()).unwrap_or("check");
    let desc = check.get("description").and_then(|x| x.as_str()).unwrap_or("");
    let t0 = Instant::now();

    if let Some(fr) = check.get("forbid_regex").and_then(|x| x.as_object()) {
        let glob_pat = fr.get("glob").and_then(|x| x.as_str()).unwrap_or("**/*");
        let pat = fr.get("pattern").and_then(|x| x.as_str()).unwrap_or("");
        let Ok(glob) = Glob::new(&glob_pat.replace('\\', "/")) else {
            return json!({"id": cid, "description": desc, "passed": false, "elapsed_ms": 0, "detail": "Invalid glob"});
        };
        let Ok(re) = Regex::new(pat) else {
            return json!({"id": cid, "description": desc, "passed": false, "elapsed_ms": 0, "detail": "Invalid regex"});
        };
        let mut files = Vec::new();
        let incomplete = walk_files_matching(ws, ws, &glob.compile_matcher(), &mut files).is_err();
        let mut checked = 0;
        let mut hits = Vec::new();
        for f in &files {
            if let Ok(txt) = fs::read_to_string(f) {
                checked += 1;
                if re.is_match(&txt) {
                    let rel = f.strip_prefix(ws).unwrap_or(f).to_string_lossy().replace('\\', "/");
                    hits.push(rel);
                }
            }
        }
        let required = fr.get("require_files").and_then(Value::as_bool).unwrap_or(false);
        let decision = if !hits.is_empty() {
            "failed"
        } else if incomplete || checked != files.len() || (required && files.is_empty()) {
            "inconclusive"
        } else {
            "passed"
        };
        return json!({"id":cid,"description":desc,"passed":decision=="passed",
            "decision":decision,"matched":files.len(),"checked":checked,"walk_incomplete":incomplete,
            "hits":hits,"detail":format!("Checked {checked} of {} matched files", files.len()),
            "elapsed_ms":t0.elapsed().as_millis()});
    }

    if check.get("kind").and_then(|x| x.as_str()) == Some("command_ref") {
        use sha2::{Digest, Sha256};
        let sha = check.get("sha256").and_then(|x| x.as_str()).unwrap_or("");
        let trusted: Option<Value> = match cid {
            "python-unittest" => Some(json!(["py", "-3", "-m", "unittest", "discover", "-s", "tests"])),
            "cargo-test" => Some(json!(["cargo", "test"])),
            _ => None,
        };
        if let Some(cmd_arr) = trusted {
            let expected_sha: String = Sha256::digest(&serde_json::to_vec(&cmd_arr).unwrap_or_default())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if expected_sha == sha {
                let mut resolved = check.clone();
                resolved.as_object_mut().unwrap().remove("kind");
                resolved["command"] = cmd_arr;
                resolved["timeout_secs"] = json!(60);
                return run_mechanical_check(ws, &resolved);
            }
        }
        return json!({
            "id": cid,
            "description": desc,
            "passed": false,
            "decision": "inconclusive",
            "elapsed_ms": 0,
            "detail": "Unresolved or untrusted imported command check"
        });
    }

    if let Some(arr) = check.get("command").and_then(|x| x.as_array()) {
        if arr.is_empty() {
            return json!({"id": cid, "description": desc, "passed": false, "elapsed_ms": 0, "detail": "Empty command"});
        }
        let prog = arr[0].as_str().unwrap_or("");
        let timeout_s = check.get("timeout_secs").and_then(|x| x.as_u64()).unwrap_or(30);
        // Keep the stored preset and its export hash compatible with older registries.
        let (mut cmd, offset) = if cid == "python-unittest" && prog == "py"
            && arr.get(1).and_then(Value::as_str) == Some("-3")
        {
            match crate::python::command() {
                Ok(cmd) => (cmd, 2),
                Err(e) => return json!({"id":cid, "description":desc, "passed":false,
                    "decision":"failed", "detail":e.to_string(), "elapsed_ms":t0.elapsed().as_millis()}),
            }
        } else {
            (Command::new(prog), 1)
        };
        for a in &arr[offset..] {
            if let Some(s) = a.as_str() {
                cmd.arg(s);
            }
        }
        cmd.current_dir(ws).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return json!({"id": cid, "description": desc, "passed": false, "elapsed_ms": t0.elapsed().as_millis(), "detail": format!("Spawn error: {e}")});
            }
        };
        let limit = Duration::from_secs(timeout_s);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if t0.elapsed() >= limit => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return json!({"id": cid, "description": desc, "passed": false, "elapsed_ms": t0.elapsed().as_millis(), "detail": format!("Timeout > {timeout_s}s")});
                }
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    return json!({"id": cid, "description": desc, "passed": false, "elapsed_ms": t0.elapsed().as_millis(), "detail": e.to_string()});
                }
            }
        };
        let code = status.code().unwrap_or(-1);
        return json!({"id": cid, "description": desc, "passed": status.success(),
            "decision":if status.success() {"passed"} else {"failed"},
            "elapsed_ms": t0.elapsed().as_millis(), "detail": format!("exit={code}")});
    }

    json!({"id": cid, "description": desc, "passed": false, "elapsed_ms": 0, "detail": "Unsupported check type"})
}

fn active_checks_for_workflow(conn: &Connection, ws: &Path, wf: &str, active_id: &str) -> Vec<Value> {
    if let Ok(raw) = conn.query_row(
        "SELECT data FROM events WHERE id = ?1 OR (kind = 'import' AND json_extract(data, '$.to') = ?1) ORDER BY sequence DESC LIMIT 1",
        [active_id],
        |r| r.get::<_, String>(0),
    ) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(arr) = v.get("checks").and_then(|c| c.as_array()) {
                return arr.clone();
            }
        }
    }
    let active_json = ws.join(".ontogen").join("active.json");
    if let Ok(txt) = fs::read_to_string(active_json) {
        if let Ok(v) = serde_json::from_str::<Value>(&txt) {
            if let Some(arr) = v
                .get("workflows")
                .and_then(|w| w.get(wf))
                .and_then(|w| w.get("checks"))
                .and_then(|c| c.as_array())
            {
                return arr.clone();
            }
        }
    }
    Vec::new()
}

pub fn cmd_verify_mechanical(
    ws: &Path,
    workflow: &str,
    changed: Option<&[String]>,
    record_receipt: bool,
) -> Result<Value> {
    let wf = validate_workflow(workflow)?;
    let conn = open_ro_registry(ws)?;
    let info = active_recipe_info(&conn, ws, wf)?;
    let applicable = changed
        .map(|c| path_matches_any(c, &info.applies_to))
        .unwrap_or(true);
    let checks = active_checks_for_workflow(&conn, ws, wf, &info.active_id);
    let test_evidence = crate::review::guidance(ws, &conn, wf);
    drop(conn);

    let t0 = Instant::now();
    let mut results = Vec::new();
    if applicable {
        for chk in &checks {
            let mut result = run_mechanical_check(ws, chk);
            if result.get("decision").is_none() {
                result["decision"] = json!("inconclusive");
            }
            results.push(result);
        }
    }
    let decision = if !applicable { "not_applicable" }
        else if results.is_empty() { "unverified" }
        else if results.iter().any(|r| r["decision"] == "failed") { "failed" }
        else if results.iter().all(|r| r["decision"] == "passed") { "passed" }
        else { "inconclusive" };
    let all_ok = decision == "passed";
    let confidence = crate::review::confidence(decision,&test_evidence,&results);
    let elapsed_ms = t0.elapsed().as_millis() as u64;

    if record_receipt {
        let rw = open_rw_registry(ws)?;
        rw.execute_batch("BEGIN IMMEDIATE")?;
        record(
            &rw,
            "receipt",
            json!({
                "workflow": wf,
                "recipe_id": info.active_id,
                "revision": info.revision_id,
                "changed_files": changed.unwrap_or(&[]),
                "caught_defect": false,
                "applicable": applicable,
                "decision": decision,
                "configured_count": checks.len(),
                "attempted_count": results.len(),
                "outcomes": results.iter().map(|r| json!({"id":r["id"],"decision":r["decision"]})).collect::<Vec<_>>(),
                "mechanical_passed": all_ok,
                "elapsed_ms": elapsed_ms,
                "note": "verify",
            }),
            None,
        )?;
        rw.execute_batch("COMMIT")?;
    }

    Ok(json!({
        "workflow": wf,
        "active": info.active_id,
        "revision": info.revision_id,
        "applicable": applicable,
        "all_mechanical_passed": all_ok,
        "decision": decision,
        "mechanical_results": results,
        "behavioral_rubric": info.recipe,
        "test_evidence": test_evidence,
        "verification_confidence": confidence,
        "elapsed_ms": elapsed_ms,
    }))
}

pub fn cmd_verify_behavioral(ws: &Path, workflow: &str, changed: Option<&[String]>) -> Result<Value> {
    let wf = validate_workflow(workflow)?;
    let conn = open_ro_registry(ws)?;
    let info = active_recipe_info(&conn, ws, wf)?;
    let applicable = changed
        .map(|c| path_matches_any(c, &info.applies_to))
        .unwrap_or(true);
    Ok(json!({
        "workflow": wf,
        "active": info.active_id,
        "revision": info.revision_id,
        "applicable": applicable,
        "behavioral_rubric": info.recipe,
        "test_evidence": crate::review::guidance(ws,&conn,wf),
    }))
}

#[allow(clippy::too_many_arguments)]
pub fn cmd_record_run(
    ws: &Path,
    workflow: &str,
    recipe_id: Option<&str>,
    changed_files: &[String],
    caught_defect: bool,
    mechanical_passed: bool,
    elapsed_ms: u64,
    note: &str,
) -> Result<Value> {
    let wf = validate_workflow(workflow)?;
    let conn = open_rw_registry(ws)?;
    let info = active_recipe_info(&conn, ws, wf)?;
    let rid = recipe_id.unwrap_or(&info.active_id);
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let res = record(
        &conn,
        "receipt",
        json!({
            "workflow": wf,
            "recipe_id": rid,
            "revision": info.revision_id,
            "changed_files": changed_files,
            "caught_defect": caught_defect,
            "mechanical_passed": mechanical_passed,
            "elapsed_ms": elapsed_ms,
            "note": note,
        }),
        None,
    )?;
    conn.execute_batch("COMMIT")?;
    Ok(res)
}

pub fn cmd_telemetry(ws: &Path, workflow: Option<&str>) -> Result<Value> {
    let wf_filter = match workflow {
        Some(w) => Some(validate_workflow(w)?.to_string()),
        None => None,
    };
    let conn = open_ro_registry(ws)?;
    let mut stmt = conn.prepare("SELECT data FROM events WHERE kind = 'receipt' ORDER BY sequence")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;

    struct Agg {
        runs: usize,
        caught: usize,
        total_ms: u64,
    }
    let mut by_recipe: std::collections::BTreeMap<String, Agg> = std::collections::BTreeMap::new();
    for raw in rows.flatten() {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            let wf = v.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW);
            if let Some(ref f) = wf_filter {
                if wf != f {
                    continue;
                }
            }
            let rid = v.get("recipe_id").and_then(|x| x.as_str()).unwrap_or(BASELINE_ID).to_string();
            let caught = v.get("caught_defect").and_then(|x| x.as_bool()).unwrap_or(false);
            let ms = v.get("elapsed_ms").and_then(|x| x.as_u64()).unwrap_or(0);
            let entry = by_recipe.entry(rid).or_insert(Agg { runs: 0, caught: 0, total_ms: 0 });
            entry.runs += 1;
            if caught {
                entry.caught += 1;
            }
            entry.total_ms += ms;
        }
    }

    let mut recipes_out = Vec::new();
    let mut prune_candidates = Vec::new();
    for (rid, agg) in by_recipe {
        let text = conn
            .query_row("SELECT data FROM events WHERE id = ?1", [&rid], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.get("recipe").and_then(|x| x.as_str()).map(String::from))
            .unwrap_or_default();
        let chars = text.chars().count();
        let items = count_checklist_items(&text);
        let catch_rate = if agg.runs > 0 { (agg.caught as f64 / agg.runs as f64) * 100.0 } else { 0.0 };
        let avg_ms = if agg.runs > 0 { agg.total_ms / agg.runs as u64 } else { 0 };
        let signal_per_1k = if chars > 0 { (agg.caught as f64 / chars as f64) * 1000.0 } else { 0.0 };
        let bloat = items > SOFT_ITEM_WARN || chars > SOFT_CHAR_WARN;
        if (agg.runs >= 10 && agg.caught == 0) || bloat {
            prune_candidates.push(rid.clone());
        }
        recipes_out.push(json!({
            "recipe_id": rid,
            "total_runs": agg.runs,
            "defects_caught": agg.caught,
            "catch_rate_pct": (catch_rate * 10.0).round() / 10.0,
            "avg_elapsed_ms": avg_ms,
            "recipe_chars": chars,
            "checklist_items": items,
            "signal_per_1k_chars": (signal_per_1k * 100.0).round() / 100.0,
            "bloat_warning": bloat,
        }));
    }
    Ok(json!({ "recipes": recipes_out, "prune_candidates": prune_candidates }))
}

pub fn cmd_init(ws: &Path, preset: &str, export: bool) -> Result<Value> {
    let (wf, preset_id, applies_to, recipe, checks) = match preset {
        "python-persistence" => (
            "code-verification",
            "preset-python-persistence-v1",
            vec!["**/*.py"],
            "1. Pre/post regression distinction: Write targeted tests that fail before the fix and pass after.\n2. Cold-restart & replay durability: Verify checkpoint/snapshot + journal replay across a fresh service instance.\n3. Legacy schema compatibility: Test loading pre-change JSON/SQLite fixtures without KeyError.\n4. Cross-checkpoint idempotency: Verify duplicate op_id retries remain no-ops after restart.\n5. Run unittest discovery in tests with the available Python 3 interpreter.",
            vec![json!({"id": "python-unittest", "description": "Run Python unittest suite", "command": ["py", "-3", "-m", "unittest", "discover", "-s", "tests"], "timeout_secs": 30})],
        ),
        "appsec-cwe" => (
            "security-verification",
            "preset-appsec-cwe-v1",
            vec!["**/*.py", "**/*.rs", "**/*.ts"],
            "1. Adversarial negative-test distinction: Verify unauthorized inputs fail before and pass after hardening.\n2. Principal lifecycle: Verify suspended/revoked users' existing sessions and keys are denied immediately.\n3. Cross-tenant & sibling-prefix isolation: Test ../<tenant>_other/ traversal payloads (CWE-22) and tenant mismatch (CWE-639).\n4. Zero-secret storage & audit hygiene: Confirm no raw tokens, API keys, or secrets appear in audit logs or state files.",
            vec![json!({"id": "no-secret-in-audit", "description": "Forbid plaintext secret tokens in audit.jsonl", "forbid_regex": {"glob": "**/audit.jsonl", "pattern": "(bk_[A-Za-z0-9_-]{16,}|bst_[A-Za-z0-9_-]{16,}|SUPER_SECRET)"}})],
        ),
        "rust-workspace" => (
            "code-verification",
            "preset-rust-workspace-v1",
            vec!["**/*.rs", "Cargo.toml"],
            "1. Regression distinction: Add a unit/integration test reproducing the bug before fixing.\n2. Handle & transaction hygiene: Ensure SQLite/file handles close cleanly and writes are atomic.\n3. Run `cargo test` and verify zero compiler warnings.",
            vec![json!({"id": "cargo-test", "description": "Run cargo test", "command": ["cargo", "test"], "timeout_secs": 60})],
        ),
        _ => {
            return Err(OntogenError::new(format!(
                "Unknown preset '{preset}'. Choose: python-persistence, appsec-cwe, rust-workspace."
            )));
        }
    };

    let conn = open_rw_registry(ws)?;
    let cur = active_recipe_info(&conn, ws, wf)?;
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let ev = record(
        &conn,
        "import",
        json!({
            "workflow": wf,
            "from": cur.active_id,
            "to": preset_id,
            "preset": preset,
            "applies_to": applies_to,
            "checks": checks,
            "recipe": recipe,
        }),
        None,
    )?;
    conn.execute_batch("COMMIT")?;
    if export {
        let ro = open_ro_registry(ws)?;
        write_shared_active(&ro, ws, None)?;
    }
    Ok(ev)
}

pub fn cmd_suggest_globs(ws: &Path) -> Result<Value> {
    let out = Command::new("git")
        .args(["diff", "--name-only", "HEAD"])
        .current_dir(ws)
        .output();
    let mut files = Vec::new();
    if let Ok(o) = out {
        if o.status.success() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let t = line.trim();
                if !t.is_empty() {
                    files.push(t.replace('\\', "/"));
                }
            }
        }
    }
    let mut globs = BTreeSet::new();
    for f in &files {
        if let Some((dir, _)) = f.rsplit_once('/') {
            globs.insert(format!("{dir}/**"));
        } else {
            globs.insert(f.clone());
        }
    }
    Ok(json!({ "changed_files": files, "suggested_globs": globs.into_iter().collect::<Vec<_>>() }))
}

pub fn cmd_hook_stop(stdin_json: &str) -> Value {
    let Ok(payload) = serde_json::from_str::<Value>(stdin_json) else {
        return json!({});
    };
    if payload.get("continuationActive").and_then(|x| x.as_bool()).unwrap_or(false) {
        return json!({});
    }
    let ws_str = payload
        .get("workspacePaths")
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_str())
        .or_else(|| payload.get("cwd").and_then(|x| x.as_str()));
    let Some(ws_str) = ws_str else {
        return json!({});
    };
    let ws = Path::new(ws_str);
    if !ws.join(".ontogen").is_dir() {
        return json!({});
    }
    let cfg_file = ws.join(".ontogen").join("hook-config.json");
    let enforce = cfg_file
        .exists()
        .then(|| fs::read_to_string(&cfg_file).ok())
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("enforce_verify_on_stop").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    if !enforce {
        return json!({});
    }
    match cmd_verify_mechanical(ws, DEFAULT_WORKFLOW, None, false) {
        Ok(res) if res["decision"] == "failed" => {
            json!({
                "decision": "continue",
                "reason": format!("Ontogen mechanical verification failed: {}", res["mechanical_results"])
            })
        }
        _ => json!({}),
    }
}
