# Ontogen AI — Standalone Runtime (`v1.2.0`)

## Download (Windows x64 Portable)
- **Google Drive (`Ontogen-AI-1.2.0-win64.zip`, `1064.32 MB`):** https://drive.google.com/drive/folders/1GJ7N45mW-qI7TmzNEcnHqKylBdW2Ed0W
- **Quickstart:**
  1. Download and unzip `Ontogen-AI-1.2.0-win64.zip` anywhere on Windows.
  2. Double-click `Start-Ontogen-UI.cmd` (opens `http://127.0.0.1:8787` in your browser).
  3. Switch to any local git repo in the sidebar to chat offline, verify git diffs, and teach Ring 1 rules (`100%` offline, `<= 2.2 GB` RAM, zero Python/Rust/API keys required).

Native **Rust Ring 0** (`ontogen-rs/`) + **C++/AVX2 Ring 1** (`llama.cpp` + frozen `Qwen2.5-Coder-1.5B-Instruct Q4_K_M`) implementing **Fixed-Weight Procedural Neuroplasticity** per [Ontogen Standalone SDD (Draft 0.3)](../01%20-%20Architecture%20%26%20SDD/Ontogen%20Standalone%20SDD%20(Draft%200.3).md).

## Architecture
- **Ring 0 (`ontogen-rs/`):** `ontogen-core` + `ontogen-cli` → single `ontogen.exe` (`2.98 MB`, bundled SQLite `PRAGMA user_version = 2`, `?mode=ro` lock-free snapshots, `.ontogen/standalone.sqlite3`, `.ontogen/blobs/<sha256>`, `[F1:L0001]` line-tagged slicer).
- **Ring 1 (`%LOCALAPPDATA%\Ontogen\sidecar\`):** Offline loopback `llama-server.exe` + `qwen2.5-coder-1.5b-instruct-q4_k_m.gguf` verified against `manifest.json` SHA-256 digests (`<= 2.2 GB` peak RSS).

## Build & Test
```powershell
# Rust unit tests & release binary
cd ontogen-rs
cargo test
cargo build --release

# Black-box CLI conformance (11/11)
$env:ONTOGEN_BIN = "$PWD\target\release\ontogen.exe"
py -3 -m unittest discover -s ..\tests -v
```
