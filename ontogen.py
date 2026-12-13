"""Ontogen's local registry for project verification workflows."""

import argparse
from contextlib import closing
from datetime import datetime, timezone
import difflib
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import sqlite3
import subprocess
import sys
import time
import uuid

VERSION = "0.3.0-dev"
SCHEMA_VERSION = 2
DEFAULT_WORKFLOW = "code-verification"
WORKFLOW_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")
OPERATION_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$")
CHECKLIST_ITEM_RE = re.compile(r"^\s*(?:[-*+]|\d+[.)])\s+\S")

BASELINE_ID = "baseline-v1"
BASELINE = """Read the project's verification guidance and inspect the changed behavior.
Run the documented checks relevant to the affected behavior.
Report the commands run, their results, and any checks that could not be run."""
MIN_CASES = 3
MAX_CHECKLIST_ITEMS = 15
SOFT_ITEM_WARN = 8
SOFT_CHAR_WARN = 2500

SCHEMA = """
CREATE TABLE IF NOT EXISTS events (
    sequence INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    data TEXT NOT NULL,
    operation_id TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_events_operation_id
ON events(operation_id) WHERE operation_id IS NOT NULL;
"""


class OntogenError(Exception):
    """An invalid request or state transition."""


def validate_operation_id(op_id: str | None) -> str | None:
    if op_id is None:
        return None
    if not isinstance(op_id, str) or not OPERATION_ID_RE.match(op_id):
        raise OntogenError(
            "operation_id must be 1-128 characters starting with alphanumeric and containing only [A-Za-z0-9._:-]."
        )
    return op_id


def check_schema_version_ro(db) -> int:
    uv = db.execute("PRAGMA user_version").fetchone()[0]
    if uv > SCHEMA_VERSION:
        raise OntogenError(
            f"Registry schema version {uv} is newer than supported version {SCHEMA_VERSION}. Upgrade Ontogen."
        )
    return uv


def ensure_schema(db) -> int:
    check_schema_version_ro(db)
    db.execute(
        """CREATE TABLE IF NOT EXISTS events (
            sequence INTEGER PRIMARY KEY,
            id TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            data TEXT NOT NULL,
            operation_id TEXT
        )"""
    )
    cols = {row[1] for row in db.execute("PRAGMA table_info(events)").fetchall()}
    if "operation_id" not in cols:
        db.execute("ALTER TABLE events ADD COLUMN operation_id TEXT")
    db.execute(
        """CREATE UNIQUE INDEX IF NOT EXISTS idx_events_operation_id
        ON events(operation_id) WHERE operation_id IS NOT NULL"""
    )
    db.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")
    return SCHEMA_VERSION


def validate_workflow(name: str) -> str:
    if not isinstance(name, str) or not WORKFLOW_RE.match(name):
        raise OntogenError(
            "Workflow name must be 1-64 lowercase alphanumeric, '-' or '_' characters."
        )
    return name


def resolve_workspace(explicit: Path | None) -> tuple[Path, str]:
    if explicit is not None:
        ws = explicit.resolve(strict=True)
        if not ws.is_dir():
            raise OntogenError("The workspace must be an existing directory.")
        return ws, "explicit"
    cwd = Path.cwd().resolve()
    for parent in (cwd, *cwd.parents):
        if (parent / ".ontogen").is_dir():
            return parent, "discovered_ontogen"
        if (parent / ".git").exists():
            return parent, "discovered_git"
    return cwd, "cwd_fallback"


def glob_matches(rel_path: str, pattern: str) -> bool:
    norm_path = rel_path.replace("\\", "/").strip("/")
    norm_pat = pattern.replace("\\", "/").strip("/")
    if norm_pat in ("*", "**"):
        return True
    i = 0
    regex_parts = ["^"]
    n = len(norm_pat)
    while i < n:
        if norm_pat[i : i + 3] == "**/":
            regex_parts.append("(?:.*/)?")
            i += 3
        elif norm_pat[i : i + 3] == "/**":
            regex_parts.append("/.*")
            i += 3
        elif norm_pat[i : i + 2] == "**":
            regex_parts.append(".*")
            i += 2
        elif norm_pat[i] == "*":
            regex_parts.append("[^/]*")
            i += 1
        elif norm_pat[i] == "?":
            regex_parts.append("[^/]")
            i += 1
        else:
            regex_parts.append(re.escape(norm_pat[i]))
            i += 1
    regex_parts.append("$")
    return re.match("".join(regex_parts), norm_path) is not None


def path_matches_any(changed_paths: list[str], patterns: list[str]) -> bool:
    if not patterns or "*" in patterns or "**" in patterns:
        return True
    return any(glob_matches(p, pat) for p in changed_paths for pat in patterns)


def count_checklist_items(text: str) -> int:
    return sum(1 for line in text.splitlines() if CHECKLIST_ITEM_RE.match(line))


def find_operation(db, op_id: str | None, expected_kind: str) -> dict | None:
    if op_id is None:
        return None
    validate_operation_id(op_id)
    row = db.execute(
        "SELECT id, kind, data FROM events WHERE operation_id = ?", (op_id,)
    ).fetchone()
    if row is None:
        return None
    row_id, row_kind, row_data = row
    if row_kind != expected_kind:
        raise OntogenError(
            f"Operation ID {op_id} was already used for '{row_kind}', cannot reuse for '{expected_kind}'."
        )
    return {"id": row_id, "idempotent_replay": True, **json.loads(row_data)}


