use ontogen_core::commands::{
    cmd_approve, cmd_doctor, cmd_export_active, cmd_feedback, cmd_history, cmd_propose,
    cmd_review, cmd_rollback, cmd_run_eval, cmd_status,
};
use ontogen_core::db::{open_ro_registry, open_rw_registry};
use ontogen_core::mechanical::{cmd_init, cmd_record_run, cmd_suggest_globs, cmd_telemetry, cmd_verify_mechanical};
use ontogen_core::workspace::resolve_workspace;
use ontogen_core::{DEFAULT_WORKFLOW, VERSION};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::path::Path;

const REVIEW_APP_URI: &str = "ui://ontogen/review.html";
const REVIEW_APP_HTML: &str = include_str!("../ui/dist/review.html");

pub fn handle_rpc_line(line: &str) -> Option<Value> {
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") }
            }));
        }
    };
    let id = req.get("id").cloned()?;
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {}, "resources": {} },
            "serverInfo": { "name": "ontogen-core", "version": VERSION }
        })),
        "ping" => Ok(json!({})),
        "resources/list" => Ok(json!({
            "resources": [{
                "uri": REVIEW_APP_URI,
                "name": "Ontogen Review UI",
                "mimeType": "text/html;profile=mcp-app",
                "_meta": { "ui": { "prefersBorder": false } }
            }]
        })),
        "resources/read" => {
            let uri = params.get("uri").and_then(|u| u.as_str()).unwrap_or("");
            if uri == REVIEW_APP_URI {
                Ok(json!({
                    "contents": [{
                        "uri": REVIEW_APP_URI,
                        "mimeType": "text/html;profile=mcp-app",
                        "text": REVIEW_APP_HTML
                    }]
                }))
            } else {
                Err((-32602, format!("Unknown resource URI: {uri}")))
            }
        }
        "tools/list" => Ok(tools_list()),
        "tools/call" => Ok(dispatch_tool_call(&params)),
        _ => Err((-32601, format!("Method not found: {method}"))),
    };

    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err((code, msg)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }),
    })
}

