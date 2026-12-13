# Ontogen for Antigravity (0.4.0)

Ontogen is a standalone Antigravity plugin powered by a native **Rust core** (`ontogen.exe`) with typed **MCP tools**, an interactive **Review MCP App**, **lifecycle hooks**, **starter presets**, and **efficacy telemetry** — zero Python runtime required.

## Requirements
- **Antigravity** (`agy` CLI or Antigravity IDE / App)
- **Python 3.10+** (standard library only — zero `pip` dependencies; on Windows use `py -3` or `python`)

## Install

Extract the zip (or point directly at the `.zip` file) and run:

```powershell
agy plugin validate --strict ./ontogen
agy plugin install ./ontogen
agy plugin list
```

You can enable, disable, or uninstall **Ontogen** anytime in Antigravity's Customizations UI or via `agy plugin uninstall ontogen`.

## 5-Step Tester Quickstart

Once installed, open any project repository in Antigravity (or run `ontogen.py` directly from your terminal):

1. **Diagnose** (read-only, creates no `.ontogen/` directory):
   ```powershell
   py -3 ~/.gemini/config/plugins/ontogen/skills/ontogen-workflow/scripts/ontogen.py --workspace /path/to/repo doctor
   ```
2. **Record feedback** when a verification gap occurs:
   > *"Use Ontogen to record workflow feedback for this repo: persisted schema changes were tested only on newly written data, missing legacy fixture compatibility."*
3. **Propose a concise candidate recipe** (`propose`) and **evaluate** it on at least 3 paired held-out cases (`evaluate` or `suite register` + `run-eval`).
4. **Review & approve** from your terminal:
   ```powershell
   py -3 ~/.gemini/config/plugins/ontogen/skills/ontogen-workflow/scripts/ontogen.py --workspace /path/to/repo review CANDIDATE_ID
   py -3 ~/.gemini/config/plugins/ontogen/skills/ontogen-workflow/scripts/ontogen.py --workspace /path/to/repo approve CANDIDATE_ID EVALUATION_ID --export
   ```
5. **Auto-activation**: Because `.ontogen/` is now present, Antigravity automatically loads the active recipe before concluding code changes. To roll back at any time:
   ```powershell
   py -3 ~/.gemini/config/plugins/ontogen/skills/ontogen-workflow/scripts/ontogen.py --workspace /path/to/repo rollback --revision REVISION_ID --to baseline-v1 --reason "Revert to baseline" --export
   ```

## Recommended `.gitignore`

Keep private local feedback and SQLite history out of Git while optionally sharing the approved recipe snapshot (`.ontogen/active.json`):

```gitignore
.ontogen/*
!.ontogen/active.json
```
