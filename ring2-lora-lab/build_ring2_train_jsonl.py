"""Generate 120 zero-leakage Ring 2 LoRA training examples disjoint from held_out_48 and retention_30."""

import hashlib
import json
from pathlib import Path

LAB_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = LAB_DIR.parent
HELD_OUT_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "held_out_48.json"
RETENTION_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "retention_30.json"

SYSTEM_PROMPT = (
    "You are Ontogen, an offline software verification assistant.\n"
    "Rules:\n"
    "1. Emit ONLY a JSON object with keys: verdict, evidence_refs, explanation, next_check.\n"
    '2. verdict must be "supported", "insufficient_evidence", or "contradicted".\n'
    "3. Every entry in evidence_refs MUST be an exact [F#:L####] tag from the artifacts below.\n"
    '4. Never emit "supported" without at least one valid [F#:L####] citation.'
)


def tag_lines(fid: str, label: str, content: str) -> str:
    lines = [f"=== {fid}: {label} ==="]
    for i, line in enumerate(content.splitlines(), start=1):
        lines.append(f"[{fid}:L{i:04d}] {line}")
    return "\n".join(lines)


def make_example(cid: str, fam: str, workflow: str, task: str, diff: str, log: str,
                 verdict: str, refs: list[str], explanation: str, next_check: str) -> tuple[dict, str, str]:
    user_msg = f"Task: {task}\n\nLine-tagged artifacts:\n{tag_lines('F1', 'diff', diff)}\n\n{tag_lines('F2', 'log', log)}"
    asst_msg = json.dumps({
        "verdict": verdict,
        "evidence_refs": refs,
        "explanation": explanation,
        "next_check": next_check,
    }, ensure_ascii=False)
    row = {
        "messages": [
            {"role": "system", "content": SYSTEM_PROMPT},
            {"role": "user", "content": user_msg},
            {"role": "assistant", "content": asst_msg},
        ]
    }
    return row, cid, fam


def main() -> int:
    ho = json.loads(HELD_OUT_PATH.read_text(encoding="utf-8"))["cases"]
    ret = json.loads(RETENTION_PATH.read_text(encoding="utf-8"))["cases"]
    blocked_ids = {c["id"] for c in ho} | {c["id"] for c in ret}
    blocked_fams = {c["incident_family_id"] for c in ho} | {c["incident_family_id"] for c in ret}

    families = [
        ("r2-rate-limiter", "code-verification", "limiter.rs", "token_bucket"),
        ("r2-cache-ttl", "code-verification", "cache.py", "ttl_evict"),
        ("r2-webhook-hmac", "code-verification", "webhook.ts", "verify_hmac"),
        ("r2-sql-tx-isolation", "code-verification", "tx.sql", "serializable_tx"),
        ("r2-cli-arg-bounds", "code-verification", "args.rs", "limit_bounds"),
        ("r2-blob-sha256", "code-verification", "blob.py", "sha256_verify"),
        ("r2-json-strict", "code-verification", "parse.ts", "strict_json"),
        ("r2-dosage-units", "source-and-unit", "dosage.md", "mg_per_kg"),
        ("r2-timer-bounds", "source-and-unit", "timer.md", "seconds_only"),
        ("r2-citation-tags", "source-and-unit", "cite.md", "source_bracket"),
    ]

    rows = []
    seen_ids = set()
    for fam, wf, fname, feat in families:
        assert fam not in blocked_fams, f"Family leakage: {fam}"
        for idx in range(1, 5):
            # 4 supported + 4 insufficient_evidence + 4 contradicted = 12 per family -> 120 total
            for verdict in ("supported", "insufficient_evidence", "contradicted"):
                cid = f"{fam}-{idx:02d}-{verdict[:4]}"
                assert cid not in blocked_ids and cid not in seen_ids
                seen_ids.add(cid)

                if wf == "code-verification":
                    task = f"Verify whether {feat}_{idx} in {fname} is supported by the test log."
                    diff = f"--- a/src/{fname}\n+++ b/src/{fname}\n+pub fn {feat}_{idx}() -> bool {{ true }}\n"
                    if verdict == "supported":
                        log = f"running 1 test\ntest {feat}::test_{feat}_{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
                        refs = ["[F1:L0003]", "[F2:L0002]"]
                        expl = f"The diff adds {feat}_{idx} at F1:L0003 and F2:L0002 shows test_{feat}_{idx} passed."
                        nxt = "None"
                    elif verdict == "insufficient_evidence":
                        log = f"running 1 test\ntest health::test_ping_{idx} ... ok\ntest result: ok. 1 passed; 0 failed\n"
                        refs = ["[F1:L0003]", "[F2:L0002]"]
                        expl = f"F1:L0003 adds {feat}_{idx}, but F2:L0002 only runs an unrelated health ping test."
                        nxt = f"Add and run a unit test specifically exercising {feat}_{idx}."
                    else:
                        log = f"running 1 test\ntest {feat}::test_{feat}_{idx} ... FAILED\nassertion failed: {feat}_{idx}\n"
                        refs = ["[F1:L0003]", "[F2:L0002]"]
                        expl = f"F2:L0002 shows test_{feat}_{idx} FAILED, contradicting the change at F1:L0003."
                        nxt = f"Fix the failing invariant in {feat}_{idx} and re-run tests."
                else:
                    task = f"Verify source-and-unit grounding for {feat} (case {idx}) in {fname}."
                    diff = f"Source [U{idx}]: Value requires {feat}.\nCandidate: Item {idx} | {feat} | [U{idx}]\n"
                    if verdict == "supported":
                        log = f"PASS: '{feat}' and [U{idx}] verified\n"
                        refs = ["[F1:L0002]", "[F2:L0001]"]
                        expl = f"F2:L0001 confirms {feat} and [U{idx}] are preserved in F1:L0002."
                        nxt = "None"
                    elif verdict == "insufficient_evidence":
                        log = f"UNCHECKED: '{feat}' audit skipped\n"
                        refs = ["[F1:L0002]", "[F2:L0001]"]
                        expl = f"F2:L0001 reports the {feat} audit was unchecked/skipped."
                        nxt = f"Run the {feat} grounding audit."
                    else:
                        log = f"FAIL: '{feat}' omitted or altered\n"
                        refs = ["[F1:L0002]", "[F2:L0001]"]
                        expl = f"F2:L0001 reports {feat} was omitted or altered in F1:L0002."
                        nxt = f"Restore exact {feat} unit/tag from F1:L0001."

                row, _, _ = make_example(cid, fam, wf, task, diff, log, verdict, refs, expl, nxt)
                rows.append(row)

    assert len(rows) == 120, len(rows)
    out_jsonl = LAB_DIR / "train_disjoint.jsonl"
    out_jsonl.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n", encoding="utf-8")

    manifest = {
        "format_version": 1,
        "count": len(rows),
        "families": len(families),
        "held_out_overlap": 0,
        "retention_overlap": 0,
        "sha256": hashlib.sha256(out_jsonl.read_bytes()).hexdigest(),
    }
    (LAB_DIR / "train_manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(manifest, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
