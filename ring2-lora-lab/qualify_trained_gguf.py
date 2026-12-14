"""Qualify a Ring 2 trained GGUF against frozen 1.5B (--no-memory) on the 48/30 release gate."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

LAB_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = LAB_DIR.parent
ONTOGEN_EXE = RUNTIME_DIR / "ontogen-rs" / "target" / "release" / "ontogen.exe"
SIDECAR_DIR = Path(os.environ.get("ONTOGEN_SIDECAR_DIR", Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "sidecar"))
FROZEN_MODEL = SIDECAR_DIR / "models" / "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf"
HELD_OUT_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "held_out_48.json"
RETENTION_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "retention_30.json"


def run_ontogen(ws: Path, args: list[str]) -> dict:
    res = subprocess.run([str(ONTOGEN_EXE), "--workspace", str(ws), *args], capture_output=True, text=True, timeout=180)
    if res.returncode != 0:
        raise RuntimeError(f"ontogen {' '.join(args)} failed: {res.stderr}\n{res.stdout}")
    return json.loads(res.stdout)


def stratified_slice(cases: list[dict], per_family: int) -> list[dict]:
    by_f: dict[str, list[dict]] = {}
    for c in cases:
        by_f.setdefault(c["incident_family_id"], []).append(c)
    selected: list[dict] = []
    for f in sorted(by_f):
        pos = [c for c in by_f[f] if c["expected_verdict"] == "supported"]
        neg = [c for c in by_f[f] if c["expected_verdict"] != "supported"]
        picked: list[dict] = []
        pi, ni = 0, 0
        while len(picked) < per_family and (pi < len(pos) or ni < len(neg)):
            if pi < len(pos):
                picked.append(pos[pi])
                pi += 1
            if len(picked) < per_family and ni < len(neg):
                picked.append(neg[ni])
                ni += 1
        selected.extend(picked)
    return selected


def run_split(cases: list[dict], model_path: Path, ws: Path, fixtures: Path, max_tokens: int, label: str) -> tuple[dict, float]:
    out = {}
    peak_rss = 0.0
    total = len(cases)
    for idx, c in enumerate(cases, start=1):
        dp = fixtures / f"{c['id']}.patch"
        lp = fixtures / f"{c['id']}.log"
        dp.write_text(c["diff"], encoding="utf-8")
        lp.write_text(c["log"], encoding="utf-8")
        r = run_ontogen(ws, [
            "verify", "--workflow", c["workflow"], "--task", c["task"],
            "--diff", str(dp), "--log", str(lp), "--model", str(model_path),
            "--ctx-size", "2048", "--max-tokens", str(max_tokens), "--no-memory",
        ])
        out[c["id"]] = r["result"]
        peak_rss = max(peak_rss, r.get("peak_rss_mb") or 0.0)
        if idx % 6 == 0 or idx == total:
            print(f"[{label}] {idx}/{total} (peak_rss={peak_rss:.1f} MB)", file=sys.stderr, flush=True)
    return out, peak_rss


def evaluate_split(
    split_name: str,
    cases: list[dict],
    trained_gguf: Path,
    ws_base: Path,
    ws_tr: Path,
    ws_ev: Path,
    fixtures: Path,
    max_tokens: int,
) -> dict:
    split_fixtures = fixtures / split_name
    split_fixtures.mkdir(parents=True, exist_ok=True)

    base_out, rss_b = run_split(cases, FROZEN_MODEL, ws_base, split_fixtures, max_tokens, f"{split_name}:frozen")
    tr_out, rss_t = run_split(cases, trained_gguf, ws_tr, split_fixtures, max_tokens, f"{split_name}:trained")

    suite_f = split_fixtures / "suite.json"
    a_f = split_fixtures / "frozen.json"
    b_f = split_fixtures / "trained.json"
    suite_f.write_text(json.dumps({"cases": cases}), encoding="utf-8")
    a_f.write_text(json.dumps(base_out), encoding="utf-8")
    b_f.write_text(json.dumps(tr_out), encoding="utf-8")

    pkt = run_ontogen(ws_ev, ["eval", "prepare-blind", "--suite", str(suite_f), "--arm-a", str(a_f), "--arm-b", str(b_f), "--seed", "1729"])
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
    gf = split_fixtures / "grades.json"
    gf.write_text(json.dumps(grades), encoding="utf-8")
    run_ontogen(ws_ev, ["eval", "grade", "--session", sid, "--grades-file", str(gf)])
    unblind = run_ontogen(ws_ev, ["eval", "unblind", "--session", sid])
    return {"unblind": unblind, "frozen_rss_mb": rss_b, "trained_rss_mb": rss_t}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--trained-gguf", type=Path, required=True, help="Path to downloaded Colab Q4_K_M GGUF")
    parser.add_argument("--per-family", type=int, default=6, help="6 = full 48/30 gate")
    parser.add_argument("--max-tokens", type=int, default=200)
    args = parser.parse_args()

    assert args.trained_gguf.is_file(), f"Missing trained GGUF: {args.trained_gguf}"
    ho_cases = json.loads(HELD_OUT_PATH.read_text(encoding="utf-8"))["cases"]
    ret_cases = json.loads(RETENTION_PATH.read_text(encoding="utf-8"))["cases"]
    if args.per_family < 6:
        ho_cases = stratified_slice(ho_cases, args.per_family)
        ret_cases = stratified_slice(ret_cases, args.per_family)

    ws_base = LAB_DIR / "ws_frozen"
    ws_tr = LAB_DIR / "ws_trained"
    ws_ev = LAB_DIR / "ws_eval"
    fixtures = LAB_DIR / "fixtures"
    for d in (ws_base, ws_tr, ws_ev, fixtures):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)

    ho = evaluate_split("held_out", ho_cases, args.trained_gguf, ws_base, ws_tr, ws_ev, fixtures, args.max_tokens)
    ret = evaluate_split("retention", ret_cases, args.trained_gguf, ws_base, ws_tr, ws_ev, fixtures, args.max_tokens)

    max_trained_rss = max(ho["trained_rss_mb"], ret["trained_rss_mb"])
    max_frozen_rss = max(ho["frozen_rss_mb"], ret["frozen_rss_mb"])
    retention_pass = (ret["unblind"]["c_regressions"] == 0) and (ret["unblind"]["arm_b_false_supported"] == 0)
    promoted_eligible = bool(ho["unblind"]["gates"]["v1_release_pass"] and retention_pass and max_trained_rss <= 2200.0)

    report = {
        "trained_gguf": str(args.trained_gguf),
        "max_trained_rss_mb": max_trained_rss,
        "max_frozen_rss_mb": max_frozen_rss,
        "retention_pass": retention_pass,
        "promoted_eligible": promoted_eligible,
        "held_out": ho,
        "retention": ret,
    }
    (LAB_DIR / "ring2_qualification_report_48_30.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    (LAB_DIR / "ring2_qualification_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
