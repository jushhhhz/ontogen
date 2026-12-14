# Roadmap & Current Status

| Track | Current Version | Status | Scope & Next Milestone |
| :--- | :---: | :---: | :--- |
| **Ontogen Plugin** | `v0.5.0-rc.2` (`v0.4.2` stable) | **Live** | In-IDE verification control plane, MCP App Review UI, hybrid `verify`, presets, zero Python runtime, zero Codex coupling. |
| **Ontogen Advisor** | `v0.2.0-rc.2` (`v0.1.3` preview) | **Preview** | Core mechanics (`ADV-0`–`ADV-5`) built: structural auditing (`coverage_mode: structural_only`), spec authority, `CHANGELOG.md` reconciliation, AAE queue, Ontogen receipts. Live multi-repo LLM behavioral grading (`ADV-6`) pending. |
| **Ontogen AI** | `v1.2.0` (`standalone-ai` branch) | **Preview / Deferred Gate** | Offline Ring 1 `llama.cpp` runtime + local UI; `Qwen2.5-Coder-1.5B-Instruct Q4_K_M` held `advisory_only` (`1,718.7 MB` measured vs `<= 2.2 GB` target); `standalone_v1` (`48/30`) gate `deferred_pending_model_selection`. |
| **Ring 2 Research** | — | **Decoupled** | Post-v1.0 CPU LoRA research; never a production runtime dependency. |
