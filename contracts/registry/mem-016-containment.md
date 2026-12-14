# MEM-016 registry-only restore containment

## Current behavior under 44H.6D.2

Owner-authorized refusal only. MEM-016 is contained at the registry restore entry point in this source revision. No platform is qualified for publication. Even fresh recovery is disabled. The prior staging experiment exposed changes after verification despite a cooperative lock.

For every parsed restore request, the CLI bypasses workspace discovery, prints the following JSON to stdout and exits 2. The core restore_registry signature remains available and returns Err with the same JSON message. Neither path inspects the source or destination. The required --from argument and optional --sha256 and --no-safety-backup flags remain parseable. No option overrides refusal. Invalid command syntax still uses normal argument errors.

```json
{"version":1,"product":"registry_only","status":"refused","reason":"registry_restore_disabled","effect":"none","exclusions":["standalone","memories","runs","artifacts","recipes","models"],"memory_recovered":false}
```

Backup creation, doctor, eligibility simulations and existing orphan behavior are unchanged. Keep the workspace and backup intact. There is no supported registry restore in this build. This containment neither repairs earlier orphans nor satisfies MEM-020 recovery availability. No staging, migration, repair or recovery is authorized.

## Deferred recovery design

The remainder is the 44H.6C.1 proposal against 9212c84. Its success cases and detailed refusal precedence are deferred. They do not apply to the unconditional guard above. This narrows the future compatibility exception in [memory integrity](memory-integrity.md) for the first containment release. See MEM-020 for product labeling and [the 18 acceptance cases](../../specs/mem-016-containment.json) for exact stimuli and observations. ONT-COMMON-001, ONT-DB-001/002 and ONT-SEC-001 under ADR-002/003/004/009/010.

## Safety rule

A registry-only operation may create one new isolated registry. It must never replace an existing Ontogen destination. Even an identical candidate cannot establish historical authorization or uninterrupted eligibility. No receipt is a permit for a later operation. Existing orphans require separate review. Never alter their status, fabricate evidence, issue overrides or run migrations here.

The protected destination is the entire .ontogen entry in a separately selected, existing recovery root. A1 uses an empty root. Ordinary unrelated project files cannot be treated as evidence of an empty recovery root. Require a dedicated empty root at admission. Refuse any existing .ontogen entry, even an empty directory, file, link, junction, lone sidecar, standalone-only or unknown state. Reject ambiguous paths, candidate and destination aliases, unreadable state, untrusted parent changes and unsupported filesystem guarantees. Require stable parent identity through commit. If dedicated isolation cannot be established, refuse. Store the backup outside the root.

## Required sequence for a future implementation

1. Enforce in ontogen-core::db::restore_registry before any destination creation, safety copy, temporary file or database initialization. CLI and direct callers must share this guard. Check occupied destinations before candidate validation so disabling a safety backup or omitting a digest cannot change that refusal. Lookup errors are uncertain, never absent.
2. Require an independent expected SHA-256 supplied from a trusted backup record. Treat this as byte identity only. Reject missing or mismatched pins, sidecars, WAL mode and ambiguous source state. Pin the source identity and prevent changes across capture or refuse. Do not validate a name then reopen it unchecked. Check identity and bytes again when staging ends. Any observed change through the staging seal must abort. The guarantee applies to the captured image, not subsequent unrelated edits to the backup.
3. Use an exclusively owned private sibling on the same filesystem, outside the destination. Copy the exact pinned bytes. Validate that image read-only, including integrity, v2 events schema, required columns, constraints, indexes and ordered event inventory. Do not initialize or upgrade. Compare the staged digest with the pin. Close handles and make staged contents durable before exposure. The staging directory contains only registry.sqlite3.
4. Reserve and expose the complete .ontogen directory in one atomic operation that fails if any entry already occupies its name. A normal replacing rename, an advisory lock ignored by other writers or a final exists check cannot substitute. Prove the no-replace primitive on every supported platform. Until proven, refuse. A writer that creates the destination first wins. Later independent writes after commit are outside this operation. Never expose an empty reservation as a usable registry.
5. Verify the result and durability before acknowledging success. If publication may have occurred but cannot be confirmed, report indeterminate and require independent reconciliation. Never delete a destination or retry a replacement to resolve uncertainty. Remove only provably owned private staging. An interrupted process may leave private evidence outside the root. Reopen and compare against the trusted record before any further action.

