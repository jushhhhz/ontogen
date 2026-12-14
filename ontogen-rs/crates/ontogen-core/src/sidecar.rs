use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::db::file_sha256;
use crate::error::{OntogenError, Result};

pub const VERIFY_GBNF_GRAMMAR: &str = r#"root ::= "{" ws "\"verdict\"" ws ":" ws verdict "," ws "\"evidence_refs\"" ws ":" ws refs "," ws "\"explanation\"" ws ":" ws string "," ws "\"next_check\"" ws ":" ws string ws "}"
verdict ::= "\"supported\"" | "\"insufficient_evidence\"" | "\"contradicted\""
refs ::= "[" ws ( span ( "," ws span )* )? ws "]"
span ::= "\"[F" [0-9]+ ":L" [0-9]+ ( "-L" [0-9]+ )? "]\""
string ::= "\"" ( [^"\\\x00-\x1f] | "\\" ( ["\\/bfnrt] | "u" [0-9a-fA-F]{4} ) )* "\""
ws ::= [ \t\n\r]*
"#;

#[derive(Debug, Clone)]
pub struct SidecarConfig {
    pub llama_bin: PathBuf,
    pub model_path: PathBuf,
    pub ctx_size: usize,
    pub threads: usize,
    pub max_tokens: usize,
    pub server_url: Option<String>,
}

pub fn parse_loopback_port(url: &str) -> Result<u16> {
    let stripped = url
        .strip_prefix("http://")
        .ok_or_else(|| OntogenError::new("server_url must use http://127.0.0.1:<port>"))?;
    let host_port = stripped.split('/').next().unwrap_or(stripped);
    let (host, port_s) = host_port
        .split_once(':')
        .ok_or_else(|| OntogenError::new("server_url must include explicit :port"))?;
    if host != "127.0.0.1" && host != "localhost" {
        return Err(OntogenError::new(
            "Only loopback (127.0.0.1 / localhost) sidecar URLs are permitted.",
        ));
    }
    port_s
        .parse::<u16>()
        .map_err(|_| OntogenError::new(format!("Invalid port in server_url: {port_s}")))
}

pub const MODEL_15B: &str = "models/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf";
pub const MODEL_3B: &str = "models/qwen2.5-coder-3b-instruct-q4_k_m.gguf";

pub fn sidecar_bin_rel() -> &'static str {
    if cfg!(windows) {
        "cpu/llama-server.exe"
    } else {
        "cpu/llama-server"
    }
}

#[derive(Debug, Clone)]
pub struct ProfileResolution {
    pub requested: String,
    pub effective: String,
    pub model_path: PathBuf,
    pub fallback_note: Option<String>,
}

pub fn resolve_profile_model(
    profile: &str,
    explicit_model: Option<&Path>,
) -> Result<ProfileResolution> {
    if !matches!(profile, "auto" | "8gb" | "16gb") {
        return Err(OntogenError::new(format!(
            "Invalid profile '{profile}'. Expected 'auto', '8gb', or '16gb'."
        )));
    }
    if let Some(p) = explicit_model {
        if !p.is_file() {
            return Err(OntogenError::new(format!(
                "Missing GGUF model at {}.",
                p.display()
            )));
        }
        return Ok(ProfileResolution {
            requested: profile.to_string(),
            effective: profile.to_string(),
            model_path: p.to_path_buf(),
            fallback_note: None,
        });
    }
    if let Ok(env_p) = std::env::var("ONTOGEN_MODEL") {
        let p = PathBuf::from(env_p);
        if !p.is_file() {
            return Err(OntogenError::new(format!(
                "Missing GGUF model at {}.",
                p.display()
            )));
        }
        return Ok(ProfileResolution {
            requested: profile.to_string(),
            effective: profile.to_string(),
            model_path: p,
            fallback_note: None,
        });
    }

    match profile {
        "8gb" => Ok(ProfileResolution {
            requested: "8gb".to_string(),
            effective: "8gb".to_string(),
            model_path: find_sidecar_asset(MODEL_15B)?,
            fallback_note: None,
        }),
        "16gb" => {
            if let Ok(p3b) = find_sidecar_asset(MODEL_3B) {
                Ok(ProfileResolution {
                    requested: "16gb".to_string(),
                    effective: "16gb".to_string(),
                    model_path: p3b,
                    fallback_note: None,
                })
            } else {
                Ok(ProfileResolution {
                    requested: "16gb".to_string(),
                    effective: "8gb".to_string(),
                    model_path: find_sidecar_asset(MODEL_15B)?,
                    fallback_note: Some(
                        "3B GGUF not installed; fell back to 8gb (1.5B Q4_K_M) profile."
                            .to_string(),
                    ),
                })
            }
        }
        _ => {
            let env_prof = std::env::var("ONTOGEN_PROFILE").unwrap_or_default();
            if env_prof != "8gb" {
                if let Ok(p3b) = find_sidecar_asset(MODEL_3B) {
                    return Ok(ProfileResolution {
                        requested: "auto".to_string(),
                        effective: "16gb".to_string(),
                        model_path: p3b,
                        fallback_note: None,
                    });
                }
            }
            Ok(ProfileResolution {
                requested: "auto".to_string(),
                effective: "8gb".to_string(),
                model_path: find_sidecar_asset(MODEL_15B)?,
                fallback_note: None,
            })
        }
    }
}

