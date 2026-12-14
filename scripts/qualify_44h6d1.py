"""44H.6D.1 Windows-only disposable capability probes. No production restore."""
import hashlib
import json
import os
from pathlib import Path
import sys
import time

REG = "registry.sqlite3"
ROOT = Path("project/recovery")
TARGET = ROOT / ".ontogen"
SCRIPT = Path(__file__).resolve()
PY = [sys.executable, "-I", "-S", "-B", str(SCRIPT)]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def identity(path):
    st = path.stat()
    return st.st_dev, st.st_ino


def image(path):
    return identity(path), digest(path)


def until(predicate):
    deadline = time.monotonic() + 30
    while not predicate():
        if time.monotonic() > deadline:
            raise TimeoutError("barrier")
        time.sleep(.002)


def rows(path):
    import sqlite3
    from contextlib import closing
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        assert db.execute("pragma integrity_check").fetchone() == ("ok",)
        assert db.execute("pragma user_version").fetchone() == (2,)
        records = db.execute("select * from events order by sequence").fetchall()
        return hashlib.sha256(repr(records).encode()).hexdigest(), len(records)


def witness():
    if not TARGET.exists():
        return ["absent"]
    names = sorted(p.name for p in TARGET.iterdir())
    if names == [REG]:
        return ["complete", digest(TARGET / REG), *rows(TARGET / REG)]
    return ["occupied", names, [digest(TARGET / name) for name in names]]


def actor(key, role):
    source = Path(key + ".db")
    stage = Path("private") / key
    staged = stage / REG

    def pause(point):
        Path(key + point).touch()
        until(Path("go" + point).exists)

    if role == "verify":
        return witness()
    if role == "reader":
        expected = digest(Path("a.db"))
        assert not TARGET.exists()

        end = time.monotonic() + 30
        absent = seen = 0
        while not Path("stop").exists():
            if time.monotonic() > end:
                raise TimeoutError("reader")
            if TARGET.exists():
                assert [p.name for p in TARGET.iterdir()] == [REG]
                assert digest(TARGET / REG) == expected
                seen += 1
                if seen == 1:
                    Path(key + "seen").touch()
            else:
                assert not seen
                absent += 1
                if absent == 1:
                    Path(key + "ready").touch()
        assert seen
        return ["observed", absent, seen]
    if role in ("init", "late"):
        TARGET.mkdir()
        if role == "init":
            (TARGET / "standalone.sqlite3").write_bytes(b"writer")
        return "initialized"

    parents = identity(ROOT.parent), identity(ROOT)
    pin = image(source)
    stage.mkdir()
    if role in ("S02", "S03"):
        pause("capture")
    with staged.open("xb") as output:
        data = source.read_bytes()
        output.write(data[:32])
        if role == "I01":
            pause("partial")
        output.write(data[32:])
        output.flush()
        os.fsync(output.fileno())
    if image(source) != pin or digest(staged) != pin[1]:
        return "candidate_changed"
    seal = image(staged)
    if role in ("S04", "S05", "S06", "C03"):
        pause("sealed")
    if parents != (identity(ROOT.parent), identity(ROOT)):
        return "parent_changed"
    if seal != image(staged):
        return "stage_changed"
    if role == "I05":
        return "cancelled"
    if role in ("C01", "C02", "C04", "C05", "C06", "I02"):
        pause("commit")
    # The sole operation under contention. Windows os.rename has no replace flag.
    try:
        os.rename(stage, TARGET)
    except FileExistsError as e:
        return ["occupied", e.winerror]
    except PermissionError as e:
        return ["unavailable", e.winerror]
    if role in ("I03", "I06"):
        pause("published")
    if role == "I04":
        return "indeterminate"
    return "created" if digest(TARGET / REG) == pin[1] else "indeterminate"


def profile(path):
    import ctypes as c
    kernel = c.WinDLL("kernel32", use_last_error=True)
    fs = c.create_unicode_buffer(64)
    drive = path.resolve().anchor
    assert kernel.GetVolumeInformationW(drive, None, 0, None, None, None, fs, len(fs))
    return [kernel.GetDriveTypeW(drive), fs.value]


def admitted(volume):
    return volume == [3, "NTFS"]


def deny_move(path):
    import ctypes as c
    k = c.WinDLL("kernel32", use_last_error=True)
    k.CreateFileW.restype = c.c_void_p
    handle = k.CreateFileW(str(path), 0x80000000, 1, None, 3, 0x02000000, None)
    assert handle != c.c_void_p(-1).value
    return lambda: k.CloseHandle(c.c_void_p(handle))


