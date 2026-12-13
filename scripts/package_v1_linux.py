"""Package Ontogen AI Standalone Ubuntu x86_64 .tar.gz with POSIX 0755 launcher."""

import argparse
import hashlib
import io
import os
from pathlib import Path
import tarfile

RUNTIME_DIR = Path(__file__).resolve().parent.parent
RELEASES_DIR = Path(os.environ.get("LOCALAPPDATA", "")) / "Ontogen" / "releases"


def add_bytes(tf: tarfile.TarFile, arcname: str, data: bytes, mode: int = 0o644) -> None:
    info = tarfile.TarInfo(name=arcname)
    info.size = len(data)
    info.mode = mode
    tf.addfile(info, io.BytesIO(data))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", type=Path, default=None, help="Path to Linux x86_64 ontogen binary")
    parser.add_argument("--out-dir", type=Path, default=RELEASES_DIR)
    parser.add_argument("--dry-run", action="store_true", help="Package with stub Linux binary for CI validation")
    args = parser.parse_args()

    args.out_dir.mkdir(parents=True, exist_ok=True)
    name = "Ontogen-AI-1.1.0-linux-x86_64"
    tar_path = args.out_dir / f"{name}.tar.gz"

    if args.bin and args.bin.is_file():
        bin_bytes = args.bin.read_bytes()
    elif args.dry_run:
        bin_bytes = b"#!/usr/bin/env bash\necho 'ontogen-linux-stub'\n"
    else:
        raise FileNotFoundError("Pass --bin <linux-ontogen-binary> or --dry-run.")

    sh_bytes = (
        b"#!/usr/bin/env bash\n"
        b'DIR="$(cd "$(dirname "$0")" && pwd)"\n'
        b'export ONTOGEN_SIDECAR_DIR="$DIR/sidecar"\n'
        b'exec "$DIR/ontogen" "$@"\n'
    )

    sums = []
    with tarfile.open(tar_path, "w:gz") as tf:
        for rel, data, mode in [
            ("ontogen", bin_bytes, 0o755),
            ("ontogen.sh", sh_bytes, 0o755),
        ]:
            add_bytes(tf, f"{name}/{rel}", data, mode)
            sums.append(f"{hashlib.sha256(data).hexdigest()}  {rel}")

        for doc in ("LICENSE", "NOTICE", "README.md", "MODEL_CARD.md", "HARDWARE_REPORT.md"):
            p = RUNTIME_DIR / doc
            if p.is_file():
                d = p.read_bytes()
                add_bytes(tf, f"{name}/{doc}", d, 0o644)
                sums.append(f"{hashlib.sha256(d).hexdigest()}  {doc}")

        abl = RUNTIME_DIR / "pilots" / "phase3-ablation" / "ablation_report_48_30.json"
        if abl.is_file():
            d = abl.read_bytes()
            add_bytes(tf, f"{name}/ABLATION_REPORT.json", d, 0o644)
            sums.append(f"{hashlib.sha256(d).hexdigest()}  ABLATION_REPORT.json")

        sums_bytes = ("\n".join(sums) + "\n").encode("utf-8")
        add_bytes(tf, f"{name}/SHA256SUMS.txt", sums_bytes, 0o644)

    print(f"Packaged Linux tarball: {tar_path} ({tar_path.stat().st_size / 1024:.1f} KB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
