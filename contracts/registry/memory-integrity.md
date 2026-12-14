---
status: proposed
phase: 44H.1
version: 1
---

# Memory integrity and workspace recovery

This is the target contract for 44H.2 through 44H.6. It grants no authority to change data. The current CLI does not yet enforce it. See the [acceptance matrix](../../specs/memory-integrity.json) and [existing registry contract](schema-v2.md).

Applies to ONT-COMMON-001, ONT-DB-001, ONT-DB-002 and ONT-SEC-001 under ADR-002, ADR-003, ADR-004, ADR-009 and ADR-010. Keep registry v2 append-only, immediate write transactions and read-only snapshots. Recipe approval and rollback remain owner-only, failure taint remains blocking, and verification defaults and mechanical precedence stay intact. The stricter retry rules below apply to standalone memory operations. They do not silently redefine existing same-kind registry event replay.

## H01. Identify the data that must agree

A workspace generation is a consistent cut of the registry, standalone database and required immutable artifacts. Track a stable workspace identity, a unique generation ID, schema versions, registry watermark and memory revision. Bind each learned version to a stable memory lineage, unique version ID, feedback event ID and digest, workspace, workflow, scope, family, instruction, optional decision pair, predecessor when applicable, and owner authorization record. Store immutable lifecycle events with operation identity, expected revision, reason, actor and resulting revision. Materialized status is derived. No contract requires this metadata to be added to registry v2 itself.

A version is eligible only if its origin resolves to the intended feedback event, identity and digest match, authorization covers the exact version, its lineage is valid and it is currently effective for that target. Reject missing, wrong-kind, foreign, cyclic and conflicting links. Verify on write, recovery and before delivery against the same generation. Reject cross-workflow attachment. A future explicit transfer requires a fresh approved destination correction with a recorded source link. Text similarity is insufficient.

## H02. Separate feedback from authority

Feedback records observations. A proposal is inert. A trusted owner action may authorize an exact scoped write or one-task selection. Bind approval to action, workspace, workflow, payload digest, expected revision and allowed lifetime. Check it at commit. Denial, cancellation, expiry, edited terms or stale revision cannot activate a version. A model response, proposed rule, feedback ID or tool visibility alone conveys no approval. Any durable owner edit requires fresh review of the final terms. The identity transport remains an implementation decision. Never promote benchmark credentials into production.

A verified one-task choice binds the task, decision key, target and eligible version. It expires on completion, cancellation or abandonment without changing durable preferences. Withhold unresolved conflicting choices for that target, identify the conflict and ask the owner. Continue independent targets. Uncertain lineage is never resolved by an override.

## H03. Retry and concurrency

For new memory writes require a stable operation ID scoped to the workspace. Store the versioned canonical request digest and original receipt atomically with the transition. Include action, workflow, origin ID and digest, family, explicit scope, full instruction, decision key/value, version and predecessor IDs as applicable, expected revision, reason and authorization identity. Canonicalize after defaults. Use UTF-8 JSON with recursively sorted keys, no insignificant whitespace, explicit nulls for absent optional fields, normalized slash separators and sorted unique scope patterns. Preserve case and instruction content. Reject invalid or ambiguous paths and duplicate object keys. Hash with SHA-256. Exclude generated timestamps, transport secrets and the operation ID itself from the payload digest.

After authenticating access, an exact committed retry returns the historical receipt marked replayed, even after subsequent revisions. It grants no current eligibility and performs no second mutation. A different payload under the same ID returns operation_mismatch. If equivalence cannot be established for legacy records return replay_unverifiable. New writes compare the current generation and expected revision inside the coordinated write boundary. Concurrent writers sharing an expected revision yield at most one new commit. No partial event, consumed approval without a recoverable outcome or success acknowledgment before durable commit. An ambiguous outcome requires reconciliation by ID before another write.

## H04. Define each transition

| Owner action | Required effect |
|---|---|
| Activate | Bind an authorized proposal to a new effective version. Preserve independent scopes. |
| Replace | Name the current head and successor in the same lineage. Atomically supersede the head and activate the successor. Do not retire the predecessor. |
| Retract | Name the exact current replacement and expected revision. Restore only its immediate eligible predecessor. When unavailable, record the retraction, withhold that lineage and request a new owner decision. Never skip back through history. |
| Retire | Permanently disqualify the named version, including a superseded one. Retiring a head does not restore its predecessor. An unrelated still-active rule can remain applicable. |
| Override | Apply H02 to one task only. No version or scope mutation. |
| Delete | Separate data-erasure process outside this contract. Retirement does not erase artifacts or backups. Preserve append-only registry guarantees and never imply deletion succeeded. |

A predecessor may return from superseded status only through a valid retraction. Recheck authorization, origin, scope, terminal events and independent conflicts. Retired, retracted, orphaned and quarantined versions cannot return automatically. Refuse stale heads without mutation. Never infer supersession from timestamp, wildcard specificity or a later contradictory instruction. Keep current CSV/JSON keyed limits. No implicit format expansion.

