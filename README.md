# Ontogen

**Fixed-Weight Procedural Neuroplasticity** — One native Rust Ring 0 core supporting independent Antigravity Plugin and Standalone (`llama.cpp` Ring 1) distributions.

## Workspace Crates
- `crates/ontogen-core` — Shared Ring 0 SQLite v2 event registry, recipe lifecycle, backup/restore, and mechanical verification.
- `crates/ontogen-inference` — Standalone Ring 1 `llama.cpp` sidecar, line-tagged `[F#:L####]` slicer, span validator, and `standalone.sqlite3` memory/blob store.
- `crates/ontogen-mcp` — Stdio MCP server and embedded MCP App review UI (`ui://ontogen/review.html`).
- `crates/ontogen-cli` — Unified `ontogen` CLI binary.

## Quick Verification
```powershell
cargo test --workspace
```
