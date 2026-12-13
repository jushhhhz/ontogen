use serde::{Deserialize, Serialize};

use crate::discovery::ProjectDiscovery;
use crate::specs::SpecificationIndex;
use crate::{ADVISOR_SCHEMA_VERSION, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PimSourceRef {
    pub path: String,
    pub kind: String,
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectIntentModel {
    pub schema_version: String,
    /// Derived index is never authoritative itself; consult original sources.
    pub authoritative: bool,
    pub project_root: String,
    pub languages: Vec<String>,
    pub spec_sources: Vec<PimSourceRef>,
    pub has_prd: bool,
    pub has_trd: bool,
    pub has_sdd: bool,
    pub has_roadmap: bool,
}

pub fn build_pim(discovery: &ProjectDiscovery, spec_index: &SpecificationIndex) -> Result<ProjectIntentModel> {
    let spec_sources: Vec<PimSourceRef> = spec_index
        .entries
        .iter()
        .map(|e| PimSourceRef {
            path: e.path.clone(),
            kind: e.kind.clone(),
            content_hash: e.content_hash.clone(),
        })
        .collect();

    Ok(ProjectIntentModel {
        schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
        authoritative: false,
        project_root: discovery.root.display().to_string(),
        languages: discovery.languages.clone(),
        has_prd: spec_index.entries.iter().any(|e| e.kind == "prd"),
        has_trd: spec_index.entries.iter().any(|e| e.kind == "trd"),
        has_sdd: spec_index.entries.iter().any(|e| e.kind == "sdd"),
        has_roadmap: spec_index.entries.iter().any(|e| e.kind == "roadmap"),
        spec_sources,
    })
}
