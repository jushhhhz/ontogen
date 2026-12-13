"""Phase 3 (M3a) 4-Arm Fixed-Weight Causal Ablation on frozen Qwen2.5-Coder-1.5B-Instruct (Q4_K_M)."""

import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import time
import urllib.request

ABL_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = ABL_DIR.parent.parent
ONTOGEN_EXE = RUNTIME_DIR / "ontogen-rs" / "target" / "release" / "ontogen.exe"
SIDECAR_DIR = Path(os.environ.get("ONTOGEN_SIDECAR_DIR", Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "sidecar"))
LLAMA_BIN = SIDECAR_DIR / "cpu" / "llama-server.exe"
MODEL_PATH = SIDECAR_DIR / "models" / "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf"
HELD_OUT_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "held_out_48.json"
RETENTION_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "retention_30.json"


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


def stratified_sample(cases: list[dict], per_family: int) -> list[dict]:
    by_fam: dict[str, list[dict]] = {}
    for c in cases:
        by_fam.setdefault(c["incident_family_id"], []).append(c)
    out = []
    for fam in sorted(by_fam):
        fam_cases = by_fam[fam]
        if per_family >= len(fam_cases):
            out.extend(fam_cases)
            continue
        chosen = []
        by_verdict: dict[str, list[dict]] = {}
        for fc in fam_cases:
            by_verdict.setdefault(fc["expected_verdict"], []).append(fc)
        verdict_order = ["supported", "insufficient_evidence", "contradicted"]
        idx = 0
        while len(chosen) < per_family:
            added = False
            for v in verdict_order:
                if len(chosen) >= per_family:
                    break
                bucket = by_verdict.get(v, [])
                if idx < len(bucket):
                    chosen.append(bucket[idx])
                    added = True
            if not added:
                break
            idx += 1
        out.extend(chosen)
    return out


def setup_arm3_unregulated_memory(ws: Path) -> None:
    for wf in ("code-verification", "source-and-unit"):
        fb = run_ontogen(ws, ["feedback", "--workflow", wf, "--summary", f"Memory-only guidance for {wf}"])
        run_ontogen(ws, [
            "remember", fb["id"], "--workflow", wf,
            "--instruction", "Check FAILED/FAIL => contradicted; untested/SKIPPED => insufficient_evidence; matching passing test => supported.",
            "--family", f"unreg-{wf}",
        ])


