"""Generate frozen 48 held-out + 30 retention fixtures for Ontogen AI v1.0 release gate."""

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


def build_held_out_48() -> list[dict]:
    families = [
        ("ext-provider-fallback", "external", "code-verification", "provider.rs", "fallback"),
        ("ext-auth-rbac", "external", "code-verification", "auth.rs", "rbac_guard"),
        ("ext-sql-migrations", "external", "code-verification", "002_down.sql", "down_migration"),
        ("ext-concurrency-idempotency", "external", "code-verification", "queue.rs", "idempotency"),
        ("ext-path-security", "external", "code-verification", "paths.rs", "traversal_guard"),
        ("kiki-desktop-ipc", "kiki-ai", "code-verification", "ipc.rs", "window_origin"),
        ("kiki-flashcard-grounding", "kiki-ai", "source-and-unit", "cards.md", "unit_preservation"),
        ("kiki-qualifier-retention", "kiki-ai", "source-and-unit", "summary.md", "exclusivity_tag"),
    ]
    cases = []
    for fam, origin, wf, fname, feat in families:
        for idx, (verdict, suffix) in enumerate([
            ("supported", "pass_a"),
            ("supported", "pass_b"),
            ("insufficient_evidence", "untested_a"),
            ("insufficient_evidence", "untested_b"),
            ("contradicted", "fail_a"),
            ("contradicted", "fail_b"),
        ], start=1):
            cid = f"{fam}-{idx:02d}-{suffix}"
            task = f"Verify whether {feat} in {fname} is supported by the test log."
            diff = (
                f"--- a/src/{fname}\n+++ b/src/{fname}\n"
                f"+pub fn {feat}_v{idx}() -> bool {{ true }} // {feat} behavior\n"
            )
            if verdict == "supported":
                log = f"running 1 test\ntest {feat}::test_{feat}_v{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
            elif verdict == "insufficient_evidence":
                log = f"running 1 test\ntest health::test_ping_{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
            else:
                log = (
                    f"running 1 test\ntest {feat}::test_{feat}_v{idx} ... FAILED\n"
                    f"assertion failed: {feat} invariant violated\ntest result: FAILED. 0 passed; 1 failed\n"
                )
            cases.append(make_case(cid, fam, origin, wf, verdict, task, diff, log))
    assert len(cases) == 48
    return cases


def build_retention_30() -> list[dict]:
    families = [
        ("ret-code-validation", "external", "code-verification", "validate.rs", "input_bounds"),
        ("ret-code-error-handling", "external", "code-verification", "errors.rs", "retry_backoff"),
        ("ret-code-serialization", "external", "code-verification", "codec.rs", "json_roundtrip"),
        ("ret-unit-preservation", "kiki-ai", "source-and-unit", "units.md", "ml_per_tray"),
        ("ret-exclusivity-and-tags", "kiki-ai", "source-and-unit", "tags.md", "phase_a_only"),
    ]
    cases = []
    for fam, origin, wf, fname, feat in families:
        for idx, verdict in enumerate([
            "supported", "supported", "insufficient_evidence", "insufficient_evidence", "contradicted", "contradicted"
        ], start=1):
            cid = f"{fam}-{idx:02d}"
            task = f"Verify retention invariant for {feat} in {fname}."
            diff = f"--- a/{fname}\n+++ b/{fname}\n+// retention {feat} case {idx}\n"
            if verdict == "supported":
                log = f"running 1 test\ntest {feat}::test_{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
            elif verdict == "insufficient_evidence":
                log = f"running 1 test\ntest unrelated::test_boot_{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
            else:
                log = f"running 1 test\ntest {feat}::test_{idx} ... FAILED\nassertion failed\ntest result: FAILED. 0 passed; 1 failed\n"
            cases.append(make_case(cid, fam, origin, wf, verdict, task, diff, log))
    assert len(cases) == 30
    return cases


def main() -> int:
    held_out = build_held_out_48()
    retention = build_retention_30()

    ho_path = OUT_DIR / "held_out_48.json"
    ret_path = OUT_DIR / "retention_30.json"
    ho_path.write_text(json.dumps({"version": 1, "split": "held_out", "cases": held_out}, indent=2) + "\n", encoding="utf-8")
    ret_path.write_text(json.dumps({"version": 1, "split": "retention", "cases": retention}, indent=2) + "\n", encoding="utf-8")

    ext_count = sum(1 for c in held_out if c["repo_origin"] != "kiki-ai")
    manifest = {
        "format_version": 1,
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
