use std::path::Path;
use std::time::Instant;

use serde_json::{Value, json};

use ontogen_core::db::{file_sha256, snapshot_active_state};
use ontogen_core::error::Result;
use crate::sidecar::{
    ManagedSidecar, SidecarConfig, parse_loopback_port, resolve_sidecar_paths, run_completion,
};
use crate::slicer::{ArtifactInput, build_line_tagged_context, validate_verify_response};
use crate::standalone_db::{
    open_standalone_rw, record_run, register_model_revision, select_active_memories, write_blob,
};
use ontogen_core::workspace::read_file_limited;

#[allow(clippy::too_many_arguments)]
pub fn cmd_verify(
    workspace: &Path,
    workflow: &str,
    task_arg: &str,
    diff_path: Option<&Path>,
    log_path: Option<&Path>,
    file_paths: &[std::path::PathBuf],
    changed_paths: &[String],
    output_targets: &[String],
    model_arg: Option<&Path>,
    llama_bin_arg: Option<&Path>,
    server_url: Option<&str>,
    ctx_size: usize,
    max_tokens: usize,
    no_memory: bool,
    memory_override: Option<&str>,
    override_path: Option<&str>,
) -> Result<Value> {
    let t_total = Instant::now();

    // 1. Lock-free <5ms ?mode=ro snapshot before spawning llama.cpp (M-02)
    let snap = snapshot_active_state(workspace, Some(workflow))?;
    let recipe_id = snap["active"].as_str().unwrap_or("baseline-v1").to_string();
    let recipe_rev = snap["revision"].as_str().unwrap_or("baseline-v1").to_string();
    let recipe_text = snap["recipe"].as_str().unwrap_or("").to_string();

    // 2. Selective memory recall
    if no_memory && (memory_override.is_some() || override_path.is_some()) {
        return Err(ontogen_core::error::OntogenError::new("Memory override cannot be combined with no-memory."));
    }
    let target_paths = if output_targets.is_empty() {
        changed_paths
    } else {
        output_targets
    };
    let (memories, memory_conflicts) = if no_memory {
        (Vec::new(), Vec::new())
    } else {
        select_active_memories(workspace, workflow, changed_paths, target_paths, crate::standalone_db::CONTEXT_BUDGET_BYTES, memory_override, override_path)?
    };
    let mut seen = std::collections::BTreeSet::new();
    let memory_ids: Vec<String> = memories.iter().filter_map(|memory| {
        seen.insert(&memory.id).then(|| memory.id.clone())
    }).collect();
    let decision_targets: Vec<Value> = memories.iter().filter_map(|memory| {
        memory.target_path.as_ref().map(|path| json!({
            "memory_id": memory.id,
            "decision_key": memory.decision_key,
            "decision_value": memory.decision_value,
            "target_path": path,
        }))
    }).collect();

    // 3. Read task & artifacts
    let task_text = if let Some(p) = task_arg.strip_prefix('@') {
        read_file_limited(Path::new(p), 65_536)?
    } else {
        task_arg.to_string()
    };

    let mut artifacts = Vec::new();
    let diff_text = match diff_path {
        Some(p) => {
            let txt = read_file_limited(p, 262_144)?;
            artifacts.push(ArtifactInput {
                label: "diff".to_string(),
                path: Some(p.to_string_lossy().to_string()),
                content: txt.clone(),
            });
            Some(txt)
        }
        None => None,
    };
    let log_text = match log_path {
        Some(p) => {
            let txt = read_file_limited(p, 262_144)?;
            artifacts.push(ArtifactInput {
                label: "log".to_string(),
                path: Some(p.to_string_lossy().to_string()),
                content: txt.clone(),
            });
            Some(txt)
        }
        None => None,
    };
    for fp in file_paths {
        let txt = read_file_limited(fp, 262_144)?;
        artifacts.push(ArtifactInput {
            label: "file".to_string(),
            path: Some(fp.to_string_lossy().to_string()),
            content: txt,
        });
    }

    let char_budget = ctx_size.saturating_sub(max_tokens + 350).max(128) * 3 / 2;
    let sliced = build_line_tagged_context(&artifacts, char_budget);

    // 4. Build ChatML prompt
    let mem_block = if memories.is_empty() {
        String::from("None.")
    } else {
        memories
            .iter()
            .map(|memory| memory.context_line())
            .collect::<Vec<_>>()
            .join("\n")
    };

    let unresolved_conflict = memory_conflicts.iter()
        .any(|conflict| conflict["selected_for_task"].is_null());
    let memory_policy = if unresolved_conflict {
        "Some applicable memories disagree and were withheld. Apply each path-specific decision only to its named target. Continue checks that do not depend on the disputed guidance. Ask the owner before making the disputed decision."
    } else {
        "Apply each path-specific decision only to its named target. Use other applicable memories for the current task."
    };

    let prompt = format!(
        "<|im_start|>system\n\
You are Ontogen, an offline software verification assistant.\n\
Active recipe ({recipe_id}):\n{recipe_text}\n\n\
Scoped memories:\n{mem_block}\n\n\
Rules:\n\
1. Emit ONLY a JSON object with keys: verdict, evidence_refs, explanation, next_check.\n\
2. verdict must be \"supported\", \"insufficient_evidence\", or \"contradicted\".\n\
3. Every entry in evidence_refs MUST be an exact [F#:L####] tag from the artifacts below.\n\
4. {memory_policy}\n\
5. Never emit \"supported\" without at least one valid [F#:L####] citation.\n\
<|im_end|>\n\
<|im_start|>user\n\
Task: {task_text}\n\n\
Line-tagged artifacts:\n{}\n\
<|im_end|>\n\
<|im_start|>assistant\n",
        sliced.tagged_text
    );

    // 5. Resolve sidecar & run inference
    let (llama_bin, model_path) = resolve_sidecar_paths(llama_bin_arg, model_arg)?;
    let model_sha256 = file_sha256(&model_path)?;
    let model_bytes = std::fs::metadata(&model_path)?.len();
    let model_name = model_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "model.gguf".to_string());

    let mut managed: Option<ManagedSidecar> = None;
    let port = if let Some(url) = server_url {
        parse_loopback_port(url)?
    } else {
        let cfg = SidecarConfig {
            llama_bin,
            model_path: model_path.clone(),
            ctx_size,
            threads: 4,
            max_tokens,
            server_url: None,
        };
        let guard = ManagedSidecar::spawn(&cfg)?;
        let p = guard.port;
        managed = Some(guard);
        p
    };

    let mut raw_response = run_completion(port, &prompt, max_tokens)?;
    let mut retries = 0u32;
    let mut validated = validate_verify_response(&raw_response, &sliced.valid_spans, &sliced.file_line_counts);
    if let Err(ref err_msg) = validated {
        retries = 1;
        let retry_prompt = format!(
            "{prompt}{raw_response}<|im_end|>\n<|im_start|>user\n\
Your previous JSON failed span validation: {err_msg}\n\
Fix it using only exact [F#:L####] tags present in the artifacts.<|im_end|>\n<|im_start|>assistant\n"
        );
        raw_response = run_completion(port, &retry_prompt, max_tokens)?;
        validated = validate_verify_response(&raw_response, &sliced.valid_spans, &sliced.file_line_counts);
    }

    let peak_rss_mb = managed.as_ref().and_then(|m| m.sample_rss_mb());
    drop(managed);

    let wall_ms = t_total.elapsed().as_millis();

    // 6. Persist blobs and run record
    let task_blob = write_blob(workspace, task_text.as_bytes())?;
    let diff_blob = match &diff_text {
        Some(t) => Some(write_blob(workspace, t.as_bytes())?),
        None => None,
    };
    let log_blob = match &log_text {
        Some(t) => Some(write_blob(workspace, t.as_bytes())?),
        None => None,
    };
    let prompt_blob = write_blob(workspace, prompt.as_bytes())?;

    let (valid_spans, verdict, cited_refs, result_json) = match validated {
        Ok(out) => (
            true,
            out.verdict.clone(),
            out.evidence_refs.clone(),
            json!({
                "verdict": out.verdict,
                "evidence_refs": out.evidence_refs,
                "explanation": out.explanation,
                "next_check": out.next_check,
            }),
        ),
        Err(err_msg) => (
            false,
            "format_failure".to_string(),
            Vec::new(),
            json!({
                "verdict": "format_failure",
                "error": err_msg,
                "raw_response": raw_response,
            }),
        ),
    };

    let sdb = open_standalone_rw(workspace)?;
    register_model_revision(&sdb, &model_sha256, &model_name, &model_path, model_bytes)?;
    let run_id = record_run(
        &sdb,
        workflow,
        &model_sha256,
        &recipe_id,
        &recipe_rev,
        &memory_ids,
        &task_blob,
        diff_blob.as_deref(),
        log_blob.as_deref(),
        &prompt_blob,
        &serde_json::to_string(&result_json)?,
        &verdict,
        &cited_refs,
        valid_spans,
        sliced.context_overflow,
        peak_rss_mb,
        wall_ms,
    )?;

    Ok(json!({
        "run_id": run_id,
        "pinned": {
            "workflow": workflow,
            "recipe_id": recipe_id,
            "recipe_revision": recipe_rev,
            "model_name": model_name,
            "model_sha256": model_sha256,
            "memory_ids": memory_ids,
            "memory_override": memory_override,
            "memory_override_path": override_path,
            "decision_targets": decision_targets,
            "decision_target_source": if output_targets.is_empty() { "changed" } else { "output-target" },
            "snapshot_ms": snap["snapshot_ms"],
        },
        "result": result_json,
        "valid_spans": valid_spans,
        "retries": retries,
        "context_overflow": sliced.context_overflow,
        "coverage_summary": sliced.coverage_summary,
        "memory_conflicts": memory_conflicts,
        "peak_rss_mb": peak_rss_mb,
        "wall_ms": wall_ms,
    }))
}
