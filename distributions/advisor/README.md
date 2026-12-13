# Ontogen Advisor (`v0.1.0`)

Independent engineering critic, Auditor, Architect, and Mentor for Antigravity, with an optional native Rust structural assessment binary (`bin/ontogen-advisor.exe`).

## Usage
- Invoke `/advisor`, `/advisor quick`, `/advisor specs`, `/advisor roadmap`, or `/advisor status` in Antigravity.
- Run on-demand structural coverage directly:
  ```powershell
  bin\ontogen-advisor.exe assess --workspace <path> --json
  ```

## Scope & Limitations
- **Read-Only Default:** Source and specification review is read-only unless explicitly authorized.
- **Structural Coverage (`structural_only`):** `ontogen-advisor.exe` performs structural workspace/spec/Ontogen checks only; it does not assess behavioral alignment.
- **Approval Boundary (`ADR-003`):** Never approves or rolls back Ontogen recipes.
- **No Always-On Watchers:** On-demand only; no background desktop observation.
