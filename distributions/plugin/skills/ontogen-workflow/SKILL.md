---
name: ontogen-workflow
description: Use Ontogen when asked to verify a code change using the project's active recipe, record explicit workflow feedback, compare a proposed verification recipe on held-out cases, or inspect its evaluation and approval history.
---

# Ontogen

Ontogen `0.4.2` is powered by a native Rust core (`ontogen.exe`) exposing typed **MCP tools** (`ontogen-core`), an interactive **Review MCP App** (`ui://ontogen/review.html`), **lifecycle hooks** (`hooks.json`), and a **CLI** (`bin/ontogen.exe`). Zero Python runtime is required.

- **Initialize with Starter Presets**: Run `ontogen_init` (`python-persistence`, `appsec-cwe`, `rust-workspace`) to bootstrap a repo with battle-tested mechanical checks and behavioral rubrics.
- **Verify & Telemetry**:
  - `ontogen_status`: Query the active recipe, revision, and path applicability (`changed: [...]`).
  - `ontogen_verify`: Execute mechanical checks (`command`, `forbid_regex`) attached to the active recipe, record a telemetry receipt, and return the behavioral rubric.
  - `ontogen_record_run` / `ontogen_telemetry`: Track `caught_defect`, `elapsed_ms`, `signal_per_1k_chars`, and `prune_candidates`.
- **Evolve & Evaluate**:
  - `ontogen_feedback`: Record sanitized workflow feedback summaries.
  - `ontogen_propose`: Register a concise candidate recipe (<= 15 items) with optional `applies_to` globs and `checks`.
  - `ontogen_run_eval`: Execute paired blind suite checks against baseline and candidate directories.
  - `ontogen_review`: Renders the interactive **Ontogen Review MCP App** (unified diff, conciseness meter, paired evaluations, and human-operated **Approve & Export** / **Rollback** buttons).
- **CLI Commands (`bin/ontogen.exe`)**: `doctor`, `suite register|show`, `evaluate`, `approve [--export]`, `rollback [--export]`, `suggest-globs`, `export-active`, `import-active`, `history`.
