<div align="center">

<img src="distributions/advisor/assets/logo.png" alt="Ontogen Logo" width="96" />

# Ontogen

**One local Rust core. Three focused tools that turn hard-won lessons into verifiable, reversible workflows—without retraining a model.**

[![CI](https://github.com/jushhhhz/ontogen/actions/workflows/ci.yml/badge.svg)](https://github.com/jushhhhz/ontogen/actions/workflows/ci.yml)
![Rust 2024](https://img.shields.io/badge/Rust-2024-orange)
![SQLite v2](https://img.shields.io/badge/SQLite-Schema%20v2-blue)
![Tests 45/45](https://img.shields.io/badge/Workspace%20Tests-45%2F45%20Passing-brightgreen)
![Platform Windows x64](https://img.shields.io/badge/Platform-Windows%20x64-0078D6)
![License MIT](https://img.shields.io/badge/License-MIT-lightgrey)

[Products](#product-lineup) · [Downloads](#downloads--installation) · [Docs](#documentation) · [Quick Start](#quick-start)

</div>

---

## Product Lineup

| Product | Role | Status | Download |
| :--- | :--- | :---: | :--- |
| **Ontogen Plugin** | In-IDE verification control plane & MCP App Review UI (`ontogen-cli` + `ontogen-mcp`) | **Live (`v0.4.2`)** | [Ontogen-Antigravity-0.4.2-win-x64.zip](https://github.com/jushhhhz/ontogen/releases/download/v0.4.2/Ontogen-Antigravity-0.4.2-win-x64.zip) |
| **Ontogen Advisor** | Independent 4-mode critic, Auditor, Architect & Mentor (`/advisor`) | **Preview (`v0.1.3`)** | [Ontogen-Advisor-0.1.3-win-x64.zip](https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.1.3/Ontogen-Advisor-0.1.3-win-x64.zip) |
| **Ontogen AI** | Offline local-first runtime (`llama.cpp` Ring 1 + UI) | **Preview (`v1.2.0`)** | [Ontogen-AI-1.2.0-win64.zip (Google Drive)](https://drive.google.com/file/d/1glBiKGfM3p1ex8set7X0svjFA7MAHjU8/view) |

- **Fixed-weight procedural neuroplasticity:** Capture failures once, validate candidate checks, and enforce **human-only approval/rollback** ([ADR-003](docs/adrs.md)).
- **Local-first & portable:** Append-only SQLite v2 registry (`.ontogen/registry.sqlite3`) and shareable `.ontogen/active.json` exports ([ADR-002](docs/adrs.md), [ADR-004](docs/adrs.md), [ADR-010](docs/adrs.md)).
- **Zero Python or Codex lock-in:** Native Rust Ring 0 binaries ([ADR-007](docs/adrs.md), [ADR-005](docs/adrs.md)).

---

## Downloads & Installation

### Ontogen Plugin (Windows x64 — `v0.4.2`)
```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/v0.4.2/Ontogen-Antigravity-0.4.2-win-x64.zip' -OutFile 'Ontogen-Antigravity-0.4.2-win-x64.zip'
Expand-Archive -Force .\Ontogen-Antigravity-0.4.2-win-x64.zip .\ontogen-pkg
agy plugin validate --strict .\ontogen-pkg\ontogen
agy plugin install .\ontogen-pkg\ontogen
```

### Ontogen Advisor (Windows x64 Preview — `advisor-v0.1.3`)
```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.1.3/Ontogen-Advisor-0.1.3-win-x64.zip' -OutFile 'Ontogen-Advisor-0.1.3-win-x64.zip'
Expand-Archive -Force .\Ontogen-Advisor-0.1.3-win-x64.zip .\advisor-pkg
agy plugin validate --strict .\advisor-pkg\ontogen-advisor
agy plugin install .\advisor-pkg\ontogen-advisor
```

### Ontogen AI (Windows x64 Portable Preview — `v1.2.0`)
- **Download (`1.06 GB`):** [Ontogen-AI-1.2.0-win64.zip (Google Drive)](https://drive.google.com/file/d/1glBiKGfM3p1ex8set7X0svjFA7MAHjU8/view) · **Source Branch:** [`standalone-ai`](https://github.com/jushhhhz/ontogen/tree/standalone-ai)
- **Quickstart:** Unzip anywhere on Windows and double-click `Start-Ontogen-UI.cmd` (opens `http://127.0.0.1:8787` with `ontogen.exe`, `llama-server.exe`, and `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` bundled).

> **macOS / Linux:** Build from source with `cargo build --release --locked -p ontogen-cli` or `cargo build --release --locked -p ontogen-advisor`.

---

## Documentation

| Document | Contents |
| :--- | :--- |
| [Architecture](docs/architecture.md) | Ring 0/1 design, distributions, and workspace map |
| [ADRs (`ADR-001`–`ADR-011`)](docs/adrs.md) | Core architectural, persistence, and evaluation decisions |
| [Benchmarks](docs/benchmarks.md) | `52/52` Plugin A/B results & methodological caveats |
| [Roadmap](docs/roadmap.md) | Status across Plugin, Advisor (`ADV-6`), AI, and Ring 2 |
| [SQLite Schema v2](contracts/registry/schema-v2.md) | Canonical registry schema & migration contract |
| [Verification CLI](contracts/verification/cli-contract.md) | `ontogen verify` subcommands & exit-code contract |
| [Invariants](specs/invariants.yaml) | Machine-readable project invariants |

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

Licensed under the [MIT License](LICENSE) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md).
