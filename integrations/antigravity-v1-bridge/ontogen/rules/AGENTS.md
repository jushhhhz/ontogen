# Ontogen Standalone Antigravity Bridge

When `.ontogen/registry.sqlite3` or `.ontogen/active.json` is present in the workspace, activate the `ontogen-standalone` skill and invoke the native `ontogen` binary (`ontogen.exe` / `ontogen.cmd`) instead of reimplementing verification state.

- **Approval Boundary (`ADR-003`):** Never run `approve` or `rollback` autonomously; always present `review` / `unblind` results to the user for explicit approval.
- **Zero-Codex (`ADR-005`):** Standalone Antigravity distribution with zero Codex coupling.
