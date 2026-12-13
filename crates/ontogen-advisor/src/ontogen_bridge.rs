use std::path::Path;

use ontogen_core::DEFAULT_WORKFLOW;
use ontogen_core::commands::{cmd_doctor, cmd_feedback, cmd_propose};
use ontogen_core::db::{open_ro_registry, open_rw_registry, snapshot_active_state};
use ontogen_core::mechanical::cmd_verify_mechanical;
use ontogen_core::recipe::active_recipe_info;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AdvisorError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OntogenStatusSummary {
    pub available: bool,
    pub schema_version: Option<i64>,
    pub doctor_ok: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OntogenVerificationReceipt {
    pub available: bool,
    pub workflow: String,
    pub decision: String,
    pub all_ok: bool,
    pub receipt_recorded: bool,
    pub raw: Option<Value>,
}

/// Inspect Ontogen state strictly read-only without creating `.ontogen/` or mutating `registry.sqlite3`.
pub fn inspect_ontogen(workspace_root: &Path) -> OntogenStatusSummary {
    let ontogen_dir = workspace_root.join(".ontogen");
    if !ontogen_dir.exists() {
        return OntogenStatusSummary {
            available: false,
            schema_version: None,
            doctor_ok: false,
            note: "Ontogen (.ontogen/) not initialized in workspace; verification receipts unavailable."
                .to_string(),
        };
    }

    let doctor_ok = cmd_doctor(workspace_root, "antigravity", DEFAULT_WORKFLOW).is_ok();
    let schema_version = match open_ro_registry(workspace_root) {
        Ok(conn) => conn
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .ok(),
        _ => None,
    };

    OntogenStatusSummary {
        available: true,
        schema_version,
        doctor_ok,
        note: "Ontogen inspected read-only via ontogen-core (?mode=ro).".to_string(),
    }
}

/// Run Ontogen mechanical verification (`ADR-009` default) and optionally record a receipt.
/// Degrades gracefully without creating `.ontogen/` when Ontogen is not initialized.
pub fn run_ontogen_verification(
    workspace_root: &Path,
    workflow: &str,
    changed: Option<&[String]>,
    record_receipt: bool,
) -> OntogenVerificationReceipt {
    if !workspace_root.join(".ontogen").exists() {
        return OntogenVerificationReceipt {
            available: false,
            workflow: workflow.to_string(),
            decision: "unavailable".to_string(),
            all_ok: false,
            receipt_recorded: false,
            raw: None,
        };
    }

    match cmd_verify_mechanical(workspace_root, workflow, changed, record_receipt) {
        Ok(val) => {
            let decision = val
                .get("decision")
                .and_then(|d| d.as_str())
                .unwrap_or("inconclusive")
                .to_string();
            let all_ok = val
                .get("all_mechanical_passed")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let receipt_recorded = record_receipt;
            OntogenVerificationReceipt {
                available: true,
                workflow: workflow.to_string(),
                decision,
                all_ok,
                receipt_recorded,
                raw: Some(val),
            }
        }
        Err(e) => OntogenVerificationReceipt {
            available: true,
            workflow: workflow.to_string(),
            decision: "error".to_string(),
            all_ok: false,
            receipt_recorded: false,
            raw: Some(json!({ "error": e.to_string() })),
        },
    }
}

/// Read-only snapshot of active Ontogen recipes (`?mode=ro`).
pub fn get_active_recipes(workspace_root: &Path, workflow: &str) -> Value {
    if !workspace_root.join(".ontogen").exists() {
        return json!({ "available": false, "workflow": workflow });
    }
    match snapshot_active_state(workspace_root, Some(workflow)) {
        Ok(val) => json!({ "available": true, "snapshot": val }),
        Err(e) => json!({ "available": false, "error": e.to_string() }),
    }
}

/// Propose a qualified candidate recipe to Ontogen (`ADR-003`: never auto-approves or rolls back).
pub fn propose_qualified_experience(
    workspace_root: &Path,
    workflow: &str,
    summary: &str,
    diagnosis: &str,
    recipe_path: &Path,
    applies_to: &[String],
    operation_id: Option<&str>,
) -> Result<Value> {
    if !workspace_root.join(".ontogen").exists() {
        return Err(AdvisorError::MissingWorkspace(
            "Ontogen (.ontogen/) is not initialized in this workspace".to_string(),
        ));
    }

    let db = open_rw_registry(workspace_root)
        .map_err(|e| AdvisorError::Io(std::io::Error::other(e.to_string())))?;

    let fb_op = operation_id.map(|id| format!("{id}-fb"));
    let fb = cmd_feedback(&db, workflow, "antigravity", summary, fb_op.as_deref())
        .map_err(|e| AdvisorError::Io(std::io::Error::other(e.to_string())))?;
    let feedback_id = fb
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AdvisorError::Io(std::io::Error::other("missing feedback id")))?;

    let info = active_recipe_info(&db, workspace_root, workflow)
        .map_err(|e| AdvisorError::Io(std::io::Error::other(e.to_string())))?;

    let cand_op = operation_id.map(|id| format!("{id}-cand"));
    let cand = cmd_propose(
        &db,
        workspace_root,
        workflow,
        &info.active_id,
        feedback_id,
        diagnosis,
        recipe_path,
        applies_to,
        false,
        cand_op.as_deref(),
    )
    .map_err(|e| AdvisorError::Io(std::io::Error::other(e.to_string())))?;

    Ok(json!({
        "feedback_id": feedback_id,
        "candidate": cand,
        "auto_approved": false,
        "approval_required_by": "user"
    }))
}
