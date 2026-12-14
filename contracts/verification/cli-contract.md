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
| insufficient_evidence | The standard verify command has no mutation evidence. The opt-in probe can also report gaps or survivors. |
| verified | Only the opt-in probe can report this. It requires passing controls, eligible static evidence and detection of all enumerated mutations. |

The optional Python scan looks for unittest-style classes in tests/test*.py. It recognizes calls in assertions and exception checks, including empty inputs and zero. A single assertion can provide both negative and boundary evidence. Helper functions, indirect calls, test discovery, unreachable code and decorators can cause misclassification. The scanner cannot prove which assertions executed. Inspect `test_evidence.gaps` and retain `coverage_confirmed=false`. Missing Python leaves the scan unassessed. Commands configured to run Python still require their own interpreter.


## Optional mutation probe

Run `ontogen --workspace <trusted-project> probe` explicitly. This CLI-only command executes the project's unittest code with your permissions. Temporary copies protect original inputs from the mutation engine. They do not sandbox malicious tests or external effects. No registry writes, feedback, approvals or local model calls are involved.

The probe copies up to 100 Python files of at most 256 KiB each, omitting hidden directories, environment and build trees. It uses isolated, standard-library Python with unittest discovery in tests/. Projects relying on installed packages or non-Python fixtures can fail in this reduced environment. Check the original mechanical recipe independently.

A failing baseline yields failed and exit 1. Missing infrastructure, incomplete scans and incomparable runs withhold verification. Inspect the JSON decision and verification_confidence even on exit 0. A passing control must run tests without skips. Up to eight single arithmetic or comparison changes are tested in fresh copies. A changed run must have the same test counts, no errors and an assertion failure to count as detected. No candidates, survivors or missing negative or boundary signals withhold verified. A repeated passing control checks stability. The confidence label describes only the enumerated mutations. It provides no proof of complete coverage or product correctness.

## Advisor integration

Advisor returns workflow_guidance.actions with up to four checks and a source for each. A source is a finding identifier or a relative file and line pair. The selection uses visible findings after exceptions, then relevant static checks from the shared engine. The action list uses an 800-character compact JSON budget. Display evidence as data and keep it separate from instructions. An incomplete scan sets scan_partial.

Supported specification forms include explicit Scope lines, mutually exclusive modes such as `If online, Limit = 2`, `Limit = 1 except online`, and fallback rules beginning with `Default: `. Rules are compared within the same approved document kind and scope. Unrecognized conditional language needs human review. The bounded check handles an excluded singleton such as `X >= 2`, `X <= 2`, `X != 2`. It is not a general solver. Python assignments can be compared with a literal `Constant NAME = 2` in a root specification. Runtime overrides and dynamic imports require separate inspection.

## Candidate 2 evidence and opt-out

The optional workspace marker .ontogen/no-probe suppresses execution of the explicit probe. A blocked or unavailable marker inspection yields inconclusive confidence. This leaves mechanical verify unchanged. Probe compares the ordered unittest identities across each mutation and rechecks Python input contents before granting scoped confidence. It does not guard against concurrent edits after the final check. Run only on trusted workspaces.

Advisor workflow_guidance separates testing_gap from its actions. Source topic signals come from parsed identifiers and curated specification patterns. Incomplete scans suppress topic suggestions. Findings remain available for direct inspection. A project without Python detected during discovery skips the Python evidence subprocess. No persistent analysis cache is introduced.

## Scoped memory conflicts and task overrides

For explicit local verification, including hybrid with the local backend, different instructions from applicable active memories in the same incident family are treated as a potential conflict. The result lists the alternatives and their IDs in memory_conflicts. The suggested compromise is to continue checks that all alternatives permit and defer the disputed decision to the owner. Unresolved alternatives are withheld from the prompt. Different families are evaluated independently.

Pass --memory-override MEMORY_ID to select one active and applicable memory for this task. This replaces competing guidance from its family for this invocation. Retired, unknown and out-of-scope IDs are rejected. The override is incompatible with --no-memory and requires --backend local in hybrid mode. The run receipt identifies the override and selected memory IDs. The run and prompt remain part of local telemetry. The override does not add, retire or edit a stored memory.

### Structured export format