def record(db, kind, data, operation_id=None):
    validate_operation_id(operation_id)
    item_id = f"{kind}-{uuid.uuid4().hex[:12]}"
    timestamp = datetime.now(timezone.utc).isoformat(timespec="seconds")
    db.execute(
        "INSERT INTO events (id, kind, recorded_at, data, operation_id) VALUES (?, ?, ?, ?, ?)",
        (item_id, kind, timestamp, json.dumps(data, ensure_ascii=False), operation_id),
    )
    return {"id": item_id, **data}


def get_event(db, item_id, kind):
    row = db.execute(
        "SELECT data FROM events WHERE id = ? AND kind = ?", (item_id, kind)
    ).fetchone()
    if row is None:
        raise OntogenError(f"Unknown {kind} ID {item_id}.")
    return json.loads(row[0])


def required_text(value, label, limit=4000):
    if not isinstance(value, str) or not value.strip() or len(value) > limit:
        raise OntogenError(f"{label} must be nonempty text of at most {limit} characters.")
    return value.strip()


def read_file(path, max_bytes):
    with Path(path).open("rb") as source:
        content = source.read(max_bytes + 1)
    if len(content) > max_bytes:
        raise OntogenError(f"{path} exceeds {max_bytes} bytes.")
    return content.decode("utf-8-sig")


def recipe_text(db, recipe_id):
    if recipe_id == BASELINE_ID:
        return BASELINE
    row = db.execute(
        "SELECT data FROM events WHERE id = ? AND kind = 'candidate'", (recipe_id,)
    ).fetchone()
    if row is not None:
        return json.loads(row[0])["recipe"]
    for (raw,) in db.execute(
        "SELECT data FROM events WHERE kind = 'import' ORDER BY sequence DESC"
    ):
        data = json.loads(raw)
        if data.get("to") == recipe_id and "recipe" in data:
            return data["recipe"]
    raise OntogenError(f"Unknown candidate ID {recipe_id}.")


def recipe_applies_to(db, recipe_id, workspace: Path | None = None, workflow: str = DEFAULT_WORKFLOW):
    if recipe_id == BASELINE_ID:
        return ["*"]
    row = db.execute(
        "SELECT data FROM events WHERE id = ? AND kind = 'candidate'", (recipe_id,)
    ).fetchone()
    if row is not None:
        return json.loads(row[0]).get("applies_to", ["*"])
    for (raw,) in db.execute(
        "SELECT data FROM events WHERE kind = 'import' ORDER BY sequence DESC"
    ):
        data = json.loads(raw)
        if data.get("to") == recipe_id:
            return data.get("applies_to", ["*"])
    if workspace is not None:
        shared = load_shared_active(workspace).get("workflows", {}).get(workflow)
        if shared and shared.get("active") == recipe_id:
            return shared.get("applies_to", ["*"])
    return ["*"]


def load_shared_active(workspace: Path) -> dict:
    shared_file = workspace / ".ontogen" / "active.json"
    if not shared_file.exists():
        return {"format_version": 1, "workflows": {}}
    data = json.loads(read_file(shared_file, 262144))
    if not isinstance(data, dict) or not isinstance(data.get("workflows"), dict):
        raise OntogenError("Invalid .ontogen/active.json format.")
    return data


def active_recipe_info(db, workspace: Path, workflow: str = DEFAULT_WORKFLOW):
    for item_id, raw in db.execute(
        """SELECT id, data FROM events
           WHERE kind IN ('approval', 'rollback', 'import') ORDER BY sequence DESC"""
    ):
        data = json.loads(raw)
        if data.get("workflow", DEFAULT_WORKFLOW) == workflow:
            to_id = data["to"]
            if to_id == BASELINE_ID:
                return BASELINE_ID, item_id, BASELINE, ["*"], "registry"
            text = data["recipe"] if "recipe" in data else recipe_text(db, to_id)
            applies_to = data.get("applies_to") or recipe_applies_to(db, to_id, workspace, workflow)
            return to_id, item_id, text, applies_to, "registry"

    shared = load_shared_active(workspace).get("workflows", {})
    if workflow in shared:
        entry = shared[workflow]
        return (
            entry["active"],
            entry["revision"],
            entry["recipe"],
            entry.get("applies_to", ["*"]),
            "shared_active",
        )
    return BASELINE_ID, BASELINE_ID, BASELINE, ["*"], "builtin"


def active_recipe(db, workspace: Path | None = None, workflow: str = DEFAULT_WORKFLOW):
    ws = workspace or Path.cwd()
    active_id, rev_id, _, _, _ = active_recipe_info(db, ws, workflow)
    return active_id, rev_id


def known_workflows(db, workspace: Path) -> list[str]:
    names = {DEFAULT_WORKFLOW}
    for (raw,) in db.execute("SELECT data FROM events"):
        wf = json.loads(raw).get("workflow")
        if wf:
            names.add(wf)
    names.update(load_shared_active(workspace).get("workflows", {}).keys())
    return sorted(names)


def status(db, args):
    if getattr(args, "all_workflows", False):
        items = []
        for wf in known_workflows(db, args.resolved_workspace):
            active_id, rev_id, text, applies_to, source = active_recipe_info(
                db, args.resolved_workspace, wf
            )
            entry = {
                "workflow": wf,
                "active": active_id,
                "revision": rev_id,
                "applies_to": applies_to,
                "source": source,
                "recipe": text,
            }
            if args.changed is not None:
                entry["applicable"] = path_matches_any(args.changed, applies_to)
            items.append(entry)
        return {"workflows": items}

    wf = validate_workflow(args.workflow)
    active_id, rev_id, text, applies_to, source = active_recipe_info(
        db, args.resolved_workspace, wf
    )
    out = {
        "workflow": wf,
        "active": active_id,
        "revision": rev_id,
        "applies_to": applies_to,
        "source": source,
        "recipe": text,
    }
    if args.changed is not None:
        out["applicable"] = path_matches_any(args.changed, applies_to)
    return out