fn tools_list() -> Value {
    json!({
        "tools": [
            {
                "name": "ontogen_status",
                "description": "Show the active verification recipe and revision for a workspace.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string", "default": DEFAULT_WORKFLOW },
                        "all_workflows": { "type": "boolean", "default": false },
                        "changed": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            {
                "name": "ontogen_doctor",
                "description": "Run read-only workspace and SQLite registry diagnostics without creating .ontogen/.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "host": { "type": "string", "default": "antigravity" }
                    }
                }
            },
            {
                "name": "ontogen_feedback",
                "description": "Record an authorized, sanitized workflow feedback summary.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string", "default": DEFAULT_WORKFLOW },
                        "host": { "type": "string", "default": "antigravity" },
                        "summary": { "type": "string" }
                    },
                    "required": ["summary"]
                }
            },
            {
                "name": "ontogen_propose",
                "description": "Register an immutable candidate recipe improvement (<=15 checklist items).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string", "default": DEFAULT_WORKFLOW },
                        "baseline": { "type": "string" },
                        "feedback": { "type": "string" },
                        "diagnosis": { "type": "string" },
                        "recipe_text": { "type": "string" },
                        "applies_to": { "type": "array", "items": { "type": "string" } },
                        "allow_long": { "type": "boolean", "default": false }
                    },
                    "required": ["baseline", "feedback", "diagnosis", "recipe_text"]
                }
            },
            {
                "name": "ontogen_review",
                "description": "Inspect a candidate recipe, unified diff, anti-bloat metrics, and paired evaluations.",
                "_meta": { "ui": { "resourceUri": REVIEW_APP_URI } },
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "candidate": { "type": "string" }
                    },
                    "required": ["candidate"]
                }
            },
            {
                "name": "ontogen_history",
                "description": "List recent Ontogen registry events, newest first.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string" },
                        "limit": { "type": "integer", "default": 20 }
                    }
                }
            },
            {
                "name": "ontogen_export_active",
                "description": "Export approved active recipes to .ontogen/active.json for git sharing.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" }
                    }
                }
            },
            {
                "name": "ontogen_verify",
                "description": "Execute mechanical checks on the active recipe and return the behavioral rubric.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string", "default": DEFAULT_WORKFLOW },
                        "changed": { "type": "array", "items": { "type": "string" } },
                        "record_receipt": { "type": "boolean", "default": true }
                    }
                }
            },
            {
                "name": "ontogen_record_run",
                "description": "Record a verification receipt for efficacy telemetry.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string", "default": DEFAULT_WORKFLOW },
                        "recipe_id": { "type": "string" },
                        "changed": { "type": "array", "items": { "type": "string" } },
                        "caught_defect": { "type": "boolean", "default": false },
                        "mechanical_passed": { "type": "boolean", "default": true },
                        "elapsed_ms": { "type": "integer", "default": 0 },
                        "note": { "type": "string", "default": "" }
                    }
                }
            },
            {
                "name": "ontogen_telemetry",
                "description": "Show live recipe efficacy telemetry and prune candidates.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string" }
                    }
                }
            },
            {
                "name": "ontogen_init",
                "description": "Initialize a workspace with a starter preset (python-persistence, appsec-cwe, rust-workspace).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "preset": { "type": "string" },
                        "export": { "type": "boolean", "default": true }
                    },
                    "required": ["preset"]
                }
            },
            {
                "name": "ontogen_suggest_globs",
                "description": "Suggest --applies-to globs from git diff --name-only HEAD.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" }
                    }
                }
            },
            {
                "name": "ontogen_run_eval",
                "description": "Execute a paired blind suite evaluation against baseline and candidate directories.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "candidate": { "type": "string" },
                        "suite": { "type": "string" },
                        "baseline_dir": { "type": "string" },
                        "candidate_dir": { "type": "string" },
                        "host": { "type": "string", "default": "antigravity" },
                        "timeout": { "type": "integer", "default": 30 },
                        "setup": { "type": "string", "default": "Automated isolated paired suite run" }
                    },
                    "required": ["candidate", "suite", "baseline_dir", "candidate_dir"]
                }
            },
            {
                "name": "ontogen_app_approve",
                "description": "App-only: approve a qualified candidate from the Ontogen Review UI.",
                "_meta": { "ui": { "resourceUri": REVIEW_APP_URI, "visibility": ["app"] } },
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "candidate": { "type": "string" },
                        "evaluation": { "type": "string" },
                        "export": { "type": "boolean", "default": true }
                    },
                    "required": ["candidate", "evaluation"]
                }
            },
            {
                "name": "ontogen_app_rollback",
                "description": "App-only: roll back an active recipe from the Ontogen Review UI.",
                "_meta": { "ui": { "resourceUri": REVIEW_APP_URI, "visibility": ["app"] } },
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "workflow": { "type": "string", "default": DEFAULT_WORKFLOW },
                        "revision": { "type": "string" },
                        "to": { "type": "string" },
                        "reason": { "type": "string" },
                        "export": { "type": "boolean", "default": true }
                    },
                    "required": ["revision", "to", "reason"]
                }
            }
        ]
    })
}

