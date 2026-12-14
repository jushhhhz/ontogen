use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::commands::cmd_feedback;
use crate::db::{ensure_schema, open_rw};
use crate::error::{OntogenError, Result};
use crate::sidecar::{find_sidecar_asset, resolve_profile_model, sidecar_bin_rel};
use crate::standalone_db::{
    append_chat_message, cmd_memory_list, cmd_memory_retire, cmd_remember, create_chat_thread,
    delete_chat_thread, get_chat_messages, get_daily_usage_heatmap, list_chat_threads,
    select_active_memories,
};
use crate::verify::cmd_verify;
use crate::{DEFAULT_WORKFLOW, VERSION};

const EMBEDDED_HTML: &str = include_str!("ui_assets/index.html");
const MAX_WARM_TURNS: usize = 25;
const MAX_WARM_RSS_MB: f64 = 2800.0;

pub struct SidecarState {
    pub llama_bin: PathBuf,
    pub model_path: PathBuf,
    pub port: u16,
    pub child: Option<Child>,
    pub turns: usize,
}

impl Drop for SidecarState {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

pub struct UiAppState {
    pub workspace: PathBuf,
    pub ui_dir: Option<PathBuf>,
    pub sidecar: SidecarState,
}

fn free_loopback_port() -> Result<u16> {
    let l = TcpListener::bind("127.0.0.1:0")?;
    Ok(l.local_addr()?.port())
}

fn sample_pid_rss_mb(pid: u32) -> Option<f64> {
    if cfg!(windows) {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().next()?.trim();
        let mem = line.trim_end_matches('"').rsplit("\",\"").next()?;
        let digits: String = mem.chars().filter(|c| c.is_ascii_digit()).collect();
        let kb: f64 = digits.parse().ok()?;
        Some((kb / 1024.0 * 10.0).round() / 10.0)
    } else {
        None
    }
}

fn discover_models(active_model: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(models_dir) = active_model.parent().and_then(|p| {
        if p.file_name().and_then(|n| n.to_str()) == Some("ring2-candidates") {
            p.parent()
        } else {
            Some(p)
        }
    }) {
        for sub in [models_dir.to_path_buf(), models_dir.join("ring2-candidates")] {
            if let Ok(rd) = fs::read_dir(&sub) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("gguf") && seen.insert(p.clone()) {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("model.gguf");
                        let tag = if sub.ends_with("ring2-candidates") { " [ring2]" } else { "" };
                        out.push(json!({ "path": p.to_string_lossy(), "label": format!("{name}{tag}") }));
                    }
                }
            }
        }
    }
    if seen.insert(active_model.to_path_buf()) {
        let name = active_model.file_name().and_then(|n| n.to_str()).unwrap_or("model.gguf");
        out.push(json!({ "path": active_model.to_string_lossy(), "label": name }));
    }
    out
}

