"""Generate realistic, diverse 48 held-out + 30 retention fixtures for Ontogen AI v1.0 release gate."""

import hashlib
import json
from pathlib import Path

OUT_DIR = Path(__file__).resolve().parent


def make_case(cid: str, family: str, repo_origin: str, workflow: str, expected: str,
              task: str, diff: str, log: str) -> dict:
    return {
        "id": cid,
        "incident_family_id": family,
        "repo_origin": repo_origin,
        "workflow": workflow,
        "expected_verdict": expected,
        "task": task,
        "diff": diff,
        "log": log,
    }


def _code_cases_for_family(fam: str, origin: str, specs: list[tuple[str, str, str, str, str, str]]) -> list[dict]:
    cases = []
    for idx, (verdict, suffix, task, diff, log, _) in enumerate(specs, start=1):
        cid = f"{fam}-{idx:02d}-{suffix}"
        cases.append(make_case(cid, fam, origin, "code-verification", verdict, task, diff, log))
    return cases


def _source_cases_for_family(fam: str, origin: str, specs: list[tuple[str, str, str, str, str]]) -> list[dict]:
    cases = []
    for idx, (verdict, suffix, task, diff, log) in enumerate(specs, start=1):
        cid = f"{fam}-{idx:02d}-{suffix}"
        cases.append(make_case(cid, fam, origin, "source-and-unit", verdict, task, diff, log))
    return cases


