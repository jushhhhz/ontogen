# Changelog

All notable changes to the **Ontogen** monorepo (`ontogen-core`, `ontogen-inference`, `ontogen-mcp`, `ontogen-cli`, `ontogen-advisor`) are documented in this file.

## [Unreleased]

### Fixed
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