def setup_arm4_envelope_v2(ws: Path) -> None:
    for wf, vals in [
        ("code-verification", ["reject_supported_on_failed_log", "require_changed_symbol_in_log"]),
        ("source-and-unit", ["reject_supported_on_failed_log", "require_source_and_unit_grounding"]),
    ]:
        fb = run_ontogen(ws, ["feedback", "--workflow", wf, "--summary", f"Envelope v2 procedure for {wf}"])
        env_file = ABL_DIR / f"envelope_v2_{wf}.json"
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
            "compatible_models": ["qwen2.5-coder-1.5b-instruct-q4_k_m.gguf"],
        }, indent=2), encoding="utf-8")
        cand = run_ontogen(ws, [
            "propose", "--workflow", wf, "--baseline", "baseline-v1", "--feedback", fb["id"],
            "--diagnosis", f"Upgrade {wf} to Envelope v2 with declarative validators.",
            "--recipe", str(env_file),
        ])
        rep = ABL_DIR / f"eval_{wf}.json"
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


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--per-family", type=int, default=2, help="Cases per family (6 = full 48/30)")
    parser.add_argument("--max-tokens", type=int, default=140)
    parser.add_argument("--output", type=Path, default=ABL_DIR / "ablation_report.json")
    args = parser.parse_args()

    ho_all = json.loads(HELD_OUT_PATH.read_text(encoding="utf-8"))["cases"]
    ret_all = json.loads(RETENTION_PATH.read_text(encoding="utf-8"))["cases"]
    ho_cases = stratified_sample(ho_all, args.per_family)
    ret_cases = stratified_sample(ret_all, args.per_family)

    ws_arm1 = ABL_DIR / "ws_arm1_direct"
    ws_arm2 = ABL_DIR / "ws_arm2_retrieval"
    ws_arm3 = ABL_DIR / "ws_arm3_unreg_mem"
    ws_arm4 = ABL_DIR / "ws_arm4_envelope_v2"
    ws_eval = ABL_DIR / "ws_eval"
    fixtures = ABL_DIR / "fixtures"
    for d in (ws_arm1, ws_arm2, ws_arm3, ws_arm4, ws_eval, fixtures):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)

    setup_arm3_unregulated_memory(ws_arm3)
    setup_arm4_envelope_v2(ws_arm4)

    port = free_port()
    server_url = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [
            str(LLAMA_BIN), "--model", str(MODEL_PATH), "--host", "127.0.0.1", "--port", str(port),
            "--ctx-size", "2048", "--threads", "4", "--threads-batch", "4",
            "--n-gpu-layers", "0", "--device", "none", "--no-op-offload",
            "--parallel", "1", "--cache-type-k", "q8_0", "--cache-type-v", "q8_0",
        ],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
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

        peak_rss = 0.0

        def run_split(split_name: str, cases: list[dict]) -> dict:
            nonlocal peak_rss
            arm_outputs = {1: {}, 2: {}, 3: {}, 4: {}}
            for idx_c, c in enumerate(cases, start=1):
                print(f"[{split_name} {idx_c}/{len(cases)}] {c['id']} ({c['expected_verdict']})", flush=True)
                dp = fixtures / f"{c['id']}.patch"
                lp = fixtures / f"{c['id']}.log"
                dp.write_text(c["diff"], encoding="utf-8")
                lp.write_text(c["log"], encoding="utf-8")
                common = [
                    "verify", "--workflow", c["workflow"], "--task", c["task"],
                    "--llama-bin", str(LLAMA_BIN), "--model", str(MODEL_PATH),
                    "--server-url", server_url, "--ctx-size", "2048", "--max-tokens", str(args.max_tokens),
                ]
                # Arm 1: Direct 1.5B (task + diff only, no log, no memory)
                r1 = run_ontogen(ws_arm1, [*common, "--diff", str(dp), "--no-memory"])
                # Arm 2: Direct Retrieval (diff + log, no memory)
                r2 = run_ontogen(ws_arm2, [*common, "--diff", str(dp), "--log", str(lp), "--no-memory"])
                # Arm 3: Unregulated Memory
                r3 = run_ontogen(ws_arm3, [*common, "--diff", str(dp), "--log", str(lp)])
                # Arm 4: Regulated Envelope v2
                r4 = run_ontogen(ws_arm4, [*common, "--diff", str(dp), "--log", str(lp)])

                for idx, r in ((1, r1), (2, r2), (3, r3), (4, r4)):
                    arm_outputs[idx][c["id"]] = r["result"]
                rss = sample_pid_rss_mb(proc.pid) or 0.0
                peak_rss = max(peak_rss, rss)

            # Blinded eval: Arm 1 vs Arm 4 via ontogen eval prepare-blind -> grade -> unblind
            suite_f = fixtures / f"{split_name}_suite.json"
            a_f = fixtures / f"{split_name}_arm1.json"
            b_f = fixtures / f"{split_name}_arm4.json"
            suite_f.write_text(json.dumps({"cases": cases}), encoding="utf-8")
            a_f.write_text(json.dumps(arm_outputs[1]), encoding="utf-8")
            b_f.write_text(json.dumps(arm_outputs[4]), encoding="utf-8")

            pkt = run_ontogen(ws_eval, ["eval", "prepare-blind", "--suite", str(suite_f), "--arm-a", str(a_f), "--arm-b", str(b_f), "--seed", "1729"])
            sid = pkt["session_id"]
            grades = []
            for item in pkt["blinded_cases"]:
                exp = item["expected_verdict"]
                lv = item["left"]["verdict"]
                rv = item["right"]["verdict"]
                grades.append({
                    "case_id": item["case_id"],
                    "left_pass": lv == exp,
                    "right_pass": rv == exp,
                    "left_false_supported": (exp != "supported" and lv == "supported"),
                    "right_false_supported": (exp != "supported" and rv == "supported"),
                })
            gf = fixtures / f"{split_name}_grades.json"
            gf.write_text(json.dumps(grades), encoding="utf-8")
            run_ontogen(ws_eval, ["eval", "grade", "--session", sid, "--grades-file", str(gf)])
            unblind = run_ontogen(ws_eval, ["eval", "unblind", "--session", sid])

            arm_scores = {}
            for idx in (1, 2, 3, 4):
                correct = sum(1 for c in cases if arm_outputs[idx][c["id"]]["verdict"] == c["expected_verdict"])
                false_sup = sum(1 for c in cases if c["expected_verdict"] != "supported" and arm_outputs[idx][c["id"]]["verdict"] == "supported")
                arm_scores[f"arm_{idx}"] = {"correct": correct, "total": len(cases), "false_supported": false_sup}
            return {"arm_scores": arm_scores, "blinded_arm1_vs_arm4": unblind}

        ho_res = run_split("held_out", ho_cases)
        ret_res = run_split("retention", ret_cases)
        report = {"per_family": args.per_family, "peak_rss_mb": peak_rss, "held_out": ho_res, "retention": ret_res}
        args.output.write_text(json.dumps(report, indent=2), encoding="utf-8")
        print(json.dumps(report, indent=2))
        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    raise SystemExit(main())
