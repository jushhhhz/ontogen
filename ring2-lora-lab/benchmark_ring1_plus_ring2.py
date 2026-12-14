"""Benchmark Ring 1 + Ring 2 combined vs v1.1.0 Ring 1 on the full 48/30 release gate."""

import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import time
import urllib.request

LAB_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = LAB_DIR.parent
ONTOGEN_EXE = RUNTIME_DIR / "ontogen-rs" / "target" / "release" / "ontogen.exe"
SIDECAR_DIR = Path(os.environ.get("ONTOGEN_SIDECAR_DIR", Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "sidecar"))
LLAMA_BIN = SIDECAR_DIR / "cpu" / "llama-server.exe"
FROZEN_MODEL = SIDECAR_DIR / "models" / "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf"
HELD_OUT_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "held_out_48.json"
RETENTION_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "retention_30.json"


def run_ontogen(ws: Path, args: list[str]) -> dict:
    res = subprocess.run([str(ONTOGEN_EXE), "--workspace", str(ws), *args], capture_output=True, text=True, timeout=180)
    if res.returncode != 0:
        raise RuntimeError(f"ontogen {' '.join(args)} failed: {res.stderr}\n{res.stdout}")
    return json.loads(res.stdout)


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def sample_pid_rss_mb(pid: int) -> float | None:
    out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"], capture_output=True, text=True).stdout
    line = out.strip().splitlines()[0] if out.strip() else ""
    if not line:
        return None
    mem_field = line.rstrip('"').rsplit('","', 1)[-1]
    digits = "".join(c for c in mem_field if c.isdigit())
    return round(int(digits) / 1024.0, 1) if digits else None


def setup_envelope_v2(ws: Path, fixtures: Path, compatible_models: list[str]) -> None:
    for wf, vals in [
        ("code-verification", ["reject_supported_on_failed_log", "require_changed_symbol_in_log"]),
        ("source-and-unit", ["reject_supported_on_failed_log", "require_source_and_unit_grounding"]),
    ]:
        fb = run_ontogen(ws, ["feedback", "--workflow", wf, "--summary", f"Envelope v2 procedure for {wf}"])
        env_file = fixtures / f"envelope_v2_{wf}.json"
        env_file.write_text(json.dumps({
            "format_version": 2,
            "workflow": wf,
            "applies_to": ["*"],
            "checklist_body": (
                "1. Inspect F1 (diff/source) and F2 (log/audit).\n"
                "2. If F2 has FAILED/FAIL/AssertionError, verdict is contradicted.\n"
                "3. If F2 has passing test matching F1 changed symbol/unit, verdict is supported.\n"
                "4. Otherwise verdict is insufficient_evidence."
            ),
            "context_budget": 2048,
            "validators": vals,
            "compatible_models": compatible_models,
        }, indent=2), encoding="utf-8")
        cand = run_ontogen(ws, [
            "propose", "--workflow", wf, "--baseline", "baseline-v1", "--feedback", fb["id"],
            "--diagnosis", f"Upgrade {wf} to Envelope v2 with declarative validators.",
            "--recipe", str(env_file),
        ])
        rep = fixtures / f"eval_{wf}.json"
        rep.write_text(json.dumps({
            "candidate": cand["id"], "baseline": "baseline-v1", "host": "antigravity", "setup": "envelope-v2-init",
            "cases": [
                {"id": "c1", "criterion": "failed -> contradicted", "evidence": "ok", "baseline_pass": False, "candidate_pass": True},
                {"id": "c2", "criterion": "untested -> insufficient_evidence", "evidence": "ok", "baseline_pass": False, "candidate_pass": True},
                {"id": "c3", "criterion": "tested -> supported", "evidence": "ok", "baseline_pass": True, "candidate_pass": True},
            ],
        }), encoding="utf-8")
        ev = run_ontogen(ws, ["evaluate", cand["id"], "--report", str(rep)])
        run_ontogen(ws, ["approve", cand["id"], ev["id"]])
        run_ontogen(ws, [
            "remember", fb["id"], "--workflow", wf,
            "--instruction", "Match F2 test/audit lines against F1 changed symbol or unit.",
            "--family", f"env2-{wf}",
        ])


