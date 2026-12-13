---
name: ontogen-standalone
description: Thin Antigravity bridge to Ontogen AI Standalone (native Rust Ring 0 + llama.cpp Ring 1).
---

# Ontogen Standalone (`v1.0.0+`)

Use `ontogen.cmd` (or `ontogen.exe` / `ontogen.sh`) to run offline verification, scoped memory, and blinded evaluation:

- `ontogen doctor` — read-only workspace & schema diagnostics (`user_version = 2`).
- `ontogen status` — inspect active recipe & revision.
- `ontogen verify --task "..." --diff <PATH> --log <PATH> --profile 8gb|16gb|auto` — offline GBNF-constrained verification with `[F#:L####]` span validation.
- `ontogen remember <FEEDBACK_ID> --instruction "..."` / `ontogen memory list` / `ontogen memory retire <ID> --reason "..."` — scoped memory lifecycle.
- `ontogen eval validate-dataset | prepare-blind | grade | unblind` — blinded A/B evaluation with exact McNemar `p`-value.
- `ontogen backup --to <PATH>` / `ontogen restore --from <PATH> --sha256 <HEX>` — online SQLite backup & atomic restore.