pub fn resolve_sidecar_paths(
    explicit_bin: Option<&Path>,
    explicit_model: Option<&Path>,
) -> Result<(PathBuf, PathBuf)> {
    let bin = if let Some(p) = explicit_bin {
        p.to_path_buf()
    } else if let Ok(env_p) = std::env::var("ONTOGEN_LLAMA_BIN") {
        PathBuf::from(env_p)
    } else {
        find_sidecar_asset(sidecar_bin_rel())?
    };

    if !bin.is_file() {
        return Err(OntogenError::new(format!(
            "Missing llama-server binary at {}.",
            bin.display()
        )));
    }
    let prof = resolve_profile_model("8gb", explicit_model)?;
    verify_sidecar_manifest(&bin, &prof.model_path)?;
    Ok((bin, prof.model_path))
}

pub fn verify_sidecar_manifest(bin: &Path, model: &Path) -> Result<()> {
    let manifest_path = bin
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.join("manifest.json"))
        .filter(|p| p.is_file());
    let Some(mpath) = manifest_path else {
        return Ok(());
    };
    let raw = crate::workspace::read_file_limited(&mpath, 262_144)?;
    let parsed: Value = serde_json::from_str(&raw)?;
    let Some(assets) = parsed.get("assets").and_then(|x| x.as_object()) else {
        return Ok(());
    };
    let bin_key = sidecar_bin_rel();
    let model_name = model
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let model_key = format!("models/{model_name}");
    for (key, path) in [(bin_key, bin), (model_key.as_str(), model)] {
        if let Some(expected) = assets
            .get(key)
            .and_then(|e| e.get("sha256"))
            .and_then(|s| s.as_str())
        {
            let actual = file_sha256(path)?;
            if actual.to_lowercase() != expected.trim().to_lowercase() {
                return Err(OntogenError::new(format!(
                    "Sidecar asset SHA-256 mismatch for {key}: expected {expected}, got {actual}."
                )));
            }
        }
    }
    Ok(())
}