fn start_llama_server(llama_bin: &Path, model_path: &Path) -> Result<(u16, Child)> {
    let port = free_loopback_port()?;
    let child = Command::new(llama_bin)
        .args([
            "--model",
            &model_path.to_string_lossy(),
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--ctx-size",
            "16384",
            "--jinja",
            "--threads",
            "4",
            "--threads-batch",
            "4",
            "--n-gpu-layers",
            "0",
            "--device",
            "none",
            "--no-op-offload",
            "--parallel",
            "1",
            "--cache-type-k",
            "q8_0",
            "--cache-type-v",
            "q8_0",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;

    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
            let mut buf = String::new();
            let _ = s.read_to_string(&mut buf);
            if buf.starts_with("HTTP/1.1 200") || buf.starts_with("HTTP/1.0 200") {
                return Ok((port, child));
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(OntogenError::new("llama-server failed /health within 60s"))
}

fn restart_sidecar(sc: &mut SidecarState, new_model: Option<PathBuf>) -> Result<()> {
    if let Some(mut c) = sc.child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if let Some(m) = new_model {
        if !m.is_file() {
            return Err(OntogenError::new(format!("Model not found: {}", m.display())));
        }
        sc.model_path = m;
    }
    let (port, child) = start_llama_server(&sc.llama_bin, &sc.model_path)?;
    sc.port = port;
    sc.child = Some(child);
    sc.turns = 0;
    Ok(())
}

fn maybe_recycle_sidecar(sc: &mut SidecarState) -> Result<()> {
    let rss = sc.child.as_ref().and_then(|c| sample_pid_rss_mb(c.id())).unwrap_or(0.0);
    if sc.turns >= MAX_WARM_TURNS || rss > MAX_WARM_RSS_MB {
        restart_sidecar(sc, None)?;
    }
    Ok(())
}

fn write_http(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nAccess-Control-Allow-Methods: GET, POST, DELETE, OPTIONS\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_json(stream: &mut TcpStream, status: &str, val: &Value) {
    let b = val.to_string();
    write_http(stream, status, "application/json; charset=utf-8", b.as_bytes());
}

fn build_state_json(st: &UiAppState) -> Value {
    let rss = st.sidecar.child.as_ref().and_then(|c| sample_pid_rss_mb(c.id()));
    let running = st.sidecar.child.is_some();
    let memories = cmd_memory_list(&st.workspace, None, false)
        .ok()
        .and_then(|v| v.get("memories").cloned())
        .unwrap_or_else(|| json!([]));
    let threads = list_chat_threads(&st.workspace).unwrap_or_default();
    json!({
        "version": VERSION,
        "workspace": st.workspace.to_string_lossy(),
        "active_model": st.sidecar.model_path.to_string_lossy(),
        "models": discover_models(&st.sidecar.model_path),
        "sidecar": {
            "running": running,
            "port": st.sidecar.port,
            "rss_mb": rss,
            "turns": st.sidecar.turns,
            "max_turns": MAX_WARM_TURNS,
        },
        "memories": memories,
        "threads": threads,
        "usage_heatmap": get_daily_usage_heatmap(&st.workspace, 84)
            .unwrap_or_else(|_| json!({"days":[],"today_count":0,"today_tokens":0,"total_tokens":0})),
    })
}

fn handle_chat_sse(mut client: TcpStream, shared: Arc<Mutex<UiAppState>>, body: Value) {
    let thread_id = body["thread_id"].as_str().unwrap_or("").to_string();
    let user_msg = body["message"].as_str().unwrap_or("").to_string();
    let workflow = body["workflow"].as_str().unwrap_or(DEFAULT_WORKFLOW).to_string();

    let (ws, llama_port, model_name) = {
        let mut st = shared.lock().unwrap();
        if let Err(e) = maybe_recycle_sidecar(&mut st.sidecar) {
            write_json(&mut client, "500 Internal Server Error", &json!({ "error": e.to_string() }));
            return;
        }
        (
            st.workspace.clone(),
            st.sidecar.port,
            st.sidecar.model_path.to_string_lossy().to_string(),
        )
    };

    let _ = append_chat_message(&ws, &thread_id, "user", &user_msg, "chat", None);
    let (mems, _) = select_active_memories(&ws, &workflow, &[], 1200).unwrap_or_default();
    let mut sys_prompt = String::from(
        "You are Ontogen AI, a concise local coding assistant. Follow any active project rules below.\n",
    );
    for m in mems {
        sys_prompt.push_str(&format!("- [{}] {}\n", m.id, m.instruction));
    }

    let history = get_chat_messages(&ws, &thread_id).unwrap_or_default();
    let mut selected_rev = Vec::new();
    let mut char_budget = 9000usize.saturating_sub(sys_prompt.len());
    for h in history.iter().rev() {
        let c = h["content"].as_str().unwrap_or("");
        if !selected_rev.is_empty() && c.len() > char_budget {
            break;
        }
        char_budget = char_budget.saturating_sub(c.len());
        selected_rev.push(json!({ "role": h["role"], "content": c }));
    }
    selected_rev.reverse();
    let mut msgs = vec![json!({ "role": "system", "content": sys_prompt })];
    msgs.extend(selected_rev);

    let req_body = json!({
        "model": model_name,
        "messages": msgs,
        "stream": true,
        "stream_options": { "include_usage": true },
        "max_tokens": 768,
        "temperature": 0.2,
    })
    .to_string();

    let Ok(mut llama) = TcpStream::connect(("127.0.0.1", llama_port)) else {
        write_json(&mut client, "502 Bad Gateway", &json!({ "error": "llama-server unreachable" }));
        return;
    };
    let http_req = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{llama_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        req_body.len(),
        req_body
    );
    if llama.write_all(http_req.as_bytes()).is_err() {
        return;
    }

    let _ = client.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
    );
    let _ = client.flush();

    let mut reader = BufReader::new(llama);
    let mut status_line = String::new();
    let _ = reader.read_line(&mut status_line);
    let status_ok = status_line.starts_with("HTTP/1.1 200") || status_line.starts_with("HTTP/1.0 200");
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let is_end = line == "\r\n" || line == "\n";
        line.clear();
        if is_end {
            break;
        }
    }
    if !status_ok {
        let mut err_body = String::new();
        let _ = reader.read_to_string(&mut err_body);
        let msg = format!("Sidecar error ({}): {}", status_line.trim(), err_body.trim());
        let _ = client.write_all(format!("data: {}\n\ndata: [DONE]\n\n", json!({ "ontogen_error": msg })).as_bytes());
        let _ = client.flush();
        return;
    }

    let mut full_reply = String::new();
    let mut prompt_tokens: Option<u64> = None;
    let mut completion_tokens: Option<u64> = None;
    let mut total_tokens: Option<u64> = None;
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let trimmed = line.trim();
        if trimmed.starts_with("data: ") {
            let payload = &trimmed[6..];
            if payload != "[DONE]" {
                if let Ok(v) = serde_json::from_str::<Value>(payload) {
                    if let Some(tok) = v["choices"][0]["delta"]["content"].as_str() {
                        full_reply.push_str(tok);
                    }
                    if let Some(p) = v["usage"]["prompt_tokens"].as_u64().or_else(|| v["timings"]["prompt_n"].as_u64()) {
                        prompt_tokens = Some(p);
                    }
                    if let Some(c) = v["usage"]["completion_tokens"].as_u64().or_else(|| v["timings"]["predicted_n"].as_u64()) {
                        completion_tokens = Some(c);
                    }
                    if let Some(t) = v["usage"]["total_tokens"].as_u64() {
                        total_tokens = Some(t);
                    }
                }
                let _ = client.write_all(format!("{trimmed}\n\n").as_bytes());
                let _ = client.flush();
            }
        }
        line.clear();
    }

    let estimated = prompt_tokens.is_none() || completion_tokens.is_none();
    let p_tok = prompt_tokens.unwrap_or_else(|| (req_body.len() as u64 / 4).max(1));
    let c_tok = completion_tokens.unwrap_or_else(|| (full_reply.len() as u64 / 4).max(1));
    let t_tok = total_tokens.unwrap_or(p_tok + c_tok);
    let usage_obj = json!({
        "prompt_tokens": p_tok,
        "completion_tokens": c_tok,
        "total_tokens": t_tok,
        "estimated": estimated,
    });
    let _ = client.write_all(format!("data: {}\n\ndata: [DONE]\n\n", json!({ "ontogen_usage": usage_obj })).as_bytes());
    let _ = client.flush();

    if !full_reply.is_empty() {
        let meta = json!({ "usage": usage_obj });
        let _ = append_chat_message(&ws, &thread_id, "assistant", &full_reply, "chat", Some(&meta));
    }
    let mut st = shared.lock().unwrap();
    st.sidecar.turns += 1;
}

fn handle_client(mut stream: TcpStream, shared: Arc<Mutex<UiAppState>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = req_line.trim_end().split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let (method, path) = (parts[0], parts[1]);

    let mut content_len = 0usize;
    let mut hdr_line = String::new();
    while reader.read_line(&mut hdr_line).unwrap_or(0) > 0 {
        if hdr_line == "\r\n" || hdr_line == "\n" {
            break;
        }
        if let Some((k, v)) = hdr_line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
        hdr_line.clear();
    }

    let mut body_bytes = vec![0u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body_bytes).is_err() {
        return;
    }
    let body: Value = if body_bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body_bytes).unwrap_or(Value::Null)
    };

    if method == "OPTIONS" {
        write_http(&mut stream, "204 No Content", "text/plain", b"");
        return;
    }

    if method == "GET" && path == "/v1/models" {
        let active = shared.lock().unwrap().sidecar.model_path.clone();
        let data: Vec<Value> = discover_models(&active)
            .into_iter()
            .filter_map(|m| {
                let p = m["path"].as_str()?;
                let id = Path::new(p).file_name()?.to_str()?;
                Some(json!({ "id": id, "object": "model", "owned_by": "ontogen-ai" }))
            })
            .collect();
        write_json(&mut stream, "200 OK", &json!({ "object": "list", "data": data }));
        return;
    }

    if method == "POST" && path == "/v1/chat/completions" {
        let llama_port = {
            let mut st = shared.lock().unwrap();
            if let Err(e) = maybe_recycle_sidecar(&mut st.sidecar) {
                write_json(&mut stream, "500 Internal Server Error", &json!({ "error": e.to_string() }));
                return;
            }
            st.sidecar.port
        };
        let is_stream = body["stream"].as_bool().unwrap_or(false);
        let Ok(mut llama) = TcpStream::connect(("127.0.0.1", llama_port)) else {
            write_json(&mut stream, "502 Bad Gateway", &json!({ "error": "llama-server unreachable" }));
            return;
        };
        let hdr = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{llama_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        if llama.write_all(hdr.as_bytes()).is_err() || llama.write_all(&body_bytes).is_err() {
            return;
        }
        let mut lreader = BufReader::new(llama);
        let mut status_line = String::new();
        let _ = lreader.read_line(&mut status_line);
        let status_ok = status_line.starts_with("HTTP/1.1 200") || status_line.starts_with("HTTP/1.0 200");
        let mut lline = String::new();
        while lreader.read_line(&mut lline).unwrap_or(0) > 0 {
            let end = lline == "\r\n" || lline == "\n";
            lline.clear();
            if end {
                break;
            }
        }
        if !status_ok {
            let mut err_body = Vec::new();
            let _ = lreader.read_to_end(&mut err_body);
            let st_code = status_line.strip_prefix("HTTP/1.1 ").or_else(|| status_line.strip_prefix("HTTP/1.0 ")).unwrap_or("502 Bad Gateway").trim();
            write_http(&mut stream, st_code, "application/json; charset=utf-8", &err_body);
            return;
        }
        if is_stream {
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.flush();
            while lreader.read_line(&mut lline).unwrap_or(0) > 0 {
                let t = lline.trim();
                if t.starts_with("data: ") {
                    let _ = stream.write_all(format!("{t}\n\n").as_bytes());
                    let _ = stream.flush();
                }
                lline.clear();
            }
        } else {
            let mut resp_body = Vec::new();
            let _ = lreader.read_to_end(&mut resp_body);
            write_http(&mut stream, "200 OK", "application/json; charset=utf-8", &resp_body);
        }
        shared.lock().unwrap().sidecar.turns += 1;
        return;
    }

    if method == "GET" && path == "/" {
        let html = {
            let st = shared.lock().unwrap();
            st.ui_dir
                .as_ref()
                .and_then(|d| fs::read_to_string(d.join("index.html")).ok())
                .unwrap_or_else(|| EMBEDDED_HTML.to_string())
        };
        write_http(&mut stream, "200 OK", "text/html; charset=utf-8", html.as_bytes());
        return;
    }

    if method == "GET" && path == "/api/state" {
        let st = shared.lock().unwrap();
        write_json(&mut stream, "200 OK", &build_state_json(&st));
        return;
    }

    if method == "POST" && path == "/api/workspace" {
        let ws_str = body["workspace"].as_str().unwrap_or("");
        let p = PathBuf::from(ws_str);
        if !p.is_dir() {
            write_json(&mut stream, "400 Bad Request", &json!({ "error": "Directory not found" }));
            return;
        }
        let mut st = shared.lock().unwrap();
        st.workspace = p;
        write_json(&mut stream, "200 OK", &build_state_json(&st));
        return;
    }

    if method == "POST" && path == "/api/sidecar/restart" {
        let model_opt = body["model_path"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from);
        let mut st = shared.lock().unwrap();
        match restart_sidecar(&mut st.sidecar, model_opt) {
            Ok(()) => write_json(&mut stream, "200 OK", &build_state_json(&st)),
            Err(e) => write_json(&mut stream, "500 Internal Server Error", &json!({ "error": e.to_string() })),
        }
        return;
    }

    if method == "GET" && path == "/api/threads" {
        let ws = shared.lock().unwrap().workspace.clone();
        write_json(&mut stream, "200 OK", &json!(list_chat_threads(&ws).unwrap_or_default()));
        return;
    }

    if method == "POST" && path == "/api/threads" {
        let ws = shared.lock().unwrap().workspace.clone();
        let title = body["title"].as_str().unwrap_or("New Conversation");
        match create_chat_thread(&ws, title) {
            Ok(v) => write_json(&mut stream, "200 OK", &v),
            Err(e) => write_json(&mut stream, "500 Internal Server Error", &json!({ "error": e.to_string() })),
        }
        return;
    }

    if let Some(tid) = path.strip_prefix("/api/threads/") {
        let ws = shared.lock().unwrap().workspace.clone();
        if method == "GET" {
            write_json(&mut stream, "200 OK", &json!(get_chat_messages(&ws, tid).unwrap_or_default()));
            return;
        }
        if method == "DELETE" {
            let _ = delete_chat_thread(&ws, tid);
            write_json(&mut stream, "200 OK", &json!({ "deleted": tid }));
            return;
        }
    }

    if method == "POST" && path == "/api/chat" {
        handle_chat_sse(stream, shared, body);
        return;
    }

    if method == "POST" && path == "/api/verify" {
        let (ws, llama_bin, model_path, server_url) = {
            let mut st = shared.lock().unwrap();
            let _ = maybe_recycle_sidecar(&mut st.sidecar);
            (
                st.workspace.clone(),
                st.sidecar.llama_bin.clone(),
                st.sidecar.model_path.clone(),
                format!("http://127.0.0.1:{}", st.sidecar.port),
            )
        };
        let thread_id = body["thread_id"].as_str().unwrap_or("");
        let task = body["task"].as_str().unwrap_or("Verify whether the test log proves the changed behavior.");
        let workflow = body["workflow"].as_str().unwrap_or(DEFAULT_WORKFLOW);
        let test_cmd = body["test_cmd"].as_str().unwrap_or("").trim();
        let log_text = body["log_text"].as_str().unwrap_or("");

        let diff_out = Command::new("git").args(["-C", &ws.to_string_lossy(), "diff"]).output();
        let mut diff_str = diff_out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        if diff_str.trim().is_empty() {
            if let Ok(o) = Command::new("git").args(["-C", &ws.to_string_lossy(), "diff", "--cached"]).output() {
                diff_str = String::from_utf8_lossy(&o.stdout).to_string();
            }
        }
        if diff_str.trim().is_empty() {
            write_json(&mut stream, "400 Bad Request", &json!({ "error": "No git diff found in workspace." }));
            return;
        }

        let log_str = if !test_cmd.is_empty() {
            let out = if cfg!(windows) {
                Command::new("powershell").args(["-NoProfile", "-Command", test_cmd]).current_dir(&ws).output()
            } else {
                Command::new("sh").args(["-c", test_cmd]).current_dir(&ws).output()
            };
            match out {
                Ok(o) => format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
                Err(e) => {
                    write_json(&mut stream, "500 Internal Server Error", &json!({ "error": e.to_string() }));
                    return;
                }
            }
        } else {
            log_text.to_string()
        };

        let tmp = std::env::temp_dir();
        let dp = tmp.join("ontogen_ui_verify.patch");
        let lp = tmp.join("ontogen_ui_verify.log");
        let _ = fs::write(&dp, diff_str.as_bytes());
        let _ = fs::write(&lp, log_str.as_bytes());

        match cmd_verify(
            &ws,
            workflow,
            task,
            Some(&dp),
            Some(&lp),
            &[],
            &[],
            Some(&model_path),
            Some(&llama_bin),
            Some(&server_url),
            2048,
            200,
            false,
            "auto",
        ) {
            Ok(res) => {
                if !thread_id.is_empty() {
                    let summary = format!(
                        "{}\n\nEvidence: {}\nPeak RSS: {} MB · Wall: {} ms",
                        res["result"]["explanation"].as_str().unwrap_or(""),
                        res["result"]["evidence_refs"],
                        res["peak_rss_mb"],
                        res["wall_ms"]
                    );
                    let _ = append_chat_message(&ws, thread_id, "assistant", &summary, "verify", Some(&res));
                }
                shared.lock().unwrap().sidecar.turns += 1;
                write_json(&mut stream, "200 OK", &res);
            }
            Err(e) => write_json(&mut stream, "500 Internal Server Error", &json!({ "error": e.to_string() })),
        }
        return;
    }

    if method == "POST" && path == "/api/label" {
        let ws = shared.lock().unwrap().workspace.clone();
        let p = ws.join(".ontogen").join("organic_labels.jsonl");
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
            let _ = writeln!(f, "{}", body);
            write_json(&mut stream, "200 OK", &json!({ "saved": true }));
        } else {
            write_json(&mut stream, "500 Internal Server Error", &json!({ "error": "Failed to write organic_labels.jsonl" }));
        }
        return;
    }

    if method == "POST" && path == "/api/teach" {
        let ws = shared.lock().unwrap().workspace.clone();
        let workflow = body["workflow"].as_str().unwrap_or(DEFAULT_WORKFLOW);
        let summary = body["summary"].as_str().unwrap_or("");
        let instruction = body["instruction"].as_str().unwrap_or("");
        let db_path = ws.join(".ontogen").join("registry.sqlite3");
        let fb_res = (|| -> Result<Value> {
            let conn = open_rw(&db_path)?;
            conn.execute_batch("BEGIN IMMEDIATE;")?;
            ensure_schema(&conn)?;
            let fb = cmd_feedback(&conn, workflow, "ontogen-ui", summary, None)?;
            conn.execute_batch("COMMIT;")?;
            let fb_id = fb["id"].as_str().unwrap_or("");
            cmd_remember(&ws, fb_id, instruction, workflow, &["*".into()], None, None)
        })();
        match fb_res {
            Ok(v) => write_json(&mut stream, "200 OK", &v),
            Err(e) => write_json(&mut stream, "500 Internal Server Error", &json!({ "error": e.to_string() })),
        }
        return;
    }

    if method == "POST" && path == "/api/memory/retire" {
        let ws = shared.lock().unwrap().workspace.clone();
        let mid = body["memory_id"].as_str().unwrap_or("");
        let reason = body["reason"].as_str().unwrap_or("Retired from UI");
        match cmd_memory_retire(&ws, mid, reason) {
            Ok(v) => write_json(&mut stream, "200 OK", &v),
            Err(e) => write_json(&mut stream, "500 Internal Server Error", &json!({ "error": e.to_string() })),
        }
        return;
    }

    write_http(&mut stream, "404 Not Found", "text/plain", b"Not Found");
}