## H05. Orphans and legacy workspaces

Reproduced baseline: back up registry at T0, create feedback and an active memory at T1, then restore only T0 over that workspace. The later memory remains listed active while its feedback ID is unknown. Restoring the same backup into an empty directory instead loses standalone state. Neither outcome establishes full recovery.

Prevent the first case by refusing a registry-only replacement that cannot prove compatibility with retained state. On finding an existing orphan, preserve its bytes and history, exclude it immediately from retrieval, prompts, exports, overrides and effective counts, and report orphan_origin with opaque IDs and affected scope. A read-only check must not repair data. Report stored status separately from effective status. If the affected boundary cannot be determined, withhold the affected store. Continue verified independent scopes only. Never invent a feedback event, substitute a similar correction or delete evidence to pass validation.

Recovery requires an owner-selected coherent snapshot or an explicitly reviewed fresh correction and new version. Preserve a non-authoritative audit link to the excluded record. Validate again before release. Legacy rows lacking required proof remain readable for review with provenance_unverified. Do not fabricate historical approvals. Dry-run inventory and export a recoverable pre-migration copy before conversion. Preserve a damaged original separately for diagnosis. It cannot be certified as a healthy recovery point.

## H06. Backup products

Registry-only backup remains a compatibility product. Label its exclusions explicitly. A registry-only restore into an empty destination reports registry_only and cannot claim memory recovery. For populated workspaces block by default unless a staged validation proves the retained generation and every dependency remain compatible. Never silently merge or leave a newer standalone store bound to older feedback.

A complete workspace snapshot must capture both SQLite stores where present, referenced blobs, recipes and other required evidence, and identify optional external dependencies and intentional exclusions. Represent an absent component explicitly and reject absence with live dependents. Derived caches may be rebuilt. No implicit inclusion of credentials or unrelated workspace files. Treat snapshots as private and distinguish them from portable recipe exports.

Use a shared writer barrier or equivalent consistent-cut protocol, SQLite-consistent images including committed WAL state and pinned immutable artifacts. Reject generation drift and incomplete copies. Manifest fields include format version, snapshot and workspace IDs, generation and watermarks, creation time, component roles and schemas, relative paths, sizes, SHA-256 digests, dependency inventory and validation result. Require a trusted expected manifest digest or authenticated equivalent. A digest inside the same untrusted bundle does not establish origin.

## H07. Restore and interruption

1. Require explicit owner selection of source and destination. Validate identity or require a separately authorized clone. Refuse unknown schema versions, duplicate or escaping paths, missing required content and mismatched hashes before live changes.
2. Stage outside the live generation. Check both databases for integrity, required schema, event and version links, active eligibility, referenced artifacts and valid revision ordering. Reject invalid snapshots rather than silently omitting rows. Present counts, exclusions and later changes that would be lost. An old snapshot cannot silently reverse newer retirements. Preserve known terminal exclusions and require explicit reconciliation before exposing a historical generation. Where later history cannot be verified, open for review with automatic delivery disabled pending owner confirmation.
3. Before promotion acquire exclusive coordination, recheck destination generation and preserve a verified recovery point. For a damaged destination preserve a forensic copy and require explicit recovery handling. Block writers and prevent readers from mixing generations. Publish through a durable generation switch or journaled equivalent. Separate sequential file copies alone are insufficient.
4. Validate the published generation before reopening access. On crash or failure resume deterministically to a fully verified old or new generation. If neither is provable, block writes and delivery pending recovery. Retain the original and a diagnostic receipt. Never signal success for a partial restore.
5. Record a privacy-minimized receipt with operation ID, actor reference, source/destination generations, validation outcomes, component counts, exclusions and final disposition. No raw feedback, prompts, tokens or private paths in shared reports.

## Implementation order

44H.2 covers identity, write matching and effective read guards without migrating live data. 44H.3 must demonstrate snapshot and recovery gates before a schema migration. 44H.4 adds explicit versions. 44H.5 adds controlled predecessor restoration. 44H.6 reruns the entire acceptance matrix against actual binaries with disposable workspaces, recording artifact hashes, failures and release status. Existing synthetic tests are design evidence only.

See [Workspace recovery package v1](workspace-recovery-v1.md) for the 44H.3A proposal and disposable fixture boundaries.

## 44H.4 disposable version ledger (historical baseline 95542c3)

Run cargo test --offline --locked -p ontogen-core --test version_ledger. The experiment in crates/ontogen-core/tests/version_ledger.rs exercises MEM-011 in a fresh temporary database. No live store, migration, runtime retrieval or recipe authority participates.

Each lineage fixes one export workflow and one exact scope (alpha or beta). A version has a unique ID. A workspace-local operation ID identifies its creation. The row combines immutable request, digest, receipt, predecessor and per-lineage revision. The fixture derives the active head from the absence of a higher revision in its lineage. Earlier versions are superseded. Replacement never retires the predecessor. Returning to the original instruction creates a distinct successor. Independent lineages may disagree and the diagnostic view withholds the disputed choice.