def doctor(db, args):
    ws = args.resolved_workspace
    db_file = ws / ".ontogen" / "registry.sqlite3"
    shared_file = ws / ".ontogen" / "active.json"
    schema_status = "absent"
    schema_version = None
    event_count = 0
    codes = []

    if db_file.exists():
        try:
            with closing(
                sqlite3.connect(db_file.as_uri() + "?mode=ro", uri=True, timeout=5)
            ) as ro_db:
                schema_version = ro_db.execute("PRAGMA user_version").fetchone()[0]
                if schema_version > SCHEMA_VERSION:
                    codes.append("UNSUPPORTED_SCHEMA_VERSION")
                has_events = ro_db.execute(
                    "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'events'"
                ).fetchone()
                if has_events:
                    schema_status = "ok"
                    event_count = ro_db.execute("SELECT COUNT(*) FROM events").fetchone()[0]
                else:
                    schema_status = "empty_file"
                    codes.append("EMPTY_REGISTRY")
        except sqlite3.Error:
            schema_status = "corrupt_or_unreadable"
            codes.append("CORRUPT_REGISTRY")
    else:
        codes.append("NO_LOCAL_REGISTRY")

    if shared_file.exists():
        try:
            load_shared_active(ws)
        except OntogenError:
            codes.append("INVALID_SHARED_ACTIVE")

    probe_dir = db_file.parent if db_file.parent.exists() else ws
    writable = os.access(probe_dir, os.W_OK)
    if not writable:
        codes.append("READ_ONLY_WORKSPACE")
    if not codes:
        codes.append("OK")

    out = {
        "version": VERSION,
        "python_version": platform.python_version(),
        "python_executable": sys.executable,
        "platform": platform.system(),
        "host": args.host,
        "workspace_root": str(ws),
        "workspace_source": args.workspace_source,
        "registry_path": str(db_file),
        "registry_exists": db_file.exists(),
        "shared_active_path": str(shared_file),
        "shared_active_exists": shared_file.exists(),
        "schema_status": schema_status,
        "schema_version": schema_version,
        "supported_schema_version": SCHEMA_VERSION,
        "event_count": event_count,
        "writable_estimate": writable,
        "codes": codes,
    }
    if schema_status == "corrupt_or_unreadable":
        raise OntogenError(f"Corrupt or unreadable registry at {db_file} ({json.dumps(out)})")
    return out


def feedback(db, args):
    op_id = getattr(args, "operation_id", None)
    if (replay := find_operation(db, op_id, "feedback")) is not None:
        return replay
    wf = validate_workflow(args.workflow)
    return record(
        db,
        "feedback",
        {
            "workflow": wf,
            "host": args.host,
            "summary": required_text(args.summary, "Feedback"),
        },
        operation_id=op_id,
    )


def propose(db, args):
    op_id = getattr(args, "operation_id", None)
    if (replay := find_operation(db, op_id, "candidate")) is not None:
        return replay
    wf = validate_workflow(args.workflow)
    baseline, revision, parent_text, _, _ = active_recipe_info(db, args.resolved_workspace, wf)
    if args.baseline != baseline:
        raise OntogenError(
            f"The active recipe for {wf} is now {baseline}. Review it before proposing a change."
        )
    get_event(db, args.feedback, "feedback")
    recipe = required_text(read_file(args.recipe, 16000), "Recipe")
    if recipe == parent_text:
        raise OntogenError("The candidate must change the baseline recipe.")
    items = count_checklist_items(recipe)
    if items > MAX_CHECKLIST_ITEMS and not args.allow_long:
        raise OntogenError(
            f"Recipe has {items} checklist items (max {MAX_CHECKLIST_ITEMS}). "
            "Consolidate overlapping items or pass --allow-long."
        )
    applies_to = [p.replace("\\", "/") for p in (args.applies_to or ["*"])]
    return record(
        db,
        "candidate",
        {
            "workflow": wf,
            "baseline": baseline,
            "baseline_revision": revision,
            "feedback": args.feedback,
            "diagnosis": required_text(args.diagnosis, "Diagnosis"),
            "applies_to": applies_to,
            "checklist_items": items,
            "recipe": recipe,
        },
        operation_id=op_id,
    )


