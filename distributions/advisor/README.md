# Ontogen Advisor (`v0.1.2` — Early-Tester Preview)

Independent engineering critic, Auditor, Architect, and Mentor for Antigravity, paired with a native Rust structural assessment binary (`bin/ontogen-advisor.exe`).

## Usage
- Invoke `/advisor`, `/advisor quick`, `/advisor specs`, `/advisor roadmap`, or `/advisor status` in Antigravity.
- Run on-demand structural coverage directly:
  ```powershell
  bin\ontogen-advisor.exe assess --workspace <path> --json
  ```

## Platform & Scope Notes
- **Platform:** Prebuilt release bundles target **Windows x64** (zero Python dependency). On macOS/Linux, build from source: `cargo build --release --locked -p ontogen-advisor`.
- **Structural Coverage (`structural_only`):** `ontogen-advisor.exe` performs deterministic structural workspace/spec/Ontogen checks, changelog journaling, and AAE queue/hook scheduling; deeper semantic criticism is performed by the host Antigravity agent via `/advisor`. Live multi-repo LLM behavioral grading (`ADV-6`) is not yet completed.
- **Read-Only Default & `ADR-003`:** Source and specification review is read-only by default; never approves or rolls back Ontogen recipes.
- **Session Lifecycle:** Runs on `/advisor` invocation and Antigravity `Stop` hooks (`hooks.json`); no always-on background OS daemon outside sessions.