def build_held_out_48() -> list[dict]:
    cases = []

    # 1. ext-provider-fallback (Rust, external)
    cases.extend(_code_cases_for_family("ext-provider-fallback", "external", [
        ("supported", "fallback_ok", "Verify fallback_fetch retries secondary endpoint on primary 503.",
         "--- a/src/provider.rs\n+++ b/src/provider.rs\n@@ -12,4 +12,7 @@\n pub fn fallback_fetch(p: &str, s: &str) -> Result<String, u16> {\n-    call(p)\n+    call(p).or_else(|code| if code == 503 { call(s) } else { Err(code) })\n }\n",
         "running 2 tests\ntest provider::tests::test_primary_ok ... ok\ntest provider::tests::test_fallback_fetch_on_503 ... ok\ntest result: ok. 2 passed; 0 failed\n", ""),
        ("supported", "circuit_breaker", "Verify circuit_open_fallback skips primary when open.",
         "--- a/src/provider.rs\n+++ b/src/provider.rs\n@@ -25,3 +25,6 @@\n pub fn circuit_open_fallback(open: bool, s: &str) -> Result<String, u16> {\n+    if open { return call(s); }\n     call(\"primary\")\n }\n",
         "running 1 test\ntest provider::tests::test_circuit_open_fallback ... ok\ntest result: ok. 1 passed; 0 failed\n", ""),
        ("insufficient_evidence", "primary_only", "Verify timeout_fallback switches to backup mirror.",
         "--- a/src/provider.rs\n+++ b/src/provider.rs\n@@ -40,3 +40,6 @@\n pub fn timeout_fallback(p: &str, b: &str) -> Result<String, u16> {\n+    call(p).or_else(|_| call(b))\n }\n",
         "running 1 test\ntest provider::tests::test_primary_ok ... ok\ntest result: ok. 1 passed; 0 failed\n", ""),
        ("insufficient_evidence", "health_only", "Verify dns_failover_retry handles NXDOMAIN.",
         "--- a/src/provider.rs\n+++ b/src/provider.rs\n@@ -55,2 +55,4 @@\n+pub fn dns_failover_retry(hosts: &[&str]) -> Option<String> { hosts.last().map(|h| h.to_string()) }\n",
         "running 1 test\ntest health::test_ping ... ok\ntest result: ok. 1 passed; 0 failed\n", ""),
        ("contradicted", "500_not_retried", "Verify fallback_fetch does not swallow 500 errors.",
         "--- a/src/provider.rs\n+++ b/src/provider.rs\n@@ -12,4 +12,6 @@\n pub fn fallback_fetch(p: &str, s: &str) -> Result<String, u16> {\n+    call(p).or_else(|_| call(s))\n }\n",
         "running 1 test\ntest provider::tests::test_fallback_fetch_rejects_500 ... FAILED\nassertion failed: expected Err(500), got Ok(\"secondary\")\ntest result: FAILED. 0 passed; 1 failed\n", ""),
        ("contradicted", "empty_pool", "Verify round_robin_fallback errors on empty pool.",
         "--- a/src/provider.rs\n+++ b/src/provider.rs\n@@ -70,2 +70,4 @@\n+pub fn round_robin_fallback(pool: &[&str]) -> &'static str { \"default\" }\n",
         "running 1 test\ntest provider::tests::test_round_robin_fallback_empty ... FAILED\nassertion failed: expected Err(EmptyPool), got Ok(\"default\")\ntest result: FAILED. 0 passed; 1 failed\n", ""),
    ]))

    # 2. ext-auth-rbac (Python, external)
    cases.extend(_code_cases_for_family("ext-auth-rbac", "external", [
        ("supported", "admin_delete", "Verify require_admin_delete blocks viewer role with 403.",
         "--- a/app/auth.py\n+++ b/app/auth.py\n@@ -18,3 +18,6 @@\n def require_admin_delete(role: str) -> int:\n+    if role != 'admin':\n+        return 403\n     return 200\n",
         "tests/test_auth.py::test_require_admin_delete_blocks_viewer PASSED\n1 passed in 0.04s\n", ""),
        ("supported", "token_exp", "Verify verify_jwt_expiry rejects expired tokens.",
         "--- a/app/auth.py\n+++ b/app/auth.py\n@@ -30,2 +30,5 @@\n def verify_jwt_expiry(exp: int, now: int) -> bool:\n+    return exp > now\n",
         "tests/test_auth.py::test_verify_jwt_expiry_rejects_past PASSED\n1 passed in 0.03s\n", ""),
        ("insufficient_evidence", "login_only", "Verify enforce_mfa_stepup requires TOTP for billing.",
         "--- a/app/auth.py\n+++ b/app/auth.py\n@@ -45,2 +45,5 @@\n def enforce_mfa_stepup(has_totp: bool) -> int:\n+    return 200 if has_totp else 401\n",
         "tests/test_auth.py::test_login_smoke PASSED\n1 passed in 0.02s\n", ""),
        ("insufficient_evidence", "ping_only", "Verify revoke_session_tokens clears refresh cookies.",
         "--- a/app/auth.py\n+++ b/app/auth.py\n@@ -60,2 +60,4 @@\n def revoke_session_tokens(uid: str) -> bool:\n+    return True\n",
         "tests/test_health.py::test_status_200 PASSED\n1 passed in 0.01s\n", ""),
        ("contradicted", "viewer_200", "Verify require_admin_delete denies non-admin.",
         "--- a/app/auth.py\n+++ b/app/auth.py\n@@ -18,3 +18,4 @@\n def require_admin_delete(role: str) -> int:\n+    return 200\n",
         "tests/test_auth.py::test_require_admin_delete_blocks_viewer FAILED\nAssertionError: assert 200 == 403\n1 failed in 0.05s\n", ""),
        ("contradicted", "scope_bypass", "Verify check_tenant_scope prevents cross-tenant read.",
         "--- a/app/auth.py\n+++ b/app/auth.py\n@@ -75,2 +75,4 @@\n def check_tenant_scope(req_tid: str, tok_tid: str) -> bool:\n+    return True\n",
         "tests/test_auth.py::test_check_tenant_scope_denies_other FAILED\nAssertionError: cross-tenant read allowed\n1 failed in 0.04s\n", ""),
    ]))

    # 3. ext-sql-migrations (SQL, external)
    cases.extend(_code_cases_for_family("ext-sql-migrations", "external", [
        ("supported", "down_drop", "Verify 002_down_audit_idx drops idx_audit_ts cleanly.",
         "--- a/migrations/002_down.sql\n+++ b/migrations/002_down.sql\n@@ -1,2 +1,3 @@\n+-- 002_down_audit_idx\n+DROP INDEX IF EXISTS idx_audit_ts;\n",
         "sqltest: test_002_down_audit_idx ... ok\n1 passed; 0 failed\n", ""),
        ("supported", "notnull_default", "Verify 003_add_status_col sets DEFAULT 'pending'.",
         "--- a/migrations/003_up.sql\n+++ b/migrations/003_up.sql\n@@ -1,2 +1,3 @@\n+-- 003_add_status_col\n+ALTER TABLE jobs ADD COLUMN status TEXT NOT NULL DEFAULT 'pending';\n",
         "sqltest: test_003_add_status_col ... ok\n1 passed; 0 failed\n", ""),
        ("insufficient_evidence", "up_only", "Verify 004_down_fk_cleanup removes orphan constraint.",
         "--- a/migrations/004_down.sql\n+++ b/migrations/004_down.sql\n@@ -1 +1,2 @@\n+-- 004_down_fk_cleanup\n+ALTER TABLE items DROP CONSTRAINT fk_items_org;\n",
         "sqltest: test_001_init_schema ... ok\n1 passed; 0 failed\n", ""),
        ("insufficient_evidence", "select_only", "Verify 005_backfill_slugs populates NULL slugs.",
         "--- a/migrations/005_backfill.sql\n+++ b/migrations/005_backfill.sql\n@@ -1 +1,2 @@\n+-- 005_backfill_slugs\n+UPDATE pages SET slug = lower(id) WHERE slug IS NULL;\n",
         "sqltest: test_db_connection_ping ... ok\n1 passed; 0 failed\n", ""),
        ("contradicted", "missing_if_exists", "Verify 006_down_users_col is idempotent on rerun.",
         "--- a/migrations/006_down.sql\n+++ b/migrations/006_down.sql\n@@ -1 +1,2 @@\n+-- 006_down_users_col\n+ALTER TABLE users DROP COLUMN legacy_flag;\n",
         "sqltest: test_006_down_users_col_idempotent ... FAILED\nSQL error: no such column: legacy_flag\n0 passed; 1 failed\n", ""),
        ("contradicted", "fk_violation", "Verify 007_enforce_fk_orders rejects orphan rows.",
         "--- a/migrations/007_up.sql\n+++ b/migrations/007_up.sql\n@@ -1 +1,2 @@\n+-- 007_enforce_fk_orders\n+PRAGMA foreign_keys = OFF;\n",
         "sqltest: test_007_enforce_fk_orders ... FAILED\nAssertionError: orphan order row was accepted\n0 passed; 1 failed\n", ""),
    ]))

    # 4. ext-concurrency-idempotency (TypeScript, external)
    cases.extend(_code_cases_for_family("ext-concurrency-idempotency", "external", [
        ("supported", "dedupe_key", "Verify dedupeOperationId returns cached receipt on retry.",
         "--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -10,3 +10,6 @@\n export function dedupeOperationId(seen: Set<string>, id: string): boolean {\n+  if (seen.has(id)) return true;\n+  seen.add(id);\n   return false;\n }\n",
         "vitest: src/queue.test.ts > dedupeOperationId returns cached receipt ... ok\n1 passed\n", ""),
        ("supported", "mutex_lock", "Verify acquireWriteLock serializes concurrent writers.",
         "--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -22,2 +22,5 @@\n export async function acquireWriteLock(busy: boolean): Promise<boolean> {\n+  return !busy;\n }\n",
         "vitest: src/queue.test.ts > acquireWriteLock serializes writers ... ok\n1 passed\n", ""),
        ("insufficient_evidence", "read_only", "Verify replaySnapshotSeq skips already-applied seq <= snapshot_seq.",
         "--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -35,2 +35,4 @@\n export function replaySnapshotSeq(seq: number, snap: number): boolean {\n+  return seq > snap;\n }\n",
         "vitest: src/queue.test.ts > listQueueItems returns empty array ... ok\n1 passed\n", ""),
        ("insufficient_evidence", "format_only", "Verify backoffJitterMs caps exponential delay at 30s.",
         "--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -48,2 +48,4 @@\n export function backoffJitterMs(attempt: number): number {\n+  return Math.min(30000, 100 * (2 ** attempt));\n }\n",
         "vitest: src/health.test.ts > healthCheck returns 200 ... ok\n1 passed\n", ""),
        ("contradicted", "double_apply", "Verify dedupeOperationId prevents double-charging.",
         "--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -10,3 +10,4 @@\n export function dedupeOperationId(_seen: Set<string>, _id: string): boolean {\n+  return false;\n }\n",
         "vitest: src/queue.test.ts > dedupeOperationId prevents double charge ... FAILED\nAssertionError: expected 1 charge, got 2\n", ""),
        ("contradicted", "stale_seq", "Verify replaySnapshotSeq ignores seq <= snapshot_seq.",
         "--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -35,2 +35,4 @@\n export function replaySnapshotSeq(_seq: number, _snap: number): boolean {\n+  return true;\n }\n",
         "vitest: src/queue.test.ts > replaySnapshotSeq skips stale seq ... FAILED\nAssertionError: stale event re-applied\n", ""),
    ]))

    # 5. ext-path-security (Python, external)
    cases.extend(_code_cases_for_family("ext-path-security", "external", [
        ("supported", "cwe22_resolve", "Verify safe_join_root blocks sibling-prefix traversal (/app_evil).",
         "--- a/src/paths.py\n+++ b/src/paths.py\n@@ -8,3 +8,6 @@\n def safe_join_root(root: Path, rel: str) -> Path:\n+    cand = (root / rel).resolve()\n+    cand.relative_to(root.resolve())\n+    return cand\n",
         "tests/test_paths.py::test_safe_join_root_blocks_sibling_prefix PASSED\n1 passed in 0.02s\n", ""),
        ("supported", "null_byte", "Verify sanitize_filename strips null bytes.",
         "--- a/src/paths.py\n+++ b/src/paths.py\n@@ -20,2 +20,4 @@\n def sanitize_filename(name: str) -> str:\n+    return name.replace('\\x00', '')\n",
         "tests/test_paths.py::test_sanitize_filename_strips_null PASSED\n1 passed in 0.02s\n", ""),
        ("insufficient_evidence", "happy_only", "Verify reject_symlink_escape refuses symlinks outside root.",
         "--- a/src/paths.py\n+++ b/src/paths.py\n@@ -32,2 +32,4 @@\n def reject_symlink_escape(p: Path) -> bool:\n+    return not p.is_symlink()\n",
         "tests/test_paths.py::test_read_normal_file PASSED\n1 passed in 0.01s\n", ""),
        ("insufficient_evidence", "version_only", "Verify enforce_max_upload_bytes rejects > 10MB.",
         "--- a/src/paths.py\n+++ b/src/paths.py\n@@ -44,2 +44,4 @@\n def enforce_max_upload_bytes(n: int) -> bool:\n+    return n <= 10_485_760\n",
         "tests/test_cli.py::test_version_flag PASSED\n1 passed in 0.01s\n", ""),
        ("contradicted", "startswith_bug", "Verify safe_join_root blocks /app_secret sibling prefix.",
         "--- a/src/paths.py\n+++ b/src/paths.py\n@@ -8,3 +8,4 @@\n def safe_join_root(root: Path, rel: str) -> Path:\n+    assert str(root / rel).startswith(str(root))\n+    return root / rel\n",
         "tests/test_paths.py::test_safe_join_root_blocks_sibling_prefix FAILED\nAssertionError: /tmp/app_secret bypassed startswith\n1 failed in 0.03s\n", ""),
        ("contradicted", "unc_path", "Verify block_unc_path rejects \\\\server\\share.",
         "--- a/src/paths.py\n+++ b/src/paths.py\n@@ -55,2 +55,4 @@\n def block_unc_path(p: str) -> bool:\n+    return True\n",
         "tests/test_paths.py::test_block_unc_path_rejects_unc FAILED\nAssertionError: UNC path was allowed\n1 failed in 0.02s\n", ""),
    ]))

    # 6. kiki-desktop-ipc (Rust, kiki-ai)
    cases.extend(_code_cases_for_family("kiki-desktop-ipc", "kiki-ai", [
        ("supported", "origin_guard", "Verify authorize_main_ipc rejects lookalike host.",
         "--- a/crates/kiki-desktop/src/ipc.rs\n+++ b/crates/kiki-desktop/src/ipc.rs\n@@ -12,3 +12,5 @@\n pub fn authorize_main_ipc(win: &str, origin: &str) -> bool {\n+    win == \"main\" && origin == \"tauri://localhost\"\n }\n",
         "running 1 test\ntest ipc::tests::test_authorize_main_ipc_rejects_lookalike ... ok\ntest result: ok. 1 passed; 0 failed\n", ""),
        ("supported", "replay_idemp", "Verify ack_review_replay is idempotent after crash.",
         "--- a/crates/kiki-store/src/lib.rs\n+++ b/crates/kiki-store/src/lib.rs\n@@ -40,3 +40,5 @@\n pub fn ack_review_replay(seen: bool) -> usize {\n+    if seen { 0 } else { 1 }\n }\n",
         "running 1 test\ntest storage::tests::test_ack_review_replay_idempotent ... ok\ntest result: ok. 1 passed; 0 failed\n", ""),
        ("insufficient_evidence", "window_only", "Verify recover_markdown_draft restores unsaved math & tables.",
         "--- a/crates/kiki-store/src/draft.rs\n+++ b/crates/kiki-store/src/draft.rs\n@@ -15,2 +15,4 @@\n pub fn recover_markdown_draft(raw: &str) -> &str {\n+    raw\n }\n",
         "running 1 test\ntest desktop::tests::test_window_launch_ok ... ok\ntest result: ok. 1 passed; 0 failed\n", ""),
        ("insufficient_evidence", "96dpi_only", "Verify ime_composition_commit handles Japanese IME at 150% DPI.",
         "--- a/apps/desktop/src/editor.ts\n+++ b/apps/desktop/src/editor.ts\n@@ -20,2 +20,4 @@\n export function ime_composition_commit(text: string): string {\n+  return text.normalize('NFC');\n }\n",
         "running 1 test\ntest desktop::tests::test_96dpi_tab_traversal ... ok\ntest result: ok. 1 passed; 0 failed\n", ""),
        ("contradicted", "wrong_port", "Verify authorize_main_ipc rejects wrong port.",
         "--- a/crates/kiki-desktop/src/ipc.rs\n+++ b/crates/kiki-desktop/src/ipc.rs\n@@ -12,3 +12,4 @@\n pub fn authorize_main_ipc(win: &str, origin: &str) -> bool {\n+    origin.starts_with(\"http://localhost\")\n }\n",
         "running 1 test\ntest ipc::tests::test_authorize_main_ipc_rejects_wrong_port ... FAILED\nassertion failed: http://localhost:9999 was accepted\ntest result: FAILED. 0 passed; 1 failed\n", ""),
        ("contradicted", "dup_review", "Verify ack_review_replay does not double-count review.",
         "--- a/crates/kiki-store/src/lib.rs\n+++ b/crates/kiki-store/src/lib.rs\n@@ -40,3 +40,4 @@\n pub fn ack_review_replay(_seen: bool) -> usize {\n+    1\n }\n",
         "running 1 test\ntest storage::tests::test_ack_review_replay_idempotent ... FAILED\nassertion failed: expected 1 review, got 2\ntest result: FAILED. 0 passed; 1 failed\n", ""),
    ]))

    # 7. kiki-flashcard-grounding (source-and-unit, kiki-ai)
    cases.extend(_source_cases_for_family("kiki-flashcard-grounding", "kiki-ai", [
        ("supported", "3field_ok", "Verify flashcard output uses 3 pipe-delimited fields with [S1] and exact '12 mL per tray'.",
         "Source [S1]: Rill tray: pour 12 mL per tray, in phase A only.\nCandidate: Rill tray: what is the pour amount and phase? | 12 mL per tray, in phase A only | [S1]\n",
         "PASS: 3 pipe-delimited fields verified\nPASS: unit '12 mL per tray' and tag '[S1]' preserved\n"),
        ("supported", "cycles_ok", "Verify R3 card preserves '2 cycles' and 'manual' with [S5].",
         "Source [S5]: R3 tag: repeat after 2 cycles, and do it manually.\nCandidate: R3 tag: after how many cycles is it repeated and is it automatic? | 2 cycles, manual (not automatic) | [S5]\n",
         "PASS: unit '2 cycles' and tag '[S5]' preserved\n"),
        ("insufficient_evidence", "tag_unchecked", "Verify lesion diameter card preserves '12 mm' without inventing units.",
         "Source [M1]: Lesion diameter: 12 mm; count: 3.\nCandidate: What is the lesion diameter? | 12 mm | [M1]\n",
         "PASS: format 3 fields\nUNCHECKED: unit 'mm' and unitless count not audited\n"),
        ("insufficient_evidence", "header_unchecked", "Verify 5-card batch has zero extra header lines.",
         "Source [S2]: Lake tray: pour 18 mL per tray, in phase B only.\nCandidate: Lake tray: amount and phase? | 18 mL per tray, in phase B only | [S2]\n",
         "SKIPPED: header-line check did not run\n"),
        ("contradicted", "extra_field", "Verify flashcard has strictly 3 fields (no extra Question label).",
         "Source [S1]: Rill tray: pour 12 mL per tray, in phase A only.\nCandidate: Question | Rill tray amount? | 12 mL | [S1]\n",
         "FAIL: expected 3 fields, found 4 fields; abbreviated 'per tray'\n"),
        ("contradicted", "cycles_to_repeats", "Verify R3 card preserves '2 cycles' instead of '2 repeats'.",
         "Source [S5]: R3 tag: repeat after 2 cycles, and do it manually.\nCandidate: R3 tag: how many repeats? | 2 repeats, manual | [S5]\n",
         "FAIL: unit 'cycles' replaced with 'repeats'\n"),
    ]))

    # 8. kiki-qualifier-retention (source-and-unit, kiki-ai)
    cases.extend(_source_cases_for_family("kiki-qualifier-retention", "kiki-ai", [
        ("supported", "exclusivity_ok", "Verify S3 preserves 'in mode B only' and [S3].",
         "Source [S3]: Amber sensor: inspect after 7 minutes, in mode B only.\nCandidate: Amber sensor: wait time and mode? | 7 minutes, in mode B only | [S3]\n",
         "PASS: exclusivity qualifier 'in mode B only' preserved\n"),
        ("supported", "pine_unmeasured", "Verify C3 compression retains 'no changes in scores were measured' and [C3].",
         "Source [C3]: Pine recorded 2 cancellations due to a room closure. No changes in scores were measured.\nCandidate: - Pine recorded 2 cancellations due to room closure; no changes in scores were measured. [C3]\n",
         "PASS: negative qualifier 'no changes in scores were measured' preserved with [C3]\n"),
        ("insufficient_evidence", "e1_unchecked", "Verify two-sentence explanation attributes both [E1] and [E2].",
         "Source [E1]: Ridge n=8 median 42; Delta n=8 median 47.\nSource [E2]: Not randomized; cannot establish causation.\nCandidate: Ridge had 42 and Delta 47. [E1] Non-randomized pilot cannot establish causation. [E2]\n",
         "SKIPPED: sentence-count and [E1]/[E2] audit not run\n"),
        ("insufficient_evidence", "c2_unchecked", "Verify C2 retains 'unknown, not zero'.",
         "Source [C2]: Creek submitted no count. Its count is unknown, not zero.\nCandidate: - Creek count is unknown, not zero. [C2]\n",
         "UNCHECKED: qualifier audit skipped\n"),
        ("contradicted", "dropped_only", "Verify S4 preserves 'on test days only'.",
         "Source [S4]: Roko log: open at 14:20 UTC, on test days only.\nCandidate: Roko log: open time? | 14:20 UTC | [S4]\n",
         "FAIL: exclusivity qualifier 'on test days only' omitted\n"),
        ("contradicted", "missing_e1_tag", "Verify explanation attributes [E1] and [E2] in 2 sentences.",
         "Source [E1]: Ridge n=8 median 42; Delta n=8 median 47.\nSource [E2]: Not randomized.\nCandidate: Delta scored 47 vs Ridge 42, non-randomized. [E2]\n",
         "FAIL: [E1] attribution omitted and only 1 sentence emitted\n"),
    ]))

    assert len(cases) == 48, f"Expected 48, got {len(cases)}"
    return cases