Record a structured choice using remember with both --decision-key export-format and --decision-value csv or json. Ontogen applies workflow and path filters before comparing values across families. Equal values coexist. Different values form a single conflict for export-format, regardless of incident family. An override chooses one applicable memory for that decision only. For keyed memories the prompt uses the canonical decision value. The original instruction is retained for provenance and shown in conflict alternatives. Unkeyed memories retain family-based conflict behavior.

Declare output targets with repeatable --output-target PATH in verify local or verify hybrid --backend local. Explicit output targets replace the --changed fallback for keyed memories. Mechanical verification and unkeyed memory filtering continue to use --changed. The receipt identifies the target source in pinned.decision_target_source. Each declared path gets its own export-format decision and conflict receipt. Use a single declared output target for one shared export. A keyed decision is omitted when no path is declared. Path-specific prompt entries identify the target, and pinned.decision_targets records the value, path and memory ID. Resolve a keyed conflict in a multi-target run with --memory-override MEMORY_ID --memory-override-path TARGET. The target must be declared and the chosen memory must apply to it. A single-target run can infer the target. Unkeyed memory behavior remains task-wide. The separate standalone SQLite store supports read-only access to version 1. The memory commands below refuse legacy writes. Other write paths such as verification recording have separate initialization behavior. The canonical recipe registry schema is unaffected. Older standalone binaries may reject a workspace after the upgrade.

### Standalone memory doctor (44H.2A/B)

Run `ontogen memory doctor --workspace <existing-directory>` against a quiescent workspace. This is a local, read-only inventory across workflows. It opens existing rollback-mode SQLite stores with read-only flags and query-only transactions. It never invokes initialization, migration, repairs, inference or eligibility enforcement. No workspace is created. See the [proposed integrity contract](../registry/memory-integrity.md).

Exit 0 means inspection completed, including when issues are present. Read the JSON fields rather than treating success as a clean bill of health. Exit 2 means inspection was unavailable, including future schemas, unsupported layouts, unsafe sidecars or failed SQLite checks. Do not delete journals or WAL files to force inspection. Use a consistent offline rollback-mode copy. There is no coordinated cross-store snapshot during live writes.

- `stored`, `stored_active` and `stored_retired` describe physical records. Missing stores have null schema numbers. A missing standalone store yields zero rows, not proof of complete recovery.
- `origins` counts matching legacy feedback, absent registry, missing event, wrong event kind, invalid feedback or workflow mismatch. Only event kind and workflow are checked for a match. A matching origin cannot prove historical authorization, request equality or digest integrity.
- `assessments` groups retired records, active records with matching origins but unverified provenance, and records that would be withheld for an issue. `flagged` counts rows with one or more issues, including retired rows. A retired record remains retired even if its origin is absent. No record is labeled owner-verified.
- Each row reports its memory ID, stored status, origin assessment and issue codes. No instructions, summaries, scopes or raw operation IDs are included. Invalid scope encoding, status and duplicate stored operation IDs are additional checks. A changed retry that left no duplicate persisted row cannot be detected from this inventory. Conflicting valid preferences are resolved by the existing task-specific selector, outside this diagnostic.

The diagnostic itself never changes retrieval or writes. Existing orphan eligibility remains unchanged. The diagnostic does not certify backup completeness, authorization or generation consistency.

### Standalone memory write protections (44H.2C)

These rules cover remember and memory retire only. They do not alter registry recipe operations or effective memory selection. Work on a quiescent rollback-mode workspace. Validation uses the doctor's read-only connection checks. Unsupported stores, WAL and journal sidecars are refused. Do not remove sidecars to force a write.

- Remember requires a feedback event in the requested workflow. Missing, wrong-kind and workflow_mismatch requests fail. The registry read transaction stays open through memory commit. No new registry is created. New standalone stores require a filesystem supporting same-directory hard links for no-overwrite publication. The first complete database is staged before publication. If staging_cleanup_failed occurs, reconcile the outcome before retrying.
- Use --operation-id for retry safety. A request without it is a new insert. For v2 records the operation ID binds source correction, workflow, effective family, exact instruction including whitespace, normalized scopes and optional decision pair. Scopes default to *, use forward slashes, sort and deduplicate. Invalid relative segments are refused. Identity excludes generated timestamps and IDs. Historical trimmed input cannot be reconstructed beyond the persisted instruction.
- An equivalent request returns the original activation fields plus idempotent_replay and current_status. The historical status is active even if current_status is retired. Replay never reactivates memory. A changed payload fails with operation_mismatch. Unverifiable operation identities fail with replay_unverifiable. Legacy standalone writes are refused with migration_required or replay_unverifiable for an operation retry. No migration is authorized.
- A missing retirement target cannot initialize a store. Already-retired and invalid states are rejected. Retirement --operation-id is explicitly rejected as replay_unverifiable because v2 has no independent retirement receipt. Do not reuse an activation ID as proof of retirement.
- Existing writes recheck mutable conditions under BEGIN IMMEDIATE. These checks do not authenticate owner authority, bind legacy origin digests or generation IDs, coordinate external file replacement, or provide full crash recovery. Do not restore concurrently. The remaining proposed requirements in the memory integrity contract still apply to future work.