pub fn find_sidecar_asset(rel: &str) -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("ONTOGEN_SIDECAR_DIR") {
        let cand = PathBuf::from(dir).join(rel);
        if cand.is_file() {
            return Ok(cand);
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let cand = PathBuf::from(local).join("Ontogen").join("sidecar").join(rel);
        if cand.is_file() {
            return Ok(cand);
        }
    }
    #[cfg(unix)]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let cand = PathBuf::from(xdg).join("ontogen").join("sidecar").join(rel);
            if cand.is_file() {
                return Ok(cand);
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let cand = PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("ontogen")
                .join("sidecar")
                .join(rel);
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().skip(1) {
            let cand = anc.join("sidecar").join(rel);
            if cand.is_file() {
                return Ok(cand);
            }
            let cand2 = anc.join(rel);
            if cand2.is_file() {
                return Ok(cand2);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors() {
            let cand = anc.join("sidecar").join(rel);
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    Err(OntogenError::new(format!(
        "Could not locate {rel}; pass --llama-bin / --model or set ONTOGEN_LLAMA_BIN / ONTOGEN_MODEL."
    )))
}

fn http_request_loopback(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(120)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;

    let req = if let Some(b) = body {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
            b.len()
        )
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
    };
    stream.write_all(req.as_bytes())?;
    stream.flush()?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let raw_str = String::from_utf8_lossy(&raw).to_string();
    let Some((head, body_part)) = raw_str.split_once("\r\n\r\n") else {
        return Err(OntogenError::new("Malformed HTTP response from llama-server."));
    };
    let status_line = head.lines().next().unwrap_or("");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);

    let is_chunked = head
        .lines()
        .any(|l| l.to_ascii_lowercase().contains("transfer-encoding: chunked"));
    let decoded = if is_chunked {
        decode_chunked(body_part)
    } else {
        body_part.to_string()
    };
    Ok((status_code, decoded))
}

fn decode_chunked(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    loop {
        let Some((size_line, after)) = rest.split_once("\r\n") else {
            break;
        };
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(size_hex, 16) else {
            break;
        };
        if len == 0 || after.len() < len {
            break;
        }
        out.push_str(&after[..len]);
        rest = after[len..].strip_prefix("\r\n").unwrap_or(&after[len..]);
    }
    out
}

pub struct ManagedSidecar {
    child: Child,
    pub port: u16,
}

impl Drop for ManagedSidecar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl ManagedSidecar {
    pub fn spawn(cfg: &SidecarConfig) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        drop(listener);

        let mut cmd = Command::new(&cfg.llama_bin);
        cmd.arg("--model")
            .arg(&cfg.model_path)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("--ctx-size")
            .arg(cfg.ctx_size.to_string())
            .arg("--threads")
            .arg(cfg.threads.to_string())
            .arg("--threads-batch")
            .arg(cfg.threads.to_string())
            .arg("--n-gpu-layers")
            .arg("0")
            .arg("--device")
            .arg("none")
            .arg("--no-op-offload")
            .arg("--parallel")
            .arg("1")
            .arg("--cache-type-k")
            .arg("q8_0")
            .arg("--cache-type-v")
            .arg("q8_0")
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let child = cmd.spawn().map_err(|e| {
            OntogenError::new(format!(
                "Failed to spawn {}: {e}",
                cfg.llama_bin.display()
            ))
        })?;
        let guard = Self { child, port };

        let start = Instant::now();
        let timeout = Duration::from_secs(60);
        loop {
            if let Ok((200, _)) = http_request_loopback(port, "GET", "/health", None) {
                break;
            }
            if start.elapsed() >= timeout {
                return Err(OntogenError::new(
                    "Timed out waiting 60s for llama-server /health.",
                ));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Ok(guard)
    }

    pub fn sample_rss_mb(&self) -> Option<f64> {
        #[cfg(windows)]
        {
            let pid = self.child.id();
            let out = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
                .output()
                .ok()?;
            let text = String::from_utf8_lossy(&out.stdout);
            let line = text.lines().next()?.trim();
            let mem_field = line.trim_end_matches('"').rsplit("\",\"").next()?;
            let digits: String = mem_field.chars().filter(|c| c.is_ascii_digit()).collect();
            let kb = digits.parse::<f64>().ok()?;
            return Some((kb / 1024.0 * 10.0).round() / 10.0);
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

pub fn run_completion(port: u16, prompt: &str, max_tokens: usize) -> Result<String> {
    let payload = json!({
        "prompt": prompt,
        "n_predict": max_tokens,
        "temperature": 0.0,
        "seed": 1729,
        "grammar": VERIFY_GBNF_GRAMMAR,
        "stop": ["<|im_end|>"],
    });
    let (status, body) = http_request_loopback(
        port,
        "POST",
        "/completion",
        Some(&serde_json::to_string(&payload)?),
    )?;
    if status != 200 {
        return Err(OntogenError::new(format!(
            "llama-server /completion returned HTTP {status}: {body}"
        )));
    }
    let v: Value = serde_json::from_str(&body)?;
    let content = v
        .get("content")
        .and_then(|x| x.as_str())
        .ok_or_else(|| OntogenError::new("llama-server response missing 'content' field."))?;
    Ok(content.to_string())
}
