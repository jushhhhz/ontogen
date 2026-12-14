# Ontogen Monorepo — Agent Governance

This repository is the unified source-code monorepo for **Ontogen** (`ontogen-core`, `ontogen-inference`, `ontogen-mcp`, `ontogen-cli`, `ontogen-advisor`).

## Canonical Knowledge & Specifications
- **Documentation:** [docs/README.md](docs/README.md) ([architecture](docs/architecture.md), [ADRs](docs/adrs.md), [benchmarks](docs/benchmarks.md), [roadmap](docs/roadmap.md))
- **Machine-Readable Specs:** `specs/requirements.yaml`, `specs/invariants.yaml`, `specs/release-gates.yaml`
- **Contracts:** `contracts/registry/schema-v2.md`, `contracts/verification/cli-contract.md`, `contracts/registry/mem-016-containment.md`, `contracts/registry/memory-integrity.md`
- **Optional Local Knowledge Vault (`ADR-006`):** Maintainers may keep long-form research notes and session logs in a separate local vault, decoupled from this repository.

## Mandatory Pre-Change & Verification Checklist
1. Identify affected requirement IDs (`ONT-*`) and ADRs (`ADR-001`–`ADR-011`).
2. Preserve non-negotiable invariants:
   - `registry.sqlite3` is append-only (`PRAGMA user_version = 2`, `BEGIN IMMEDIATE` writes, `?mode=ro` reads).
   - `approve` and `rollback` are strictly user-operated (never agent-callable via MCP).
   - `ontogen verify` default preserves Plugin `v0.4.0`; local LLM inference requires explicit `local` or `hybrid --backend local`.
   - Mechanical failures are never overridden by LLM verdicts.
3. Run `cargo test --workspace --locked` (`148` tests, **0 warnings**) before concluding any change.
