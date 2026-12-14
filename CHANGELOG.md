# Changelog

All notable changes to the **Ontogen** monorepo (`ontogen-core`, `ontogen-inference`, `ontogen-mcp`, `ontogen-cli`, `ontogen-advisor`) are documented in this file.

## [Unreleased]

## [v0.5.0-rc.2 / advisor-v0.2.0-rc.2] - 2026-12-14 (Pre-release)

- **Breaking change (MEM-016).** Registry restore is disabled for every destination, including an empty one. The CLI exits 2 with a registry_restore_disabled JSON refusal. The core returns an error. Backup creation and diagnostics remain available. Keep existing workspaces and backups intact. This build cannot recover them.

- The optional CLI-only `ontogen probe` checks trusted Python suites on disposable copies. The standard verify command now withholds verified when only static test evidence is available. Mechanical exit behavior stays unchanged.
- Advisor reports conditional and three-rule conflicts, literal mismatches and import-chain evidence. Its workflow_guidance field identifies the source for each selected check. Both skills describe the coordinated workflow.

- Ontogen adds [verification confidence](contracts/verification/cli-contract.md) and Python assertion signals to mechanical reports. Existing decisions and schema v2 are preserved.
- Advisor checks scoped requirements for conflicting bounds, equality and exclusions within and across documents. For example, Latency <= 2 s conflicts with Latency > 2000 ms. Supported units include ms, s, min, h, decimal bytes and binary bytes through GiB. Review ambiguous wording and floating-point conversions manually.
- Release rehearsal used local Windows debug binaries. Before tagging, validate both optimized distributions, repeat timing checks and smoke-test loading in Codex. Preserve both prior plugin directories for restoration. Restoring binaries requires no workflow rollback or registry migration.

## [advisor-v0.1.2] - 2026-12-14

### Added
- `ontogen-advisor`: Implemented `ADV-7` GitHub Actions release workflow (`.github/workflows/release-advisor.yml`) with SHA-256 manifest (`2cc9da4`).
- `ontogen-advisor`: Implemented `ADV-6` isolated Arm A–D deterministic evaluation harness (`eval`) and baseline fixtures (`f50b10c`).
- `ontogen-advisor`: Implemented `ADV-5` Vision Guard (`external_spec_roots`, `detect_spec_conflicts`, and time-bounded controlled exceptions protecting `ADR-003`) (`ceab0ad`).
- `ontogen-advisor`: Implemented `ADV-4` Ontogen verification receipt integration (`verify`) and qualified candidate recipe proposals (`learn`) enforcing `ADR-003` user-only approval (`8833c08`).
- `ontogen-advisor`: Implemented `ADV-3` automated `.advisor/journal.jsonl` & idempotent `CHANGELOG.md` reconciliation (`5edc169`) and `ADV-2` debounced AAE dispatcher, `history.jsonl`, and `hooks.json` `Stop` hook (`c8d7d96`).
- `release`: Added Antigravity plugin distribution (`distributions/plugin/`), GitHub Actions release workflow (`.github/workflows/release-plugin.yml`), and `scripts/publish-release.ps1` (`v0.4.1`, `f8e8935`).

### Changed
- `docs`: Rewrote and polished `README.md` with Ontogen Advisor download link, platform notes, and tester scope guide (`582539f`, `55f5dc6`).

### Fixed
- `ontogen-advisor`: Matched canonical spec tokens (`PRD`, `TRD`, `SDD`, `ROADMAP`, etc.) across word boundaries in prefixed Markdown filenames (`fd393b4`).
- `ontogen-core`, `ontogen-advisor`: Preserved declarative checks in `active.json` and executed real assessments in queue dispatch (`a90502f`).
- `ontogen-core`: Drain `stdout` and `stderr` concurrently in `run_arm_case` to prevent pipe deadlock on verbose child processes (`a87d538`).

## [advisor-v0.1.0] - 2026-12-11 (Structural-Only MVP Preview)

> [!NOTE]
> Tag `advisor-v0.1.0` (`3b5ab33`) is a **structural-only MVP preview** (`ADV-1`). Full Revision `1.3` `v0.1.0` release gates (active-session `ADV-2` Adaptive Audit Engine scheduling, `ADV-3` automated `.advisor/journal.jsonl` changelog reconciliation, and `ADV-6` independent evaluation) remain pending.

### Added
- `ontogen-advisor`: Scaffolded `crates/ontogen-advisor` (`0.1.0-dev`) and `distributions/advisor/` plugin, packaged and installed globally (`8b45357`, `3b5ab33`).

### Changed
- `specs`: Reconciled `ONT-DB-001`/`002` status and marked approved specifications (`dcde639`).
- `release-gates`: Marked `standalone_v1` `1.5B` model as `advisory_only` and deferred `48/30` gate (`gate_status: deferred_pending_model_selection`) (`a01cf35`).
- `core`: Established G2 shared Cargo workspace baseline (`920c563`).

### Fixed
- `reliability`: Applied Codex audit stabilization patch (`15/15` tests passing) (`dc6ce1d`).