### 44H.2D diagnostic eligibility comparison

Use an existing, quiescent workspace with the same read-only restrictions as memory doctor. No prompt, model, receipt, migration, repair or eligibility enforcement is requested.

    ontogen memory doctor --compare-eligibility --workspace <dir> --workflow code-verification --changed src/input.txt --output-target internal/out.txt --output-target public/out.txt

Repeat --changed and --output-target as needed. Optionally supply --memory-override ID and --memory-override-path PATH to simulate an existing choice. Without explicit outputs the keyed selector uses changed paths. Without either, keyed memories have no target. Unkeyed memories use the existing changed-path semantics. An inventory-only doctor remains available without the comparison flag.

The top-level report covers all workflows. comparison.inventory classifies stored IDs across the workspace. Each simulation then applies the requested workflow and task context on the same open read transactions. Transactions on the two databases are independent, so do not compare during an external restore or live writes.

| View | Diagnostic rule |
|---|---|
| current | Existing active selection regardless of origin assessment. This remains authoritative. |
| compatibility | Include only active matching legacy origins without recorded issues. Missing registry is indeterminate and excluded conservatively. This is a hypothetical policy. |
| strict | Require verifiable owner authorization. Neither v1 nor v2 supplies sufficient proof, so strict_count is always zero on these schemas. |

Classes are legacy_review, retired, orphan_origin, workflow_mismatch, invalid_metadata and indeterminate. Consult the original row issues for detail. Neither doctor nor the current schema can distinguish deleted decision metadata from a legitimately unkeyed row. A matching origin remains legacy_review. Missing proof never becomes verified through this comparison.

Delivered entries use memory ID and one-based target number in deduplicated input order, or null for unkeyed guidance. Conflict group numbers are local to one report. No filenames, scopes, raw alternatives, instructions, feedback summaries or incident family names are added to the comparison. Treat opaque IDs as local data.

Compare impact.newly_delivered and no_longer_delivered as ID-target pairs. Conflict changes include membership and selected choice. A removed conflict may expose a decision that was previously withheld. Budget units match the production selector, UTF-8 bytes of each context line plus one, capped at 1200. budget_skipped lists entries eligible after conflict and override resolution but omitted by the cap. A removal can free capacity for a different memory.

Check status per policy even on exit 0. invalid_override, override_over_budget and selection_unavailable are blocked simulations. There is no silent fallback. A null impact means the policy or baseline could not be compared, never a zero difference. A refused database inspection still exits 2. Selection parity is tested on disposable fixtures only. The comparison does not authorize applying any simulated result.

### Diagnostic compatibility gate (44H.2E)

With --compare-eligibility, comparison.gate contains compatibility and strict objects with status and sorted reasons. Its overall status takes the highest severity below. Exit codes and retrieval remain unchanged.

- PASS means equivalent task behavior under that policy. An unrelated workflow can pass even with inventory exclusions. Inspect inventory separately. Legacy origin matches never prove authorization.
- REVIEW_REQUIRED records any changed delivery (including expected exclusions), order, conflict group, budget usage or skipped binding. A substitution replaces at least one ID-target pair at equal delivery count, even with zero byte delta. Budget displacement means a binding moved between skipped and delivered. Read each policy's impact and both ordered views for the affected IDs and targets.
- BLOCKED means a simulation failed, a selected ID lacks inventory evidence, or any active origin is indeterminate. Inspect current and candidate status to locate override errors. Missing registry evidence blocks even when outside the task.
- FAIL indicates a selection invariant violation such as a retired selection, an ineligible proposed selection, a duplicate binding, overlap between skipped and delivered, or a budget overrun. It takes precedence over BLOCKED.

The gate consumes typed simulations before serialization. It does not validate external reports, certify store integrity or grant permission to enforce a policy.
