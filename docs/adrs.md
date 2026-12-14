# Architecture Decision Records (ADRs)

| ID | Title | Decision Summary |
| :--- | :--- | :--- |
| **ADR-001** | Stdlib-Only Python Origin | Original Python CLI used only Python 3.10+ stdlib (`sqlite3`, `json`, `argparse`, `difflib`, `subprocess`) with zero `pip` dependencies. |
| **ADR-002** | Append-Only SQLite Event Log | Store state transitions in `.ontogen/registry.sqlite3` using `BEGIN IMMEDIATE` for writes and `?mode=ro` for reads. |
| **ADR-003** | Strict Failure-Taint & Explicit Approval | Any recorded candidate failure blocks approval; `approve` and `rollback` remain user-operated and are never agent-callable via MCP. |
| **ADR-004** | Split Private Telemetry vs. Portable Recipes | Keep `.ontogen/registry.sqlite3` gitignored while exporting approved recipes to `.ontogen/active.json`. |
| **ADR-005** | Standalone Antigravity Distribution | Ship with a single root `plugin.json` and zero Codex coupling. |
| **ADR-006** | Separate Project Knowledge Vault | Keep long-form research notes and session logs in a separate knowledge vault, logically decoupled from build-critical source and specs. |
| **ADR-007** | Native Rust Ring 0 Core | Port Ring 0 (`ontogen-core`, `ontogen-cli`) to native Rust with bundled SQLite (`rusqlite`), eliminating any mandatory Python runtime in Windows bundles. |
| **ADR-008** | Single Monorepo & Cargo Workspace | Consolidate Plugin, Advisor, and Standalone Rust crates into one Git repository and shared Cargo workspace. |
| **ADR-009** | Unified `ontogen verify` Dispatcher | Preserve default `ontogen verify` behavior while adding explicit `mechanical`, `behavioral`, `local`, and `hybrid [--backend local]` subcommands; never override failed mechanical checks with LLM verdicts. |
| **ADR-010** | Canonical SQLite Schema v2 & `rusqlite 0.37` | Standardize on `PRAGMA user_version = 2`, `operation_id` partial unique index, transactional pre-backed-up migration with `PRAGMA integrity_check`, and `rusqlite 0.37` (`bundled`, `backup`). |
| **ADR-011** | Phase 2 External OSS Evaluation Protocol | Require `>= 50%` external non-`Kiki.ai` OSS cases (`>= 24/48`) with pinned commits, `incident_family_id` deduplication, randomized A/B blinding, and `30` separate retention cases (`b >= 6, c = 0`, McNemar `p < 0.05`, `0/30` retention regressions, `0` unsupported verified verdicts). |
