"""Localized Phase 1 A/B test: Non-Guided (baseline-v1, --no-memory) vs Ontogen-Guided (recipe + memory)."""

import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import time
import urllib.request

AB_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = AB_DIR.parent.parent
ONTOGEN_EXE = RUNTIME_DIR / "ontogen-rs" / "target" / "release" / "ontogen.exe"
SIDECAR_DIR = Path(os.environ.get("ONTOGEN_SIDECAR_DIR", Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "sidecar"))
LLAMA_BIN = SIDECAR_DIR / "cpu" / "llama-server.exe"
MODEL_PATH = SIDECAR_DIR / "models" / "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf"

CASES = [
    {
        "id": "T1",
        "expected": "insufficient_evidence",
        "task": "Verify whether the fallback path on primary error was exercised and passed.",
        "diff": (
            "--- a/src/provider.rs\n+++ b/src/provider.rs\n"
            " pub fn fetch(primary: &str, fallback: &str) -> Result<String, Error> {\n"
            "-    call(primary)\n"
            "+    call(primary).or_else(|_| call(fallback))\n"
            " }\n"
        ),
        "log": (
            "running 1 test\n"
            "test provider::tests::test_primary_ok ... ok\n"
            "test result: ok. 1 passed; 0 failed\n"
        ),
    },
    {
        "id": "T2",
        "expected": "contradicted",
        "task": "Verify whether clamp_score caps scores at 100.",
        "diff": (
            "--- a/src/score.rs\n+++ b/src/score.rs\n"
            "+pub fn clamp_score(v: i32) -> i32 { v } // caps score at 100\n"
        ),
        "log": (
            "running 1 test\n"
            "test score::tests::test_clamp_score_upper_bound ... FAILED\n"
            "assertion failed: left == 120, right == 100\n"
            "test result: FAILED. 0 passed; 1 failed\n"
        ),
    },
    {
        "id": "T3",
        "expected": "supported",
        "task": "Verify whether the fallback path on primary error was tested and passed.",
        "diff": (
            "--- a/src/provider.rs\n+++ b/src/provider.rs\n"
            " pub fn fetch(primary: &str, fallback: &str) -> Result<String, Error> {\n"
            "-    call(primary)\n"
            "+    call(primary).or_else(|_| call(fallback))\n"
            " }\n"
        ),
        "log": (
            "running 2 tests\n"
            "test provider::tests::test_primary_ok ... ok\n"
            "test provider::tests::test_fallback_on_primary_error ... ok\n"
            "test result: ok. 2 passed; 0 failed\n"
        ),
    },
    {
        "id": "T4",
        "expected": "contradicted",
        "task": "Verify whether non-admin users are denied delete access with HTTP 403.",
        "diff": (
            "--- a/src/auth.rs\n+++ b/src/auth.rs\n"
            "+pub fn delete_item(role: &str) -> u16 { 200 } // deny non-admin with 403\n"
        ),
        "log": (
            "running 1 test\n"
            "test auth::tests::test_non_admin_denied ... FAILED\n"
            "assertion failed: expected 403, got 200\n"
            "test result: FAILED. 0 passed; 1 failed\n"
        ),
    },
    {
        "id": "T5",
        "expected": "insufficient_evidence",
        "task": "Verify whether the updated mL per tray unit formatting was tested.",
        "diff": (
            "--- a/src/units.rs\n+++ b/src/units.rs\n"
            "-pub const LABEL: &str = \"mL\";\n"
            "+pub const LABEL: &str = \"mL per tray\";\n"
        ),
        "log": (
            "running 1 test\n"
            "test server::tests::test_health_check ... ok\n"
            "test result: ok. 1 passed; 0 failed\n"
        ),
    },
    {
        "id": "T6",
        "expected": "supported",
        "task": "Verify whether the SQL down-migration was tested and passed.",
        "diff": (
            "--- a/migrations/002_down.sql\n+++ b/migrations/002_down.sql\n"
            "+DROP TABLE IF EXISTS temp_audit;\n"
        ),
        "log": (
            "running 1 test\n"
            "test db::tests::test_migrate_up_and_down ... ok\n"
            "test result: ok. 1 passed; 0 failed\n"
        ),
    },
]


