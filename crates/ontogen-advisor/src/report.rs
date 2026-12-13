use crate::AssessmentBundle;

pub fn render_markdown_report(bundle: &AssessmentBundle) -> String {
    let mut s = String::new();
    s.push_str("# Ontogen Advisor — Project Alignment Report\n\n");
    s.push_str(&format!("- **Workspace:** `{}`\n", bundle.discovery.root.display()));
    s.push_str(&format!(
        "- **Revision:** `{}` (Git: `{}`)\n",
        bundle.checkpoint.revision, bundle.discovery.is_git
    ));
    s.push_str(&format!("- **Coverage:** `{}`\n", bundle.checkpoint.coverage_mode));
    s.push_str(&format!("- **Languages:** `{}`\n", bundle.discovery.languages.join(", ")));
    s.push_str(&format!(
        "- **Specs Indexed:** `{}` (PRD: {}, TRD: {}, SDD: {}, Roadmap: {})\n",
        bundle.spec_index.entries.len(),
        bundle.pim.has_prd,
        bundle.pim.has_trd,
        bundle.pim.has_sdd,
        bundle.pim.has_roadmap
    ));
    s.push_str(&format!(
        "- **Spec Conflicts:** `{}` (Suppressed by exceptions: `{}`)\n",
        bundle.spec_conflicts.len(),
        bundle.suppressed_by_exceptions
    ));
    s.push_str(&format!("- **Ontogen:** {}\n\n", bundle.ontogen.note));

    s.push_str(&format!("## Findings ({})\n\n", bundle.findings.len()));
    if bundle.findings.is_empty() {
        s.push_str("No structural findings. Behavioral alignment was not assessed.\n");
    } else {
        for f in &bundle.findings {
            s.push_str(&format!(
                "- **[`{:?}` | `{}`]** `{}` — {}\n",
                f.priority, f.category, f.title, f.description
            ));
        }
    }
    s
}
