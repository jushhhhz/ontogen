//! Diagnostic only. Never call schema initialization or enforce eligibility here.
use ontogen_core::error::{OntogenError, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

pub(crate) fn open(dir: &Path, name: &str) -> Result<Option<(Connection, u32)>> {
    let path = dir.join(name);
    // SQLite can create shared-memory sidecars even for read-only WAL readers.
    // Require a quiescent rollback-mode image instead of silently ignoring a WAL.
    for suffix in ["-wal", "-shm", "-journal"] {
        if dir.join(format!("{name}{suffix}")).try_exists()? {
            return Err(OntogenError::new(format!(
                "{name}: sidecar present, inspection unavailable"
            )));
        }
    }
    if !path.try_exists()? {
        return Ok(None);
    }
    // Bytes 16-17 encode the page size. Bytes 18-19 are write/read versions.
    let mut header = [0; 20];
    File::open(&path)?.read_exact(&mut header)?;
    if header[18..20] != [1, 1] {
        return Err(OntogenError::new(format!(
            "{name}: WAL or unsupported file format"
        )));
    }
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.execute_batch(
        "PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; BEGIN DEFERRED",
    )?;
    let version: u32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > 2 {
        return Err(OntogenError::new(format!(
            "{name}: unsupported schema {version}"
        )));
    }
    if db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))? != "ok" {
        return Err(OntogenError::new(format!(
            "{name}: failed SQLite quick check"
        )));
    }
    Ok(Some((db, version)))
}

fn origin(registry: Option<&Connection>, source: &str, workflow: &str) -> Result<&'static str> {
    let Some(db) = registry else {
        return Ok("registry_missing");
    };
    let mut lookup = db.prepare_cached("SELECT kind, data FROM events WHERE id=?1")?;
    let event: Option<(String, String)> = lookup
        .query_row([source], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((kind, data)) = event else {
        return Ok("orphan_origin");
    };
    if kind != "feedback" {
        return Ok("wrong_event_kind");
    }
    let Ok(event) = serde_json::from_str::<Value>(&data) else {
        return Ok("invalid_feedback");
    };
    Ok(match event["workflow"].as_str() {
        Some(w) if !w.trim().is_empty() && w == workflow => "matching_legacy_origin",
        Some(w) if !w.trim().is_empty() => "workflow_mismatch",
        _ => "invalid_feedback",
    })
}

mod shadow;
pub use shadow::Context;

pub fn inspect(workspace: &Path) -> Result<Value> {
    report(workspace, None)
}

pub fn compare(workspace: &Path, context: Context<'_>) -> Result<Value> {
    ontogen_core::workspace::validate_workflow(context.workflow)?;
    report(workspace, Some(context))
}

fn report(workspace: &Path, context: Option<Context<'_>>) -> Result<Value> {
    let mut inventory = BTreeMap::new();
    let dir = workspace.join(".ontogen");
    let memories = open(&dir, "standalone.sqlite3")?;
    let registry = open(&dir, "registry.sqlite3")?;
    if let Some((db, _)) = &registry {
        db.prepare("SELECT kind,data FROM events WHERE id=?1")?;
    }
    let mut rows = Vec::new();
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut active = 0;
    let mut retired = 0;
    let mut flagged = 0;
    let mut assessments = BTreeMap::<&str, usize>::new();
    if let Some((db, _)) = &memories {
        let ops = db
            .prepare("SELECT * FROM memories LIMIT 0")?
            .column_names()
            .contains(&"operation_id");
        let duplicate = if ops {
            "operation_id IS NOT NULL AND operation_id IN
             (SELECT operation_id FROM memories WHERE operation_id IS NOT NULL GROUP BY operation_id HAVING count(*)>1)"
        } else {
            "0"
        };
        let mut stmt = db.prepare(&format!("SELECT id,workflow,source_correction_id,status,scope_globs_json,{duplicate} FROM memories ORDER BY id"))?;
        let mut cursor = stmt.query([])?;
        while let Some(row) = cursor.next()? {
            let id: String = row.get(0)?;
            let workflow: String = row.get(1)?;
            let source: String = row.get(2)?;
            let status: String = row.get(3)?;
            let scopes: String = row.get(4)?;
            let duplicate: bool = row.get(5)?;
            let matching = origin(registry.as_ref().map(|(db, _)| db), &source, &workflow)?;
            *counts.entry(matching).or_default() += 1;
            let mut issues = Vec::new();
            if matching != "matching_legacy_origin" {
                issues.push(matching);
            }
            if duplicate {
                issues.push("duplicate_operation_id");
            }
            if !matches!(serde_json::from_str::<Vec<String>>(&scopes), Ok(s) if !s.is_empty() && s.iter().all(|v| !v.trim().is_empty()))
            {
                issues.push("invalid_scope");
            }
            match status.as_str() {
                "retired" => retired += 1,
                "active" => active += 1,
                _ => issues.push("invalid_status"),
            }
            if !issues.is_empty() {
                flagged += 1;
            }
            let eligibility = shadow::Eligibility::classify(&status, matching, &issues);
            let assessment = eligibility.assessment();
            if context.is_some() && inventory.insert(id.clone(), eligibility).is_some() {
                return Err(OntogenError::new("Ambiguous memory identity"));
            }
            *assessments.entry(assessment).or_default() += 1;
            rows.push(
                json!({"memory_id":id,"stored_status":status,"origin":matching,
                "assessment":assessment,"issues":issues}),
            );
        }
    }
    let mut result = json!({"mode":"diagnostic_only","repairs":0,"eligibility_enforced":false,
        "standalone_schema":memories.as_ref().map(|(_,v)|v),
        "registry_schema":registry.as_ref().map(|(_,v)|v),
        "stored":rows.len(),"stored_active":active,"stored_retired":retired,
        "flagged":flagged,"assessments":assessments,"origins":counts,"memories":rows});
    if let Some(ctx) = context {
        result["comparison"] =
            shadow::compare(memories.as_ref().map(|(db, _)| db), &inventory, &ctx);
    }
    Ok(result)
}
