use std::path::Path;

use ontogen_core::DEFAULT_WORKFLOW;
use ontogen_core::commands::cmd_doctor;
use ontogen_core::db::open_ro_registry;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OntogenStatusSummary {
    pub available: bool,
    pub schema_version: Option<i64>,
    pub doctor_ok: bool,
    pub note: String,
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
