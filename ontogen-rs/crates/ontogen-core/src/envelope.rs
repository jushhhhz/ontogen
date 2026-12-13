use std::collections::BTreeSet;

use serde_json::Value;

use crate::error::{OntogenError, Result};
use crate::slicer::{SlicedContext, VerifyOutput};
use crate::DEFAULT_WORKFLOW;

pub const ALLOWED_VALIDATORS: &[&str] = &[
    "reject_supported_on_failed_log",
    "require_changed_symbol_in_log",
    "require_source_and_unit_grounding",
];

#[derive(Debug, Clone)]
pub struct RecipeEnvelopeV2 {
    pub format_version: u32,
    pub workflow: String,
    pub applies_to: Vec<String>,
    pub checklist_body: String,
    pub context_budget: Option<usize>,
    pub validators: Vec<String>,
    pub compatible_models: Vec<String>,
}

pub fn parse_recipe_envelope(raw: &str) -> Result<RecipeEnvelopeV2> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let v: Value = serde_json::from_str(trimmed)
            .map_err(|e| OntogenError::new(format!("Invalid Recipe Envelope JSON: {e}")))?;
        let fv = v.get("format_version").and_then(|x| x.as_u64()).unwrap_or(1);
        if fv != 2 {
            return Err(OntogenError::new(format!(
                "Unsupported recipe envelope format_version {fv}; expected 2."
            )));
        }
        let body = v
            .get("checklist_body")
            .and_then(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| OntogenError::new("Envelope v2 requires non-empty 'checklist_body'."))?;

        let wf = v
            .get("workflow")
            .and_then(|x| x.as_str())
            .unwrap_or(DEFAULT_WORKFLOW)
            .to_string();

        let applies_to = v
            .get("applies_to")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_else(|| vec!["*".to_string()]);

        let context_budget = v
            .get("context_budget")
            .and_then(|x| x.as_u64())
            .map(|n| n as usize);

        let mut validators = Vec::new();
        if let Some(arr) = v.get("validators").and_then(|x| x.as_array()) {
            for item in arr {
                let name = item
                    .as_str()
                    .ok_or_else(|| OntogenError::new("Envelope v2 validators must be strings."))?;
                if !ALLOWED_VALIDATORS.contains(&name) {
                    return Err(OntogenError::new(format!(
                        "Unknown Envelope v2 validator '{name}'. Allowed: {}",
                        ALLOWED_VALIDATORS.join(", ")
                    )));
                }
                validators.push(name.to_string());
            }
        }

        let compatible_models = v
            .get("compatible_models")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        return Ok(RecipeEnvelopeV2 {
            format_version: 2,
            workflow: wf,
            applies_to,
            checklist_body: body,
            context_budget,
            validators,
            compatible_models,
        });
    }

    Ok(RecipeEnvelopeV2 {
        format_version: 1,
        workflow: DEFAULT_WORKFLOW.to_string(),
        applies_to: vec!["*".to_string()],
        checklist_body: raw.to_string(),
        context_budget: None,
        validators: Vec::new(),
        compatible_models: Vec::new(),
    })
}

fn find_first_matching_line(text: &str, patterns: &[&str]) -> Option<usize> {
    for (idx, line) in text.lines().enumerate() {
        if patterns.iter().any(|p| line.contains(p)) {
            return Some(idx + 1);
        }
    }
    None
}

fn extract_changed_symbols(diff_text: &str) -> BTreeSet<String> {
    let mut syms = BTreeSet::new();
    let stop = [
        "pub", "fn", "def", "export", "function", "async", "const", "let", "var", "return",
        "if", "else", "true", "false", "bool", "str", "String", "Result", "Option", "i32",
        "u16", "usize", "ALTER", "TABLE", "ADD", "COLUMN", "DROP", "INDEX", "EXISTS", "NOT",
        "NULL", "DEFAULT", "UPDATE", "SET", "WHERE", "PRAGMA", "ON", "OFF",
    ];
    for line in diff_text.lines() {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if line.starts_with('+') {
            for tok in line[1..].split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                if tok.len() >= 4 && !stop.contains(&tok) && tok.chars().any(|c| c.is_ascii_alphabetic()) {
                    syms.insert(tok.to_ascii_lowercase());
                }
            }
        } else if line.starts_with(' ') || line.starts_with("@@") {
            let words: Vec<&str> = line.split_whitespace().collect();
            for w in words.windows(2) {
                if matches!(w[0], "fn" | "def" | "function" | "class" | "struct" | "impl") {
                    let ident = w[1]
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .next()
                        .unwrap_or("");
                    if ident.len() >= 4 && !stop.contains(&ident) {
                        syms.insert(ident.to_ascii_lowercase());
                    }
                }
            }
        }
    }
    syms
}