def run_model_warm(
    model_path: Path,
    ws: Path,
    ho_cases: list[dict],
    ret_cases: list[dict],
    fixtures: Path,
    max_tokens: int,
    label: str,
) -> tuple[dict, dict, float]:
    port = free_port()
    server_url = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [
            str(LLAMA_BIN), "--model", str(model_path), "--host", "127.0.0.1", "--port", str(port),
            "--ctx-size", "2048", "--threads", "4", "--threads-batch", "4",
            "--n-gpu-layers", "0", "--device", "none", "--no-op-offload",
            "--parallel", "1", "--cache-type-k", "q8_0", "--cache-type-v", "q8_0",
        ],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    peak_rss = 0.0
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
            raise RuntimeError(f"llama-server failed /health within 60s for {label}")

        def run_cases(split_name: str, cases: list[dict]) -> dict:
            nonlocal peak_rss
            out = {}
            total = len(cases)
            for idx, c in enumerate(cases, start=1):
                dp = fixtures / f"{c['id']}.patch"
                lp = fixtures / f"{c['id']}.log"
                dp.write_text(c["diff"], encoding="utf-8")
                lp.write_text(c["log"], encoding="utf-8")
                r = run_ontogen(ws, [
                    "verify", "--workflow", c["workflow"], "--task", c["task"],
                    "--diff", str(dp), "--log", str(lp),
                    "--llama-bin", str(LLAMA_BIN), "--model", str(model_path),
                    "--server-url", server_url, "--ctx-size", "2048", "--max-tokens", str(max_tokens),
                ])
                out[c["id"]] = r["result"]
                peak_rss = max(peak_rss, sample_pid_rss_mb(proc.pid) or 0.0)
                if idx % 6 == 0 or idx == total:
                    print(f"[{label}:{split_name}] {idx}/{total} (peak_rss={peak_rss:.1f} MB)", file=sys.stderr, flush=True)
            return out

        ho_out = run_cases("held_out", ho_cases)
        ret_out = run_cases("retention", ret_cases)
        return ho_out, ret_out, peak_rss
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()


def grade_split(split_name: str, cases: list[dict], arm_a: dict, arm_b: dict, ws_eval: Path, fixtures: Path) -> dict:
    sf = fixtures / f"{split_name}_suite.json"
    af = fixtures / f"{split_name}_arm_a.json"
    bf = fixtures / f"{split_name}_arm_b.json"
    sf.write_text(json.dumps({"cases": cases}), encoding="utf-8")
    af.write_text(json.dumps(arm_a), encoding="utf-8")
    bf.write_text(json.dumps(arm_b), encoding="utf-8")

    pkt = run_ontogen(ws_eval, ["eval", "prepare-blind", "--suite", str(sf), "--arm-a", str(af), "--arm-b", str(bf), "--seed", "1729"])
    sid = pkt["session_id"]
    grades = []
    for item in pkt["blinded_cases"]:
        exp, lv, rv = item["expected_verdict"], item["left"]["verdict"], item["right"]["verdict"]
        grades.append({
            "case_id": item["case_id"],
            "left_pass": lv == exp,
            "right_pass": rv == exp,
            "left_false_supported": exp != "supported" and lv == "supported",
            "right_false_supported": exp != "supported" and rv == "supported",
        })
    gf = fixtures / f"{split_name}_grades.json"
    gf.write_text(json.dumps(grades), encoding="utf-8")
    run_ontogen(ws_eval, ["eval", "grade", "--session", sid, "--grades-file", str(gf)])
    unblind = run_ontogen(ws_eval, ["eval", "unblind", "--session", sid])

    a_misses = [{"id": c["id"], "expected": c["expected_verdict"], "got": arm_a[c["id"]]["verdict"]} for c in cases if arm_a[c["id"]]["verdict"] != c["expected_verdict"]]
    b_misses = [{"id": c["id"], "expected": c["expected_verdict"], "got": arm_b[c["id"]]["verdict"]} for c in cases if arm_b[c["id"]]["verdict"] != c["expected_verdict"]]
    return {"unblind": unblind, "arm_a_misses": a_misses, "arm_b_misses": b_misses}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--trained-gguf", type=Path, required=True)
    parser.add_argument("--max-tokens", type=int, default=200)
    args = parser.parse_args()
    assert args.trained_gguf.is_file(), f"Missing trained GGUF: {args.trained_gguf}"

    ho_cases = json.loads(HELD_OUT_PATH.read_text(encoding="utf-8"))["cases"]
    ret_cases = json.loads(RETENTION_PATH.read_text(encoding="utf-8"))["cases"]

    ws_a = LAB_DIR / "ws_r1_frozen"
    ws_b = LAB_DIR / "ws_r1_ring2"
    ws_ev = LAB_DIR / "ws_r1_eval"
    fixtures = LAB_DIR / "fixtures_r1_r2"
    for d in (ws_a, ws_b, ws_ev, fixtures):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)

    compat = ["qwen2.5-coder-1.5b-instruct-q4_k_m.gguf", args.trained_gguf.name]
    setup_envelope_v2(ws_a, fixtures, compat)
    setup_envelope_v2(ws_b, fixtures, compat)

    a_ho, a_ret, rss_a = run_model_warm(FROZEN_MODEL, ws_a, ho_cases, ret_cases, fixtures, args.max_tokens, "r1+frozen")
    b_ho, b_ret, rss_b = run_model_warm(args.trained_gguf, ws_b, ho_cases, ret_cases, fixtures, args.max_tokens, "r1+ring2")

    ho_res = grade_split("held_out", ho_cases, a_ho, b_ho, ws_ev, fixtures)
    ret_res = grade_split("retention", ret_cases, a_ret, b_ret, ws_ev, fixtures)

    report = {
        "trained_gguf": str(args.trained_gguf),
        "frozen_r1_rss_mb": rss_a,
        "ring2_r1_rss_mb": rss_b,
        "held_out": ho_res,
        "retention": ret_res,
    }
    (LAB_DIR / "ring1_plus_ring2_report_48_30.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
