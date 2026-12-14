<div align="center">

<img src="distributions/advisor/assets/logo.png" alt="Ontogen Logo" width="96" />

# Ontogen

**One local Rust core. Three focused tools that turn hard-won lessons into verifiable, reversible workflows—without retraining a model.**

![Rust 2024](https://img.shields.io/badge/Rust-2024-orange)
![SQLite v2](https://img.shields.io/badge/SQLite-Schema%20v2-blue)
![Tests 36/36](https://img.shields.io/badge/Workspace%20Tests-36%2F36%20Passing-brightgreen)
![Platform Windows x64](https://img.shields.io/badge/Platform-Windows%20x64-0078D6)
![License MIT](https://img.shields.io/badge/License-MIT-lightgrey)

[Products](#meet-the-suite) · [Downloads](#downloads--installation) · [Architecture](#architecture-at-a-glance) · [Quick Start](#quick-start) · [Guarantees](#built-on-strict-guarantees)

</div>

---

## Why Ontogen?

- **Stop repeating the same mistakes:** Capture a real failure once, turn it into a scoped check or procedure, and run it automatically where it applies.
- **No silent self-modification:** Every candidate adaptation is isolated, evaluated, and **blocked from approval if any failure is recorded**—only *you* can approve or roll back.
- **Zero vendor lock-in:** Your recipes, decisions, and evidence live in a local, append-only SQLite registry (`.ontogen/registry.sqlite3`) and portable JSON exports (`.ontogen/active.json`) that survive model and provider changes.

---

## Product Lineup

| Product | Role | Status | Distribution |
| :--- | :--- | :---: | :--- |
| **Ontogen Plugin** | In-IDE verification control plane & MCP App Review UI | **Live (`v0.4.2`)** | [Ontogen-Antigravity-0.4.2-win-x64.zip](https://github.com/jushhhhz/ontogen/releases/download/v0.4.2/Ontogen-Antigravity-0.4.2-win-x64.zip) |
| **Ontogen Advisor** | Independent 4-mode critic, Auditor, Architect & Mentor | **Preview (`v0.1.3`)** | [Ontogen-Advisor-0.1.3-win-x64.zip](https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.1.3/Ontogen-Advisor-0.1.3-win-x64.zip) |
| **Ontogen AI** | Offline local-first runtime (`llama.cpp` Ring 1 + UI) | **Preview (`v1.2.0`)** | [Ontogen-AI-1.2.0-win64.zip (Google Drive)](https://drive.google.com/file/d/1glBiKGfM3p1ex8set7X0svjFA7MAHjU8/view) |

---

## Meet the Suite

### 1. Ontogen Plugin *(Antigravity Verification Control Plane)*
> **Catch regressions inside your IDE before they ship.**

Built in `crates/ontogen-mcp` + `crates/ontogen-cli`, **Ontogen Plugin** is a single native executable (`ontogen`) with **zero Python runtime** (`ADR-007`) and **zero Codex coupling** (`ADR-005`):
- **Embedded MCP App Review UI:** Inspect unified diffs, 15-item anti-bloat metrics, and paired evaluations directly in Antigravity (`ui://ontogen/review.html`), with app-only approve/rollback controls.
- **Hybrid `verify`:** Combines deterministic mechanical checks (`command` + pure-Rust `forbid_regex`) with behavioral rubrics—reporting explicit decisions (`not_applicable`, `unverified`, `inconclusive`, `failed`, `passed`).
- **Portable & measurable:** Share declarative checks across repos via `.ontogen/active.json` (with `command_ref` SHA-256 verification), track live efficacy with `telemetry`, and bootstrap in seconds with `init --preset` (`python-persistence`, `appsec-cwe`, `rust-workspace`).

### 2. Ontogen Advisor *(Independent Critic, Auditor, Architect & Mentor)*
> **The teammate that challenges assumptions and keeps your project honest.**

Built in `crates/ontogen-advisor` and shipped as a standalone global Antigravity plugin (`distributions/advisor`, **`v0.1.3`**), **Ontogen Advisor** provides:
- **4-Mode Reviews (`/advisor`):** Separates **Auditor** (observed facts vs. unknowns), **Critic** (riskiest assumption or confound), **Architect** (concrete options + residual risks), and **Mentor** (one check you can run yourself).
- **Honest Structural Coverage:** Explicitly reports **`coverage_mode: structural_only`**—never pretending a file scan proves behavioral alignment.
- **Drift & Queue Discipline:** Uses working-content SHA-256 fingerprinting (`HEAD:fingerprint`) + `assessment_digest`, requires explicit `status: approved` headers for spec authority, and executes real `assess_workspace` runs with `report_sha256` binding in its AAE queue.

### 3. Ontogen AI *(Standalone Local Runtime)*
> **Your offline, local-first assistant and verification engine.**

Built in `crates/ontogen-inference`, **Ontogen AI** pairs Ring 0's event-sourced registry with a pinned `llama.cpp` AVX2 CPU sidecar (Ring 1) for **fixed-weight procedural adaptation**:
- **Grounded by design:** Deterministic `[F#:L####]` line-tagged context slicing and GBNF-constrained 4-field JSON output—every cited line range is validated against the exact excerpt sent to the model.
- **Lock-free & portable:** Takes a `<5 ms` read-only SQLite snapshot before inference and stores content-addressed artifacts in `.ontogen/standalone.sqlite3` + `.ontogen/blobs/<sha256>`.
- **Current status:** Local `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` is held **`advisory_only`** and the `standalone_v1` (`48/30`) release gate is **`deferred_pending_model_selection`** (`specs/release-gates.yaml`).

---

## Downloads & Installation

### Ontogen Plugin (Windows x64)
- **Direct Download (`v0.4.2`):** [Ontogen-Antigravity-0.4.2-win-x64.zip](https://github.com/jushhhhz/ontogen/releases/download/v0.4.2/Ontogen-Antigravity-0.4.2-win-x64.zip)
- **All Releases & Checksums:** [GitHub Releases](https://github.com/jushhhhz/ontogen/releases)

```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/v0.4.2/Ontogen-Antigravity-0.4.2-win-x64.zip' -OutFile 'Ontogen-Antigravity-0.4.2-win-x64.zip'
Expand-Archive -Force .\Ontogen-Antigravity-0.4.2-win-x64.zip .\ontogen-pkg
agy plugin validate --strict .\ontogen-pkg\ontogen
agy plugin install .\ontogen-pkg\ontogen
```

### Ontogen Advisor (Windows x64 Preview — `advisor-v0.1.3`)
- **Direct Download (`advisor-v0.1.3`):** [Ontogen-Advisor-0.1.3-win-x64.zip](https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.1.3/Ontogen-Advisor-0.1.3-win-x64.zip)
- **Release & Checksums (`SHA256SUMS.txt`):** [advisor-v0.1.3 Release](https://github.com/jushhhhz/ontogen/releases/tag/advisor-v0.1.3)

```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.1.3/Ontogen-Advisor-0.1.3-win-x64.zip' -OutFile 'Ontogen-Advisor-0.1.3-win-x64.zip'
Expand-Archive -Force .\Ontogen-Advisor-0.1.3-win-x64.zip .\advisor-pkg
agy plugin validate --strict .\advisor-pkg\ontogen-advisor
agy plugin install .\advisor-pkg\ontogen-advisor
```

- **Platform Support:** Prebuilt release zips target **Windows x64** (zero Python dependency). On **macOS/Linux**, build from source with `cargo build --release --locked -p ontogen-advisor` or `cargo build --release --locked -p ontogen-cli`.
- **Early-Tester Scope & Expectations:** The native `ontogen-advisor` binary provides deterministic structural checks (`coverage_mode: structural_only`), spec/PIM/roadmap indexing, `.advisor/journal.jsonl` + `CHANGELOG.md` reconciliation, AAE queue/hook scheduling, and Ontogen verification receipts. Deeper semantic criticism is provided by the host Antigravity agent via `/advisor`; live multi-repo LLM behavioral grading (`ADV-6`) is not yet completed.

### Ontogen AI (Windows x64 Portable Preview — `v1.2.0`)
- **Direct Download (`v1.2.0`, `1.06 GB`):** [Ontogen-AI-1.2.0-win64.zip (Google Drive)](https://drive.google.com/file/d/1glBiKGfM3p1ex8set7X0svjFA7MAHjU8/view)
- **Source Branch:** [`standalone-ai`](https://github.com/jushhhhz/ontogen/tree/standalone-ai)
- **Quickstart:** Unzip anywhere on Windows and double-click `Start-Ontogen-UI.cmd` (opens the offline local console at `http://127.0.0.1:8787` with `ontogen.exe`, `llama-server.exe`, and `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` bundled — zero Python, Rust, or API keys required).

---

## Architecture at a Glance

```mermaid
flowchart TB
  CORE["ontogen-core (Ring 0)<br/>SQLite v2 Event Log · Operation IDs · Failure-Taint · Approval & Rollback · Mechanical Checks"]
  CORE --> PLUGIN["Ontogen Plugin (Antigravity)<br/>ontogen-mcp · CLI · Review App UI"]
  CORE --> ADVISOR["Ontogen Advisor<br/>ontogen-advisor · 4-Mode Critic & Auditor"]
  CORE --> AI["Ontogen AI (Standalone)<br/>ontogen-inference · Ring 1 llama.cpp"]
```

---

## Quick Start

```powershell
# Run the full workspace test suite (offline, locked)
cargo test --workspace --offline --locked

# Run Ontogen mechanical verification in a workspace
ontogen verify --workflow code-verification

# Run an on-demand structural assessment with Ontogen Advisor
ontogen-advisor assess --workspace . --json
```

### Workspace Map

| Path | Role |
| :--- | :--- |
| `crates/ontogen-core` | Shared Ring 0 SQLite v2 event registry, transactional migration, backup/restore, mechanical checks |
| `crates/ontogen-cli` | Unified `ontogen` binary & `verify` dispatcher (`default`, `mechanical`, `behavioral`, `local`, `hybrid`) |
| `crates/ontogen-mcp` | Stdio MCP server + embedded `527 KB` MCP App Review UI |
| `crates/ontogen-inference` | Standalone Ring 1 `llama.cpp` sidecar, `[F#:L####]` slicer, span validator, `standalone.sqlite3` |
| `crates/ontogen-advisor` | Native `ontogen-advisor` binary (workspace discovery, spec authority, `CHANGELOG.md` engine, AAE queue) |
| `distributions/advisor` | Standalone Antigravity Advisor plugin bundle (`v0.1.3`) |
| `distributions/plugin` | Standalone Antigravity Ontogen plugin bundle (packaged by GitHub Actions) |
| `.github/workflows/release-plugin.yml` | Automated Windows x64 Ontogen plugin release builder & publisher |
| `.github/workflows/release-advisor.yml` | Automated Windows x64 Ontogen Advisor release builder & publisher |
| `specs/` & `contracts/` | Machine-readable requirements, invariants, release gates, and schema/CLI contracts |

---

## Built on Strict Guarantees

- **Append-Only SQLite v2 (`ADR-002`, `ADR-004`, `ADR-010`):** `.ontogen/registry.sqlite3` uses `PRAGMA user_version = 2`, `BEGIN IMMEDIATE` writes, `?mode=ro` reads, and idempotent `operation_id`s.
- **Human-Only Authority (`ADR-003`):** `approve` and `rollback` are never agent-callable via MCP; any recorded candidate failure blocks approval.
- **Explicit Inference (`ADR-009`):** Local LLM verification is opt-in only, and mechanical failures are never overridden by LLM verdicts.

Licensed under the [MIT License](Cargo.toml).
