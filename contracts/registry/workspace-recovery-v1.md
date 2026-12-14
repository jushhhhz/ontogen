# Workspace recovery package v1

44H.3A defines the proposed wire format and fixture expectations for [H05 through H07](memory-integrity.md). No runtime command accepts this format yet. The original registry backup remains a partial product. A raw registry file has no implied manifest or generation.

## Package boundary

Use a private directory with one UTF-8 manifest.json and only its listed regular files. The mandatory fields below define v1. Reject duplicate JSON keys, unknown formats, unsupported schemas, missing fields and invalid types. Hash exact file bytes with SHA-256. The owner supplies the expected manifest digest through a separate trusted channel. Never accept a digest supplied only inside the package. Receipts belong outside the immutable package.

| Field | Value and constraint |
| --- | --- |
| format, product | Integer 1 and either workspace or registry_only |
| workspace, snapshot, generation | Nonempty opaque strings for stable workspace, unique capture and coherent source generation respectively. Never derive identity from a path. |
| created_utc | RFC 3339 UTC string. Time cannot establish ancestry. |
| registry_watermark, memory_revision | Nonnegative integer event and lifecycle high-water marks in that generation. Null means unavailable or absent. Unknown history precludes automatic delivery. |
| components | Array of records with role, path, schema, bytes and sha256. Use integer SQLite schema versions, null for opaque artifacts, nonnegative byte lengths and lowercase 64-digit hex hashes. |
| dependencies | Array of edges with from and requires paths. Both must resolve to inventoried components. Independently trace references from staged records to detect omitted dependencies. |
| absent, excluded, external | Arrays of distinct role or dependency identifiers. Distinguish nonexistent stores, intentionally omitted content and optional external dependencies. None may satisfy a required reference. |
| validation | fixture_only for synthetic packages. A future consistent capture uses captured only after verifying its cut. Neither value grants restore authority. |

Use registry at stores/registry.sqlite3 and standalone at stores/standalone.sqlite3, each at most once. A workspace includes every present store and required blob, recipe and evidence file beneath artifacts/. Record genuinely absent stores and reject dependents on them. Registry_only requires the registry alone and lists standalone and artifacts as exclusions. Never include credentials, unrelated files or rebuildable caches.

Allow only normalized relative slash-separated paths. Reject empty, absolute, drive-qualified, dot, parent, ambiguous and colliding names, including case aliases on Windows. Reject links, reparse points, alternate streams and unlisted files before opening payloads. Bind the destination identity independently. A clone requires separate authorization.

## Capture and reconciliation

44H.3B must coordinate writers across stores and pin artifacts. Capture SQLite images including committed WAL data, recheck watermarks and dependencies under coordination, then seal the manifest. Refuse an unprovable cut. Two individually sound databases can represent different histories.

For staged inspection apply the following rules in order. No outcome in 44H.3A permits publication.

1. Reject an untrusted manifest, wrong identity, malformed inventory, missing dependency, mismatched component, unsupported schema or incoherent generation before touching the destination. Independently validate database integrity, event kinds, links and authorization. Never synthesize missing feedback or relink an orphan.
2. Report registry_only with exclusions for an empty destination. Refuse replacement in a populated workspace by default (MEM-016, MEM-020). Preserve the current pair.
3. Compare against independently retained destination history. Verify ancestry and continuous revisions, including retirements, revocations and superseding corrections. Compare version content, scope, decision, origin digest and authorization even when IDs match. Preserve all known exclusions even if the remaining history is incomplete. Never pick a winner from timestamps.
4. Require reconciliation for a later terminal event or correction (MEM-026). Keep the old version excluded and preserve later evidence. Present potential losses for owner review. A new correction requires fresh approval. Missing, divergent or unverifiable history allows inspection only. Legacy byte equality proves neither authorization nor continuity.
5. Before any future promotion, compare ordered ID-target bindings, content, conflicts, overrides and budget impacts. Require independent owner selection, destination recheck, a verified recovery point and interruption-safe publication (MEM-025). Replaying the same authorized operation must return its prior receipt without publishing twice. Record operation, actor reference, generations, counts, exclusions and outcome without private content (MEM-027).

