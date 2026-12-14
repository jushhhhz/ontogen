"""Package Ontogen AI Standalone v1.0 portable Windows x64 .zip into %LOCALAPPDATA%\\Ontogen\\releases\\."""

import argparse
import hashlib
import os
from pathlib import Path
import shutil
import zipfile

RUNTIME_DIR = Path(__file__).resolve().parent.parent
ONTOGEN_EXE = RUNTIME_DIR / "ontogen-rs" / "target" / "release" / "ontogen.exe"
SIDECAR_DIR = Path(os.environ.get("ONTOGEN_SIDECAR_DIR", Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "sidecar"))
RELEASES_DIR = Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "releases"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(65536):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", default="1.2.0", help="Release version label")
    parser.add_argument("--no-weights", action="store_true", help="Omit 1.06 GB GGUF for fast lite bundle")
    parser.add_argument("--ablation-report", type=Path, default=RUNTIME_DIR / "pilots" / "phase3-ablation" / "ablation_report_48_30.json")
    args = parser.parse_args()

    RELEASES_DIR.mkdir(parents=True, exist_ok=True)
    name = f"Ontogen-AI-{args.version}-win64-lite" if args.no_weights else f"Ontogen-AI-{args.version}-win64"
    stage = RELEASES_DIR / name
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True)

    shutil.copy2(ONTOGEN_EXE, stage / "ontogen.exe")
    (stage / "ontogen.cmd").write_text(
        '@echo off\r\nset "ONTOGEN_SIDECAR_DIR=%~dp0sidecar"\r\n"%~dp0ontogen.exe" %*\r\n',
        encoding="utf-8",
    )
    (stage / "Start-Ontogen-UI.cmd").write_text(
        '@echo off\r\nset "ONTOGEN_SIDECAR_DIR=%~dp0sidecar"\r\necho Starting Ontogen AI Local Console (http://127.0.0.1:8787)...\r\n"%~dp0ontogen.exe" ui\r\npause\r\n',
        encoding="utf-8",
    )
    (stage / "QUICKSTART.txt").write_text(
        f"Ontogen AI {args.version} (Portable Windows x64)\r\n"
        "===========================================\r\n\r\n"
        "1. Unzip this folder anywhere on your PC.\r\n"
        "2. Double-click Start-Ontogen-UI.cmd (opens http://127.0.0.1:8787 in your browser).\r\n"
        "3. In the sidebar, paste any local git repo path and click Switch:\n"
        "   - Chat offline with Ring 1 memory injection & per-message token counts\n"
        "   - Click 'Verify Git Diff' to run strict verification on your changes\n"
        "   - Click 'Approve Run' or 'Correct & Teach' to teach Ontogen new rules\n\n"
        "100% local & offline (~1.7 GB RAM). No Python, Rust, or API keys required.\r\n",
        encoding="utf-8",
    )

    for doc in ("LICENSE", "NOTICE", "README.md", "MODEL_CARD.md", "HARDWARE_REPORT.md"):
        shutil.copy2(RUNTIME_DIR / doc, stage / doc)
    if args.ablation_report.is_file():
        shutil.copy2(args.ablation_report, stage / "ABLATION_REPORT.json")

    sc_stage = stage / "sidecar"
    shutil.copytree(SIDECAR_DIR / "cpu", sc_stage / "cpu")
    shutil.copy2(SIDECAR_DIR / "manifest.json", sc_stage / "manifest.json")
    if not args.no_weights:
        (sc_stage / "models").mkdir(parents=True, exist_ok=True)
        shutil.copy2(
            SIDECAR_DIR / "models" / "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
            sc_stage / "models" / "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
        )

    sums = []
    for p in sorted(stage.rglob("*")):
        if p.is_file():
            rel = p.relative_to(stage).as_posix()
            sums.append(f"{sha256_file(p)}  {rel}")
    (stage / "SHA256SUMS.txt").write_text("\n".join(sums) + "\n", encoding="utf-8")

    zip_path = RELEASES_DIR / f"{name}.zip"
    if zip_path.exists():
        zip_path.unlink()
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for p in sorted(stage.rglob("*")):
            if p.is_file():
                zf.write(p, arcname=f"{name}/{p.relative_to(stage).as_posix()}")

    print(f"Packaged: {zip_path} ({zip_path.stat().st_size / (1024*1024):.2f} MB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
