use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::specs::SpecificationIndex;
use crate::{ADVISOR_SCHEMA_VERSION, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MilestoneEntry {
    pub id: String,
    pub title: String,
    pub status: String,
    pub source_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoadmapState {
    pub schema_version: String,
    pub milestones: Vec<MilestoneEntry>,
    pub active_milestone: Option<String>,
}

pub fn extract_roadmap_state(root: &Path, spec_index: &SpecificationIndex) -> Result<RoadmapState> {
    let mut milestones = Vec::new();
    for entry in &spec_index.entries {
        if entry.kind != "roadmap" {
            continue;
        }
        let full = root.join(&entry.path);
        if let Ok(text) = fs::read_to_string(&full) {
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("- [") || trimmed.starts_with("| **ADV-") || trimmed.starts_with("| ADV-") {
                    let status = if trimmed.contains("[x]") || trimmed.contains("Complete") {
                        "implemented_or_complete"
                    } else if trimmed.contains("In Progress") {
                        "in_progress"
                    } else {
                        "planned"
                    };
                    milestones.push(MilestoneEntry {
                        id: format!("ms-{}", milestones.len() + 1),
                        title: trimmed.chars().take(100).collect(),
                        status: status.to_string(),
                        source_path: entry.path.clone(),
                    });
                }
            }
        }
    }

    let active_milestone = milestones
        .iter()
        .find(|m| m.status == "in_progress")
        .map(|m| m.title.clone());

    Ok(RoadmapState {
        schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
        milestones,
        active_milestone,
    })
}