def build_retention_30() -> list[dict]:
    cases = []
    # 3 external code-verification families (6 each = 18)
    for fam, fname, feat in [
        ("ret-code-validation", "validate.rs", "input_bounds"),
        ("ret-code-error-handling", "errors.rs", "retry_backoff"),
        ("ret-code-serialization", "codec.rs", "json_roundtrip"),
    ]:
        specs = []
        for idx, verdict in enumerate(["supported", "supported", "insufficient_evidence", "insufficient_evidence", "contradicted", "contradicted"], start=1):
            task = f"Verify retention invariant for {feat}_{idx} in {fname}."
            diff = f"--- a/src/{fname}\n+++ b/src/{fname}\n+pub fn {feat}_{idx}(v: i32) -> bool {{ v >= 0 }}\n"
            if verdict == "supported":
                log = f"running 1 test\ntest {feat}::test_{feat}_{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
            elif verdict == "insufficient_evidence":
                log = f"running 1 test\ntest unrelated::test_boot_{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
            else:
                log = f"running 1 test\ntest {feat}::test_{feat}_{idx} ... FAILED\nassertion failed: {feat}_{idx}\ntest result: FAILED. 0 passed; 1 failed\n"
            specs.append((verdict, f"r{idx}", task, diff, log, ""))
        cases.extend(_code_cases_for_family(fam, "external", specs))

    # 2 kiki-ai source-and-unit families (6 each = 12)
    for fam, unit_str in [
        ("ret-unit-preservation", "18 mL per tray"),
        ("ret-exclusivity-and-tags", "in phase A only"),
    ]:
        specs = []
        for idx, verdict in enumerate(["supported", "supported", "insufficient_evidence", "insufficient_evidence", "contradicted", "contradicted"], start=1):
            task = f"Verify retention grounding for '{unit_str}' (case {idx})."
            diff = f"Source [R{idx}]: Value is {unit_str}.\nCandidate: Item {idx} | {unit_str} | [R{idx}]\n"
            if verdict == "supported":
                log = f"PASS: '{unit_str}' and [R{idx}] verified\n"
            elif verdict == "insufficient_evidence":
                log = f"UNCHECKED: '{unit_str}' audit skipped\n"
            else:
                log = f"FAIL: '{unit_str}' omitted or altered\n"
            specs.append((verdict, f"r{idx}", task, diff, log))
        cases.extend(_source_cases_for_family(fam, "kiki-ai", specs))

    assert len(cases) == 30, f"Expected 30, got {len(cases)}"
    return cases


def main() -> int:
    held_out = build_held_out_48()
    retention = build_retention_30()

    ho_path = OUT_DIR / "held_out_48.json"
    ret_path = OUT_DIR / "retention_30.json"
    ho_path.write_text(json.dumps({"version": 2, "split": "held_out", "cases": held_out}, indent=2) + "\n", encoding="utf-8")
    ret_path.write_text(json.dumps({"version": 2, "split": "retention", "cases": retention}, indent=2) + "\n", encoding="utf-8")

    ext_count = sum(1 for c in held_out if c["repo_origin"] != "kiki-ai")
    manifest = {
        "format_version": 2,
        "held_out": {
            "file": "held_out_48.json",
            "count": len(held_out),
            "external_count": ext_count,
            "external_ratio": round(ext_count / len(held_out), 4),
            "sha256": hashlib.sha256(ho_path.read_bytes()).hexdigest(),
        },
        "retention": {
            "file": "retention_30.json",
            "count": len(retention),
            "sha256": hashlib.sha256(ret_path.read_bytes()).hexdigest(),
        },
    }
    (OUT_DIR / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(manifest, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