An immediate transaction checks a synthetic grant against a sorted JSON request including the feedback digest, checks previous operations before head validation, and requires both the expected revision and named predecessor. An exact retry returns its historical receipt without reactivation. A new version and receipt commit in one insert. Append guards reject history edits through fixture connections. The source data and grants are synthetic. The tests assume authenticated access and cannot establish owner identity, expiry or protection against direct database replacement.

A fresh reader process must see JSON on alpha, its CSV predecessor superseded and beta unchanged. Additional tests cover rejected mutations, an aborted insert, competing writers, overlapping lineages, a pinned WAL reader and an older snapshot whose instruction matches a later head. The snapshot comparison is diagnostic only. The ledger has no retire or retract operation. Before 44H.5, replace the highest-revision shortcut with an explicit lifecycle projection capable of preserving terminal exclusions and distinguishing a superseded version from a retired one. The 44H.3 freshness witness assumes past heads were retired and cannot directly represent these replacement semantics. MEM-016 remains an operational blocker.


## 44H.5 disposable lifecycle projection

Run cargo test --offline --locked -p ontogen-core --test version_ledger. The same temporary ledger retains the seven MEM-011 regression tests. See crates/ontogen-core/tests/version_ledger.rs for schema and write boundaries and version_ledger/lifecycle.rs for decisions, scope probes and MEM-012 through MEM-015 experiments.

Each accepted operation appends an immutable event with the target, action, lineage revision, resulting head (possibly null), exact request and receipt. The heads view reads the latest event per lineage. A version's creation revision stays fixed. A restored head can therefore receive a new successor without pointing through a retracted version. The immediate transaction writes the version, when needed, and its event together. Exact request replay returns the prior receipt. A changed request or stale revision cannot alter the head.

- Retract requires the current replacement and its revision. Inspect only the named predecessor. Restore its original identity only if superseded and eligible. Otherwise append the retraction with a null head and request review. Leave the lineage inactive or propose a fresh scoped rule.
- Retire permanently excludes the named head or superseded version. Retiring the head leaves no head. An independent lineage stays independent.
- A restored head may still conflict at delivery. Withhold the disputed target and allow a choice only among its eligible conflicting versions for that call. The next task resolves from the ledger again. No durable override event exists.

The tests cover a separate read-only restart, replacement after restoration, no ancestor skipping, denied overrides, input exclusions, direct SQL guard checks, WAL reader isolation, interrupted event insertion, a historical snapshot and competing decisions. Retractions advance the event revision without creating a version. An older image cannot establish the latest event. No old image is promoted.

Scope is one disposable workflow, two exact first-level scopes and CSV/JSON. The exclusion table models external disqualifications, including orphaned evidence, quarantine, scope mismatch and withdrawn authorization. Owner grants and task choices are synthetic. No live authorization, recovery integration or migration is established. The separate 44H.3C.1 witness still models retirement only. Do not infer terminal retirement from supersession when designing the 44H.6 replay. MEM-016 remains open.

## 44H.5.1 event-aware freshness experiment

Run cargo test --offline --locked -p ontogen-core --test version_ledger witness::. See crates/ontogen-core/tests/version_ledger/witness.rs. This profile retains the earlier retirement-only 44H.3C.1 experiment separately. It uses the test ledger's event rows and reconstructs effective heads without consulting the heads view. It does not validate arbitrary database files.

For each accepted source, save a separate temporary reference file with one SHA-256 chain per lineage and retain its digest outside the candidate. Each link includes the workspace and generation fixture IDs, lineage, contiguous revision, previous digest, operation, action, target, previous and resulting heads, and request and receipt digests. Each operation is unique across the workspace. Only creation allocates a new version identity. Retraction may return to the recorded direct predecessor. Retirement and retraction are terminal for the named target. A disqualified predecessor leaves a null head. The fixture receipt records any modeled external exclusion at the time of retraction.

Report transition validity separately from history freshness. Reject malformed links, skipped revisions and duplicated effects. Compare every lineage in the union of candidate and reference. A matching prefix with missing suffix is STALE. A longer prefix-compatible candidate is AHEAD_UNVERIFIED. A conflicting link is DIVERGENT. Missing or damaged reference evidence is UNVERIFIED. A failed comparison anywhere withholds the whole candidate. MATCH permits fixture inspection only. No automatic delivery, restoration or publication follows.

The paired control returns identical Alpha and Beta choices for an old image and a valid restoration. The latter has a longer Alpha history. A separate control regresses only Beta. Full rollback of the reference and its pin still hides total loss. The synthetic source capture assumes a trusted reference and uses the same event replay code for both projections. This demonstrates relative continuity only. It does not authenticate owners, verify the integrity of every materialized table, prove a coherent cross-store cut or replace the MEM-016 production blocker.
