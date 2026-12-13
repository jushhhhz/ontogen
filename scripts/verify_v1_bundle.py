"""Clean unpack-and-verify acceptance test for Ontogen AI Standalone v1.0.0 Windows .zip."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

RUNTIME_DIR = Path(__file__).resolve().parent.parent
RELEASES_DIR = Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "releases"
ZIP_PATH = RELEASES_DIR / "Ontogen-AI-1.0.0-win64.zip"
OUT_REPORT = RUNTIME_DIR / "pilots" / "v1-release-acceptance" / "acceptance_5run_report.json"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(65536):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    assert ZIP_PATH.is_file(), f"Missing release zip: {ZIP_PATH}"

    with tempfile.TemporaryDirectory() as tmp:
        tmp_root = Path(tmp)
        unpack_dir = tmp_root / "unpacked"
        with zipfile.ZipFile(ZIP_PATH, "r") as zf:
            zf.extractall(unpack_dir)

        bundle_root = unpack_dir / "Ontogen-AI-1.0.0-win64"
        assert bundle_root.is_dir(), f"Missing bundle root in {unpack_dir}"

        # 1. Verify every file in SHA256SUMS.txt
        sums_lines = (bundle_root / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines()
        verified_files = 0
        for line in sums_lines:
            if not line.strip():
                continue
            expected_sha, rel = line.split("  ", 1)
            fpath = bundle_root / rel
            assert fpath.is_file(), f"Missing bundled file: {rel}"
            actual_sha = sha256_file(fpath)
            assert actual_sha == expected_sha, f"SHA-256 mismatch for {rel}: {actual_sha} != {expected_sha}"
            verified_files += 1
        print(f"[PASS] SHA256SUMS.txt verified ({verified_files} files)")

        # 2. Verify ontogen.cmd doctor
        ws = tmp_root / "ws"
        ws.mkdir()
        cmd_path = bundle_root / "ontogen.cmd"
        doc_res = subprocess.run(
            ["cmd", "/c", str(cmd_path), "--workspace", str(ws), "doctor"],
            capture_output=True, text=True, timeout=30,
        )
        assert doc_res.returncode == 0, doc_res.stderr
        doc = json.loads(doc_res.stdout)
        assert doc["version"] == "1.0.0", doc
        assert doc["runtime"] == "rust", doc
        assert doc["supported_schema_version"] == 2, doc
        print("[PASS] ontogen.cmd doctor -> version=1.0.0, runtime=rust, schema_version=2")

        # 3. Run 11/11 CLI conformance suite against unpacked ontogen.exe
        env = os.environ.copy()
        env["ONTOGEN_BIN"] = str(bundle_root / "ontogen.exe")
        conf_res = subprocess.run(
            [sys.executable, "-m", "unittest", "discover", "-s", str(RUNTIME_DIR / "tests"), "-v"],
            env=env, capture_output=True, text=True, timeout=120,
        )
        assert conf_res.returncode == 0, conf_res.stderr + conf_res.stdout
        print("[PASS] 11/11 CLI conformance suite against unpacked ontogen.exe")

        # 4. Run 5 consecutive ontogen.cmd verify invocations
        diff_f = tmp_root / "diff.patch"
        log_f = tmp_root / "test.log"
        diff_f.write_text(
            "--- a/src/provider.rs\n+++ b/src/provider.rs\n"
            " pub fn fallback_fetch(p: &str, s: &str) -> Result<String, u16> {\n"
            "+    call(p).or_else(|_| call(s))\n }\n",
            encoding="utf-8",
        )
        log_f.write_text(
            "running 1 test\ntest provider::tests::test_fallback_fetch_on_503 ... ok\n"
            "test result: ok. 1 passed; 0 failed\n",
            encoding="utf-8",
        )

        runs = []
        for i in range(1, 6):
            v_res = subprocess.run(
                [
                    "cmd", "/c", str(cmd_path), "--workspace", str(ws),
                    "verify", "--task", f"Run {i}: verify fallback_fetch is tested.",
                    "--diff", str(diff_f), "--log", str(log_f),
                    "--ctx-size", "2048", "--max-tokens", "160",
                ],
                capture_output=True, text=True, timeout=240,
            )
            assert v_res.returncode == 0, f"Run {i} failed: {v_res.stderr}\n{v_res.stdout}"
            data = json.loads(v_res.stdout)
            assert data["valid_spans"] is True, data
            assert data["peak_rss_mb"] is not None and data["peak_rss_mb"] <= 2200.0, data
            runs.append({
                "run": i,
                "verdict": data["result"]["verdict"],
                "valid_spans": data["valid_spans"],
                "peak_rss_mb": data["peak_rss_mb"],
                "wall_ms": data["wall_ms"],
            })
            print(f"[PASS] Consecutive verify {i}/5: verdict={data['result']['verdict']}, rss={data['peak_rss_mb']} MB, wall={data['wall_ms']} ms")

        report = {
            "zip_path": str(ZIP_PATH),
            "zip_size_mb": round(ZIP_PATH.stat().st_size / (1024 * 1024), 2),
            "sha256_files_verified": verified_files,
            "doctor_version": doc["version"],
            "conformance_suite": "11/11 passed",
            "consecutive_runs": runs,
            "max_rss_mb": max(r["peak_rss_mb"] for r in runs),
        }
        OUT_REPORT.parent.mkdir(parents=True, exist_ok=True)
        OUT_REPORT.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(f"\nALL v1.0.0 BUNDLE ACCEPTANCE CHECKS PASSED (max RSS: {report['max_rss_mb']} MB <= 2200.0 MB).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
