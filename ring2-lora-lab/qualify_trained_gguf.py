"""Qualify a Ring 2 trained GGUF against frozen 1.5B (--no-memory) on the 48/30 release gate."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess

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


def run_split(cases: list[dict], model_path: Path, ws: Path, fixtures: Path, max_tokens: int) -> tuple[dict, float]:
    out = {}
    peak_rss = 0.0
    for c in cases:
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
    return out, peak_rss


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--trained-gguf", type=Path, required=True, help="Path to downloaded Colab Q4_K_M GGUF")
    parser.add_argument("--per-family", type=int, default=6, help="6 = full 48/30 gate")
    parser.add_argument("--max-tokens", type=int, default=160)
    args = parser.parse_args()

    assert args.trained_gguf.is_file(), f"Missing trained GGUF: {args.trained_gguf}"
    ho_cases = json.loads(HELD_OUT_PATH.read_text(encoding="utf-8"))["cases"]
    if args.per_family < 6:
        by_f = {}
        for c in ho_cases:
            by_f.setdefault(c["incident_family_id"], []).append(c)
        ho_cases = [x for f in sorted(by_f) for x in by_f[f][:args.per_family]]

    ws_base = LAB_DIR / "ws_frozen"
    ws_tr = LAB_DIR / "ws_trained"
    ws_ev = LAB_DIR / "ws_eval"
    fixtures = LAB_DIR / "fixtures"
    for d in (ws_base, ws_tr, ws_ev, fixtures):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)

    base_out, rss_b = run_split(ho_cases, FROZEN_MODEL, ws_base, fixtures, args.max_tokens)
    tr_out, rss_t = run_split(ho_cases, args.trained_gguf, ws_tr, fixtures, args.max_tokens)

    suite_f = fixtures / "suite.json"
    a_f = fixtures / "frozen.json"
    b_f = fixtures / "trained.json"
    suite_f.write_text(json.dumps({"cases": ho_cases}), encoding="utf-8")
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
    gf = fixtures / "grades.json"
    gf.write_text(json.dumps(grades), encoding="utf-8")
    run_ontogen(ws_ev, ["eval", "grade", "--session", sid, "--grades-file", str(gf)])
    unblind = run_ontogen(ws_ev, ["eval", "unblind", "--session", sid])

    promoted = unblind["gates"]["v1_release_pass"] and rss_t <= 2200.0
    report = {"trained_gguf": str(args.trained_gguf), "peak_rss_mb": rss_t, "frozen_rss_mb": rss_b, "promoted": promoted, "unblind": unblind}
    (LAB_DIR / "ring2_qualification_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
