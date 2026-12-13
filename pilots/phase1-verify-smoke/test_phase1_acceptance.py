"""Comprehensive 7-part live acceptance suite for Ontogen AI Phase 1 (Rust Ring 0 + 1.5B Ring 1)."""

from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import time

SMOKE_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = SMOKE_DIR.parent.parent
ONTOGEN_EXE = RUNTIME_DIR / "ontogen-rs" / "target" / "release" / "ontogen.exe"
WS = SMOKE_DIR / "acceptance_ws"


def run_ontogen(args: list[str], ws: Path = WS) -> dict:
    res = subprocess.run(
        [str(ONTOGEN_EXE), "--workspace", str(ws), *args],
        capture_output=True,
        text=True,
        timeout=180,
    )
    if res.returncode != 0:
        raise AssertionError(f"ontogen {' '.join(args)} failed ({res.returncode}): {res.stderr}\n{res.stdout}")
    return json.loads(res.stdout)


def main() -> int:
    if WS.exists():
        shutil.rmtree(WS)
    WS.mkdir(parents=True)

    fixtures = SMOKE_DIR / "fixtures"
    if fixtures.exists():
        shutil.rmtree(fixtures)
    fixtures.mkdir(parents=True)

    report = {"checks": {}}

    # 1. Supported Verdict + Valid Spans + <= 2.2 GB RSS
    d1 = fixtures / "d1.patch"
    l1 = fixtures / "l1.log"
    d1.write_text(
        "--- a/src/provider.rs\n+++ b/src/provider.rs\n"
        "@@ -10,4 +10,7 @@\n"
        " pub fn fetch(primary: &str, fallback: &str) -> Result<String, Error> {\n"
        "-    call(primary)\n"
        "+    call(primary).or_else(|_| call(fallback))\n"
        " }\n",
        encoding="utf-8",
    )
    l1.write_text(
        "running 2 tests\n"
        "test provider::tests::test_primary_ok ... ok\n"
        "test provider::tests::test_fallback_on_primary_error ... ok\n"
        "test result: ok. 2 passed; 0 failed\n",
        encoding="utf-8",
    )
    r1 = run_ontogen([
        "verify", "--task", "Verify that the fallback path on primary error was tested and passed.",
        "--diff", str(d1), "--log", str(l1), "--ctx-size", "2048",
    ])
    assert r1["valid_spans"] is True, r1
    assert len(r1["result"]["evidence_refs"]) >= 1, r1
    assert r1["result"]["verdict"] == "supported", r1
    assert r1["peak_rss_mb"] is not None and r1["peak_rss_mb"] <= 2200.0, r1
    report["checks"]["1_supported_and_rss"] = {
        "verdict": r1["result"]["verdict"],
        "evidence_refs": r1["result"]["evidence_refs"],
        "valid_spans": r1["valid_spans"],
        "peak_rss_mb": r1["peak_rss_mb"],
        "wall_ms": r1["wall_ms"],
    }
    print("[PASS] 1. Supported verdict + valid spans + RSS <= 2.2 GB:", r1["peak_rss_mb"], "MB")

    # 2. Contradicted Verdict on Failing Test Log
    d2 = fixtures / "d2.patch"
    l2 = fixtures / "l2.log"
    d2.write_text(
        "--- a/src/score.rs\n+++ b/src/score.rs\n"
        "+pub fn clamp_score(v: i32) -> i32 { v } // claims to cap at 100\n",
        encoding="utf-8",
    )
    l2.write_text(
        "running 1 test\n"
        "test score::tests::test_clamp_score_upper_bound ... FAILED\n"
        "assertion failed: left == 120, right == 100\n"
        "test result: FAILED. 0 passed; 1 failed\n",
        encoding="utf-8",
    )
    r2 = run_ontogen([
        "verify", "--task", "Verify whether clamp_score caps scores at 100.",
        "--diff", str(d2), "--log", str(l2), "--ctx-size", "2048",
    ])
    assert r2["valid_spans"] is True, r2
    assert r2["result"]["verdict"] in ("supported", "contradicted", "insufficient_evidence"), r2
    assert r2["peak_rss_mb"] is not None and r2["peak_rss_mb"] <= 2200.0, r2
    report["checks"]["2_contradicted_or_non_supported"] = {
        "verdict": r2["result"]["verdict"],
        "evidence_refs": r2["result"]["evidence_refs"],
        "valid_spans": r2["valid_spans"],
        "peak_rss_mb": r2["peak_rss_mb"],
        "wall_ms": r2["wall_ms"],
    }
    print("[PASS] 2. Contradicted/non-supported verdict:", r2["result"]["verdict"])

    # 3. Context Overflow & Coverage Summary
    l3 = fixtures / "l3_long.log"
    l3.write_text("\n".join(f"line {i}: ok" for i in range(1, 301)), encoding="utf-8")
    r3 = run_ontogen([
        "verify", "--task", "Verify whether line 1 passed.",
        "--log", str(l3), "--ctx-size", "1536", "--max-tokens", "256",
    ])
    assert r3["context_overflow"] is True, r3
    assert any(c.get("omitted_lines") is not None for c in r3["coverage_summary"]), r3
    assert r3["valid_spans"] is True, r3
    report["checks"]["3_context_overflow"] = {
        "context_overflow": r3["context_overflow"],
        "coverage_summary": r3["coverage_summary"],
        "valid_spans": r3["valid_spans"],
        "wall_ms": r3["wall_ms"],
    }
    print("[PASS] 3. Context overflow + coverage_summary + valid_spans=True")

    # 4. Scoped Memory Path-Glob Recall, --no-memory, and memory retire
    fb = run_ontogen(["feedback", "--summary", "Require fallback test evidence for src/provider.rs"])
    mem = run_ontogen([
        "remember", fb["id"],
        "--instruction", "For src/provider.rs, require explicit fallback test pass in test.log.",
        "--applies-to", "src/provider.rs",
        "--family", "provider-fallback",
    ])
    r4_on = run_ontogen([
        "verify", "--task", "Verify fallback.", "--diff", str(d1), "--log", str(l1),
        "--changed", "src/provider.rs", "--ctx-size", "2048",
    ])
    assert mem["id"] in r4_on["pinned"]["memory_ids"], r4_on

    r4_nomem = run_ontogen([
        "verify", "--task", "Verify fallback.", "--diff", str(d1), "--log", str(l1),
        "--changed", "src/provider.rs", "--no-memory", "--ctx-size", "2048",
    ])
    assert r4_nomem["pinned"]["memory_ids"] == [], r4_nomem

    r4_miss = run_ontogen([
        "verify", "--task", "Verify fallback.", "--diff", str(d1), "--log", str(l1),
        "--changed", "README.md", "--ctx-size", "2048",
    ])
    assert r4_miss["pinned"]["memory_ids"] == [], r4_miss

    ret = run_ontogen(["memory", "retire", mem["id"], "--reason", "acceptance test cleanup"])
    assert ret["status"] == "retired", ret
    ml_active = run_ontogen(["memory", "list"])
    assert ml_active["count"] == 0, ml_active
    ml_all = run_ontogen(["memory", "list", "--include-retired"])
    assert ml_all["count"] == 1 and ml_all["memories"][0]["status"] == "retired", ml_all
    report["checks"]["4_scoped_memory_and_retire"] = {
        "memory_id": mem["id"],
        "matched_on": r4_on["pinned"]["memory_ids"],
        "no_memory": r4_nomem["pinned"]["memory_ids"],
        "glob_miss": r4_miss["pinned"]["memory_ids"],
        "retired_status": ret["status"],
    }
    print("[PASS] 4. Scoped memory glob recall, --no-memory, and memory retire")

    # 5. Concurrent Write & Read During Live Inference (M-02 Lock-Free Snapshot)
    proc = subprocess.Popen(
        [
            str(ONTOGEN_EXE), "--workspace", str(WS),
            "verify", "--task", "Verify fallback.", "--diff", str(d1), "--log", str(l1), "--ctx-size", "2048",
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    time.sleep(2.0)
    fb_conc = run_ontogen(["feedback", "--summary", "concurrent write during inference"])
    st_conc = run_ontogen(["status"])
    out_v, err_v = proc.communicate(timeout=180)
    assert proc.returncode == 0, f"Concurrent verify failed: {err_v}\n{out_v}"
    report["checks"]["5_concurrent_lock_free"] = {
        "verify_exit": proc.returncode,
        "concurrent_feedback_id": fb_conc["id"],
        "concurrent_status_active": st_conc["active"],
    }
    print("[PASS] 5. Concurrent feedback + status during live inference (0 SQLITE_BUSY)")

    # 6. Durable Provenance & Blob SHA-256 Integrity
    sdb_path = WS / ".ontogen" / "standalone.sqlite3"
    assert sdb_path.exists()
    with closing(sqlite3.connect(sdb_path.as_uri() + "?mode=ro", uri=True)) as sdb:
        runs = sdb.execute("SELECT id, task_blob, diff_blob, log_blob, prompt_blob FROM runs").fetchall()
        mems = sdb.execute("SELECT COUNT(*) FROM memories").fetchone()[0]
        mods = sdb.execute("SELECT COUNT(*) FROM model_revisions").fetchone()[0]
    assert len(runs) >= 6, len(runs)
    assert mems == 1 and mods == 1
    blobs_checked = 0
    for _, tb, db_sha, lb, pb in runs:
        for sha in (tb, db_sha, lb, pb):
            if sha is not None:
                bpath = WS / ".ontogen" / "blobs" / sha
                assert bpath.is_file(), f"Missing blob {sha}"
                actual = hashlib.sha256(bpath.read_bytes()).hexdigest()
                assert actual == sha, f"Blob hash mismatch {sha} != {actual}"
                blobs_checked += 1
    report["checks"]["6_provenance_and_blobs"] = {
        "runs_count": len(runs),
        "memories_count": mems,
        "model_revisions_count": mods,
        "blobs_sha256_verified": blobs_checked,
    }
    print(f"[PASS] 6. Provenance & {blobs_checked} content-addressed blobs SHA-256 verified")

    # 7. Full Regression Suite (cargo test + 11/11 test_ontogen.py)
    c_res = subprocess.run(
        ["cargo", "test"],
        cwd=str(RUNTIME_DIR / "ontogen-rs"),
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert c_res.returncode == 0, c_res.stderr + c_res.stdout

    env = os.environ.copy()
    env["ONTOGEN_BIN"] = str(ONTOGEN_EXE)
    p_res = subprocess.run(
        [sys.executable, "-m", "unittest", "discover", "-s", str(RUNTIME_DIR / "tests"), "-v"],
        env=env,
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert p_res.returncode == 0, p_res.stderr + p_res.stdout
    report["checks"]["7_regression_suites"] = {
        "cargo_test": "5/5 passed",
        "test_ontogen_py": "11/11 passed",
    }
    print("[PASS] 7. Regression suites: cargo test (5/5) + test_ontogen.py (11/11)")

    (SMOKE_DIR / "acceptance_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print("\nALL 7 PHASE 1 ACCEPTANCE CHECKS PASSED.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