## Compatibility and receipts

- Current restore --from accepts an optional --sha256 and can overwrite a populated registry. Proposed behavior requires --sha256 for fresh recovery and refuses all in-place replacements. The core Option may remain source-compatible, but None cannot publish. Keep --no-safety-backup accepted with no effect on containment. No force switch. Backup creation remains unchanged.
- Existing users must keep the original workspace and supply a separate empty recovery root. No automatic import, merge, selection change or switch to the result. An unpinned legacy backup requires review. Computing a digest from the same untrusted file cannot establish independent trust.
- Treat this as a breaking behavioral and response change. Update CLI help, release notes, recovery instructions and consumers of restored_from, registry_path, sha256, schema_version, event_count and safety_backup before release. Keep sensitive correlation evidence local. Share only the allowlisted receipt below.
- Proposed receipt fields are version (1), product (registry_only), status (registry_only, refused or indeterminate), reason (stable code), effect (created, none or unknown), exclusions (standalone, memories, runs, artifacts, recipes, models), and memory_recovered (false). Exclusions describe unavailable products even if the registry references them. No private paths, digests, identifiers, event bodies, prompts or raw error text. Only confirmed creation returns exit 0. Refusal returns nonzero and none. Ambiguous commit returns nonzero and unknown. A killed process may emit nothing.

## Transition and evidence gates

Preserve the 9212c84 characterization evidence. In 44H.6D only after separate authorization, change restored_registry_leaves_orphan_observable_without_repair into refusal plus an independently constructed legacy orphan inspection. Split acceptance_restore_surfaces into A1 labeling and A3 preservation. Update test_backup_restore_and_failure_taint_and_rollback in convergence.rs to verify a fresh recovery and populated refusal while retaining history and prior unrelated checks. Review scripts/replay_44h6.py and version its evidence mapping before changing assertions. Historical verdicts cannot follow reused test names.

Run all cases on disposable data only. Capture independently observed before and after file inventory, bytes, origin links, status, decision and run references and applicable doctor selections. No model delivery. In writer cases compare to writer-only effects. Check receipts and stderr for private canaries. Use synchronized process barriers, not sleeps. For each case retain case ID, revision, binary hash, platform, observed disposition and evidence result outside shared receipts. Block acceptance on missing evidence, unexpected mutation, new sidecars, migrations, extra winners, unverified success, privacy leaks or bypasses. Preserve behavioral coverage of the 146-test baseline. Require fresh-process checks and zero compiler warnings. No real data, enforcement, production versioning, live restore, migration, publication, 44D or model calls in this phase.

## 44H.6C.1 decision rules

These rules control the preceding proposal wherever a detail was previously ambiguous. They apply only to restore. No platform is qualified by this document.

### Explicit destination and refusal order

Preserve the original workspace argument. Dispatch restore before generic workspace discovery or canonicalization. Pass the explicit path through the shared core guard. Direct callers must supply the intended root. No automatic discovery, fallback, parent selection or implicit directory creation. Other commands retain existing resolution. For well-formed restore requests, apply the first matching rule below. Keep --sha256 optional at parse time to preserve precedence, including an explicitly supplied empty value.