def evaluate(db, args):
    op_id = getattr(args, "operation_id", None)
    if (replay := find_operation(db, op_id, "evaluation")) is not None:
        return replay
    candidate = get_event(db, args.candidate, "candidate")
    wf = candidate.get("workflow", DEFAULT_WORKFLOW)
    report = json.loads(read_file(args.report, 262144))
    if not isinstance(report, dict):
        raise OntogenError("The evaluation report must be a JSON object.")
    if report.get("illustrative", False) is not False:
        raise OntogenError("Use observed evaluation results before removing the illustrative marker.")
    if report.get("candidate") != args.candidate or report.get("baseline") != candidate["baseline"]:
        raise OntogenError("The report must identify the exact candidate and its baseline.")
    host = report.get("host", "antigravity")
    if not isinstance(host, str) or not WORKFLOW_RE.match(host):
        raise OntogenError("Evaluation host must be a valid lowercase identifier.")
    setup = required_text(report.get("setup"), "Evaluation setup")
    cases = report.get("cases")
    if not isinstance(cases, list) or not MIN_CASES <= len(cases) <= 100:
        raise OntogenError(f"Supply {MIN_CASES} to 100 paired held-out cases.")

    suite_id = report.get("suite")
    suite_case_ids = None
    if suite_id is not None:
        suite_obj = get_event(db, suite_id, "suite")
        if suite_obj.get("workflow", DEFAULT_WORKFLOW) != wf:
            raise OntogenError("Suite workflow does not match candidate workflow.")
        suite_case_ids = {c["id"] for c in suite_obj["cases"]}

    results = {}
    seen = {candidate["feedback"].casefold()}
    improvements = 0
    candidate_failures = 0
    inconclusive = 0
    for case in cases:
        if not isinstance(case, dict):
            raise OntogenError("Each case must be a JSON object.")
        case_id = required_text(case.get("id"), "Case ID", 120)
        if case_id.casefold() in seen:
            raise OntogenError("Case IDs must be distinct and independent of the recorded feedback.")
        seen.add(case_id.casefold())
        baseline_pass = case.get("baseline_pass")
        candidate_pass = case.get("candidate_pass")
        if case.get("outcome") == "inconclusive" or baseline_pass is None or candidate_pass is None:
            inconclusive += 1
            results[case_id] = {
                "criterion": required_text(case.get("criterion"), "Criterion"),
                "evidence": required_text(case.get("evidence"), "Evidence"),
                "outcome": "inconclusive",
            }
            continue
        if type(baseline_pass) is not bool or type(candidate_pass) is not bool:
            raise OntogenError(
                f"Case {case_id} must have boolean baseline_pass and candidate_pass values."
            )
        results[case_id] = {
            "criterion": required_text(case.get("criterion"), "Criterion"),
            "evidence": required_text(case.get("evidence"), "Evidence"),
            "baseline_pass": baseline_pass,
            "candidate_pass": candidate_pass,
        }
        improvements += candidate_pass and not baseline_pass
        candidate_failures += not candidate_pass

    if suite_case_ids is not None and set(results.keys()) != suite_case_ids:
        raise OntogenError("Report cases must match the registered suite case IDs.")

    payload = {
        "workflow": wf,
        "candidate": args.candidate,
        "baseline": candidate["baseline"],
        "host": host,
        "setup": setup,
        "cases": results,
        "improvements": improvements,
        "candidate_failures": candidate_failures,
        "inconclusive_cases": inconclusive,
        "qualified": improvements > 0 and candidate_failures == 0 and inconclusive == 0,
    }
    if suite_id is not None:
        payload["suite"] = suite_id
    return record(db, "evaluation", payload, operation_id=op_id)


def suite_register(db, args):
    op_id = getattr(args, "operation_id", None)
    if (replay := find_operation(db, op_id, "suite")) is not None:
        return replay
    wf = validate_workflow(args.workflow)
    raw = json.loads(read_file(args.file, 262144))
    if not isinstance(raw, dict):
        raise OntogenError("Suite file must be a JSON object.")
    cases = raw.get("cases")
    if not isinstance(cases, list) or not MIN_CASES <= len(cases) <= 100:
        raise OntogenError(f"Supply {MIN_CASES} to 100 cases in the suite.")
    seen = set()
    norm_cases = []
    for c in cases:
        if not isinstance(c, dict):
            raise OntogenError("Each suite case must be a JSON object.")
        cid = required_text(c.get("id"), "Case ID", 120)
        if cid.casefold() in seen:
            raise OntogenError(f"Duplicate suite case ID: {cid}")
        seen.add(cid.casefold())
        entry = {"id": cid, "criterion": required_text(c.get("criterion"), "Criterion")}
        if "python_check" in c:
            entry["python_check"] = required_text(c["python_check"], "python_check", 16000)
        if "command" in c:
            if not isinstance(c["command"], list) or not c["command"]:
                raise OntogenError(f"Case {cid} command must be a non-empty list.")
            entry["command"] = [str(x) for x in c["command"]]
        norm_cases.append(entry)
    canonical = json.dumps(norm_cases, sort_keys=True, ensure_ascii=False).encode("utf-8")
    digest = hashlib.sha256(canonical).hexdigest()[:16]
    return record(
        db,
        "suite",
        {
            "workflow": wf,
            "description": required_text(raw.get("description", "Verification suite"), "Description"),
            "rubric_version": str(raw.get("rubric_version", "v1")),
            "digest": digest,
            "cases": norm_cases,
        },
        operation_id=op_id,
    )


def suite_show(db, args):
    return {"id": args.suite_id, **get_event(db, args.suite_id, "suite")}


def _run_arm_case(arm_dir: Path, case: dict, timeout_s: int) -> tuple[bool | None, str]:
    case_dir = arm_dir / case["id"] if (arm_dir / case["id"]).is_dir() else arm_dir
    if "python_check" in case:
        cmd = [sys.executable, "-c", case["python_check"]]
    elif "command" in case:
        cmd = case["command"]
    else:
        raise OntogenError(f"Case {case['id']} has neither python_check nor command.")
    t0 = time.monotonic()
    try:
        res = subprocess.run(
            cmd, cwd=str(case_dir), capture_output=True, text=True, timeout=timeout_s
        )
    except subprocess.TimeoutExpired:
        return None, f"timeout>{timeout_s}s"
    elapsed_ms = int((time.monotonic() - t0) * 1000)
    out_hash = hashlib.sha256((res.stdout + res.stderr).encode("utf-8")).hexdigest()[:12]
    return res.returncode == 0, f"exit={res.returncode} ({elapsed_ms}ms, sha256={out_hash})"


