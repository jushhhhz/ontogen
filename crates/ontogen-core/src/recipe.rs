use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value, json};

use crate::error::{OntogenError, Result};
use crate::workspace::{read_file_limited, validate_workflow};
use crate::{BASELINE, BASELINE_ID, DEFAULT_WORKFLOW};

#[derive(Debug, Clone)]
pub struct ActiveRecipeInfo {
    pub active_id: String,
    pub revision_id: String,
    pub recipe: String,
    pub applies_to: Vec<String>,
    pub source: &'static str,
}

pub fn count_checklist_items(text: &str) -> usize {
    text.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            if trimmed.is_empty() {
                return false;
            }
            let bytes = trimmed.as_bytes();
            if matches!(bytes[0], b'-' | b'*' | b'+') {
                return bytes.len() > 1 && bytes[1].is_ascii_whitespace() && trimmed[2..].trim_start().len() > 0;
            }
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0 && digits < bytes.len() && matches!(bytes[digits], b'.' | b')') {
                let after = &trimmed[digits + 1..];
                return !after.is_empty() && after.as_bytes()[0].is_ascii_whitespace() && !after.trim().is_empty();
            }
            false
        })
        .count()
}

pub fn recipe_text(db: &Connection, recipe_id: &str) -> Result<String> {
    if recipe_id == BASELINE_ID {
        return Ok(BASELINE.to_string());
    }
    let row: Option<String> = db
        .query_row(
            "SELECT data FROM events WHERE id = ?1 AND kind = 'candidate'",
            [recipe_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(raw) = row {
        let v: Value = serde_json::from_str(&raw)?;
        if let Some(r) = v.get("recipe").and_then(|x| x.as_str()) {
            return Ok(r.to_string());
        }
    }
    let mut stmt = db.prepare("SELECT data FROM events WHERE kind = 'import' ORDER BY sequence DESC")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        let data: Value = serde_json::from_str(&raw)?;
        if data.get("to").and_then(|x| x.as_str()) == Some(recipe_id) {
            if let Some(r) = data.get("recipe").and_then(|x| x.as_str()) {
                return Ok(r.to_string());
            }
        }
    }
    Err(OntogenError::new(format!("Unknown candidate ID {recipe_id}.")))
}

fn json_string_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_else(|| vec!["*".to_string()])
}

pub fn recipe_applies_to(
    db: &Connection,
    recipe_id: &str,
    workspace: Option<&Path>,
    workflow: &str,
) -> Result<Vec<String>> {
    if recipe_id == BASELINE_ID {
        return Ok(vec!["*".to_string()]);
    }
    let row: Option<String> = db
        .query_row(
            "SELECT data FROM events WHERE id = ?1 AND kind = 'candidate'",
            [recipe_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(raw) = row {
        let v: Value = serde_json::from_str(&raw)?;
        return Ok(json_string_array(v.get("applies_to")));
    }
    let mut stmt = db.prepare("SELECT data FROM events WHERE kind = 'import' ORDER BY sequence DESC")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        let data: Value = serde_json::from_str(&raw)?;
        if data.get("to").and_then(|x| x.as_str()) == Some(recipe_id) {
            return Ok(json_string_array(data.get("applies_to")));
        }
    }
    if let Some(ws) = workspace {
        let shared = load_shared_active(ws)?;
        if let Some(entry) = shared
            .get("workflows")
            .and_then(|w| w.get(workflow))
        {
            if entry.get("active").and_then(|x| x.as_str()) == Some(recipe_id) {
                return Ok(json_string_array(entry.get("applies_to")));
            }
        }
    }
    Ok(vec!["*".to_string()])
}

pub fn load_shared_active(workspace: &Path) -> Result<Value> {
    let shared_file = workspace.join(".ontogen").join("active.json");
    if !shared_file.exists() {
        return Ok(json!({"format_version": 1, "workflows": {}}));
    }
    let raw = read_file_limited(&shared_file, 262_144)?;
    let data: Value = serde_json::from_str(&raw)?;
    if !data.is_object() || !data.get("workflows").is_some_and(|w| w.is_object()) {
        return Err(OntogenError::new("Invalid .ontogen/active.json format."));
    }
    Ok(data)
}

pub fn active_recipe_info(
    db: &Connection,
    workspace: &Path,
    workflow: &str,
) -> Result<ActiveRecipeInfo> {
    let mut stmt = db.prepare(
        "SELECT id, data FROM events WHERE kind IN ('approval', 'rollback', 'import') ORDER BY sequence DESC",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let item_id: String = row.get(0)?;
        let raw: String = row.get(1)?;
        let data: Value = serde_json::from_str(&raw)?;
        let row_wf = data
            .get("workflow")
            .and_then(|x| x.as_str())
            .unwrap_or(DEFAULT_WORKFLOW);
        if row_wf == workflow {
            let to_id = data
                .get("to")
                .and_then(|x| x.as_str())
                .ok_or_else(|| OntogenError::new("Corrupt event missing 'to' field."))?;
            if to_id == BASELINE_ID {
                return Ok(ActiveRecipeInfo {
                    active_id: BASELINE_ID.to_string(),
                    revision_id: item_id,
                    recipe: BASELINE.to_string(),
                    applies_to: vec!["*".to_string()],
                    source: "registry",
                });
            }
            let text = match data.get("recipe").and_then(|x| x.as_str()) {
                Some(r) => r.to_string(),
                None => recipe_text(db, to_id)?,
            };
            let applies_to = if data.get("applies_to").is_some() {
                json_string_array(data.get("applies_to"))
            } else {
                recipe_applies_to(db, to_id, Some(workspace), workflow)?
            };
            return Ok(ActiveRecipeInfo {
                active_id: to_id.to_string(),
                revision_id: item_id,
                recipe: text,
                applies_to,
                source: "registry",
            });
        }
    }

    let shared = load_shared_active(workspace)?;
    if let Some(entry) = shared.get("workflows").and_then(|w| w.get(workflow)) {
        let active = entry
            .get("active")
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new("Invalid .ontogen/active.json entry."))?;
        let revision = entry
            .get("revision")
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new("Invalid .ontogen/active.json entry."))?;
        let recipe = entry
            .get("recipe")
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new("Invalid .ontogen/active.json entry."))?;
        return Ok(ActiveRecipeInfo {
            active_id: active.to_string(),
            revision_id: revision.to_string(),
            recipe: recipe.to_string(),
            applies_to: json_string_array(entry.get("applies_to")),
            source: "shared_active",
        });
    }

    Ok(ActiveRecipeInfo {
        active_id: BASELINE_ID.to_string(),
        revision_id: BASELINE_ID.to_string(),
        recipe: BASELINE.to_string(),
        applies_to: vec!["*".to_string()],
        source: "builtin",
    })
}

