pub mod commands;
pub mod db;
pub mod dispatcher;
pub mod envelope;
pub mod error;
pub mod eval_grade;
pub mod recipe;
pub mod sidecar;
pub mod slicer;
pub mod standalone_db;
pub mod ui_server;
pub mod verify;
pub mod workspace;

pub const VERSION: &str = "1.1.0";
pub const SCHEMA_VERSION: u32 = 2;
pub const DEFAULT_WORKFLOW: &str = "code-verification";
pub const BASELINE_ID: &str = "baseline-v1";
pub const BASELINE: &str = "Read the project's verification guidance and inspect the changed behavior.\nRun the documented checks relevant to the affected behavior.\nReport the commands run, their results, and any checks that could not be run.";
pub const MIN_CASES: usize = 3;
pub const MAX_CHECKLIST_ITEMS: usize = 15;
pub const SOFT_ITEM_WARN: usize = 8;
pub const SOFT_CHAR_WARN: usize = 2500;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{cmd_doctor, cmd_feedback};
    use crate::db::{backup_registry, ensure_schema, open_rw, restore_registry, snapshot_active_state};
    use crate::workspace::glob_matches;
    use tempfile::TempDir;

    #[test]
    fn test_glob_matches_parity() {
        assert!(glob_matches("app/models.py", "**/models.py"));
        assert!(glob_matches("migrations/001.sql", "migrations/**"));
        assert!(!glob_matches("README.md", "migrations/**"));
        assert!(glob_matches("anything/file.txt", "*"));
    }

    #[test]
    fn test_schema_v2_and_snapshot_and_backup_restore() {
        let tmp = TempDir::new().unwrap();
        let ws = tmp.path();
        let db_path = ws.join(".ontogen").join("registry.sqlite3");
        {
            let conn = open_rw(&db_path).unwrap();
            conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
            ensure_schema(&conn).unwrap();
            let fb1 = cmd_feedback(&conn, DEFAULT_WORKFLOW, "antigravity", "first", Some("op-1")).unwrap();
            let fb2 = cmd_feedback(&conn, DEFAULT_WORKFLOW, "antigravity", "dup", Some("op-1")).unwrap();
            assert_eq!(fb1["id"], fb2["id"]);
            assert_eq!(fb2["idempotent_replay"], true);
            conn.execute_batch("COMMIT;").unwrap();
        }

        let snap = snapshot_active_state(ws, None).unwrap();
        assert_eq!(snap["schema_version"], 2);
        assert_eq!(snap["active"], "baseline-v1");

        let bak_path = ws.join("bak.sqlite3");
        let bak = backup_registry(ws, &bak_path, false).unwrap();
        assert_eq!(bak["event_count"], 1);

        {
            let conn = open_rw(&db_path).unwrap();
            conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
            cmd_feedback(&conn, DEFAULT_WORKFLOW, "antigravity", "second", None).unwrap();
            conn.execute_batch("COMMIT;").unwrap();
        }
        assert_eq!(cmd_doctor(ws, "explicit", "antigravity").unwrap()["event_count"], 2);

        let res = restore_registry(ws, &bak_path, bak["sha256"].as_str(), false).unwrap();
        assert_eq!(res["event_count"], 1);
        assert_eq!(cmd_doctor(ws, "explicit", "antigravity").unwrap()["event_count"], 1);
    }

    #[test]
    fn test_slicer_and_span_validator() {
        use crate::slicer::{ArtifactInput, build_line_tagged_context, validate_verify_response};
        let arts = vec![
            ArtifactInput {
                label: "diff".into(),
                path: Some("a.rs".into()),
                content: "fn main() {\n    println!(\"ok\");\n}".into(),
            },
        ];
        let sliced = build_line_tagged_context(&arts, 4000);
        assert!(!sliced.context_overflow);
        assert!(sliced.valid_spans.contains("[F1:L0001]"));
        assert!(sliced.valid_spans.contains("[F1:L0003]"));

        let ok_json = r#"{"verdict":"supported","evidence_refs":["[F1:L0002]"],"explanation":"Verified.","next_check":"None"}"#;
        assert!(validate_verify_response(ok_json, &sliced.valid_spans, &sliced.file_line_counts).is_ok());

        let range_json = r#"{"verdict":"supported","evidence_refs":["[F1:L0001-L0003]"],"explanation":"Verified.","next_check":"None"}"#;
        assert!(validate_verify_response(range_json, &sliced.valid_spans, &sliced.file_line_counts).is_ok());

        let bad_line = r#"{"verdict":"supported","evidence_refs":["[F1:L0099]"],"explanation":"Bad.","next_check":"None"}"#;
        assert!(validate_verify_response(bad_line, &sliced.valid_spans, &sliced.file_line_counts).is_err());

        let empty_supported = r#"{"verdict":"supported","evidence_refs":[],"explanation":"No refs.","next_check":"None"}"#;
        assert!(validate_verify_response(empty_supported, &sliced.valid_spans, &sliced.file_line_counts).is_err());
    }

    #[test]
    fn test_standalone_blobs_and_memories() {
        use crate::standalone_db::{
            cmd_memory_list, cmd_memory_retire, cmd_remember, read_blob, select_active_memories,
            write_blob,
        };
        let tmp = TempDir::new().unwrap();
        let ws = tmp.path();

        let sha = write_blob(ws, b"hello ontogen").unwrap();
        assert_eq!(read_blob(ws, &sha).unwrap(), b"hello ontogen");

        let db_path = ws.join(".ontogen").join("registry.sqlite3");
        let fb_id: String;
        {
            let conn = open_rw(&db_path).unwrap();
            conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
            ensure_schema(&conn).unwrap();
            let fb = cmd_feedback(&conn, DEFAULT_WORKFLOW, "antigravity", "check fallback", None).unwrap();
            fb_id = fb["id"].as_str().unwrap().to_string();
            conn.execute_batch("COMMIT;").unwrap();
        }

        let m1 = cmd_remember(
            ws,
            &fb_id,
            "Always verify fallback logs.",
            DEFAULT_WORKFLOW,
            &["src/**".into()],
            Some("fallback-fam"),
            Some("op-mem-1"),
        ).unwrap();
        let m1_replay = cmd_remember(
            ws,
            &fb_id,
            "Always verify fallback logs.",
            DEFAULT_WORKFLOW,
            &["src/**".into()],
            Some("fallback-fam"),
            Some("op-mem-1"),
        ).unwrap();
        assert_eq!(m1["id"], m1_replay["id"]);
        assert_eq!(m1_replay["idempotent_replay"], true);

        let (sel, _) = select_active_memories(ws, DEFAULT_WORKFLOW, &["src/lib.rs".into()], 1000).unwrap();
        assert_eq!(sel.len(), 1);
        let (miss, _) = select_active_memories(ws, DEFAULT_WORKFLOW, &["README.md".into()], 1000).unwrap();
        assert_eq!(miss.len(), 0);

        cmd_memory_retire(ws, m1["id"].as_str().unwrap(), "superseded").unwrap();
        let list = cmd_memory_list(ws, None, false).unwrap();
        assert_eq!(list["count"], 0);
    }

    #[test]
    fn test_sidecar_loopback_validation() {
        use crate::sidecar::{VERIFY_GBNF_GRAMMAR, parse_loopback_port, verify_sidecar_manifest};
        assert!(!VERIFY_GBNF_GRAMMAR.is_empty());
        assert_eq!(parse_loopback_port("http://127.0.0.1:8080").unwrap(), 8080);
        assert!(parse_loopback_port("http://example.com:8080").is_err());

        let tmp = TempDir::new().unwrap();
        let sc = tmp.path().join("sidecar");
        std::fs::create_dir_all(sc.join("cpu")).unwrap();
        std::fs::create_dir_all(sc.join("models")).unwrap();
        let bin = sc.join("cpu").join("llama-server.exe");
        let model = sc.join("models").join("qwen2.5-coder-1.5b-instruct-q4_k_m.gguf");
        std::fs::write(&bin, b"bin").unwrap();
        std::fs::write(&model, b"mod").unwrap();
        let bin_sha = crate::db::file_sha256(&bin).unwrap();
        let mod_sha = crate::db::file_sha256(&model).unwrap();
        std::fs::write(
            sc.join("manifest.json"),
            format!(
                r#"{{"format_version":1,"assets":{{"cpu/llama-server.exe":{{"sha256":"{bin_sha}"}},"models/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf":{{"sha256":"{mod_sha}"}}}}}}"#
            ),
        ).unwrap();
        assert!(verify_sidecar_manifest(&bin, &model).is_ok());

        std::fs::write(&bin, b"tampered").unwrap();
        assert!(verify_sidecar_manifest(&bin, &model).is_err());
    }

    #[test]
    fn test_dataset_validation_and_leakage_rejection() {
        use crate::eval_grade::cmd_eval_validate_dataset;
        let tmp = TempDir::new().unwrap();
        let ho_path = tmp.path().join("ho.json");
        let ret_path = tmp.path().join("ret.json");

        let mut ho_cases = Vec::new();
        for i in 0..48 {
            let origin = if i < 30 { "external" } else { "kiki-ai" };
            ho_cases.push(serde_json::json!({
                "id": format!("ho-{i}"),
                "incident_family_id": format!("ho-fam-{}", i / 6),
                "repo_origin": origin,
                "expected_verdict": "supported",
            }));
        }
        let mut ret_cases = Vec::new();
        for i in 0..30 {
            ret_cases.push(serde_json::json!({
                "id": format!("ret-{i}"),
                "incident_family_id": format!("ret-fam-{}", i / 6),
                "repo_origin": "external",
                "expected_verdict": "contradicted",
            }));
        }
        std::fs::write(&ho_path, serde_json::json!({ "cases": ho_cases }).to_string()).unwrap();
        std::fs::write(&ret_path, serde_json::json!({ "cases": ret_cases }).to_string()).unwrap();
        let res = cmd_eval_validate_dataset(&ho_path, &ret_path).unwrap();
        assert_eq!(res["valid"], true);
        assert_eq!(res["family_leakage"], 0);

        // Leakage check: share a family across held-out and retention
        ret_cases[0]["incident_family_id"] = serde_json::json!("ho-fam-0");
        std::fs::write(&ret_path, serde_json::json!({ "cases": ret_cases }).to_string()).unwrap();
        assert!(cmd_eval_validate_dataset(&ho_path, &ret_path).is_err());
    }

    #[test]
    fn test_blinded_eval_prepare_grade_unblind_and_mcnemar_exact() {
        use crate::eval_grade::{
            cmd_eval_grade, cmd_eval_prepare_blind, cmd_eval_unblind, mcnemar_exact_two_sided,
        };
        assert!((mcnemar_exact_two_sided(6, 0) - 0.03125).abs() < 1e-9);

        let tmp = TempDir::new().unwrap();
        let ws = tmp.path();
        let suite_path = ws.join("suite.json");
        let a_path = ws.join("a.json");
        let b_path = ws.join("b.json");

        let mut cases = Vec::new();
        let mut a_map = serde_json::Map::new();
        let mut b_map = serde_json::Map::new();
        for i in 0..48 {
            let cid = format!("c-{i}");
            cases.push(serde_json::json!({
                "id": cid,
                "incident_family_id": format!("fam-{}", i / 6),
                "task": "t",
                "expected_verdict": "supported",
            }));
            a_map.insert(cid.clone(), serde_json::json!({"verdict": "a"}));
            b_map.insert(cid, serde_json::json!({"verdict": "b"}));
        }
        std::fs::write(&suite_path, serde_json::json!({ "cases": cases }).to_string()).unwrap();
        std::fs::write(&a_path, serde_json::Value::Object(a_map).to_string()).unwrap();
        std::fs::write(&b_path, serde_json::Value::Object(b_map).to_string()).unwrap();

        let pkt = cmd_eval_prepare_blind(ws, &suite_path, &a_path, &b_path, 42).unwrap();
        let sid = pkt["session_id"].as_str().unwrap().to_string();
        let blinded = pkt["blinded_cases"].as_array().unwrap();
        for (idx, item) in blinded.iter().enumerate() {
            let cid = item["case_id"].as_str().unwrap();
            let left_is_b = item["left"]["verdict"].as_str().unwrap() == "b";
            let (lp, rp) = if idx < 6 {
                // Arm B improves 6 cases
                (left_is_b, !left_is_b)
            } else {
                (true, true)
            };
            cmd_eval_grade(ws, &sid, cid, lp, rp, false, false, None).unwrap();
        }
        let unblind = cmd_eval_unblind(ws, &sid).unwrap();
        assert_eq!(unblind["b_improvements"], 6);
        assert_eq!(unblind["c_regressions"], 0);
        assert_eq!(unblind["gates"]["v1_release_pass"], true);
    }

    #[test]
    fn test_envelope_v2_parsing_and_validators() {
        use crate::envelope::{apply_declarative_validators, parse_recipe_envelope};
        use crate::slicer::{ArtifactInput, VerifyOutput, build_line_tagged_context};

        let bad_env = r#"{"format_version":2,"checklist_body":"1. Check.","validators":["exec_shell"]}"#;
        assert!(parse_recipe_envelope(bad_env).is_err());

        let good_env = r#"{"format_version":2,"workflow":"code-verification","applies_to":["*"],"checklist_body":"1. Check.","validators":["reject_supported_on_failed_log","require_changed_symbol_in_log","require_source_and_unit_grounding"]}"#;
        let env = parse_recipe_envelope(good_env).unwrap();
        assert_eq!(env.format_version, 2);

        let diff = "--- a/src/provider.rs\n+++ b/src/provider.rs\n+pub fn fallback_fetch() {}\n";
        let fail_log = "running 1 test\ntest provider::test_x ... FAILED\n";
        let sliced = build_line_tagged_context(&[
            ArtifactInput { label: "diff".into(), path: None, content: diff.into() },
            ArtifactInput { label: "log".into(), path: None, content: fail_log.into() },
        ], 4000);
        let out = VerifyOutput {
            verdict: "supported".into(),
            evidence_refs: vec!["[F1:L0003]".into()],
            explanation: "ok".into(),
            next_check: "None".into(),
        };
        let (fixed, adj) = apply_declarative_validators(&env, "code-verification", Some(diff), Some(fail_log), &sliced, out);
        assert_eq!(fixed.verdict, "contradicted");
        assert!(!adj.is_empty());

        let unrelated_log = "running 1 test\ntest health::test_ping ... ok\n";
        let sliced2 = build_line_tagged_context(&[
            ArtifactInput { label: "diff".into(), path: None, content: diff.into() },
            ArtifactInput { label: "log".into(), path: None, content: unrelated_log.into() },
        ], 4000);
        let out2 = VerifyOutput {
            verdict: "supported".into(),
            evidence_refs: vec!["[F1:L0003]".into()],
            explanation: "ok".into(),
            next_check: "None".into(),
        };
        let (fixed2, _) = apply_declarative_validators(&env, "code-verification", Some(diff), Some(unrelated_log), &sliced2, out2);
        assert_eq!(fixed2.verdict, "insufficient_evidence");

        // Context-line enclosing function name should match passing test
        let ctx_diff = "--- a/src/provider.rs\n+++ b/src/provider.rs\n@@ -12,4 +12,6 @@\n pub fn fallback_fetch(p: &str, s: &str) -> Result<String, u16> {\n+    call(p).or_else(|_| call(s))\n }\n";
        let pass_log = "running 1 test\ntest provider::tests::test_fallback_fetch_on_503 ... ok\n";
        let sliced3 = build_line_tagged_context(&[
            ArtifactInput { label: "diff".into(), path: None, content: ctx_diff.into() },
            ArtifactInput { label: "log".into(), path: None, content: pass_log.into() },
        ], 4000);
        let out3 = VerifyOutput {
            verdict: "supported".into(),
            evidence_refs: vec!["[F1:L0004]".into()],
            explanation: "ok".into(),
            next_check: "None".into(),
        };
        let (fixed3, _) = apply_declarative_validators(&env, "code-verification", Some(ctx_diff), Some(pass_log), &sliced3, out3);
        assert_eq!(fixed3.verdict, "supported");
    }

    #[test]
    fn test_foreground_priority_dispatcher() {
        use crate::dispatcher::{acquire_foreground_lease, is_foreground_active};
        let tmp = TempDir::new().unwrap();
        assert!(!is_foreground_active(tmp.path()));
        {
            let _lease = acquire_foreground_lease(tmp.path()).unwrap();
            assert!(is_foreground_active(tmp.path()));
        }
        assert!(!is_foreground_active(tmp.path()));
    }

    #[test]
    fn test_profile_routing_8gb_16gb_fallback() {
        use crate::sidecar::resolve_profile_model;
        assert!(resolve_profile_model("32gb", None).is_err());

        let tmp = TempDir::new().unwrap();
        let explicit = tmp.path().join("custom.gguf");
        std::fs::write(&explicit, b"gguf").unwrap();
        let res = resolve_profile_model("16gb", Some(&explicit)).unwrap();
        assert_eq!(res.effective, "16gb");
        assert!(res.fallback_note.is_none());
    }

    #[test]
    fn test_chat_threads_and_ui_routes() {
        use crate::standalone_db::{
            append_chat_message, create_chat_thread, delete_chat_thread, get_chat_messages,
            get_daily_usage_heatmap, list_chat_threads,
        };
        let tmp = TempDir::new().unwrap();
        let ws = tmp.path();
        let thr = create_chat_thread(ws, "UI Test Thread").unwrap();
        let tid = thr["id"].as_str().unwrap();
        assert_eq!(list_chat_threads(ws).unwrap().len(), 1);

        append_chat_message(ws, tid, "user", "hello", "chat", None).unwrap();
        let meta = serde_json::json!({ "usage": { "prompt_tokens": 100, "completion_tokens": 50, "total_tokens": 150 } });
        append_chat_message(ws, tid, "assistant", "hi there", "chat", Some(&meta)).unwrap();
        let msgs = get_chat_messages(ws, tid).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[1]["content"], "hi there");

        let hm = get_daily_usage_heatmap(ws, 84).unwrap();
        assert!(hm["today_tokens"].as_u64().unwrap() >= 150);
        assert!(hm["today_count"].as_u64().unwrap() >= 1);

        delete_chat_thread(ws, tid).unwrap();
        assert_eq!(list_chat_threads(ws).unwrap().len(), 0);
    }
}