def run_eval(db, args):
    op_id = getattr(args, "operation_id", None)
    if (replay := find_operation(db, op_id, "evaluation")) is not None:
        return replay
    candidate = get_event(db, args.candidate, "candidate")
    wf = candidate.get("workflow", DEFAULT_WORKFLOW)
    base_dir = args.baseline_dir.resolve(strict=True)
    cand_dir = args.candidate_dir.resolve(strict=True)

    suite_id = None
    if args.suite.startswith("suite-"):
        suite_obj = get_event(db, args.suite, "suite")
        suite_id = args.suite
    else:
        suite_obj = json.loads(read_file(args.suite, 262144))

    cases = suite_obj.get("cases", [])
    if not MIN_CASES <= len(cases) <= 100:
        raise OntogenError(f"Supply {MIN_CASES} to 100 cases in the suite.")

    results = {}
    improvements = 0
    candidate_failures = 0
    inconclusive = 0
    for c in cases:
        cid = c["id"]
        b_ok, b_ev = _run_arm_case(base_dir, c, args.timeout)
        c_ok, c_ev = _run_arm_case(cand_dir, c, args.timeout)
        ev_str = f"Baseline: {b_ev} | Candidate: {c_ev}"
        if b_ok is None or c_ok is None:
            inconclusive += 1
            results[cid] = {
                "criterion": c["criterion"],
                "evidence": ev_str,
                "outcome": "inconclusive",
            }
        else:
            results[cid] = {
                "criterion": c["criterion"],
                "evidence": ev_str,
                "baseline_pass": b_ok,
                "candidate_pass": c_ok,
            }
            improvements += c_ok and not b_ok
            candidate_failures += not c_ok

    payload = {
        "workflow": wf,
        "candidate": args.candidate,
        "baseline": candidate["baseline"],
        "host": args.host,
        "setup": args.setup,
        "cases": results,
        "improvements": improvements,
        "candidate_failures": candidate_failures,
        "inconclusive_cases": inconclusive,
        "qualified": improvements > 0 and candidate_failures == 0 and inconclusive == 0,
    }
    if suite_id:
        payload["suite"] = suite_id
    return record(db, "evaluation", payload, operation_id=op_id)


def evaluations_for(db, candidate_id):
    for item_id, timestamp, raw in db.execute(
        "SELECT id, recorded_at, data FROM events WHERE kind = 'evaluation' ORDER BY sequence"
    ):
        evaluation = json.loads(raw)
        if evaluation["candidate"] == candidate_id:
            yield {"id": item_id, "recorded_at": timestamp, **evaluation}


def review(db, args):
    if args.candidate == BASELINE_ID:
        return {"id": BASELINE_ID, "workflow": DEFAULT_WORKFLOW, "recipe": BASELINE, "evaluations": []}
    candidate = get_event(db, args.candidate, "candidate")
    wf = candidate.get("workflow", DEFAULT_WORKFLOW)
    parent_text = recipe_text(db, candidate["baseline"])
    cand_text = candidate["recipe"]
    diff = "".join(
        difflib.unified_diff(
            parent_text.splitlines(keepends=True),
            cand_text.splitlines(keepends=True),
            fromfile=candidate["baseline"],
            tofile=args.candidate,
        )
    )
    items = candidate.get("checklist_items", count_checklist_items(cand_text))
    evals = list(evaluations_for(db, args.candidate))
    _, cur_rev, _, _, _ = active_recipe_info(db, args.resolved_workspace, wf)
    blocked = None
    if cur_rev != candidate["baseline_revision"]:
        blocked = f"Stale: active revision for {wf} changed to {cur_rev}."
    elif any(e.get("candidate_failures", 0) for e in evals):
        blocked = "Blocked: a recorded evaluation found candidate failures."
    elif not any(e.get("qualified") for e in evals):
        blocked = "Needs qualifying evaluation (0 qualified evaluations recorded)."

    return {
        "id": args.candidate,
        **candidate,
        "diff": diff,
        "metrics": {
            "baseline_chars": len(parent_text),
            "candidate_chars": len(cand_text),
            "char_delta": len(cand_text) - len(parent_text),
            "checklist_items": items,
            "bloat_warning": items > SOFT_ITEM_WARN or len(cand_text) > SOFT_CHAR_WARN,
        },
        "approval_blocked_reason": blocked,
        "evaluations": evals,
    }


def write_shared_active(db, workspace: Path, output_path: Path | None = None) -> dict:
    workflows_map = {}
    for wf in known_workflows(db, workspace):
        active_id, rev_id, text, applies_to, source = active_recipe_info(db, workspace, wf)
        if source == "registry" and active_id != BASELINE_ID:
            workflows_map[wf] = {
                "active": active_id,
                "revision": rev_id,
                "applies_to": applies_to,
                "recipe": text,
            }
    target = output_path or (workspace / ".ontogen" / "active.json")
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(
        json.dumps({"format_version": 1, "workflows": workflows_map}, indent=2, ensure_ascii=False)
        + "\n",
        encoding="utf-8",
    )
    return {"path": str(target), "workflows": sorted(workflows_map.keys())}


def export_active(db, args):
    return write_shared_active(db, args.resolved_workspace, args.output)