## Executable fixture profile

Run cargo test --locked --offline -p ontogen-cli --test memory_doctor recovery:: from the monorepo. See crates/ontogen-cli/tests/memory_doctor/recovery.rs. The tests create closed disposable v2 stores using the CLI, fixed synthetic identities, a rowid watermark, a null lifecycle revision and one synthetic blob edge. Independent test state holds the expected digest and exact allowed inventory. Review reads only known fixture paths. Raw file copies are restricted to closed fixtures.

| Evidence | Boundaries |
| --- | --- |
| Historical review twice, later retirement and surviving correction, partial product and wrong destination | Models MEM-016, 020 and 026. No restore or history merge. |
| Changed manifest, missing blob, mixed registry, duplicate or escaping path, unsupported schema | Exercises a fixed inventory for MEM-023 and 024. No general archive parser or adversarial filesystem coverage. |
| Same ID, target and byte length with changed instruction | The existing shadow view stays identical. Store digest drift forces unknown history. Physical differences can also trigger this conservative result. |

These checks do not certify MEM-019 or MEM-021 through MEM-027. Real generation provenance, WAL capture, dependency discovery, trusted history, staged restore, concurrent readers, crash recovery and publication receipts remain open.

## 44H.3B disposable coordinated capture

Run cargo test --locked --offline -p ontogen-cli --test memory_doctor recovery::snapshot. The prototype in crates/ontogen-cli/tests/memory_doctor/snapshot.rs accepts only a test-owned temporary source. It produces fixture_only packages. No CLI path invokes it.

The control copies the registry, advances the source and copies standalone. Both SQLite integrity checks succeed while the oracle rejects the pair. The coordinated variant holds BEGIN IMMEDIATE reservations on registry then standalone, with zero busy wait, until the temporary manifest is sealed. Separate read-only connections feed SQLite backup. Staged images switch to DELETE journal mode. A failed second reservation unwinds the first. An injected error drops the unpublished temporary directory. The tests use a callback between images and a joined writer thread without sleeps.

Capture checks the fixture's expected event boundary, row count, active ID, feedback links and externally pinned artifact digest. The independent oracle ignores the manifest and compares the staged stores against source identity pairs and two predefined outcomes. A has one active CSV memory and artifact A. B retains the retired CSV memory, adds active JSON guidance and includes artifact B. The WAL case commits fixture rows through SQLite while both connections stay open. Bare main files still show A counts. SQLite backup must recover B, even during an attempted truncating checkpoint.

These checks cover a narrow MEM-021 scenario. The event count assumption holds only for these fixtures. The synthetic generation label and pinned blob do not establish production history or dependency discovery. No arbitrary file replacement, process death, sustained load, external CLI coordination or publication is certified. Keep 44H.3C isolated.

## 44H.3C isolated inspection

Run cargo test --locked --offline -p ontogen-cli --test memory_doctor snapshot::restore. The test module crates/ontogen-cli/tests/memory_doctor/restore.rs launches the test executable again for each review after discarding the source workspace. A separate temporary directory supplies a synthetic trust record and history. The child receives a package path, reads no producer object and chooses its own empty staging directory. Neither a restore command nor a publication path is exposed.

The child verifies the separately supplied manifest digest, fixture identity, product, exact component layout, dependency edge, lengths, hashes, SQLite schemas, integrity and registry watermark. For a complete package it runs the read-only doctor and compares projected feedback, memory versions, scope, keyed decisions and ordered two-target behavior with a source observation. It never replays a previous task override. Historical delivery counts describe a simulation. They grant no permission to deliver.

The history fixture binds a workspace and exact manifest digest to a numbered sequence of retirement events with optional correction IDs. Compare its final projection with independently retained later versions. Preserve known exclusions even if the history file disappears. The fixture generation label alone proves no lineage.

| Disposition | Meaning within this experiment |
| --- | --- |
| VERIFIED_FOR_INSPECTION | Equivalent source projection and complete unchanged synthetic history |
| REGISTRY_ONLY | Partial package staged without standalone memory |
| RECONCILIATION_REQUIRED | Later retirement confirmed, with any correction listed separately |
| HISTORY_UNVERIFIED | Missing, stale, divergent, misbound or incomplete history. Preserve known exclusions. |
| REJECTED | Fixture identity, layout, bytes, links or logical observation failed validation |