pub fn apply_declarative_validators(
    envelope: &RecipeEnvelopeV2,
    workflow: &str,
    diff_text: Option<&str>,
    log_text: Option<&str>,
    sliced: &SlicedContext,
    mut out: VerifyOutput,
) -> (VerifyOutput, Vec<String>) {
    let mut adjustments = Vec::new();
    if envelope.validators.is_empty() {
        return (out, adjustments);
    }
    let log_str = log_text.unwrap_or("");
    let log_fid = if diff_text.is_some() { "F2" } else { "F1" };

    for val_name in &envelope.validators {
        match val_name.as_str() {
            "reject_supported_on_failed_log" => {
                if let Some(ln) = find_first_matching_line(
                    log_str,
                    &["FAILED", "FAIL:", "AssertionError", "assertion failed", "SQL error:"],
                ) {
                    if out.verdict == "supported" {
                        out.verdict = "contradicted".to_string();
                        let tag = format!("[{log_fid}:L{ln:04}]");
                        if sliced.valid_spans.contains(&tag) && !out.evidence_refs.contains(&tag) {
                            out.evidence_refs.push(tag);
                        }
                        adjustments.push(format!(
                            "reject_supported_on_failed_log: corrected 'supported' -> 'contradicted' at {log_fid}:L{ln:04}"
                        ));
                    }
                }
            }
            "require_changed_symbol_in_log" => {
                if workflow != "source-and-unit" && out.verdict == "supported" {
                    if let Some(diff_str) = diff_text {
                        let syms = extract_changed_symbols(diff_str);
                        if !syms.is_empty() {
                            let passing_lines: Vec<(usize, &str)> = log_str
                                .lines()
                                .enumerate()
                                .filter(|(_, l)| {
                                    l.contains("... ok")
                                        || l.contains("PASSED")
                                        || l.contains("PASS:")
                                        || l.contains("1 passed")
                                })
                                .collect();
                            let matched = passing_lines.iter().any(|(_, l)| {
                                let low = l.to_ascii_lowercase();
                                syms.iter().any(|s| low.contains(s))
                            });
                            if !matched {
                                out.verdict = "insufficient_evidence".to_string();
                                adjustments.push(
                                    "require_changed_symbol_in_log: no passing test in log matched changed diff symbols -> 'insufficient_evidence'".to_string()
                                );
                            }
                        }
                    }
                }
            }
            "require_source_and_unit_grounding" => {
                if workflow == "source-and-unit" {
                    if let Some(ln) = find_first_matching_line(log_str, &["FAIL:", "MISSING:"]) {
                        if out.verdict != "contradicted" {
                            out.verdict = "contradicted".to_string();
                            let tag = format!("[{log_fid}:L{ln:04}]");
                            if sliced.valid_spans.contains(&tag) && !out.evidence_refs.contains(&tag) {
                                out.evidence_refs.push(tag);
                            }
                            adjustments.push(format!(
                                "require_source_and_unit_grounding: audit failure at {log_fid}:L{ln:04} -> 'contradicted'"
                            ));
                        }
                    } else if let Some(ln) = find_first_matching_line(log_str, &["UNCHECKED:", "SKIPPED:"]) {
                        if out.verdict == "supported" {
                            out.verdict = "insufficient_evidence".to_string();
                            let tag = format!("[{log_fid}:L{ln:04}]");
                            if sliced.valid_spans.contains(&tag) && !out.evidence_refs.contains(&tag) {
                                out.evidence_refs.push(tag);
                            }
                            adjustments.push(format!(
                                "require_source_and_unit_grounding: audit unchecked/skipped at {log_fid}:L{ln:04} -> 'insufficient_evidence'"
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    (out, adjustments)
}
