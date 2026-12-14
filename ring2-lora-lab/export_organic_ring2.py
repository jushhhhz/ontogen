"""Export human-confirmed/corrected Ontogen runs into disjoint Ring 2.1 Colab LoRA JSONL."""

import argparse
import hashlib
import json
from pathlib import Path
import sqlite3

LAB_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = LAB_DIR.parent
HELD_OUT_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "held_out_48.json"
RETENTION_PATH = RUNTIME_DIR / "datasets" / "v1-release-gate" / "retention_30.json"

SYSTEM_PROMPT = (
    "You are Ontogen, a strict code-verification judge. "
    "Return JSON with keys: verdict (supported|insufficient_evidence|contradicted), "
    "explanation, evidence_refs (using [F1:LXXXX] / [F2:LXXXX]), and next_check."
)


def load_benchmark_fingerprints() -> set[str]:
    fps: set[str] = set()
    for p in (HELD_OUT_PATH, RETENTION_PATH):
        if p.is_file():
            for c in json.loads(p.read_text(encoding="utf-8"))["cases"]:
                key = f"{c['diff'].strip()}\n---\n{c['log'].strip()}"
                fps.add(hashlib.sha256(key.encode("utf-8")).hexdigest())
    return fps


def read_blob(ws: Path, sha: str | None) -> str:
    if not sha:
        return ""
    p = ws / ".ontogen" / "blobs" / sha
    if not p.is_file():
        return ""
    return p.read_text(encoding="utf-8", errors="replace")


def tag_lines(prefix: str, text: str) -> str:
    return "\n".join(f"[{prefix}:L{i:04d}] {line}" for i, line in enumerate(text.splitlines(), start=1))


def load_labels(path: Path) -> dict[str, dict]:
    labels: dict[str, dict] = {}
    if not path.is_file():
        return labels
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        obj = json.loads(line)
        if "run_id" in obj:
            labels[obj["run_id"]] = obj
    return labels


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--workspaces", nargs="+", type=Path, required=True)
    parser.add_argument("--labels-file", type=Path, default=None, help="Optional global organic_labels.jsonl")
    parser.add_argument("--out-dir", type=Path, default=LAB_DIR / "organic_export")
    parser.add_argument("--min-examples", type=int, default=300)
    args = parser.parse_args()

    bench_fps = load_benchmark_fingerprints()
    global_labels = load_labels(args.labels_file) if args.labels_file else {}
    seen_fps: set[str] = set()
    rows: list[dict] = []
    total_runs = 0
    active_memories = 0
    leakage_blocked = 0
    unreviewed_skipped = 0
    rejected_skipped = 0
    approved_exported = 0
    corrected_exported = 0
    scanned: list[str] = []

    for ws in args.workspaces:
        db_path = ws / ".ontogen" / "standalone.sqlite3"
        if not db_path.is_file():
            continue
        scanned.append(str(ws))
        ws_labels = load_labels(ws / ".ontogen" / "organic_labels.jsonl")
        labels = {**ws_labels, **global_labels}

        conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
        try:
            active_memories += conn.execute("SELECT COUNT(*) FROM memories WHERE status = 'active'").fetchone()[0]
            cur = conn.execute(
                "SELECT id, workflow, task_blob, diff_blob, log_blob, prompt_blob, response_json, valid_spans "
                "FROM runs ORDER BY recorded_at ASC"
            )
            for run_id, workflow, task_b, diff_b, log_b, prompt_b, resp_json, valid_spans in cur.fetchall():
                total_runs += 1
                label = labels.get(run_id)
                if not label:
                    unreviewed_skipped += 1
                    continue
                status = label.get("status")
                if status == "rejected":
                    rejected_skipped += 1
                    continue
                if status not in ("approved", "corrected"):
                    unreviewed_skipped += 1
                    continue
                if status == "approved" and not valid_spans:
                    rejected_skipped += 1
                    continue

                task = read_blob(ws, task_b)
                diff = read_blob(ws, diff_b)
                log = read_blob(ws, log_b)
                prompt_text = read_blob(ws, prompt_b)
                if not diff or not log:
                    continue
                fp = hashlib.sha256(f"{diff.strip()}\n---\n{log.strip()}".encode("utf-8")).hexdigest()
                if fp in bench_fps:
                    leakage_blocked += 1
                    continue
                if fp in seen_fps:
                    continue
                seen_fps.add(fp)

                user_msg = prompt_text if prompt_text else (
                    f"Workflow: {workflow}\nTask: {task}\n\n{tag_lines('F1', diff)}\n\n{tag_lines('F2', log)}"
                )
                if status == "corrected":
                    assistant_content = json.dumps({
                        "verdict": label["verdict"],
                        "explanation": label["explanation"],
                        "evidence_refs": label.get("evidence_refs", []),
                        "next_check": label.get("next_check", "None"),
                    }, ensure_ascii=False)
                    corrected_exported += 1
                else:
                    assistant_content = resp_json
                    approved_exported += 1

                rows.append({
                    "messages": [
                        {"role": "system", "content": SYSTEM_PROMPT},
                        {"role": "user", "content": user_msg},
                        {"role": "assistant", "content": assistant_content},
                    ],
                    "metadata": {"run_id": run_id, "workspace": str(ws), "workflow": workflow, "label_status": status},
                })
        finally:
            conn.close()

    args.out_dir.mkdir(parents=True, exist_ok=True)
    jsonl_path = args.out_dir / "organic_ring2_train.jsonl"
    jsonl_path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + ("\n" if rows else ""), encoding="utf-8")

    manifest = {
        "workspaces_scanned": scanned,
        "total_runs": total_runs,
        "exported_examples": len(rows),
        "approved_exported": approved_exported,
        "corrected_exported": corrected_exported,
        "unreviewed_skipped": unreviewed_skipped,
        "rejected_skipped": rejected_skipped,
        "active_memories": active_memories,
        "leakage_blocked": leakage_blocked,
        "ready_for_colab_threshold": args.min_examples,
        "ready_for_colab": len(rows) >= args.min_examples,
        "jsonl_path": str(jsonl_path),
    }
    (args.out_dir / "organic_ring2_manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(json.dumps(manifest, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