pub fn active_recipe(
    db: &Connection,
    workspace: Option<&Path>,
    workflow: &str,
) -> Result<(String, String)> {
    let ws = match workspace {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir()?,
    };
    let info = active_recipe_info(db, &ws, workflow)?;
    Ok((info.active_id, info.revision_id))
}

pub fn known_workflows(db: &Connection, workspace: &Path) -> Result<Vec<String>> {
    let mut names = BTreeSet::new();
    names.insert(DEFAULT_WORKFLOW.to_string());
    let mut stmt = db.prepare("SELECT data FROM events")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(wf) = v.get("workflow").and_then(|x| x.as_str()) {
                if !wf.is_empty() {
                    names.insert(wf.to_string());
                }
            }
        }
    }
    let shared = load_shared_active(workspace)?;
    if let Some(obj) = shared.get("workflows").and_then(|w| w.as_object()) {
        for k in obj.keys() {
            names.insert(k.clone());
        }
    }
    Ok(names.into_iter().collect())
}

pub fn write_shared_active(
    db: &Connection,
    workspace: &Path,
    output_path: Option<&Path>,
) -> Result<Value> {
    use sha2::{Digest, Sha256};
    let mut workflows_map = Map::new();
    let mut keys = Vec::new();
    for wf in known_workflows(db, workspace)? {
        validate_workflow(&wf)?;
        let info = active_recipe_info(db, workspace, &wf)?;
        if info.source == "registry" && info.active_id != BASELINE_ID {
            keys.push(wf.clone());
            let mut wf_obj = Map::new();
            wf_obj.insert("active".into(), json!(info.active_id));
            wf_obj.insert("revision".into(), json!(info.revision_id));
            wf_obj.insert("applies_to".into(), json!(info.applies_to));
            wf_obj.insert("recipe".into(), json!(info.recipe));

            if let Ok(raw) = db.query_row(
                "SELECT data FROM events WHERE id = ?1 OR (kind = 'import' AND json_extract(data, '$.to') = ?1) ORDER BY sequence DESC LIMIT 1",
                [&info.active_id],
                |r| r.get::<_, String>(0),
            ) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    if let Some(arr) = v.get("checks").and_then(|c| c.as_array()) {
                        let mut exported_checks = Vec::new();
                        for chk in arr {
                            let cid = chk.get("id").and_then(|x| x.as_str()).unwrap_or("check");
                            let desc = chk.get("description").and_then(|x| x.as_str()).unwrap_or("");
                            if let Some(fr) = chk.get("forbid_regex") {
                                exported_checks.push(json!({
                                    "id": cid,
                                    "description": desc,
                                    "forbid_regex": fr,
                                }));
                            } else if let Some(cmd) = chk.get("command") {
                                let cmd_bytes = serde_json::to_vec(cmd).unwrap_or_default();
                                let digest: String = Sha256::digest(&cmd_bytes)
                                    .iter()
                                    .map(|b| format!("{b:02x}"))
                                    .collect();
                                exported_checks.push(json!({
                                    "id": cid,
                                    "description": desc,
                                    "kind": "command_ref",
                                    "sha256": digest,
                                }));
                            } else if chk.get("kind").and_then(|x| x.as_str()) == Some("command_ref") {
                                exported_checks.push(chk.clone());
                            }
                        }
                        if !exported_checks.is_empty() {
                            wf_obj.insert("checks".into(), Value::Array(exported_checks));
                        }
                    }
                }
            }

            workflows_map.insert(wf, Value::Object(wf_obj));
        }
    }
    let target = output_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| workspace.join(".ontogen").join("active.json"));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = json!({
        "format_version": 1,
        "workflows": workflows_map,
    });
    fs::write(&target, format!("{}\n", serde_json::to_string_pretty(&payload)?))?;
    Ok(json!({
        "path": target.to_string_lossy(),
        "workflows": keys,
    }))
}

pub fn unified_diff(from_label: &str, to_label: &str, old_text: &str, new_text: &str) -> String {
    if old_text == new_text {
        return String::new();
    }
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();
    let mut out = format!("--- {from_label}\n+++ {to_label}\n@@ -1,{} +1,{} @@\n", old_lines.len(), new_lines.len());
    let mut old_map: BTreeMap<&str, usize> = BTreeMap::new();
    for l in &old_lines {
        *old_map.entry(l).or_insert(0) += 1;
    }
    for l in &old_lines {
        if new_lines.contains(l) {
            out.push_str(&format!(" {l}\n"));
        } else {
            out.push_str(&format!("-{l}\n"));
        }
    }
    for l in &new_lines {
        if !old_lines.contains(l) {
            out.push_str(&format!("+{l}\n"));
        }
    }
    out
}
