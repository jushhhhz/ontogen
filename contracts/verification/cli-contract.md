---
status: approved
---

# Unified `ontogen verify` CLI Contract (`ADR-009`)

## Command Family
| Command | Behavior |
| :--- | :--- |
| `ontogen verify [--workflow W] [--changed ...] [--record-receipt]` | Exact Plugin `v0.4.0` default: runs mechanical checks (`command` + `forbid_regex`) and returns `behavioral_rubric`. |
| `ontogen verify mechanical [--workflow W] [--changed ...] [--record-receipt]` | Explicit mechanical-only verification. |
| `ontogen verify behavioral [--workflow W] [--changed ...]` | Returns active `behavioral_rubric` and applicability without running mechanical checks or local LLM. |
| `ontogen verify local --task T [--diff D] [--log L] [--file F]... [--model M] [--llama-bin B] [--server-url U]` | Explicit Ring 1 `llama.cpp` verification with `[F#:L####]` span validation. |
| `ontogen verify hybrid [--backend local] [--workflow W] [--changed ...] [--record-receipt] [--task T] ...` | Runs mechanical checks first; if `--backend local` is specified, runs local LLM verification too. `overall_passed = all_mechanical_passed && local_verdict_supported`. |

## Invariants
- Local inference is **never** invoked implicitly by `ontogen verify`.
- Missing `llama-server` or GGUF model returns an explicit non-zero error (no silent fallback).
- Mechanical failures are **never** overridden by LLM verdicts.

## Verification confidence

Mechanical reports include an additive `verification_confidence` field. Existing consumers can keep using `decision` and `all_mechanical_passed`. Confidence never changes the exit decision or authorizes approval.

| Value | Interpretation |
|---|---|
| failed | Mechanical verification failed. |
| inconclusive | No usable complete scan, no passing python-unittest command, or no definitive mechanical outcome. |
| insufficient_evidence | Mechanical checks passed but eligible assertions were fewer than two, or negative or boundary evidence was absent. |
| verified | Mechanical checks passed and the static evidence threshold was met. |

The optional Python scan looks for unittest-style classes in tests/test*.py. It recognizes calls in assertions and exception checks, including empty inputs and zero. A single assertion can provide both negative and boundary evidence. Helper functions, indirect calls, test discovery, unreachable code and decorators can cause misclassification. The scanner cannot prove which assertions executed. Inspect `test_evidence.gaps` and retain `coverage_confirmed=false`. Missing Python leaves the scan unassessed. Commands configured to run Python still require their own interpreter.
