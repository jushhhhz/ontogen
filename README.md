# Ontogen

**Regulated, fixed-weight procedural adaptation** built on one native Rust Ring 0 core (`ontogen-core`) supporting three distinct, independently packaged products: **Ontogen AI**, **Ontogen Plugin**, and **Ontogen Advisor**.

```mermaid
flowchart TB
  CORE["ontogen-core (Ring 0)<br/>SQLite v2 Event Log · Operation IDs · Failure-Taint · Approval & Rollback · Mechanical Checks"]
  CORE --> AI["Ontogen AI (Standalone)<br/>ontogen-inference · Ring 1 llama.cpp"]
  CORE --> PLUGIN["Ontogen Plugin (Antigravity)<br/>ontogen-mcp · CLI · Review App UI"]
  CORE --> ADVISOR["Ontogen Advisor<br/>ontogen-advisor · 4-Mode Critic & Auditor"]
```

---

## 1. Ontogen AI (Standalone Local Runtime)

**Ontogen AI** is an offline, local-first verification and personal continuity runtime designed to learn from authorized in-app experience without modifying neural model weights.

- **How it works:** Combines Ring 0's event-sourced SQLite registry (`.ontogen/registry.sqlite3`) with Ring 1 (`crates/ontogen-inference`): a pinned `llama.cpp` AVX2 CPU sidecar, deterministic `[F#:L####]` line-tagged context slicing, GBNF-constrained 4-field JSON output, and `.ontogen/standalone.sqlite3` + content-addressed `.ontogen/blobs/<sha256>`.
- **Current status:** Local `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` is held **`advisory_only`** and the `standalone_v1` (`48/30`) release gate is **`deferred_pending_model_selection`** (`specs/release-gates.yaml`).

---

## 2. Ontogen Plugin (Antigravity Verification Control Plane)

**Ontogen Plugin** brings Ontogen's experience-driven verification loop directly into Antigravity so mistakes found once become repeatable, scoped checks on future changes.

- **How it works:** Ships a single native executable (`ontogen`) with zero Python runtime dependency (`ADR-007`) and zero Codex coupling (`ADR-005`), exposing both the unified CLI and a stdio MCP server (`ontogen --mcp`, `crates/ontogen-mcp`) with an embedded MCP App Review UI (`ui://ontogen/review.html`).
- **Key capabilities:**
  - **Hybrid `verify`:** Runs deterministic mechanical checks (`command` and pure-Rust `forbid_regex`) alongside behavioral rubrics, reporting explicit decisions (`not_applicable`, `unverified`, `inconclusive`, `failed`, `passed`).
  - **Portable Declarative Recipes (`.ontogen/active.json`):** Transfers `forbid_regex` checks and `command_ref` SHA-256 digests safely across workspaces without executing untrusted imported shell commands.
  - **Lifecycle & Telemetry:** `init --preset` (`python-persistence`, `appsec-cwe`, `rust-workspace`), fail-open `Stop` hook, `suggest-globs`, and `record-run` / `telemetry`.

---

## 3. Ontogen Advisor (Independent Critic, Auditor, Architect & Mentor)

**Ontogen Advisor** is an independent engineering critic and specification auditor that challenges assumptions, tracks workspace drift, and prevents silent self-certification.

- **How it works:** Implemented in `crates/ontogen-advisor` and packaged as a standalone global Antigravity plugin (`distributions/advisor`, `v0.1.0` shipped).
- **4-Mode Discipline:** Every review separates **Auditor** (observed facts vs. unknowns), **Critic** (riskiest assumption or confound), **Architect** (concrete options + residual risks), and **Mentor** (one check the owner can verify independently).
- **Key safeguards:**
  - **Read-only by default** and **never** approves or rolls back Ontogen recipes (`ADR-003`).
  - Explicitly reports **`coverage_mode: structural_only`**—never equating structural checks with behavioral alignment.
  - Uses working-content SHA-256 fingerprinting (`HEAD:fingerprint`), requires explicit `status: approved` headers for spec authority, and executes real `assess_workspace` runs with `report_sha256` binding in its AAE queue.

---

## Workspace Layout

| Path | Role |
| :--- | :--- |
| `crates/ontogen-core` | Shared Ring 0 SQLite v2 event registry, transactional migration, backup/restore, mechanical checks |
| `crates/ontogen-cli` | Unified `ontogen` binary & `verify` dispatcher (`default`, `mechanical`, `behavioral`, `local`, `hybrid`) |
| `crates/ontogen-mcp` | Stdio MCP server + embedded `527 KB` MCP App Review UI |
| `crates/ontogen-inference` | Standalone Ring 1 `llama.cpp` sidecar, `[F#:L####]` slicer, span validator, `standalone.sqlite3` |
| `crates/ontogen-advisor` | Native `ontogen-advisor` binary (workspace discovery, spec authority, `CHANGELOG.md` engine, AAE queue) |
| `distributions/advisor` | Standalone Antigravity plugin bundle (`v0.1.0`) |
| `specs/` & `contracts/` | Machine-readable requirements, invariants, release gates, and schema/CLI contracts |

---

## Quick Start & Verification

```powershell
# Run the full workspace test suite (offline, locked)
cargo test --workspace --offline --locked

# Run Ontogen mechanical verification in a workspace
ontogen verify --workflow code-verification

# Run an on-demand structural assessment with Ontogen Advisor
ontogen-advisor assess --workspace . --json
```

---

## Core Invariants
- **SQLite Boundary (`ADR-002`, `ADR-004`, `ADR-010`):** `.ontogen/registry.sqlite3` is an append-only `events` log (`PRAGMA user_version = 2`, `BEGIN IMMEDIATE` writes, `?mode=ro` reads).
- **Failure-Taint & Human Approval (`ADR-003`):** Any recorded candidate failure blocks approval; `approve` and `rollback` are strictly user-operated (never agent-callable via MCP).
- **Unified `verify` (`ADR-009`):** Local inference is opt-in only, and mechanical failures are never overridden by LLM verdicts.

Licensed under the [MIT License](Cargo.toml).
