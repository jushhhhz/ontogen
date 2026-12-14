# Ontogen for Antigravity (0.5.0-rc.2)

Ontogen is a standalone Antigravity plugin powered by a native **Rust core** (`ontogen.exe`) with typed **MCP tools**, an interactive **Review MCP App**, **lifecycle hooks**, **starter presets**, and **efficacy telemetry** — zero Python runtime required.

## Requirements
- **Antigravity** (`agy` CLI or Antigravity IDE / App)
- **Zero Python Runtime Required** (`ontogen.exe` starts without Python; Python 3 is only needed when running Python-targeted recipe checks or optional mutation probes)

## Install

Extract the zip (or point directly at the `.zip` file) and run:

```powershell
agy plugin validate --strict ./ontogen
agy plugin install ./ontogen
agy plugin list
```

You can enable, disable, or uninstall **Ontogen** anytime in Antigravity's Customizations UI or via `agy plugin uninstall ontogen`.

## 5-Step Tester Quickstart

Once installed, open any project repository in Antigravity (or run `ontogen.exe` directly from your terminal):

1. **Diagnose** (read-only, creates no `.ontogen/` directory):
   ```powershell
   & "$env:USERPROFILE\.gemini\config\plugins\ontogen\bin\ontogen.exe" --workspace /path/to/repo doctor
   ```
2. **Record feedback** when a verification gap occurs:
   > *"Use Ontogen to record workflow feedback for this repo: persisted schema changes were tested only on newly written data, missing legacy fixture compatibility."*
3. **Propose a concise candidate recipe** (`propose`) and **evaluate** it on at least 3 paired held-out cases (`evaluate` or `suite register` + `run-eval`).
4. **Review & approve** from your terminal:
   ```powershell
   & "$env:USERPROFILE\.gemini\config\plugins\ontogen\bin\ontogen.exe" --workspace /path/to/repo review CANDIDATE_ID
   & "$env:USERPROFILE\.gemini\config\plugins\ontogen\bin\ontogen.exe" --workspace /path/to/repo approve CANDIDATE_ID EVALUATION_ID --export
   ```
5. **Auto-activation**: Because `.ontogen/` is now present, Antigravity automatically loads the active recipe before concluding code changes. To roll back at any time:
   ```powershell
   & "$env:USERPROFILE\.gemini\config\plugins\ontogen\bin\ontogen.exe" --workspace /path/to/repo rollback --revision REVISION_ID --to baseline-v1 --reason "Revert to baseline" --export
   ```

## Recommended `.gitignore`

Keep private local feedback and SQLite history out of Git while optionally sharing the approved recipe snapshot (`.ontogen/active.json`):

```gitignore
.ontogen/*
!.ontogen/active.json
```
