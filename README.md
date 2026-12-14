# Ontogen

Hi, I am Jush and I am a veterinary student who just happens to come across agentic coding, enjoy my slop :D

> [!WARNING]
> **Experimental Stage:** Ontogen (**Ontogen Plugin**, **Ontogen Advisor**, and **Ontogen AI**) is currently in an experimental stage. Interfaces, schemas, and behavior may change between releases, and some features (such as registry restore under [MEM-016](contracts/registry/mem-016-containment.md)) are intentionally restricted. Use under supervision and keep backups of important workspaces.

Coding agents repeat the same mistakes across sessions. Piling more prose into prompt rules or retraining weights every time something breaks does not scale.

**Ontogen is a procedural alternative.** Capture a real failure once, turn it into a scoped, verifiable check or procedure, and store it in a local append-only SQLite registry (`.ontogen/registry.sqlite3`) and shareable `.ontogen/active.json`—without retraining the underlying model.

**Human approval is non-negotiable.** Every candidate adaptation is isolated and evaluated, and any recorded failure blocks approval ([ADR-003](docs/adrs.md)). `approve` and `rollback` are never exposed as agent-callable MCP tools.

**One Rust core, three focused tools.** Native Rust Ring 0 (`ontogen-core`) with zero mandatory Python runtime ([ADR-007](docs/adrs.md)) and zero Codex coupling ([ADR-005](docs/adrs.md)), powering **Ontogen Plugin**, **Ontogen Advisor**, and **Ontogen AI**.

Pull requests and issues are welcome.

## How Each Product Works

- **Ontogen Plugin (`ontogen-cli` + `ontogen-mcp`):** Runs inside your IDE as a single native binary and stdio MCP server. When a mistake happens, you record it as a scoped verification recipe, run deterministic mechanical checks (`command` + `forbid_regex`) alongside behavioral rubrics via `ontogen verify`, and review diffs, 15-item conciseness metrics, and paired evaluations in the embedded MCP App UI (`ui://ontogen/review.html`) before approving or rolling back.
- **Ontogen Advisor (`ontogen-advisor`):** Acts as an independent engineering critic via `/advisor`. It scans your repository, indexes specifications and roadmaps, checks for drift using working-content SHA-256 fingerprints (`coverage_mode: structural_only`), and structures every review into four modes: **Auditor**, **Critic**, **Architect**, and **Mentor**.
- **Ontogen AI (`ontogen-inference`):** Pairs the shared SQLite v2 registry with a local, offline `llama.cpp` AVX2 sidecar (Ring 1) and frozen `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` weights. Before inference, it takes a `<5 ms` read-only SQLite snapshot, slices context deterministically with `[F#:L####]` line tags, and enforces GBNF-constrained JSON output where every cited line range is validated against the exact source excerpt.

## Install

### Ontogen Plugin (Windows x64 — `v0.5.0-rc.2`)

