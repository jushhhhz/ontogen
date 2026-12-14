"""Automated unit test for export_organic_ring2.py (anti-poisoning + prompt_blob grounding)."""

import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile

EXPORTER = Path(__file__).resolve().parent / "export_organic_ring2.py"


def write_blob(ws: Path, text: str) -> str:
    sha = hashlib.sha256(text.encode("utf-8")).hexdigest()
    p = ws / ".ontogen" / "blobs" / sha
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text, encoding="utf-8")
    return sha


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        ws = root / "ws"
        (ws / ".ontogen").mkdir(parents=True)
        db = sqlite3.connect(ws / ".ontogen" / "standalone.sqlite3")
        db.executescript(
            "CREATE TABLE runs (id TEXT PRIMARY KEY, recorded_at TEXT, workflow TEXT, task_blob TEXT, diff_blob TEXT, log_blob TEXT, prompt_blob TEXT, response_json TEXT, valid_spans INTEGER);"
            "CREATE TABLE memories (id TEXT PRIMARY KEY, status TEXT);"
        )

        cases = [
            ("run-approved", "2026-12-14T01:00:00Z", "diff1", "log1", "supported"),
            ("run-corrected", "2026-12-14T01:01:00Z", "diff2", "log2", "supported"),
            ("run-unreviewed", "2026-12-14T01:02:00Z", "diff3", "log3", "supported"),
            ("run-rejected", "2026-12-14T01:03:00Z", "diff4", "log4", "supported"),
        ]
        for rid, ts, d, l, v in cases:
            tb = write_blob(ws, f"Task for {rid}")
            db_sha = write_blob(ws, f"--- a/f.rs\n+++ b/f.rs\n+// {d}")
            lb_sha = write_blob(ws, f"test {l} ... ok")
            pb_sha = write_blob(ws, f"[F1:L0001] // {d}\n[F2:L0001] test {l} ... ok")
            resp = json.dumps({"verdict": v, "explanation": "ok", "evidence_refs": ["[F1:L0001]"], "next_check": "None"})
            db.execute("INSERT INTO runs VALUES (?,?,?,?,?,?,?,?,?)", (rid, ts, "code-verification", tb, db_sha, lb_sha, pb_sha, resp, 1))
        db.commit()
        db.close()

        labels = [
            {"run_id": "run-approved", "status": "approved"},
            {"run_id": "run-corrected", "status": "corrected", "verdict": "insufficient_evidence", "explanation": "Missing test for changed fn.", "evidence_refs": ["[F1:L0001]", "[F2:L0001]"]},
            {"run_id": "run-rejected", "status": "rejected"},
        ]
        (ws / ".ontogen" / "organic_labels.jsonl").write_text("\n".join(json.dumps(x) for x in labels) + "\n", encoding="utf-8")

        out_dir = root / "out"
        res = subprocess.run([sys.executable, str(EXPORTER), "--workspaces", str(ws), "--out-dir", str(out_dir)], capture_output=True, text=True, check=True)
        manifest = json.loads(res.stdout)
        assert manifest["exported_examples"] == 2, manifest
        assert manifest["approved_exported"] == 1, manifest
        assert manifest["corrected_exported"] == 1, manifest
        assert manifest["unreviewed_skipped"] == 1, manifest
        assert manifest["rejected_skipped"] == 1, manifest

        exported = [json.loads(line) for line in (out_dir / "organic_ring2_train.jsonl").read_text(encoding="utf-8").splitlines() if line.strip()]
        assert len(exported) == 2
        assert "[F1:L0001]" in exported[0]["messages"][1]["content"]
        corrected_asst = json.loads(exported[1]["messages"][2]["content"])
        assert corrected_asst["verdict"] == "insufficient_evidence", corrected_asst
        print("ALL_ORGANIC_EXPORT_TESTS_PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
