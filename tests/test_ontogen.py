"""Regression and Phase 0 integration suite for Ontogen AI (v0.3.0-dev)."""

from contextlib import closing
import importlib.util
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

RUNTIME_DIR = Path(__file__).resolve().parent.parent
SCRIPT = RUNTIME_DIR / "ontogen.py"

_spec = importlib.util.spec_from_file_location("ontogen_runtime", SCRIPT)
ontogen_mod = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ontogen_mod)


def run_cli(args: list[str], cwd: Path | None = None, expect_ok: bool = True):
    ontogen_bin = os.environ.get("ONTOGEN_BIN")
    cmd = [ontogen_bin, *args] if ontogen_bin else [sys.executable, str(SCRIPT), *args]
    res = subprocess.run(
        cmd,
        cwd=str(cwd) if cwd else None,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if expect_ok and res.returncode != 0:
        raise AssertionError(f"CLI failed ({res.returncode}): {res.stderr}\n{res.stdout}")
    if not expect_ok:
        return res.returncode, res.stderr
    return json.loads(res.stdout)


class Ontogen020Tests(unittest.TestCase):
    def test_legacy_010_database_compatibility(self):
        with tempfile.TemporaryDirectory() as tmp:
            ws = Path(tmp)
            db_dir = ws / ".ontogen"
            db_dir.mkdir()
            db_file = db_dir / "registry.sqlite3"
            with closing(sqlite3.connect(db_file)) as db, db:
                db.execute(
                    "CREATE TABLE events (sequence INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, recorded_at TEXT NOT NULL, data TEXT NOT NULL)"
                )
                db.execute(
                    "INSERT INTO events (id, kind, recorded_at, data) VALUES (?, ?, ?, ?)",
                    ("feedback-old1", "feedback", "2026-12-10T00:00:00+00:00", json.dumps({"host": "codex", "summary": "old"})),
                )
                db.execute(
                    "INSERT INTO events (id, kind, recorded_at, data) VALUES (?, ?, ?, ?)",
                    (
                        "candidate-old1",
                        "candidate",
                        "2026-12-10T00:01:00+00:00",
                        json.dumps({
                            "baseline": "baseline-v1",
                            "baseline_revision": "baseline-v1",
                            "feedback": "feedback-old1",
                            "diagnosis": "old diag",
                            "recipe": "1. Old step one.\n2. Old step two.",
                        }),
                    ),
                )
                db.execute(
                    "INSERT INTO events (id, kind, recorded_at, data) VALUES (?, ?, ?, ?)",
                    (
                        "approval-old1",
                        "approval",
                        "2026-12-10T00:02:00+00:00",
                        json.dumps({"from": "baseline-v1", "to": "candidate-old1", "evaluation": "evaluation-old1"}),
                    ),
                )

            st = run_cli(["--workspace", str(ws), "status"])
            self.assertEqual(st["active"], "candidate-old1")
            self.assertEqual(st["revision"], "approval-old1")
            self.assertEqual(st["workflow"], "code-verification")
            rev = run_cli(["--workspace", str(ws), "review", "candidate-old1"])
            self.assertIn("diff", rev)
            self.assertEqual(rev["metrics"]["checklist_items"], 2)
            rb = run_cli(["--workspace", str(ws), "rollback", "--revision", "approval-old1", "--to", "baseline-v1", "--reason", "restore"])
            self.assertTrue(rb["id"].startswith("rollback-"))

    def test_canonical_workspace_discovery(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".git").mkdir()
            nested = root / "a" / "b" / "c"
            nested.mkdir(parents=True)
            doc = run_cli(["doctor", "--host", "antigravity"], cwd=nested)
            self.assertEqual(Path(doc["workspace_root"]), root.resolve())
            self.assertEqual(doc["workspace_source"], "discovered_git")
            self.assertFalse((root / ".ontogen").exists())

            wt = root / "wt"
            wt.mkdir()
            (wt / ".git").write_text("gitdir: ../.git/worktrees/wt\n", encoding="utf-8")
            wt_sub = wt / "sub"
            wt_sub.mkdir()
            doc_wt = run_cli(["doctor"], cwd=wt_sub)
            self.assertEqual(Path(doc_wt["workspace_root"]), wt.resolve())

    def test_doctor_corrupt_registry_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            ws = Path(tmp)
            (ws / ".ontogen").mkdir()
            (ws / ".ontogen" / "registry.sqlite3").write_text("not a sqlite db", encoding="utf-8")
            code, err = run_cli(["--workspace", str(ws), "doctor"], expect_ok=False)
            self.assertEqual(code, 1)
            self.assertIn("Corrupt or unreadable registry", err)

    def test_multi_workflow_isolation_and_path_globs(self):
        with tempfile.TemporaryDirectory() as tmp:
            ws = Path(tmp)
            fb = run_cli(["--workspace", str(ws), "feedback", "--workflow", "db-migration", "--host", "antigravity", "--summary", "Need migration check"])
            rec = ws / "db_recipe.md"
            rec.write_text("1. Check up/down migration.\n2. Verify rollback.", encoding="utf-8")
            cand = run_cli([
                "--workspace", str(ws), "propose", "--workflow", "db-migration",
                "--baseline", "baseline-v1", "--feedback", fb["id"],
                "--diagnosis", "Missing migration check", "--recipe", str(rec),
                "--applies-to", "migrations/**", "**/models.py",
            ])
            rep = ws / "rep.json"
            rep.write_text(json.dumps({
                "candidate": cand["id"], "baseline": "baseline-v1", "host": "antigravity", "setup": "test",
                "cases": [
                    {"id": "c1", "criterion": "c1", "evidence": "e1", "baseline_pass": False, "candidate_pass": True},
                    {"id": "c2", "criterion": "c2", "evidence": "e2", "baseline_pass": True, "candidate_pass": True},
                    {"id": "c3", "criterion": "c3", "evidence": "e3", "baseline_pass": True, "candidate_pass": True},
                ],
            }), encoding="utf-8")
            ev = run_cli(["--workspace", str(ws), "evaluate", cand["id"], "--report", str(rep)])
            run_cli(["--workspace", str(ws), "approve", cand["id"], ev["id"]])

            st_code = run_cli(["--workspace", str(ws), "status", "--workflow", "code-verification"])
            self.assertEqual(st_code["active"], "baseline-v1")

            st_match = run_cli(["--workspace", str(ws), "status", "--workflow", "db-migration", "--changed", r"app\models.py"])
            self.assertTrue(st_match["applicable"])
            st_miss = run_cli(["--workspace", str(ws), "status", "--workflow", "db-migration", "--changed", "README.md"])
            self.assertFalse(st_miss["applicable"])

            all_wf = run_cli(["--workspace", str(ws), "status", "--all-workflows"])
            self.assertEqual({w["workflow"] for w in all_wf["workflows"]}, {"code-verification", "db-migration"})

    def test_anti_bloat_and_allow_long(self):
        with tempfile.TemporaryDirectory() as tmp:
            ws = Path(tmp)
            fb = run_cli(["--workspace", str(ws), "feedback", "--host", "antigravity", "--summary", "Too many rules"])
            long_rec = ws / "long.md"
            long_rec.write_text("\n".join(f"{i}. Step {i}" for i in range(1, 17)), encoding="utf-8")
            code, err = run_cli([
                "--workspace", str(ws), "propose", "--baseline", "baseline-v1",
                "--feedback", fb["id"], "--diagnosis", "long", "--recipe", str(long_rec),
            ], expect_ok=False)
            self.assertEqual(code, 1)
            self.assertIn("16 checklist items", err)
            ok = run_cli([
                "--workspace", str(ws), "propose", "--baseline", "baseline-v1",
                "--feedback", fb["id"], "--diagnosis", "long", "--recipe", str(long_rec), "--allow-long",
            ])
            self.assertEqual(ok["checklist_items"], 16)

    def test_suite_register_and_run_eval(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ws = root / "ws"
            base_dir = root / "base"
            cand_dir = root / "cand"
            for d in (ws, base_dir, cand_dir):
                d.mkdir()
            (base_dir / "flag.txt").write_text("old", encoding="utf-8")
            (cand_dir / "flag.txt").write_text("new", encoding="utf-8")

            fb = run_cli(["--workspace", str(ws), "feedback", "--host", "antigravity", "--summary", "Check flag"])
            rec = root / "rec.md"
            rec.write_text("1. Verify flag.txt is new.", encoding="utf-8")
            cand = run_cli(["--workspace", str(ws), "propose", "--baseline", "baseline-v1", "--feedback", fb["id"], "--diagnosis", "flag", "--recipe", str(rec)])

            suite_file = root / "suite.json"
            suite_file.write_text(json.dumps({
                "description": "Flag suite",
                "cases": [
                    {"id": "c1", "criterion": "flag is new", "python_check": "from pathlib import Path; assert Path('flag.txt').read_text() == 'new'"},
                    {"id": "c2", "criterion": "file exists", "python_check": "from pathlib import Path; assert Path('flag.txt').exists()"},
                    {"id": "c3", "criterion": "nonempty", "python_check": "from pathlib import Path; assert len(Path('flag.txt').read_text()) > 0"},
                ],
            }), encoding="utf-8")
            suite = run_cli(["--workspace", str(ws), "suite", "register", "--file", str(suite_file)])
            ev = run_cli([
                "--workspace", str(ws), "run-eval", cand["id"],
                "--suite", suite["id"], "--baseline-dir", str(base_dir), "--candidate-dir", str(cand_dir),
                "--host", "antigravity",
            ])
            self.assertEqual(ev["improvements"], 1)
            self.assertEqual(ev["candidate_failures"], 0)
            self.assertTrue(ev["qualified"])

    def test_export_active_and_import_active(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ws1 = root / "ws1"
            ws2 = root / "ws2"
            ws1.mkdir()
            ws2.mkdir()
            fb = run_cli(["--workspace", str(ws1), "feedback", "--host", "antigravity", "--summary", "share"])
            rec = root / "rec.md"
            rec.write_text("1. Shared check.", encoding="utf-8")
            cand = run_cli(["--workspace", str(ws1), "propose", "--baseline", "baseline-v1", "--feedback", fb["id"], "--diagnosis", "share", "--recipe", str(rec)])
            rep = root / "rep.json"
            rep.write_text(json.dumps({
                "candidate": cand["id"], "baseline": "baseline-v1", "host": "antigravity", "setup": "t",
                "cases": [
                    {"id": "c1", "criterion": "c1", "evidence": "e1", "baseline_pass": False, "candidate_pass": True},
                    {"id": "c2", "criterion": "c2", "evidence": "e2", "baseline_pass": True, "candidate_pass": True},
                    {"id": "c3", "criterion": "c3", "evidence": "e3", "baseline_pass": True, "candidate_pass": True},
                ],
            }), encoding="utf-8")
            ev = run_cli(["--workspace", str(ws1), "evaluate", cand["id"], "--report", str(rep)])
            run_cli(["--workspace", str(ws1), "approve", cand["id"], ev["id"], "--export"])

            shared = ws1 / ".ontogen" / "active.json"
            self.assertTrue(shared.exists())
            (ws2 / ".ontogen").mkdir()
            (ws2 / ".ontogen" / "active.json").write_text(shared.read_text(encoding="utf-8"), encoding="utf-8")

            st2 = run_cli(["--workspace", str(ws2), "status"])
            self.assertEqual(st2["active"], cand["id"])
            self.assertEqual(st2["source"], "shared_active")
            self.assertFalse((ws2 / ".ontogen" / "registry.sqlite3").exists())

            imp = run_cli(["--workspace", str(ws2), "import-active"])
            self.assertEqual(imp["count"], 1)
            st2_after = run_cli(["--workspace", str(ws2), "status"])
            self.assertEqual(st2_after["active"], cand["id"])
            self.assertEqual(st2_after["source"], "registry")


class OntogenPhase0Tests(unittest.TestCase):
    def test_schema_v2_migration_and_v020_ro_compat(self):
        with tempfile.TemporaryDirectory() as tmp:
            ws = Path(tmp)
            db_dir = ws / ".ontogen"
            db_dir.mkdir()
            db_file = db_dir / "registry.sqlite3"
            with closing(sqlite3.connect(db_file)) as db, db:
                db.execute(
                    "CREATE TABLE events (sequence INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, recorded_at TEXT NOT NULL, data TEXT NOT NULL)"
                )
                db.execute(
                    "INSERT INTO events (id, kind, recorded_at, data) VALUES (?, ?, ?, ?)",
                    ("feedback-leg1", "feedback", "2026-12-10T00:00:00+00:00", json.dumps({"host": "antigravity", "summary": "legacy"})),
                )

            doc_before = run_cli(["--workspace", str(ws), "doctor"])
            self.assertEqual(doc_before["schema_version"], 0)
            self.assertEqual(doc_before["supported_schema_version"], 2)

            fb = run_cli(["--workspace", str(ws), "feedback", "--summary", "trigger migration"])
            self.assertTrue(fb["id"].startswith("feedback-"))

            doc_after = run_cli(["--workspace", str(ws), "doctor"])
            self.assertEqual(doc_after["schema_version"], 2)

            with closing(sqlite3.connect(db_file.as_uri() + "?mode=ro", uri=True)) as ro_db:
                rows = ro_db.execute("SELECT id, kind, recorded_at, data FROM events ORDER BY sequence").fetchall()
                self.assertEqual(len(rows), 2)
                cols = {r[1] for r in ro_db.execute("PRAGMA table_info(events)").fetchall()}
                self.assertIn("operation_id", cols)

            with closing(sqlite3.connect(db_file)) as db, db:
                db.execute("PRAGMA user_version = 99")

            code_ro, err_ro = run_cli(["--workspace", str(ws), "status"], expect_ok=False)
            self.assertEqual(code_ro, 1)
            self.assertIn("newer than supported version 2", err_ro)

            code_wr, err_wr = run_cli(["--workspace", str(ws), "feedback", "--summary", "fail"], expect_ok=False)
            self.assertEqual(code_wr, 1)
            self.assertIn("newer than supported version 2", err_wr)

    def test_idempotent_operation_id_retries(self):
        with tempfile.TemporaryDirectory() as tmp:
            ws = Path(tmp)
            fb1 = run_cli(["--workspace", str(ws), "feedback", "--summary", "s1", "--operation-id", "op-fb-1"])
            fb2 = run_cli(["--workspace", str(ws), "feedback", "--summary", "s1", "--operation-id", "op-fb-1"])
            self.assertEqual(fb1["id"], fb2["id"])
            self.assertTrue(fb2.get("idempotent_replay"))

            code_reuse, err_reuse = run_cli([
                "--workspace", str(ws), "propose", "--baseline", "baseline-v1",
                "--feedback", fb1["id"], "--diagnosis", "d", "--recipe", str(ws / "missing.md"),
                "--operation-id", "op-fb-1",
            ], expect_ok=False)
            self.assertEqual(code_reuse, 1)
            self.assertIn("already used for 'feedback'", err_reuse)

            rec = ws / "rec.md"
            rec.write_text("1. Check idempotency.", encoding="utf-8")
            cand1 = run_cli([
                "--workspace", str(ws), "propose", "--baseline", "baseline-v1",
                "--feedback", fb1["id"], "--diagnosis", "d", "--recipe", str(rec),
                "--operation-id", "op-cand-1",
            ])
            cand2 = run_cli([
                "--workspace", str(ws), "propose", "--baseline", "baseline-v1",
                "--feedback", fb1["id"], "--diagnosis", "d", "--recipe", str(rec),
                "--operation-id", "op-cand-1",
            ])
            self.assertEqual(cand1["id"], cand2["id"])
            self.assertTrue(cand2.get("idempotent_replay"))

            rep = ws / "rep.json"
            rep.write_text(json.dumps({
                "candidate": cand1["id"], "baseline": "baseline-v1", "host": "antigravity", "setup": "t",
                "cases": [
                    {"id": "c1", "criterion": "c1", "evidence": "e1", "baseline_pass": False, "candidate_pass": True},
                    {"id": "c2", "criterion": "c2", "evidence": "e2", "baseline_pass": True, "candidate_pass": True},
                    {"id": "c3", "criterion": "c3", "evidence": "e3", "baseline_pass": True, "candidate_pass": True},
                ],
            }), encoding="utf-8")
            ev = run_cli(["--workspace", str(ws), "evaluate", cand1["id"], "--report", str(rep), "--operation-id", "op-eval-1"])
            app1 = run_cli(["--workspace", str(ws), "approve", cand1["id"], ev["id"], "--operation-id", "op-app-1"])
            app2 = run_cli(["--workspace", str(ws), "approve", cand1["id"], ev["id"], "--operation-id", "op-app-1"])
            self.assertEqual(app1["id"], app2["id"])
            self.assertTrue(app2.get("idempotent_replay"))

            rb1 = run_cli(["--workspace", str(ws), "rollback", "--revision", app1["id"], "--to", "baseline-v1", "--reason", "r", "--operation-id", "op-rb-1"])
            rb2 = run_cli(["--workspace", str(ws), "rollback", "--revision", app1["id"], "--to", "baseline-v1", "--reason", "r", "--operation-id", "op-rb-1"])
            self.assertEqual(rb1["id"], rb2["id"])
            self.assertTrue(rb2.get("idempotent_replay"))

            hist = run_cli(["--workspace", str(ws), "history", "--limit", "50"])
            self.assertEqual(len(hist), 5)

    def test_online_backup_and_restore_roundtrip(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ws = root / "ws"
            ws.mkdir()
            run_cli(["--workspace", str(ws), "feedback", "--summary", "one"])
            run_cli(["--workspace", str(ws), "feedback", "--summary", "two"])

            bak_file = root / "backups" / "reg.sqlite3"
            bak = run_cli(["--workspace", str(ws), "backup", "--to", str(bak_file)])
            self.assertEqual(bak["event_count"], 2)
            self.assertEqual(bak["schema_version"], 2)
            self.assertTrue(bak_file.exists())

            run_cli(["--workspace", str(ws), "feedback", "--summary", "three"])
            self.assertEqual(run_cli(["--workspace", str(ws), "doctor"])["event_count"], 3)

            code_bad_sha, err_bad_sha = run_cli([
                "--workspace", str(ws), "restore", "--from", str(bak_file), "--sha256", "0" * 64
            ], expect_ok=False)
            self.assertEqual(code_bad_sha, 1)
            self.assertIn("SHA-256 mismatch", err_bad_sha)

            corrupt_bak = root / "backups" / "corrupt.sqlite3"
            corrupt_bak.write_text("not sqlite", encoding="utf-8")
            code_corrupt, _ = run_cli([
                "--workspace", str(ws), "restore", "--from", str(corrupt_bak)
            ], expect_ok=False)
            self.assertEqual(code_corrupt, 1)

            res = run_cli([
                "--workspace", str(ws), "restore", "--from", str(bak_file), "--sha256", bak["sha256"]
            ])
            self.assertEqual(res["event_count"], 2)
            self.assertIsNotNone(res["safety_backup"])
            self.assertTrue(Path(res["safety_backup"]).exists())
            self.assertEqual(run_cli(["--workspace", str(ws), "doctor"])["event_count"], 2)

    def test_lock_free_snapshot_helper(self):
        with tempfile.TemporaryDirectory() as tmp:
            ws = Path(tmp)
            snap_empty = ontogen_mod.snapshot_active_state(ws)
            self.assertEqual(snap_empty["active"], "baseline-v1")
            self.assertEqual(snap_empty["schema_version"], 0)

            run_cli(["--workspace", str(ws), "feedback", "--summary", "snap test"])
            snap = ontogen_mod.snapshot_active_state(ws)
            self.assertEqual(snap["schema_version"], 2)
            self.assertEqual(snap["active"], "baseline-v1")
            self.assertLess(snap["snapshot_ms"], 50.0)

            fb2 = run_cli(["--workspace", str(ws), "feedback", "--summary", "after snap"])
            self.assertTrue(fb2["id"].startswith("feedback-"))


if __name__ == "__main__":
    unittest.main()