Direct download: [`Ontogen-Antigravity-0.5.0-rc.2-win-x64.zip`](https://github.com/jushhhhz/ontogen/releases/download/v0.5.0-rc.2/Ontogen-Antigravity-0.5.0-rc.2-win-x64.zip) *(previous stable: [`v0.4.2`](https://github.com/jushhhhz/ontogen/releases/download/v0.4.2/Ontogen-Antigravity-0.4.2-win-x64.zip) · [All Releases](https://github.com/jushhhhz/ontogen/releases))*

```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/v0.5.0-rc.2/Ontogen-Antigravity-0.5.0-rc.2-win-x64.zip' -OutFile 'Ontogen-Antigravity-0.5.0-rc.2-win-x64.zip'
Expand-Archive -Force .\Ontogen-Antigravity-0.5.0-rc.2-win-x64.zip .\ontogen-pkg
agy plugin validate --strict .\ontogen-pkg\ontogen
agy plugin install .\ontogen-pkg\ontogen
```

### Ontogen Advisor (Windows x64 Preview — `advisor-v0.2.0-rc.2`)

Direct download: [`Ontogen-Advisor-0.2.0-rc.2-win-x64.zip`](https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.2.0-rc.2/Ontogen-Advisor-0.2.0-rc.2-win-x64.zip) *(previous preview: [`advisor-v0.1.3`](https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.1.3/Ontogen-Advisor-0.1.3-win-x64.zip) · [All Releases](https://github.com/jushhhhz/ontogen/releases))*

```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.2.0-rc.2/Ontogen-Advisor-0.2.0-rc.2-win-x64.zip' -OutFile 'Ontogen-Advisor-0.2.0-rc.2-win-x64.zip'
Expand-Archive -Force .\Ontogen-Advisor-0.2.0-rc.2-win-x64.zip .\advisor-pkg
agy plugin validate --strict .\advisor-pkg\ontogen-advisor
agy plugin install .\advisor-pkg\ontogen-advisor
```

### Ontogen AI (Windows x64 Portable Preview — `v1.2.0`)

Download [`Ontogen-AI-1.2.0-win64.zip` (1.06 GB, Google Drive)](https://drive.google.com/file/d/1glBiKGfM3p1ex8set7X0svjFA7MAHjU8/view) or inspect the [`standalone-ai`](https://github.com/jushhhhz/ontogen/tree/standalone-ai) branch. Unzip anywhere on Windows and double-click `Start-Ontogen-UI.cmd` to open the offline local console at `http://127.0.0.1:8787` (`ontogen.exe`, `llama-server.exe`, and `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` bundled).

On macOS or Linux, build from source: `cargo build --release --locked -p ontogen-cli -p ontogen-advisor`.

## Get Started

Three steps:

1. Bootstrap a workspace with `ontogen init --preset rust-workspace` (or `python-persistence`, `appsec-cwe`).
2. Run `ontogen verify --workflow code-verification` before shipping changes.
3. Run `/advisor` in Antigravity (or `ontogen-advisor assess --workspace . --json`) when you want an independent 4-mode review.

## Usage

Run mechanical and hybrid verification from the CLI, or let Antigravity invoke the MCP server (`ui://ontogen/review.html`) for interactive recipe review:

```powershell
# Run default mechanical verification
ontogen verify --workflow code-verification

# Record a verification receipt
ontogen verify --workflow code-verification --record-receipt

# Run an on-demand structural assessment with Advisor
ontogen-advisor assess --workspace . --json
```

`/advisor` structures every review into four modes: **Auditor** (observed facts vs. unknowns), **Critic** (highest-risk assumption or confound), **Architect** (concrete options + residual risks), and **Mentor** (one check you can run yourself).

<details>
<summary>The Three Tools & Workspace Map</summary>

| Path | Role |
|---|---|
| `crates/ontogen-core` | Shared Ring 0 SQLite v2 event registry, transactional migration, backup (restore disabled under [MEM-016](contracts/registry/mem-016-containment.md)), mechanical checks |
| `crates/ontogen-cli` | Unified `ontogen` binary & `verify` dispatcher (`default`, `mechanical`, `behavioral`, `local`, `hybrid`) |
| `crates/ontogen-mcp` | Stdio MCP server + embedded MCP App Review UI |
| `crates/ontogen-advisor` | Native `ontogen-advisor` binary (workspace discovery, spec authority, `CHANGELOG.md` engine, AAE queue) |
| `crates/ontogen-inference` | Standalone Ring 1 `llama.cpp` sidecar, `[F#:L####]` slicer, span validator, `standalone.sqlite3` |
| `distributions/` | Standalone Antigravity plugin & advisor bundles |
| `specs/` & `contracts/` | Machine-readable requirements, invariants, release gates, and schema/CLI contracts |

</details>

<details>
<summary>Guarantees & Architecture Decisions (ADR-001–ADR-011)</summary>

- **Append-only SQLite v2 ([ADR-002](docs/adrs.md), [ADR-004](docs/adrs.md), [ADR-010](docs/adrs.md)):** `.ontogen/registry.sqlite3` uses `PRAGMA user_version = 2`, `BEGIN IMMEDIATE` writes, `?mode=ro` reads, and idempotent `operation_id`s.
- **Human-only authority ([ADR-003](docs/adrs.md)):** `approve` and `rollback` are user-operated only; any recorded candidate failure blocks approval.
- **Explicit inference ([ADR-009](docs/adrs.md)):** Local LLM verification is opt-in only, and mechanical failures are never overridden by LLM verdicts.

</details>

<details>
<summary>Empirical Benchmarks & Caveats</summary>

Across 3 blind A/B experiments (`VaultFlow`, `Bastion`, `SyncQueue`), Ontogen-assisted runs scored **52/52 (100%)** vs. **47/52 (90.4%)** control, cutting escaped defects from **5 to 0**. These 52 checks span 11 paired tasks (not 52 independent subjects) and measure plugin workflow efficacy separately from standalone local-model evaluation. See [Benchmarks](docs/benchmarks.md).

</details>

## Why No Autonomous Approval?

A system that evaluates its own work should not be allowed to approve its own rules. Keeping `approve` and `rollback` strictly human-operated ([ADR-003](docs/adrs.md)) ensures failed or noisy candidates stay blocked instead of silently rewriting your workflow.

## What's Experimental (Not Shipped in the Default Plugin)

- **Ontogen AI (`crates/ontogen-inference`):** Local `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` is held `advisory_only` and the `standalone_v1` (`48/30`) release gate is `deferred_pending_model_selection` ([release-gates.yaml](specs/release-gates.yaml)).
- **Ontogen Advisor (`crates/ontogen-advisor`):** Native checks report `coverage_mode: structural_only`; live multi-repo LLM behavioral grading (`ADV-6`) is still in progress.
- **Ring 2 research:** CPU LoRA consolidation is decoupled from production and never required for the plugin or standalone runtime.

## Docs

- [docs/README.md](docs/README.md) — Documentation index ([Architecture](docs/architecture.md), [ADRs](docs/adrs.md), [Benchmarks](docs/benchmarks.md), [Roadmap](docs/roadmap.md))
- [contracts/registry/schema-v2.md](contracts/registry/schema-v2.md) — Canonical SQLite schema v2 & migration contract
- [contracts/verification/cli-contract.md](contracts/verification/cli-contract.md) — `ontogen verify` subcommands & exit-code contract
- [specs/invariants.yaml](specs/invariants.yaml) — Machine-readable project invariants
- [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md)

## License

[MIT](LICENSE)