def sample(base, probe, iteration, sources):
    import subprocess as sp
    from contextlib import ExitStack
    folder = base / (probe + str(iteration))
    root = folder / ROOT
    target = folder / TARGET
    root.mkdir(parents=True)
    (folder / "private").mkdir()
    (root.parent / "original").write_bytes(b"untouched")
    (folder / ".disposable").touch()
    project_id = identity(root.parent)
    inputs = list(sources)
    if iteration % 2:
        inputs.reverse()
    if probe == "C02":
        inputs[1] = inputs[0]
    for key, data in zip("ab", inputs):
        (folder / (key + ".db")).write_bytes(data[0])
    expected = ["absent"]
    detail = "verified"

    with ExitStack() as stack:
        def start(role, key="a"):
            p = sp.Popen(PY + [key, role], cwd=folder, stdout=sp.PIPE, stderr=sp.PIPE)
            def finish():
                if p.poll() is None:
                    p.kill()
                p.wait()
            stack.callback(finish)
            return p

        def result(p):
            out, err = p.communicate(timeout=40)
            assert p.returncode == 0 and not err, (probe, err.decode()[-240:])
            return json.loads(out)

        def wait(point, keys="a"):
            until(lambda: all((folder / (k + point)).exists() for k in keys))

        def release(point):
            (folder / ("go" + point)).touch()

        def occupied(value):
            assert value[0] == "occupied" and value[1] in (80, 183), value
            return value[1]

        if probe == "P01":
            assert admitted(profile(root))
            detail = profile(root)
        elif probe == "P02":
            assert identity(root)[0] == identity(folder / "private")[0]
        elif probe == "P03":
            assert not admitted([4, "NTFS"]) and not admitted([3, "unknown"])
            detail = "simulated"
        elif probe in ("P04", "P05"):
            target.mkdir()
            if probe == "P05":
                (target / "original").write_bytes(b"original")
            baseline = identity(target)
            expected = ["occupied", [], []] if probe == "P04" else [
                "occupied", ["original"], [hashlib.sha256(b"original").hexdigest()]]
            detail = occupied(result(start(probe)))
            assert identity(target) == baseline
        elif probe in ("P06", "S01"):
            assert result(start(probe)) == "created"
            expected = inputs[0][1]
        elif probe in ("S02", "S03", "S04", "S05", "S06"):
            child = start(probe)
            point = "capture" if probe in ("S02", "S03") else "sealed"
            wait(point)
            original = folder / "a.db"
            if probe == "S03":
                original.rename(folder / "previous")
                original.write_bytes(inputs[0][0])
                assert identity(original) != identity(folder / "previous")
            elif probe == "S06":
                root.rename(root.parent / "previous")
                root.mkdir()
            elif probe == "S05":
                (folder / "private/a" / REG).write_bytes(inputs[1][0])
            else:
                original.write_bytes(inputs[1][0])
            release(point)
            detail = result(child)
            assert detail == {"S04":"created", "S05":"stage_changed",
                              "S06":"parent_changed"}.get(probe, "candidate_changed")
            if probe == "S04":
                expected = inputs[0][1]
        elif probe in ("C01", "C02"):
            children = [start(probe, k) for k in ("ab" if iteration % 2 else "ba")]
            wait("commit", "ab")
            release("commit")
            replies = [result(p) for p in children]
            assert replies.count("created") == 1, replies
            win = replies.index("created")
            detail = occupied(replies[1-win])
            key = ("ab" if iteration % 2 else "ba")[win]
            expected = inputs["ab".index(key)][1]
            assert not (folder / "private" / key).exists()
            assert len(list((folder / "private").iterdir())) == 1
        elif probe in ("C03", "C04"):
            child = start(probe)
            phase = "sealed" if probe == "C03" else "commit"
            wait(phase)
            assert result(start("init" if probe == "C03" else "late")) == "initialized"
            prior = identity(target)
            release(phase)
            detail = occupied(result(child))
            assert identity(target) == prior
            expected = ["occupied", [], []] if probe == "C04" else [
                "occupied", ["standalone.sqlite3"], [hashlib.sha256(b"writer").hexdigest()]]
        elif probe == "C05":
            child = start(probe)
            wait("commit")
            readers = [start("reader", k) for k in "xy"]
            wait("ready", "xy")
            release("commit")
            assert result(child) == "created"
            wait("seen", "xy")
            (folder / "stop").touch()
            detail = [result(p) for p in readers]
            expected = inputs[0][1]
        elif probe == "C06":
            child = start(probe)
            wait("commit")
            close = deny_move(folder / "private/a")
            try:
                release("commit")
                detail = result(child)
                assert detail[0] == "unavailable" and detail[1] in (5, 32), detail
            finally:
                close()
            assert result(start("verify")) == ["absent"]
            assert result(start("control", "b")) == "created"
            expected = inputs[1][1]
        elif probe in ("I01", "I02", "I03", "I06"):
            child = start(probe)
            wait({"I01":"partial", "I02":"commit"}.get(probe, "published"))
            child.kill()
            out, err = child.communicate(timeout=10)
            assert child.returncode and not out and not err
            if probe in ("I03", "I06"):
                expected = inputs[0][1]
            if probe == "I06":
                before = identity(target)
                detail = occupied(result(start("repeat", "b")))
                assert identity(target) == before
        elif probe == "I04":
            assert result(start(probe)) == "indeterminate"
            expected = inputs[0][1]
            detail = "injected"
        elif probe == "I05":
            assert result(start(probe)) == "cancelled"
        else:
            raise ValueError(probe)

        assert result(start("verify")) == expected, probe
        assert identity(root.parent) == project_id
        assert (root.parent / "original").read_bytes() == b"untouched"
        assert set(p.name for p in root.parent.iterdir()) == (
            {"original", "recovery", "previous"} if probe == "S06" else {"original", "recovery"})
        assert [p.name for p in root.iterdir()] == ([] if expected == ["absent"] else [".ontogen"])
        return detail


