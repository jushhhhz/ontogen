# Ontogen Monorepo — Agent Governance

This repository is the unified source-code monorepo for **Ontogen** (`ontogen-core`, `ontogen-inference`, `ontogen-mcp`, `ontogen-cli`).

## Canonical Knowledge & Specifications
- **Obsidian Vault (Product & Research):** `C:\Users\Jush\Documents\Ontogen Project Vault\00 - Ontogen Project Home.md`
- **Governance Hub:** `C:\Users\Jush\Documents\Ontogen Project Vault\Governance\00 - Governance Hub.md`
- **Machine-Readable Specs:** `specs/requirements.yaml`, `specs/invariants.yaml`, `specs/release-gates.yaml`
- **Contracts:** `contracts/registry/schema-v2.md`, `contracts/verification/cli-contract.md`

## Mandatory Pre-Change & Verification Checklist
1. Identify affected requirement IDs (`ONT-*`) and ADRs (`ADR-001`–`ADR-011`).
2. Preserve non-negotiable invariants:
   - `registry.sqlite3` is append-only (`PRAGMA user_version = 2`, `BEGIN IMMEDIATE` writes, `?mode=ro` reads).
   - `approve` and `rollback` are strictly user-operated (never agent-callable via MCP).
   - `ontogen verify` default preserves Plugin `v0.4.0`; local LLM inference requires explicit `local` or `hybrid --backend local`.
   - Mechanical failures are never overridden by LLM verdicts.
3. Run `cargo test --workspace` and verify **0 warnings** before concluding any change.
