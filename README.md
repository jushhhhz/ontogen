# ontogen

coding agents repeat the same mistakes across sessions. piling more prose into prompt rules or retraining weights every time something breaks doesn't scale.

**ontogen is my answer.** capture a real failure once, turn it into a scoped, verifiable check or procedure, and store it in a local append-only SQLite registry (`.ontogen/registry.sqlite3`) and shareable `.ontogen/active.json`—without retraining the underlying model.

**human approval is non-negotiable.** every candidate adaptation is isolated and evaluated, and any recorded failure blocks approval ([ADR-003](docs/adrs.md)). `approve` and `rollback` are never exposed as agent-callable MCP tools.

**one rust core, three focused tools.** native Rust Ring 0 (`ontogen-core`) with zero mandatory Python runtime ([ADR-007](docs/adrs.md)) and zero Codex coupling ([ADR-005](docs/adrs.md)), powering **Ontogen Plugin**, **Ontogen Advisor**, and **Ontogen AI**.

PRs and issues are welcome.

## install

### ontogen plugin (windows x64 — `v0.4.2`)

```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/v0.4.2/Ontogen-Antigravity-0.4.2-win-x64.zip' -OutFile 'Ontogen-Antigravity-0.4.2-win-x64.zip'
Expand-Archive -Force .\Ontogen-Antigravity-0.4.2-win-x64.zip .\ontogen-pkg
agy plugin validate --strict .\ontogen-pkg\ontogen
agy plugin install .\ontogen-pkg\ontogen
```

### ontogen advisor (windows x64 preview — `advisor-v0.1.3`)

```powershell
Invoke-WebRequest -Uri 'https://github.com/jushhhhz/ontogen/releases/download/advisor-v0.1.3/Ontogen-Advisor-0.1.3-win-x64.zip' -OutFile 'Ontogen-Advisor-0.1.3-win-x64.zip'
Expand-Archive -Force .\Ontogen-Advisor-0.1.3-win-x64.zip .\advisor-pkg
agy plugin validate --strict .\advisor-pkg\ontogen-advisor
agy plugin install .\advisor-pkg\ontogen-advisor
```

### ontogen ai (windows x64 portable preview — `v1.2.0`)

download [`Ontogen-AI-1.2.0-win64.zip` (1.06 GB, Google Drive)](https://drive.google.com/file/d/1glBiKGfM3p1ex8set7X0svjFA7MAHjU8/view) or inspect the [`standalone-ai`](https://github.com/jushhhhz/ontogen/tree/standalone-ai) branch. unzip anywhere on Windows and double-click `Start-Ontogen-UI.cmd` to open the offline local console at `http://127.0.0.1:8787` (`ontogen.exe`, `llama-server.exe`, and `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` bundled).

on macOS or Linux, build from source: `cargo build --release --locked -p ontogen-cli -p ontogen-advisor`.

## get started

three steps:

1. bootstrap a workspace with `ontogen init --preset rust-workspace` (or `python-persistence`, `appsec-cwe`).
2. run `ontogen verify --workflow code-verification` before shipping changes.
3. run `/advisor` in Antigravity (or `ontogen-advisor assess --workspace . --json`) when you want an independent 4-mode review.

## usage

run mechanical and hybrid verification from the CLI, or let Antigravity invoke the MCP server (`ui://ontogen/review.html`) for interactive recipe review:

```powershell
# run default mechanical verification
ontogen verify --workflow code-verification

# record a verification receipt
ontogen verify --workflow code-verification --record-receipt

# run an on-demand structural assessment with Advisor
ontogen-advisor assess --workspace . --json
```

`/advisor` structures every review into four modes: **Auditor** (observed facts vs. unknowns), **Critic** (highest-risk assumption or confound), **Architect** (concrete options + residual risks), and **Mentor** (one check you can run yourself).

<details>
<summary>the three tools & workspace map</summary>

| path | role |
|---|---|
| `crates/ontogen-core` | shared Ring 0 SQLite v2 event registry, transactional migration, backup/restore, mechanical checks |
| `crates/ontogen-cli` | unified `ontogen` binary & `verify` dispatcher (`default`, `mechanical`, `behavioral`, `local`, `hybrid`) |
| `crates/ontogen-mcp` | stdio MCP server + embedded MCP App Review UI |
| `crates/ontogen-advisor` | native `ontogen-advisor` binary (workspace discovery, spec authority, `CHANGELOG.md` engine, AAE queue) |
| `crates/ontogen-inference` | standalone Ring 1 `llama.cpp` sidecar, `[F#:L####]` slicer, span validator, `standalone.sqlite3` |
| `distributions/` | standalone Antigravity plugin & advisor bundles |
| `specs/` & `contracts/` | machine-readable requirements, invariants, release gates, and schema/CLI contracts |

</details>

<details>
<summary>guarantees & architecture decisions (ADR-001–ADR-011)</summary>

- **append-only SQLite v2 ([ADR-002](docs/adrs.md), [ADR-004](docs/adrs.md), [ADR-010](docs/adrs.md)):** `.ontogen/registry.sqlite3` uses `PRAGMA user_version = 2`, `BEGIN IMMEDIATE` writes, `?mode=ro` reads, and idempotent `operation_id`s.
- **human-only authority ([ADR-003](docs/adrs.md)):** `approve` and `rollback` are user-operated only; any recorded candidate failure blocks approval.
- **explicit inference ([ADR-009](docs/adrs.md)):** local LLM verification is opt-in only, and mechanical failures are never overridden by LLM verdicts.

</details>

<details>
<summary>empirical benchmarks & caveats</summary>

across 3 blind A/B experiments (`VaultFlow`, `Bastion`, `SyncQueue`), Ontogen-assisted runs scored **52/52 (100%)** vs. **47/52 (90.4%)** control, cutting escaped defects from **5 to 0**. these 52 checks span 11 paired tasks (not 52 independent subjects) and measure plugin workflow efficacy separately from standalone local-model evaluation. see [benchmarks](docs/benchmarks.md).

</details>

## why no autonomous approval?

a system that evaluates its own work should not be allowed to approve its own rules. keeping `approve` and `rollback` strictly human-operated ([ADR-003](docs/adrs.md)) ensures failed or noisy candidates stay blocked instead of silently rewriting your workflow.

## what's experimental (not shipped in the default plugin)

- **ontogen ai (`crates/ontogen-inference`):** local `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` is held `advisory_only` and the `standalone_v1` (`48/30`) release gate is `deferred_pending_model_selection` ([release-gates.yaml](specs/release-gates.yaml)).
- **ontogen advisor (`crates/ontogen-advisor`):** native checks report `coverage_mode: structural_only`; live multi-repo LLM behavioral grading (`ADV-6`) is still in progress.
- **ring 2 research:** CPU LoRA consolidation is decoupled from production and never required for the plugin or standalone runtime.

## docs

- [docs/README.md](docs/README.md) — documentation index ([architecture](docs/architecture.md), [ADRs](docs/adrs.md), [benchmarks](docs/benchmarks.md), [roadmap](docs/roadmap.md))
- [contracts/registry/schema-v2.md](contracts/registry/schema-v2.md) — canonical SQLite schema v2 & migration contract
- [contracts/verification/cli-contract.md](contracts/verification/cli-contract.md) — `ontogen verify` subcommands & exit-code contract
- [specs/invariants.yaml](specs/invariants.yaml) — machine-readable project invariants
- [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md)

## license

[MIT](LICENSE)
