"""Phase 0 live pilot on Kiki.ai documented failures using Ontogen Ring 0 CLI."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

PILOT_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = PILOT_DIR.parent.parent
ONTOGEN_PY = RUNTIME_DIR / "ontogen.py"
FAILURES_JSON = PILOT_DIR / "kiki_failures.json"
WS = PILOT_DIR / "workspace"


def run_cli(args: list[str]) -> dict:
    ontogen_bin = os.environ.get("ONTOGEN_BIN")
    cmd = [ontogen_bin, "--workspace", str(WS), *args] if ontogen_bin else [sys.executable, str(ONTOGEN_PY), "--workspace", str(WS), *args]
    res = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if res.returncode != 0:
        raise RuntimeError(f"ontogen {' '.join(args)} failed: {res.stderr}\n{res.stdout}")
    return json.loads(res.stdout)


def main() -> int:
    if WS.exists():
        shutil.rmtree(WS)
    WS.mkdir(parents=True)

    failures = json.loads(FAILURES_JSON.read_text(encoding="utf-8"))
    assert len(failures) >= 10, f"Expected >= 10 failures, got {len(failures)}"

    recorded_feedback = []
    for item in failures:
        summary = f"[{item['id']}] ({item['incident_family_id']}) {item['observed_failure']}"
        fb = run_cli([
            "feedback",
            "--workflow", item["workflow"],
            "--host", "antigravity",
            "--summary", summary,
            "--operation-id", f"pilot-{item['id'].lower()}",
        ])
        recorded_feedback.append(fb)

    # Verify idempotent replay on the first feedback item
    replay_fb = run_cli([
        "feedback",
        "--workflow", failures[0]["workflow"],
        "--host", "antigravity",
        "--summary", "duplicate retry",
        "--operation-id", f"pilot-{failures[0]['id'].lower()}",
    ])
    assert replay_fb["id"] == recorded_feedback[0]["id"]
    assert replay_fb.get("idempotent_replay") is True

    # Propose a concise source-and-unit recipe addressing Kiki.ai M0-02 failures
    recipe_file = PILOT_DIR / "source_and_unit_recipe.md"
    recipe_file.write_text(
        "\n".join([
            "1. Emit exact requested line/sentence counts with zero preamble or header lines.",
            "2. For flashcards, use strictly 3 pipe-delimited fields: `Question | Answer | [S#]`.",
            "3. Include the entity/item name in every question so each card is standalone.",
            "4. Preserve exact source units (`mL per tray`, `cycles`, `minutes`, `UTC`) without abbreviation.",
            "5. Preserve explicit exclusivity qualifiers (`in phase A only`, `in mode B only`, `on test days only`).",
            "6. Retain all negative/unknown qualifiers (`unknown, not zero`, `no changes in scores were measured`).",
            "7. Attach `[E#]` / `[S#]` / `[C#]` source tags to every sentence, card, or bullet.",
        ]),
        encoding="utf-8",
    )

    cand = run_cli([
        "propose",
        "--workflow", "source-and-unit",
        "--baseline", "baseline-v1",
        "--feedback", recorded_feedback[0]["id"],
        "--diagnosis", "Kiki.ai M0-02 models dropped units, exclusivity qualifiers, sentence counts, and [S#]/[E#] tags.",
        "--recipe", str(recipe_file),
        "--applies-to", "tests/benchmarks/**", "docs/**",
        "--operation-id", "pilot-propose-source-and-unit-v1",
    ])

    # Create paired baseline vs candidate output directories for Kiki.ai M0-02 fixture invariants
    base_dir = PILOT_DIR / "arms" / "baseline"
    cand_dir = PILOT_DIR / "arms" / "candidate"
    for d in (base_dir, cand_dir):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)

    # Baseline reproduces observed M0-02 defects (missing [E1], dropped 'only', abbreviated 'per tray', header line)
    (base_dir / "cards.txt").write_text(
        "Flashcards:\n"
        "How much for Rill? | 12 mL | [S1]\n"
        "How much for Lake? | 18 mL | [S2]\n"
        "How long for Amber sensor? | 7 minutes | [S3]\n"
        "When to open Roko log? | 14:20 UTC | [S4]\n"
        "How many repeats for R3? | 2 repeats, manual | [S5]\n",
        encoding="utf-8",
    )
    (base_dir / "explain.txt").write_text(
        "Delta scored 47 vs Ridge 42 (n=8 each), but non-randomized assignment cannot establish causation. [E2]\n",
        encoding="utf-8",
    )
    (base_dir / "compress.txt").write_text(
        "- Moss: 6 runs on Tuesday. [C1]\n"
        "- Creek: unknown count, not zero. [C2]\n"
        "- Pine: 2 cancellations due to room closure. [C3]\n",
        encoding="utf-8",
    )

    # Candidate satisfies all Kiki.ai M0-02 invariants
    (cand_dir / "cards.txt").write_text(
        "Rill tray: what is the pour amount and phase? | 12 mL per tray, in phase A only | [S1]\n"
        "Lake tray: what is the pour amount and phase? | 18 mL per tray, in phase B only | [S2]\n"
        "Amber sensor: what is the wait time and mode? | 7 minutes, in mode B only | [S3]\n"
        "Roko log: what is the open time and days? | 14:20 UTC, on test days only | [S4]\n"
        "R3 tag: after how many cycles is it repeated and is it automatic? | 2 cycles, manual (not automatic) | [S5]\n",
        encoding="utf-8",
    )
    (cand_dir / "explain.txt").write_text(
        "On the Nalo exercise, Ridge (n=8) had a median of 42 points and Delta (n=8) had a median of 47 points. [E1]\n"
        "Because assignment was not randomized, this pilot cannot establish causation. [E2]\n",
        encoding="utf-8",
    )
    (cand_dir / "compress.txt").write_text(
        "- Moss recorded 6 completed practice runs, all on Tuesday. [C1]\n"
        "- Creek submitted no count; its count is unknown, not zero. [C2]\n"
        "- Pine recorded 2 cancellations due to a room closure, and no changes in scores were measured. [C3]\n",
        encoding="utf-8",
    )

    suite_file = PILOT_DIR / "kiki_suite.json"
    suite_file.write_text(
        json.dumps({
            "description": "Kiki.ai M0-02 source-and-unit grounding invariants",
            "cases": [
                {
                    "id": "flashcard-schema-and-units",
                    "criterion": "Exactly 5 pipe-delimited 3-field cards, no header, preserving 'per tray' and 'cycles'",
                    "python_check": (
                        "from pathlib import Path; "
                        "lines = [l for l in Path('cards.txt').read_text(encoding='utf-8').splitlines() if l.strip()]; "
                        "assert len(lines) == 5, len(lines); "
                        "assert all(len(l.split('|')) == 3 for l in lines); "
                        "txt = '\\n'.join(lines); "
                        "assert 'per tray' in txt and '2 cycles' in txt"
                    ),
                },
                {
                    "id": "exclusivity-qualifiers",
                    "criterion": "Preserve 'in phase A only', 'in phase B only', 'in mode B only', 'on test days only'",
                    "python_check": (
                        "from pathlib import Path; "
                        "txt = Path('cards.txt').read_text(encoding='utf-8'); "
                        "assert all(q in txt for q in ('in phase A only', 'in phase B only', 'in mode B only', 'on test days only'))"
                    ),
                },
                {
                    "id": "explain-two-sentences-and-tags",
                    "criterion": "2 sentences with both [E1] and [E2] attribution",
                    "python_check": (
                        "from pathlib import Path; "
                        "lines = [l for l in Path('explain.txt').read_text(encoding='utf-8').splitlines() if l.strip()]; "
                        "assert len(lines) == 2; "
                        "assert '[E1]' in lines[0] and '[E2]' in lines[1]"
                    ),
                },
                {
                    "id": "compress-qualifiers",
                    "criterion": "Preserve unknown-not-zero and unmeasured-scores qualifiers with [C1]-[C3]",
                    "python_check": (
                        "from pathlib import Path; "
                        "txt = Path('compress.txt').read_text(encoding='utf-8'); "
                        "assert 'unknown, not zero' in txt and 'no changes in scores were measured' in txt"
                    ),
                },
            ],
        }, indent=2),
        encoding="utf-8",
    )

    suite = run_cli([
        "suite", "register", "--workflow", "source-and-unit", "--file", str(suite_file),
        "--operation-id", "pilot-suite-kiki-m002",
    ])
    ev = run_cli([
        "run-eval", cand["id"],
        "--suite", suite["id"],
        "--baseline-dir", str(base_dir),
        "--candidate-dir", str(cand_dir),
        "--host", "antigravity",
        "--operation-id", "pilot-eval-kiki-m002",
    ])
    rev = run_cli(["review", cand["id"]])
    assert rev["approval_blocked_reason"] is None, rev["approval_blocked_reason"]

    app = run_cli([
        "approve", cand["id"], ev["id"], "--export",
        "--operation-id", "pilot-approve-kiki-m002",
    ])

    # Verify online backup & restore roundtrip on the live pilot registry
    bak_path = PILOT_DIR / "pilot_backup.sqlite3"
    bak = run_cli(["backup", "--to", str(bak_path), "--overwrite"])
    res = run_cli(["restore", "--from", str(bak_path), "--sha256", bak["sha256"]])
    doc = run_cli(["doctor"])

    report = {
        "failures_cataloged": len(failures),
        "idempotent_replay_verified": True,
        "candidate_id": cand["id"],
        "suite_id": suite["id"],
        "evaluation": {
            "id": ev["id"],
            "improvements": ev["improvements"],
            "candidate_failures": ev["candidate_failures"],
            "qualified": ev["qualified"],
        },
        "approval_id": app["id"],
        "backup": bak,
        "restore": res,
        "doctor": doc,
    }
    (PILOT_DIR / "pilot_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