def import_active(db, args):
    op_id = getattr(args, "operation_id", None)
    if op_id is not None:
        validate_operation_id(op_id)
        conflict = db.execute(
            "SELECT kind FROM events WHERE operation_id = ? AND kind != 'import'", (op_id,)
        ).fetchone()
        if conflict is not None:
            raise OntogenError(
                f"Operation ID {op_id} was already used for '{conflict[0]}', cannot reuse for 'import'."
            )
        existing = db.execute(
            "SELECT id, data FROM events WHERE kind = 'import' AND (operation_id = ? OR operation_id LIKE ?) ORDER BY sequence",
            (op_id, f"{op_id}:%"),
        ).fetchall()
        if existing:
            replayed = [{"id": r_id, **json.loads(r_data)} for r_id, r_data in existing]
            return {"imported": replayed, "count": len(replayed), "idempotent_replay": True}

    source = args.source or (args.resolved_workspace / ".ontogen" / "active.json")
    data = json.loads(read_file(source, 262144))
    workflows = data.get("workflows")
    if not isinstance(workflows, dict):
        raise OntogenError("Invalid active.json: missing 'workflows' object.")
    imported = []
    for wf, entry in sorted(workflows.items()):
        validate_workflow(wf)
        cur_id, _, _, _, source_kind = active_recipe_info(db, args.resolved_workspace, wf)
        if source_kind == "registry" and cur_id == entry["active"]:
            continue
        ev = record(
            db,
            "import",
            {
                "workflow": wf,
                "from": cur_id,
                "to": entry["active"],
                "source_revision": entry.get("revision", ""),
                "applies_to": entry.get("applies_to", ["*"]),
                "recipe": required_text(entry["recipe"], "Imported recipe", 16000),
            },
            operation_id=f"{op_id}:{wf}" if op_id is not None else None,
        )
        imported.append(ev)
    return {"imported": imported, "count": len(imported)}


def approve(db, args):
    op_id = getattr(args, "operation_id", None)
    if (replay := find_operation(db, op_id, "approval")) is not None:
        return replay
    candidate = get_event(db, args.candidate, "candidate")
    wf = candidate.get("workflow", DEFAULT_WORKFLOW)
    evaluation = get_event(db, args.evaluation, "evaluation")
    if evaluation["candidate"] != args.candidate or not evaluation["qualified"]:
        raise OntogenError("Approval requires a qualifying evaluation of this candidate.")
    current, revision = active_recipe(db, args.resolved_workspace, wf)
    if revision != candidate["baseline_revision"]:
        raise OntogenError("The active recipe changed since proposal. Create a new candidate and evaluate it.")
    if any(result.get("candidate_failures", 0) for result in evaluations_for(db, args.candidate)):
        raise OntogenError("A recorded evaluation found candidate failures. Revise and re-evaluate the recipe.")
    res = record(
        db,
        "approval",
        {
            "workflow": wf,
            "from": current,
            "to": args.candidate,
            "evaluation": args.evaluation,
        },
        operation_id=op_id,
    )
    if getattr(args, "export", False):
        write_shared_active(db, args.resolved_workspace)
    return res


def rollback(db, args):
    op_id = getattr(args, "operation_id", None)
    if (replay := find_operation(db, op_id, "rollback")) is not None:
        return replay
    wf = validate_workflow(args.workflow)
    current, revision = active_recipe(db, args.resolved_workspace, wf)
    if revision != args.revision:
        raise OntogenError(f"Active revision changed to {revision}. Review status before rolling back.")
    if current == args.to:
        raise OntogenError("That recipe is already active.")
    approved = any(
        (d := json.loads(data)).get("workflow", DEFAULT_WORKFLOW) == wf and d["to"] == args.to
        for (data,) in db.execute("SELECT data FROM events WHERE kind IN ('approval', 'import')")
    )
    if args.to != BASELINE_ID and not approved:
        raise OntogenError("Rollback requires a previously approved recipe or the built-in baseline.")
    res = record(
        db,
        "rollback",
        {
            "workflow": wf,
            "from": current,
            "to": args.to,
            "reason": required_text(args.reason, "Rollback reason"),
        },
        operation_id=op_id,
    )
    if getattr(args, "export", False):
        write_shared_active(db, args.resolved_workspace)
    return res


def file_sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(65536):
            h.update(chunk)
    return h.hexdigest()


def backup_registry(db, args):
    db_file = args.resolved_workspace / ".ontogen" / "registry.sqlite3"
    if not db_file.exists():
        raise OntogenError("No local registry.sqlite3 exists to back up.")
    dest = args.to.resolve()
    if dest.exists() and not args.overwrite:
        raise OntogenError(f"Backup destination {dest} already exists. Pass --overwrite to replace it.")
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.parent / f".{dest.name}.tmp-{uuid.uuid4().hex[:8]}"
    try:
        with closing(sqlite3.connect(db_file.as_uri() + "?mode=ro", uri=True, timeout=10)) as src:
            uv = check_schema_version_ro(src)
            with closing(sqlite3.connect(tmp, timeout=10)) as dst:
                src.backup(dst)
        with closing(sqlite3.connect(tmp, timeout=10)) as ver:
            integrity = ver.execute("PRAGMA integrity_check").fetchone()[0]
            if integrity != "ok":
                raise OntogenError(f"Backup integrity check failed: {integrity}")
            count = ver.execute("SELECT COUNT(*) FROM events").fetchone()[0]
        digest = file_sha256(tmp)
        os.replace(tmp, dest)
    except Exception:
        if tmp.exists():
            try:
                tmp.unlink()
            except OSError:
                pass
        raise
    return {
        "backup_path": str(dest),
        "sha256": digest,
        "bytes": dest.stat().st_size,
        "schema_version": uv,
        "event_count": count,
    }