def backups(base, cli):
    import sqlite3
    import subprocess as sp
    for i, mode in enumerate(("initialized", "multiple", "retired", "wal")):
        root = base / mode
        root.mkdir()
        def run(*args):
            p = sp.run([cli, "--workspace", root, *args], cwd=root, capture_output=True, timeout=30)
            assert p.returncode == 0, (mode, p.stderr.decode()[-150:])
            return json.loads(p.stdout)
        src = root / ".ontogen" / REG
        if i == 0:
            run("init","--preset","rust-workspace")
        else:
            for j in range(3):
                event = run("feedback", "--summary", f"fixture {i} {j}")
                if i == 2:
                    item = run("remember", event["id"], "--instruction", f"sample {j}")
                    if j == 0:
                        run("memory", "retire", item["id"])
        writer = None
        if i == 3:
            writer = sqlite3.connect(src)
            writer.executescript("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
            writer.execute("SELECT count(*) FROM events").fetchone()
            run("feedback", "--summary", "later")
        try:
            if writer:
                assert Path(str(src)+"-wal").stat().st_size > 32
            expected = rows(src)
            candidate = base / (mode + ".db")
            record = run("backup", "--to", candidate)
            assert record["sha256"].lower() == digest(candidate)
            assert rows(candidate) == expected == rows(src)
            assert record["event_count"] == expected[1]
            assert digest(candidate) == record["sha256"].lower()
            yield candidate.read_bytes(), ["complete", digest(candidate), *expected]
        finally:
            if writer:
                writer.close()


def main():
    import tempfile
    from concurrent.futures import ThreadPoolExecutor
    cli = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="ontogen-d1-") as tmp:
        base = Path(tmp)
        assert admitted(profile(base))
        print(json.dumps(dict(build=sys.getwindowsversion().build, volume=profile(base),
                              binary=digest(cli), script=digest(SCRIPT))), flush=True)
        sources = list(backups(base, cli))
        def execute(pair):
            probe, n = pair
            try:
                samples = sources[1:3] if probe != "S01" else [sources[n],sources[(n+1)%4]]
                if probe == "S01" and samples[0][0][18:20] != bytes([1,1]):
                    return [probe,n,"blocked","backup_header",samples[0][0][18:20].hex()]
                return [probe,n,"checked",sample(base, probe, n, samples)]
            except Exception as e:
                import traceback
                return [probe,n,"failed",type(e).__name__,traceback.extract_tb(e.__traceback__)[-1].lineno]
        failed = blocked = 0
        smoke = "--smoke" in sys.argv
        with ThreadPoolExecutor(max_workers=4) as pool:
            for group in "PSCI":
                for i in range(1,7):
                    probe = f"{group}{i:02}"
                    count = 4 if probe=="S01" else 1 if smoke else {"C":30,"I":10}.get(group,1)
                    trials = list(pool.map(execute, [(probe,n) for n in range(count)]))
                    failed += sum(r[2]=="failed" for r in trials)
                    blocked += sum(r[2]=="blocked" for r in trials)
                    print(json.dumps(trials), flush=True)
        print(json.dumps({"failed":failed,"blocked":blocked,"smoke":smoke}))
        sys.exit(int(bool(failed or blocked)))


if __name__ == "__main__":
    if sys.platform != "win32" or not __debug__:
        raise SystemExit("Windows and enabled assertions required")
    if len(sys.argv)==3 and sys.argv[1] in ("a","b","x","y"):
        assert Path(".disposable").is_file()
        print(json.dumps(actor(*sys.argv[1:])))
    else:
        main()