1. Absent workspace yields workspace_required. An empty or missing root, ambiguous path, redirection in the root or its ancestors, failed lookup or untrusted parent identity yields uncertain_state. Inspect original components without following links. Validate stable identity before using a normalized path.
2. Under a trusted root, an existing .ontogen entry of any kind yields destination_exists, including a dangling link. Do not follow it. Other entries alone yield recovery_root_not_empty. An explicitly selected empty child of a project is eligible. Never touch the parent project. Unqualified filesystem or unavailable isolation yields uncertain_state.
3. Missing digest yields digest_required. Anything except exactly 64 ASCII hex digits yields invalid_digest. Accept either letter case. An unpinned legacy backup remains untouched for separate inspection. No trust-on-first-use or automatic pin generation.
4. Unsafe source identity, aliases, WAL, sidecars or inability to establish stable capture yield uncertain_state. Digest inequality on a stable source yields digest_mismatch. Unreadable SQLite structure or invalid v2 schema yields invalid_candidate. On a readable database check user_version first, returning unsupported_schema for any version other than 2. No downgrade or upgrade.
5. During staging, changed pinned source identity or contents yields candidate_changed. Lost parent identity or unknown state yields uncertain_state. A competing destination claim after admission yields destination_raced, including an empty directory. Refuse pre-commit cancellation as interrupted. Once commit might have happened, uncertainty always takes precedence and yields indeterminate with reconciliation_required.

### Capture, commit and platform evidence

Capture begins when the source identity and expected digest are bound. Keep a stable source handle and guard the source against writes or refuse. A seal requires verified staged bytes, completed schema and inventory checks and a final match of the source path identity, pinned handle, sidecar state and content. Protect the private staged image from substitution through publication. Later changes solely to the original source do not invalidate sealed bytes. In C2 inject observable changes at controlled barriers. If the platform prevents a mutation, record that separately and exercise the mismatch branch with a deterministic fault injector. A prevented edit alone cannot count as an observed mismatch.

Initial qualification targets only an explicitly tested local Windows filesystem and OS build. Record volume type, build, same-volume capability and the actual no-replace operation. Unknown, network, synchronized, redirected and cross-volume configurations fail closed. A platform is eligible only after a disposable capability harness proves parent identity retention, atomic no-replace against existing empty and populated targets, competing claims, complete visibility to concurrent readers and fresh-process recovery across termination points. Synchronize contenders after admission and release at commit. A refusal on an unqualified platform is never a passing positive control. Separate process termination from power-loss durability. No power-loss guarantee is established here.

### Receipt and evidence boundaries

Each subcase inherits its parent assertion. Default setup uses an explicit empty trusted root, qualified environment, stable valid v2 backup outside it and correct independent pin unless the stimulus changes them. A parent passes only if every child passes independently. Record unexecuted and blocked outcomes separately. These definitions supersede the previous mixed parent outcomes.

Only registry_only with isolated_registry and created, refused with a listed refusal code and none, or indeterminate with reconciliation_required and unknown are wire combinations. Use the exact version 1 allowlist above for both CLI and core. Keep stderr free of raw errors and private canaries. The matrix labels contended/single_winner and no_receipt/killed_before or killed_after are harness observations only. Process termination produces no synthetic receipt. For a lost acknowledgment, inspect the image independently. Never infer success from an absent reply. Store no extra private records by default. A local test harness may compare schema version, counts and digests in memory. Any future retention beyond existing authorized evidence requires explicit approval.

### A1.4 ordinary backup round trip

Create a disposable v2 source with multiple ordered events via the ordinary CLI. Capture the expected ordered rows independently. Run the unchanged backup --to command outside both roots. Retain the returned SHA-256 separately in harness memory and compare it with an independent file hash. Supply that recorded value to restore --from with explicit --workspace and --sha256 on a second empty root. No manual checkpoint, editing, repacking or rehashing to manufacture eligibility. If ordinary output is refused, record a release-blocking compatibility failure. Reopen the result in a fresh process, verify the source rows, event count, schema, exact backup digest, success receipt and exclusions. Check source and backup preservation. A1.2 checks nested-root routing. A1.3 repeats against an already created target. This control tests transport integrity only. No external authenticity claim.