fn dispatch_tool_call(params: &Value) -> Value {
    let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let ws_arg = args.get("workspace").and_then(|w| w.as_str()).map(Path::new);
    let resolved = resolve_workspace(ws_arg);

    let out: Result<Value, String> = match resolved {
        Err(e) => Err(e.to_string()),
        Ok((ws, source)) => match name {
            "ontogen_status" => {
                let wf = args.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW);
                let all_wf = args.get("all_workflows").and_then(|x| x.as_bool()).unwrap_or(false);
                let changed: Option<Vec<String>> = args
                    .get("changed")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect());
                open_ro_registry(&ws)
                    .and_then(|conn| cmd_status(&conn, &ws, wf, all_wf, changed.as_deref()))
                    .map_err(|e| e.to_string())
            }
            "ontogen_doctor" => {
                let host = args.get("host").and_then(|x| x.as_str()).unwrap_or("antigravity");
                cmd_doctor(&ws, source, host).map_err(|e| e.to_string())
            }
            "ontogen_feedback" => {
                let wf = args.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW);
                let host = args.get("host").and_then(|x| x.as_str()).unwrap_or("antigravity");
                let summary = args.get("summary").and_then(|x| x.as_str()).unwrap_or("");
                open_rw_registry(&ws)
                    .and_then(|conn| {
                        conn.execute_batch("BEGIN IMMEDIATE")?;
                        let r = cmd_feedback(&conn, wf, host, summary, None)?;
                        conn.execute_batch("COMMIT")?;
                        Ok(r)
                    })
                    .map_err(|e| e.to_string())
            }
            "ontogen_propose" => {
                let wf = args.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW);
                let baseline = args.get("baseline").and_then(|x| x.as_str()).unwrap_or("");
                let feedback = args.get("feedback").and_then(|x| x.as_str()).unwrap_or("");
                let diagnosis = args.get("diagnosis").and_then(|x| x.as_str()).unwrap_or("");
                let recipe_text = args.get("recipe_text").and_then(|x| x.as_str()).unwrap_or("");
                let applies_to: Vec<String> = args
                    .get("applies_to")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                    .filter(|v: &Vec<String>| !v.is_empty())
                    .unwrap_or_else(|| vec!["*".to_string()]);
                let allow_long = args.get("allow_long").and_then(|x| x.as_bool()).unwrap_or(false);
                open_rw_registry(&ws)
                    .and_then(|conn| {
                        conn.execute_batch("BEGIN IMMEDIATE")?;
                        let tmp_dir = std::env::temp_dir().join(format!("ontogen-mcp-propose-{}.md", std::process::id()));
                        let _ = std::fs::write(&tmp_dir, recipe_text);
                        let r = cmd_propose(&conn, &ws, wf, baseline, feedback, diagnosis, &tmp_dir, &applies_to, allow_long, None);
                        let _ = std::fs::remove_file(&tmp_dir);
                        let r = r?;
                        conn.execute_batch("COMMIT")?;
                        Ok(r)
                    })
                    .map_err(|e| e.to_string())
            }
            "ontogen_review" => {
                let cand = args.get("candidate").and_then(|x| x.as_str()).unwrap_or("");
                open_ro_registry(&ws)
                    .and_then(|conn| cmd_review(&conn, &ws, cand))
                    .map_err(|e| e.to_string())
            }
            "ontogen_history" => {
                let wf = args.get("workflow").and_then(|x| x.as_str());
                let limit = args.get("limit").and_then(|x| x.as_u64()).unwrap_or(20) as usize;
                open_ro_registry(&ws)
                    .and_then(|conn| cmd_history(&conn, wf, limit))
                    .map_err(|e| e.to_string())
            }
            "ontogen_export_active" => open_ro_registry(&ws)
                .and_then(|conn| cmd_export_active(&conn, &ws, None))
                .map_err(|e| e.to_string()),
            "ontogen_verify" => {
                let wf = args.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW);
                let changed: Option<Vec<String>> = args
                    .get("changed")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect());
                let record_receipt = args.get("record_receipt").and_then(|x| x.as_bool()).unwrap_or(true);
                cmd_verify_mechanical(&ws, wf, changed.as_deref(), record_receipt).map_err(|e| e.to_string())
            }
            "ontogen_record_run" => {
                let wf = args.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW);
                let rid = args.get("recipe_id").and_then(|x| x.as_str());
                let changed: Vec<String> = args
                    .get("changed")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                let caught = args.get("caught_defect").and_then(|x| x.as_bool()).unwrap_or(false);
                let passed = args.get("mechanical_passed").and_then(|x| x.as_bool()).unwrap_or(true);
                let elapsed = args.get("elapsed_ms").and_then(|x| x.as_u64()).unwrap_or(0);
                let note = args.get("note").and_then(|x| x.as_str()).unwrap_or("");
                cmd_record_run(&ws, wf, rid, &changed, caught, passed, elapsed, note).map_err(|e| e.to_string())
            }
            "ontogen_telemetry" => {
                let wf = args.get("workflow").and_then(|x| x.as_str());
                cmd_telemetry(&ws, wf).map_err(|e| e.to_string())
            }
            "ontogen_init" => {
                let preset = args.get("preset").and_then(|x| x.as_str()).unwrap_or("");
                let export = args.get("export").and_then(|x| x.as_bool()).unwrap_or(true);
                cmd_init(&ws, preset, export).map_err(|e| e.to_string())
            }
            "ontogen_suggest_globs" => cmd_suggest_globs(&ws).map_err(|e| e.to_string()),
            "ontogen_run_eval" => {
                let cand = args.get("candidate").and_then(|x| x.as_str()).unwrap_or("");
                let suite = args.get("suite").and_then(|x| x.as_str()).unwrap_or("");
                let bdir = Path::new(args.get("baseline_dir").and_then(|x| x.as_str()).unwrap_or(""));
                let cdir = Path::new(args.get("candidate_dir").and_then(|x| x.as_str()).unwrap_or(""));
                let host = args.get("host").and_then(|x| x.as_str()).unwrap_or("antigravity");
                let timeout = args.get("timeout").and_then(|x| x.as_u64()).unwrap_or(30);
                let setup = args.get("setup").and_then(|x| x.as_str()).unwrap_or("Automated isolated paired suite run");
                open_rw_registry(&ws)
                    .and_then(|conn| {
                        conn.execute_batch("BEGIN IMMEDIATE")?;
                        let r = cmd_run_eval(&conn, cand, suite, bdir, cdir, host, timeout, setup, None)?;
                        conn.execute_batch("COMMIT")?;
                        Ok(r)
                    })
                    .map_err(|e| e.to_string())
            }
            "ontogen_app_approve" => {
                let cand = args.get("candidate").and_then(|x| x.as_str()).unwrap_or("");
                let eval = args.get("evaluation").and_then(|x| x.as_str()).unwrap_or("");
                let export = args.get("export").and_then(|x| x.as_bool()).unwrap_or(true);
                open_rw_registry(&ws)
                    .and_then(|conn| {
                        conn.execute_batch("BEGIN IMMEDIATE")?;
                        let r = cmd_approve(&conn, &ws, cand, eval, export, None)?;
                        conn.execute_batch("COMMIT")?;
                        Ok(r)
                    })
                    .map_err(|e| e.to_string())
            }
            "ontogen_app_rollback" => {
                let wf = args.get("workflow").and_then(|x| x.as_str()).unwrap_or(DEFAULT_WORKFLOW);
                let rev = args.get("revision").and_then(|x| x.as_str()).unwrap_or("");
                let to = args.get("to").and_then(|x| x.as_str()).unwrap_or("");
                let reason = args.get("reason").and_then(|x| x.as_str()).unwrap_or("");
                let export = args.get("export").and_then(|x| x.as_bool()).unwrap_or(true);
                open_rw_registry(&ws)
                    .and_then(|conn| {
                        conn.execute_batch("BEGIN IMMEDIATE")?;
                        let r = cmd_rollback(&conn, &ws, wf, rev, to, reason, export, None)?;
                        conn.execute_batch("COMMIT")?;
                        Ok(r)
                    })
                    .map_err(|e| e.to_string())
            }
            _ => Err(format!("Unknown tool: {name}")),
        },
    };

    match out {
        Ok(val) => {
            let txt = serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".to_string());
            json!({
                "content": [{ "type": "text", "text": txt }],
                "structuredContent": val
            })
        }
        Err(e) => json!({
            "isError": true,
            "content": [{ "type": "text", "text": e }]
        }),
    }
}

pub fn serve_stdio() -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_rpc_line(trimmed) {
            let s = serde_json::to_string(&resp).map_err(|e| e.to_string())?;
            writeln!(out, "{s}").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
