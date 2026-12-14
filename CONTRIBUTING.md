# Contributing to Ontogen

## Prerequisites
- **Rust toolchain** (stable, Rust 2024 edition)

## Build & Test
```powershell
# Run the full workspace test suite (locked)
cargo test --workspace --locked

# Build release binaries
cargo build --release --locked -p ontogen-cli -p ontogen-advisor
```

## Non-Negotiable Invariants
Before opening a pull request, verify that your changes preserve:
- **Append-only SQLite v2 (`ADR-002`, `ADR-010`):** `.ontogen/registry.sqlite3` uses `PRAGMA user_version = 2`, `BEGIN IMMEDIATE` writes, `?mode=ro` reads, and idempotent `operation_id`s.
- **Human-only authority (`ADR-003`):** `approve` and `rollback` are never agent-callable via MCP; any recorded candidate failure blocks approval.
- **Zero Codex coupling (`ADR-005`) & zero mandatory Python (`ADR-007`):** Distributions must run standalone without Python or Codex runtime dependencies.
- **Explicit inference (`ADR-009`):** Local LLM verification is opt-in only, and mechanical failures are never overridden by LLM verdicts.

## Commit Hygiene
- Never commit runtime state or build artifacts: `.ontogen/`, `.advisor/`, `*.sqlite3`, `*.gguf`, `*.zip`, or `target/`.
- Keep `cargo test --workspace --locked` passing with **0 warnings**.