pub fn run_ui_server(
    workspace: PathBuf,
    port: u16,
    profile: &str,
    model_override: Option<&Path>,
    ui_dir: Option<PathBuf>,
    open_browser: bool,
) -> Result<()> {
    let llama_bin = find_sidecar_asset(sidecar_bin_rel())?;
    let prof = resolve_profile_model(profile, model_override)?;
    eprintln!("Starting Ontogen UI on http://127.0.0.1:{port} (model: {})...", prof.model_path.display());
    let (sc_port, child) = start_llama_server(&llama_bin, &prof.model_path)?;

    let shared = Arc::new(Mutex::new(UiAppState {
        workspace,
        ui_dir,
        sidecar: SidecarState {
            llama_bin,
            model_path: prof.model_path,
            port: sc_port,
            child: Some(child),
            turns: 0,
        },
    }));

    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let url = format!("http://127.0.0.1:{port}");
    eprintln!("Ontogen UI ready at {url} (Ctrl+C to stop)");
    if open_browser && cfg!(windows) {
        let _ = Command::new("cmd").args(["/C", "start", "", &url]).spawn();
    }

    for stream in listener.incoming().flatten() {
        let st = Arc::clone(&shared);
        std::thread::spawn(move || handle_client(stream, st));
    }
    Ok(())
}