def restore_registry(db, args):
    src_path = args.source.resolve(strict=True)
    if not src_path.is_file():
        raise OntogenError(f"Backup source {src_path} is not a file.")
    actual_sha = file_sha256(src_path)
    if args.sha256 and actual_sha.lower() != args.sha256.strip().lower():
        raise OntogenError(f"Backup SHA-256 mismatch: expected {args.sha256}, got {actual_sha}.")
    try:
        with closing(sqlite3.connect(src_path.as_uri() + "?mode=ro", uri=True, timeout=10)) as src:
            integrity = src.execute("PRAGMA integrity_check").fetchone()[0]
            if integrity != "ok":
                raise OntogenError(f"Backup file integrity check failed: {integrity}")
            has_events = src.execute(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'events'"
            ).fetchone()
            if not has_events:
                raise OntogenError("Backup file does not contain an events table.")
            uv = check_schema_version_ro(src)
            count = src.execute("SELECT COUNT(*) FROM events").fetchone()[0]
    except sqlite3.Error as exc:
        raise OntogenError(f"Backup file is unreadable or corrupt: {exc}") from exc

    db_dir = args.resolved_workspace / ".ontogen"
    db_dir.mkdir(mode=0o700, exist_ok=True)
    live_db = db_dir / "registry.sqlite3"
    safety_path = None
    if live_db.exists() and not args.no_safety_backup:
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        safety_path = db_dir / f"registry.sqlite3.pre-restore-{stamp}.bak"
        with closing(sqlite3.connect(live_db.as_uri() + "?mode=ro", uri=True, timeout=10)) as cur_src:
            with closing(sqlite3.connect(safety_path, timeout=10)) as cur_dst:
                cur_src.backup(cur_dst)

    tmp_live = db_dir / f".registry.sqlite3.restore-{uuid.uuid4().hex[:8]}.tmp"
    try:
        with closing(sqlite3.connect(src_path.as_uri() + "?mode=ro", uri=True, timeout=10)) as src:
            with closing(sqlite3.connect(tmp_live, timeout=10)) as dst:
                src.backup(dst)
        with closing(sqlite3.connect(tmp_live, timeout=10)) as ver:
            if ver.execute("PRAGMA integrity_check").fetchone()[0] != "ok":
                raise OntogenError("Restored temporary database failed integrity check.")
        os.replace(tmp_live, live_db)
    except Exception:
        if tmp_live.exists():
            try:
                tmp_live.unlink()
            except OSError:
                pass
        raise

    return {
        "restored_from": str(src_path),
        "registry_path": str(live_db),
        "sha256": actual_sha,
        "schema_version": uv,
        "event_count": count,
        "safety_backup": str(safety_path) if safety_path else None,
    }


def snapshot_active_state(workspace: Path, workflow: str = DEFAULT_WORKFLOW) -> dict:
    t0 = time.perf_counter()
    wf = validate_workflow(workflow)
    db_file = workspace / ".ontogen" / "registry.sqlite3"
    if db_file.exists():
        with closing(sqlite3.connect(db_file.as_uri() + "?mode=ro", uri=True, timeout=10)) as ro_db:
            uv = check_schema_version_ro(ro_db)
            active_id, rev_id, text, applies_to, source = active_recipe_info(ro_db, workspace, wf)
    else:
        uv = 0
        with closing(sqlite3.connect(":memory:")) as empty:
            empty.execute(
                """CREATE TABLE IF NOT EXISTS events (
                    sequence INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE,
                    kind TEXT NOT NULL, recorded_at TEXT NOT NULL, data TEXT NOT NULL, operation_id TEXT
                )"""
            )
            active_id, rev_id, text, applies_to, source = active_recipe_info(empty, workspace, wf)
    return {
        "schema_version": uv,
        "workflow": wf,
        "active": active_id,
        "revision": rev_id,
        "applies_to": list(applies_to),
        "recipe": text,
        "source": source,
        "snapshot_ms": round((time.perf_counter() - t0) * 1000, 3),
    }


def history(db, args):
    wf_filter = validate_workflow(args.workflow) if args.workflow else None
    out = []
    for item_id, kind, recorded_at, data in db.execute(
        "SELECT id, kind, recorded_at, data FROM events ORDER BY sequence DESC"
    ):
        parsed = json.loads(data)
        if wf_filter and parsed.get("workflow", DEFAULT_WORKFLOW) != wf_filter:
            continue
        out.append({"id": item_id, "kind": kind, "recorded_at": recorded_at, **parsed})
        if len(out) >= args.limit:
            break
    return out