This provides partial evidence for MEM-019, 020, 022 through 024 and 026. Inputs are controlled fixtures. External evidence is assumed trusted, contains private test data and has no real authentication or freshness guarantee. This is no general parser or lifecycle replay engine. No reconciliation writes, owner authorizations, process-crash guarantees or live publication are tested. Shared receipts omit raw content. Keep IDs local.

## 44H.3C.1 independent history head

Run cargo test --locked --offline -p ontogen-cli --test memory_doctor restore::freshness. The test-only freshness.rs module uses the 44H.3C staging and logical comparison in a fresh child process. Existing 44H.3C cases without this experiment report unverified freshness.

The witness records accepted source projections before replay in a third temporary directory. Its head carries workspace, epoch, revision, tip digest and a short chain of revision entries. Each entry binds its predecessor, active memory ID and SHA-256 of the observed logical projection. In this one-lineage experiment every successor retires the previous active version. The reference is synthetic and assumed independent. File separation on one host cannot authenticate it or prevent rollback.

The child locates the staged projection in the reference chain, then checks the history bound to the exact manifest. The history starts at the matched snapshot revision. Its numbered correction events must link retired and replacement IDs without gaps or cycles and agree with each witnessed state digest. Report package age separately from history freshness and recovery disposition.

- MATCH means agreement with the supplied witness. An older package with a matching history still requires reconciliation. Only the final correction is reported as latest.
- STALE means a valid prefix stops before the reference. DIVERGENT means a conflicting projection or correction at a witnessed revision.
- AHEAD_UNVERIFIED means a linked suffix extends beyond the witness. Missing or inconsistent evidence yields UNVERIFIED. A foreign workspace is rejected and an epoch change requires LINEAGE_REVIEW.
- Retain observed retirements and independently established exclusions. No verdict enables automatic delivery or publication.

The complete-rollback control deliberately restores the original witness too. Agreement returns MATCH because no surviving evidence distinguishes that replay from the original state. Production freshness needs an independently protected reference. This experiment only covers the projected fields and one synthetic correction lineage. It does not establish trusted time, durable monotonic storage, authenticated history, or crash-safe publication.

## 44H.3D disposable generation switch

Run cargo test --offline --locked -p ontogen-cli --test memory_doctor snapshot::switching. The test-only switching.rs module uses the A and B packages from the coordinated snapshot fixtures. It exposes no runtime command. The old generation stays available for existing readers. The parent checks the source identities and independently retains SHA-256 values for each manifest, database and artifact.

A separate temporary SQLite WAL catalog holds the pointer, a trigger-recorded transition log and a receipt bound to the operation and both manifest digests. One immediate transaction serializes competing switches and commits all three records together. Staging copies into the inactive directory only while A is current and no transition exists. A retry verifies the visible generation and existing binding before returning replay success. An inconsistent catalog, damaged generation or changed candidate blocks the tested operation. No fallback silently reactivates A.

Readers query pointer, transition counts and receipt in one statement. They verify the selected directory and hold its path for registry, standalone and artifact reads. Three readers pause after a registry read. An unsafe control resolves the path again after commit. The independent check compares feedback identity, current memory origin, decision and artifact bytes. Old readers can finish on A. New readers see B after commit. These are storage observations only. They confer no permission to deliver retired memory.

The parent terminates only its own paused test children. Before staging, after one component, after verification, after the pointer write and after the receipt write, observers must see A with no committed switch or receipt. After commit before acknowledgement and during replay they must see B with one switch and one receipt. Fresh child retries must converge to B with the same receipt and exactly one recorded A-to-B transition.

This is partial MEM-025 and MEM-027 evidence for one synthetic operation. The experiment assumes immutable generation files and trusted parent bindings. No arbitrary termination inside SQLite commit, power loss, durable filesystem guarantee, old-generation reclamation, authenticated history or runtime authorization is established. Full rollback of all independent evidence remains unresolved. No live publication or migration is enabled.