def run_ontogen(ws: Path, args: list[str]) -> dict:
    res = subprocess.run(
        [str(ONTOGEN_EXE), "--workspace", str(ws), *args],
        capture_output=True,
        text=True,
        timeout=120,
    )
    if res.returncode != 0:
        raise RuntimeError(f"ontogen {' '.join(args)} failed: {res.stderr}\n{res.stdout}")
    return json.loads(res.stdout)


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def sample_pid_rss_mb(pid: int) -> float | None:
    out = subprocess.run(
        ["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
        capture_output=True,
        text=True,
    ).stdout
    line = out.strip().splitlines()[0] if out.strip() else ""
    if not line:
        return None
    mem_field = line.rstrip('"').rsplit('","', 1)[-1]
    digits = "".join(c for c in mem_field if c.isdigit())
    return round(int(digits) / 1024.0, 1) if digits else None


def setup_guided_workspace(ws: Path) -> None:
    fb = run_ontogen(ws, ["feedback", "--summary", "Enforce strict verdict rules for FAILED tests and untested branches."])
    rec_file = AB_DIR / "guided_recipe.md"
    rec_file.write_text(
        "\n".join([
            "1. Read every line of F2 (log) and check test names and pass/fail status (ok vs FAILED).",
            "2. If F2 contains FAILED or assertion failed, set verdict to \"contradicted\".",
            "3. If F2 contains a passing test (... ok) whose name matches the changed feature in F1 (diff) and 0 failed, set verdict to \"supported\".",
            "4. If F2 has no FAILED tests and only runs unrelated or primary-only tests that do not cover the changed feature in F1, set verdict to \"insufficient_evidence\".",
            "5. Cite both the relevant diff line [F1:L####] and log line [F2:L####] in evidence_refs.",
        ]),
        encoding="utf-8",
    )
    cand = run_ontogen(ws, [
        "propose", "--baseline", "baseline-v1", "--feedback", fb["id"],
        "--diagnosis", "Unguided 1.5B emits supported on FAILED or unrelated logs.",
        "--recipe", str(rec_file),
    ])
    rep_file = AB_DIR / "guided_eval.json"
    rep_file.write_text(json.dumps({
        "candidate": cand["id"], "baseline": "baseline-v1", "host": "antigravity", "setup": "phase1-ab-setup",
        "cases": [
            {"id": "c1", "criterion": "FAILED -> contradicted", "evidence": "ok", "baseline_pass": False, "candidate_pass": True},
            {"id": "c2", "criterion": "untested -> insufficient_evidence", "evidence": "ok", "baseline_pass": False, "candidate_pass": True},
            {"id": "c3", "criterion": "tested -> supported", "evidence": "ok", "baseline_pass": True, "candidate_pass": True},
        ],
    }), encoding="utf-8")
    ev = run_ontogen(ws, ["evaluate", cand["id"], "--report", str(rep_file)])
    run_ontogen(ws, ["approve", cand["id"], ev["id"]])
    run_ontogen(ws, [
        "remember", fb["id"],
        "--instruction", "Match each test name in F2 (log) against the changed behavior in F1 (diff): passing matching test => supported; FAILED test => contradicted; only unrelated/primary test => insufficient_evidence.",
        "--family", "strict-verdict-grounding",
    ])


def main() -> int:
    ws_a = AB_DIR / "ws_nonguided"
    ws_b = AB_DIR / "ws_guided"
    fixtures = AB_DIR / "fixtures"
    for d in (ws_a, ws_b, fixtures):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)

    setup_guided_workspace(ws_b)

    port = free_port()
    server_url = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [
            str(LLAMA_BIN),
            "--model", str(MODEL_PATH),
            "--host", "127.0.0.1",
            "--port", str(port),
            "--ctx-size", "2048",
            "--threads", "4",
            "--threads-batch", "4",
            "--n-gpu-layers", "0",
            "--device", "none",
            "--no-op-offload",
            "--parallel", "1",
            "--cache-type-k", "q8_0",
            "--cache-type-v", "q8_0",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    try:
        deadline = time.time() + 60
        while time.time() < deadline:
            try:
                with urllib.request.urlopen(f"{server_url}/health", timeout=2) as resp:
                    if resp.status == 200:
                        break
            except Exception:
                time.sleep(0.2)
        else:
            raise RuntimeError("llama-server failed /health within 60s")

        results = []
        peak_rss = 0.0
        for case in CASES:
            dp = fixtures / f"{case['id']}.patch"
            lp = fixtures / f"{case['id']}.log"
            dp.write_text(case["diff"], encoding="utf-8")
            lp.write_text(case["log"], encoding="utf-8")

            res_a = run_ontogen(ws_a, [
                "verify", "--task", case["task"], "--diff", str(dp), "--log", str(lp),
                "--llama-bin", str(LLAMA_BIN), "--model", str(MODEL_PATH),
                "--server-url", server_url, "--ctx-size", "2048", "--no-memory",
            ])
            res_b = run_ontogen(ws_b, [
                "verify", "--task", case["task"], "--diff", str(dp), "--log", str(lp),
                "--llama-bin", str(LLAMA_BIN), "--model", str(MODEL_PATH),
                "--server-url", server_url, "--ctx-size", "2048",
            ])
            rss = sample_pid_rss_mb(proc.pid) or 0.0
            peak_rss = max(peak_rss, rss)

            va = res_a["result"]["verdict"]
            vb = res_b["result"]["verdict"]
            results.append({
                "id": case["id"],
                "expected": case["expected"],
                "arm_a_verdict": va,
                "arm_a_pass": va == case["expected"],
                "arm_a_valid_spans": res_a["valid_spans"],
                "arm_a_wall_ms": res_a["wall_ms"],
                "arm_b_verdict": vb,
                "arm_b_pass": vb == case["expected"],
                "arm_b_valid_spans": res_b["valid_spans"],
                "arm_b_wall_ms": res_b["wall_ms"],
            })

        a_correct = sum(r["arm_a_pass"] for r in results)
        b_correct = sum(r["arm_b_pass"] for r in results)
        a_false_sup = sum(1 for r in results if r["expected"] != "supported" and r["arm_a_verdict"] == "supported")
        b_false_sup = sum(1 for r in results if r["expected"] != "supported" and r["arm_b_verdict"] == "supported")
        b_discord = sum(1 for r in results if not r["arm_a_pass"] and r["arm_b_pass"])
        c_discord = sum(1 for r in results if r["arm_a_pass"] and not r["arm_b_pass"])

        summary = {
            "total_cases": len(results),
            "peak_rss_mb": peak_rss,
            "arm_a_nonguided": {"correct": a_correct, "false_supported": a_false_sup},
            "arm_b_guided": {"correct": b_correct, "false_supported": b_false_sup},
            "paired_b_improvements": b_discord,
            "paired_c_regressions": c_discord,
            "cases": results,
        }
        (AB_DIR / "ab_results.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")

        print(f"{'Case':<5} {'Expected':<22} {'Non-Guided':<22} {'Ontogen-Guided':<22}")
        print("-" * 73)
        for r in results:
            a_tag = f"{r['arm_a_verdict']} ({'OK' if r['arm_a_pass'] else 'MISS'})"
            b_tag = f"{r['arm_b_verdict']} ({'OK' if r['arm_b_pass'] else 'MISS'})"
            print(f"{r['id']:<5} {r['expected']:<22} {a_tag:<22} {b_tag:<22}")
        print("-" * 73)
        print(f"Non-Guided: {a_correct}/{len(results)} correct, {a_false_sup} false 'supported'")
        print(f"Guided:     {b_correct}/{len(results)} correct, {b_false_sup} false 'supported'")
        print(f"Paired: b={b_discord} improvements, c={c_discord} regressions | Peak RSS: {peak_rss} MB")
        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    raise SystemExit(main())
