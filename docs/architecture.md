# Ontogen Architecture

Ontogen is a single-repository, native Rust Cargo workspace built around **fixed-weight procedural neuroplasticity**: capturing real failures, validating candidate adaptations, and enforcing explicit human approval without retraining model weights.

```mermaid
flowchart TB
  CORE["ontogen-core (Ring 0)<br/>SQLite v2 Event Log · Operation IDs · Failure-Taint · Approval & Rollback · Mechanical Checks"]
  CORE --> PLUGIN["Ontogen Plugin (Antigravity)<br/>ontogen-mcp · ontogen-cli · Review App UI"]
  CORE --> ADVISOR["Ontogen Advisor<br/>ontogen-advisor · 4-Mode Critic & Auditor"]
  CORE --> AI["Ontogen AI (Standalone)<br/>ontogen-inference · Ring 1 llama.cpp"]
```

## Ring 0 — Shared Core (`crates/ontogen-core`)
- **Append-Only SQLite v2 Registry:** `.ontogen/registry.sqlite3` (`PRAGMA user_version = 2`), `BEGIN IMMEDIATE` writes, `?mode=ro` reads, and idempotent `operation_id`s.
- **Failure-Taint & Human-Only Approval:** Any recorded candidate failure blocks approval; `approve` and `rollback` are never exposed as agent-callable MCP tools.
- **Portable Active Recipes:** Approved recipes export to `.ontogen/active.json` with `command_ref` SHA-256 verification.

## Distributions
- **Ontogen Plugin (`crates/ontogen-cli`, `crates/ontogen-mcp`):** Single native executable (`ontogen`) with zero Python runtime and zero Codex coupling, stdio MCP server, embedded Review App UI (`ui://ontogen/review.html`), and hybrid `verify`.
- **Ontogen Advisor (`crates/ontogen-advisor`):** Independent 4-mode critic, Auditor, Architect, and Mentor (`/advisor`) with deterministic workspace discovery, `coverage_mode: structural_only`, `CHANGELOG.md` reconciliation, and AAE queue scheduling.
- **Ontogen AI (`crates/ontogen-inference`):** Offline Ring 1 `llama.cpp` AVX2 CPU sidecar with `<5 ms` read-only SQLite snapshots, `[F#:L####]` line-tagged context slicing, span validation, and `.ontogen/standalone.sqlite3`.

## Workspace Map

| Path | Role |
| :--- | :--- |
| `crates/ontogen-core` | Shared Ring 0 SQLite v2 event registry, transactional migration, backup (restore disabled under [MEM-016](../contracts/registry/mem-016-containment.md)), mechanical checks |
| `crates/ontogen-cli` | Unified `ontogen` binary & `verify` dispatcher (`default`, `mechanical`, `behavioral`, `local`, `hybrid`) |
| `crates/ontogen-mcp` | Stdio MCP server + embedded MCP App Review UI |
| `crates/ontogen-inference` | Standalone Ring 1 `llama.cpp` sidecar, `[F#:L####]` slicer, span validator, `standalone.sqlite3` |
| `crates/ontogen-advisor` | Native `ontogen-advisor` binary (workspace discovery, spec authority, `CHANGELOG.md` engine, AAE queue) |
| `distributions/advisor` | Standalone Antigravity Advisor plugin bundle |
| `distributions/plugin` | Standalone Antigravity Ontogen plugin bundle |
| `specs/` & `contracts/` | Machine-readable requirements, invariants, release gates, and schema/CLI contracts |

## Related Contracts & Specs
- [SQLite Schema v2 Contract](../contracts/registry/schema-v2.md)
- [Verification CLI Contract](../contracts/verification/cli-contract.md)
- [Invariants Specification](../specs/invariants.yaml)