def command_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--workspace",
        type=Path,
        default=None,
        help="Project checkout root (auto-discovers .ontogen/ or .git/ if omitted)",
    )
    commands = parser.add_subparsers(required=True)

    def command(name, handler, help_text, writes=False):
        sub = commands.add_parser(name, help=help_text)
        sub.set_defaults(handler=handler, writes=writes)
        return sub

    sub = command("status", status, "Show the active recipe and revision")
    sub.add_argument("--workflow", default=DEFAULT_WORKFLOW)
    sub.add_argument("--all-workflows", action="store_true")
    sub.add_argument("--changed", nargs="*", default=None)

    sub = command("doctor", doctor, "Run read-only workspace and registry diagnostics")
    sub.add_argument("--host", default="antigravity")

    sub = command("feedback", feedback, "Record an authorized correction", writes=True)
    sub.add_argument("--workflow", default=DEFAULT_WORKFLOW)
    sub.add_argument("--host", default="antigravity")
    sub.add_argument("--summary", required=True)
    sub.add_argument("--operation-id", default=None)

    sub = command("propose", propose, "Register an immutable candidate", writes=True)
    sub.add_argument("--workflow", default=DEFAULT_WORKFLOW)
    sub.add_argument("--baseline", required=True)
    sub.add_argument("--feedback", required=True)
    sub.add_argument("--diagnosis", required=True)
    sub.add_argument("--recipe", type=Path, required=True)
    sub.add_argument("--applies-to", nargs="+", default=["*"])
    sub.add_argument("--allow-long", action="store_true")
    sub.add_argument("--operation-id", default=None)

    sub = command("evaluate", evaluate, "Record paired evaluation evidence", writes=True)
    sub.add_argument("candidate")
    sub.add_argument("--report", type=Path, required=True)
    sub.add_argument("--operation-id", default=None)

    sub = command("run-eval", run_eval, "Execute paired blind suite checks and record evaluation", writes=True)
    sub.add_argument("candidate")
    sub.add_argument("--suite", required=True)
    sub.add_argument("--baseline-dir", type=Path, required=True)
    sub.add_argument("--candidate-dir", type=Path, required=True)
    sub.add_argument("--host", default="antigravity")
    sub.add_argument("--timeout", type=int, default=30)
    sub.add_argument("--setup", default="Automated isolated paired suite run")
    sub.add_argument("--operation-id", default=None)

    suite_cmd = commands.add_parser("suite", help="Manage immutable evaluation suites")
    suite_sub = suite_cmd.add_subparsers(required=True)
    s_reg = suite_sub.add_parser("register", help="Register an immutable suite")
    s_reg.add_argument("--file", type=Path, required=True)
    s_reg.add_argument("--workflow", default=DEFAULT_WORKFLOW)
    s_reg.add_argument("--operation-id", default=None)
    s_reg.set_defaults(handler=suite_register, writes=True)
    s_show = suite_sub.add_parser("show", help="Show a registered suite")
    s_show.add_argument("suite_id")
    s_show.set_defaults(handler=suite_show, writes=False)

    sub = command("review", review, "Show the exact recipe, diff, metrics, and evaluations")
    sub.add_argument("candidate")

    sub = command("approve", approve, "Activate a candidate after user review", writes=True)
    sub.add_argument("candidate")
    sub.add_argument("evaluation")
    sub.add_argument("--export", action="store_true", help="Also sync .ontogen/active.json")
    sub.add_argument("--operation-id", default=None)

    sub = command("rollback", rollback, "Restore a previously active recipe", writes=True)
    sub.add_argument("--workflow", default=DEFAULT_WORKFLOW)
    sub.add_argument("--revision", required=True, help="Current revision shown by status")
    sub.add_argument("--to", required=True, help="Previously approved recipe ID or baseline-v1")
    sub.add_argument("--reason", required=True)
    sub.add_argument("--export", action="store_true", help="Also sync .ontogen/active.json")
    sub.add_argument("--operation-id", default=None)

    sub = command("export-active", export_active, "Export active recipes to .ontogen/active.json")
    sub.add_argument("--output", type=Path, default=None)

    sub = command("import-active", import_active, "Import active recipes from .ontogen/active.json", writes=True)
    sub.add_argument("--from", dest="source", type=Path, default=None)
    sub.add_argument("--operation-id", default=None)

    sub = command("backup", backup_registry, "Create an online SQLite backup of registry.sqlite3")
    sub.add_argument("--to", type=Path, required=True)
    sub.add_argument("--overwrite", action="store_true")

    sub = command("restore", restore_registry, "Verify and atomically restore registry.sqlite3 from a backup")
    sub.add_argument("--from", dest="source", type=Path, required=True)
    sub.add_argument("--sha256", default=None)
    sub.add_argument("--no-safety-backup", action="store_true")

    sub = command("history", history, "Show recent events, newest first")
    sub.add_argument("--workflow", default=None)
    sub.add_argument("--limit", type=int, default=20)
    return parser


def run(args):
    workspace, source = resolve_workspace(args.workspace)
    args.resolved_workspace = workspace
    args.workspace_source = source
    db_file = workspace / ".ontogen" / "registry.sqlite3"
    if args.writes:
        db_file.parent.mkdir(mode=0o700, exist_ok=True)
        connection = sqlite3.connect(db_file, timeout=10)
    elif db_file.exists() and args.handler not in (doctor, backup_registry, restore_registry):
        connection = sqlite3.connect(db_file.as_uri() + "?mode=ro", uri=True, timeout=10)
    else:
        with closing(sqlite3.connect(":memory:")) as empty:
            ensure_schema(empty)
            return args.handler(empty, args)

    with closing(connection) as db, db:
        if args.writes:
            db.execute("BEGIN IMMEDIATE")
            ensure_schema(db)
        else:
            db.execute("BEGIN")
            check_schema_version_ro(db)
            if not db.execute(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'events'"
            ).fetchone():
                with closing(sqlite3.connect(":memory:")) as empty:
                    ensure_schema(empty)
                    return args.handler(empty, args)
        return args.handler(db, args)


def main():
    parser = command_parser()
    args = parser.parse_args()
    if not 1 <= getattr(args, "limit", 1) <= 1000:
        parser.error("--limit must be between 1 and 1000")
    try:
        result = run(args)
    except (OntogenError, OSError, ValueError, sqlite3.Error) as error:
        print(f"ontogen: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, ensure_ascii=True, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
