use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct ArtifactInput {
    pub label: String,
    pub path: Option<String>,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct SlicedContext {
    pub tagged_text: String,
    pub valid_spans: HashSet<String>,
    pub file_line_counts: BTreeMap<String, usize>,
    pub context_overflow: bool,
    pub coverage_summary: Vec<Value>,
}

#[derive(Debug, Clone)]
pub struct VerifyOutput {
    pub verdict: String,
    pub evidence_refs: Vec<String>,
    pub explanation: String,
    pub next_check: String,
}

fn format_line_tag(file_id: &str, line_num: usize) -> String {
    if line_num >= 10000 {
        format!("[{file_id}:L{line_num:05}]")
    } else {
        format!("[{file_id}:L{line_num:04}]")
    }
}

pub fn build_line_tagged_context(artifacts: &[ArtifactInput], max_chars: usize) -> SlicedContext {
    let mut valid_spans = HashSet::new();
    let mut file_line_counts = BTreeMap::new();
    let mut coverage_summary = Vec::new();
    let mut context_overflow = false;
    let mut tagged_sections = Vec::new();

    if artifacts.is_empty() {
        return SlicedContext {
            tagged_text: String::new(),
            valid_spans,
            file_line_counts,
            context_overflow,
            coverage_summary,
        };
    }

    let per_artifact_budget = (max_chars / artifacts.len().max(1)).max(400);

    for (idx, art) in artifacts.iter().enumerate() {
        let fid = format!("F{}", idx + 1);
        let lines: Vec<&str> = art.content.lines().collect();
        let total_lines = lines.len();
        file_line_counts.insert(fid.clone(), total_lines);

        let header = match &art.path {
            Some(p) => format!("=== {fid}: {} ({p}) ===", art.label),
            None => format!("=== {fid}: {} ===", art.label),
        };

        let mut section_lines = vec![header];
        let mut used_chars = 0usize;
        let mut head_end = 0usize;

        for (i, line) in lines.iter().enumerate() {
            let ln = i + 1;
            let tag = format_line_tag(&fid, ln);
            let formatted = format!("{tag} {line}");
            if used_chars + formatted.len() + 1 > per_artifact_budget && head_end > 0 {
                break;
            }
            used_chars += formatted.len() + 1;
            valid_spans.insert(tag);
            section_lines.push(formatted);
            head_end = ln;
        }

        if head_end < total_lines {
            context_overflow = true;
            let omitted_start = head_end + 1;
            section_lines.push(format!(
                "... [OMITTED {fid}:L{omitted_start:04}-L{total_lines:04} due to context budget] ..."
            ));
            coverage_summary.push(json!({
                "file_id": fid,
                "label": art.label,
                "included_lines": format!("1-{head_end}"),
                "omitted_lines": format!("{omitted_start}-{total_lines}"),
                "total_lines": total_lines,
            }));
        } else {
            coverage_summary.push(json!({
                "file_id": fid,
                "label": art.label,
                "included_lines": if total_lines == 0 { "0".to_string() } else { format!("1-{total_lines}") },
                "omitted_lines": Value::Null,
                "total_lines": total_lines,
            }));
        }

        tagged_sections.push(section_lines.join("\n"));
    }

    SlicedContext {
        tagged_text: tagged_sections.join("\n\n"),
        valid_spans,
        file_line_counts,
        context_overflow,
        coverage_summary,
    }
}

fn validate_single_span(
    span: &str,
    valid_spans: &HashSet<String>,
    file_line_counts: &BTreeMap<String, usize>,
) -> bool {
    if valid_spans.contains(span) {
        return true;
    }
    let inner = match span.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        Some(s) => s,
        None => return false,
    };
    let Some((fid, range_part)) = inner.split_once(':') else {
        return false;
    };
    let Some(&max_line) = file_line_counts.get(fid) else {
        return false;
    };
    if let Some((start_s, end_s)) = range_part.split_once('-') {
        let Some(s_num) = start_s.strip_prefix('L').and_then(|n| n.parse::<usize>().ok()) else {
            return false;
        };
        let Some(e_num) = end_s.strip_prefix('L').and_then(|n| n.parse::<usize>().ok()) else {
            return false;
        };
        return s_num >= 1
            && s_num <= e_num
            && e_num <= max_line
            && (s_num..=e_num).all(|n| valid_spans.contains(&format_line_tag(fid, n)));
    }
    false
}

pub fn validate_verify_response(
    raw: &str,
    valid_spans: &HashSet<String>,
    file_line_counts: &BTreeMap<String, usize>,
) -> Result<VerifyOutput, String> {
    let trimmed = raw.trim();
    let v: Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("Invalid JSON output: {e}"))?;
    let obj = v
        .as_object()
        .ok_or_else(|| "Output must be a JSON object.".to_string())?;

    let verdict = obj
        .get("verdict")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "Missing string field 'verdict'.".to_string())?;
    if !matches!(
        verdict,
        "supported" | "insufficient_evidence" | "contradicted"
    ) {
        return Err(format!("Invalid verdict '{verdict}'."));
    }

    let refs_arr = obj
        .get("evidence_refs")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "Missing array field 'evidence_refs'.".to_string())?;
    let mut evidence_refs = Vec::with_capacity(refs_arr.len());
    for item in refs_arr {
        let s = item
            .as_str()
            .ok_or_else(|| "Each evidence_ref must be a string.".to_string())?;
        if !validate_single_span(s, valid_spans, file_line_counts) {
            return Err(format!("Cited span '{s}' does not exist in supplied artifacts."));
        }
        evidence_refs.push(s.to_string());
    }

    if verdict == "supported" && evidence_refs.is_empty() {
        return Err("Verdict 'supported' requires at least one valid cited evidence_ref.".to_string());
    }

    let explanation = obj
        .get("explanation")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "Missing string field 'explanation'.".to_string())?
        .trim()
        .to_string();
    let next_check = obj
        .get("next_check")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "Missing string field 'next_check'.".to_string())?
        .trim()
        .to_string();

    Ok(VerifyOutput {
        verdict: verdict.to_string(),
        evidence_refs,
        explanation,
        next_check,
    })
}
