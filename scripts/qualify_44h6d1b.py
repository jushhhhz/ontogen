"""Disposable 44H.6D.1B staging experiment. No production restore."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify_44h6d1a as prior

SELF = [sys.executable, "-I", "-B", "-S", str(Path(__file__).resolve())]
TARGET = Path("project/recovery/.ontogen")
REG = "registry.sqlite3"
STAGE = Path("private/a")


def reader():
    expected = prior.sha(Path("a.db").read_bytes())
    assert not TARGET.exists()
    print("ready", flush=True)
    until = time.monotonic() + 20
    count = 0
    while time.monotonic() < until:
        if TARGET.exists():
            assert list(TARGET.iterdir()) == [TARGET / REG]
            assert prior.sha((TARGET / REG).read_bytes()) == expected
            count += 1
            if count == 1:
                print("visible", flush=True)
        else:
            assert not count
        if Path("stop").exists():
            assert count
            print("complete")
            return
    raise TimeoutError("reader")


def actor(action):
    assert Path(".disposable").read_text() == "44H.6D.1A"
    if action == "reader":
        return reader()
    if action == "init":
        TARGET.mkdir()
        (TARGET / "marker").write_bytes(b"initializer")
        print("initialized")
        return
    with ExitStack() as stack:
        try:
            if action == "cooperate":
                stack.enter_context(open("private/a.lock", "rb"))
            if action in ("stage", "parent"):
                obj = STAGE if action == "stage" else TARGET.parent
                obj.rename("moved")
            elif action == "extra":
                (STAGE / "unexpected").write_bytes(b"unexpected")
            else:
                (STAGE / REG).write_bytes(Path("b.db").read_bytes())
        except PermissionError:
            print("denied")
            return
    print("modified")


def trial(path, code, arm, n, samples, reference, candidate):
    prior.setup(path)
    target = path / TARGET
    a, b = samples[::(-1 if n % 2 else 1)]
    for k, sample in zip("ab", (a, b)):
        (path / (k + ".db")).write_bytes(sample[0])
        (path / "private" / (k + ".lock")).touch()
    initial = prior.inventory(path / "project")
    with ExitStack() as stack:
        def launch(cmd):
            return prior.launch(stack, path, cmd)

        def act(action):
            return prior.done(launch(SELF + [action]))

        def start(k="a"):
            if arm == "reference":
                return launch([reference, "R05-gap", k, a[1][0]])
            return launch([candidate, code, k, (a if k == "a" else b)[1][0]])

        def check(expected, label):
            assert prior.verify(path) == expected
            if expected == "absent":
                assert prior.inventory(path / "project") == initial
            assert not (path / "moved").exists()
            assert (target.parent.stat().st_ino == initial["recovery"][0])
            return label

        if arm == "refusal" or code == "V05":
            release = prior.deny_share(path / "private/a.lock")
            try:
                assert prior.done(start()) == "unavailable"
                assert not (path / STAGE).exists()
            finally:
                release()
            return check("absent", "REFUSED")

        p = start()
        if code == "F01":
            prior.wait(p, "start")
            prior.terminate(p)
            return check("absent", "KILLED_BEFORE")
        if code == "T02":
            prior.wait(p, "precheck")
            assert act("write") == "modified"
            prior.go(p)
            assert prior.done(p) == "changed"
            return check("absent", "DETECTED")
        prior.wait(p, "commit" if arm == "reference" else "verified")
        if code == "F02":
            prior.terminate(p)
            return check("absent", "KILLED_VERIFIED")
        if code == "T03":
            assert act("write") == "denied"
        if code == "T06" and arm == "early":
            assert act("extra") == "modified"
            prior.go(p)
            assert prior.done(p) == "inventory"
            return check("absent", "DETECTED")
        prior.go(p)
        if code == "F04":
            prior.wait(p, "lost")
            assert act("cooperate") == "modified"
            prior.go(p)
            assert prior.done(p) == "protection_lost"
            return check("absent", "INJECTED_REFUSAL")
        prior.wait(p, "released")
        if code == "T04":
            if arm in ("reference", "direct"):
                assert act("write") == "modified"
                prior.go(p)
                assert prior.done(p) == "indeterminate"
                return check(b[1], "REFERENCE_EXPOSED" if arm == "reference" else "BLOCKED_CONTENT")
            assert act("cooperate") == "denied"
        if code == "T05":
            assert act("stage") == "denied"
        if code == "T06":
            assert act("extra") == "modified"
            prior.go(p)
            assert prior.done(p) == "indeterminate"
            assert prior.done(launch(SELF + ["check_extra"])) == "extra_visible"
            return "BLOCKED_INVENTORY"
        if code == "V01":
            readers = [launch(SELF + ["reader"]) for _ in range(2)]
            for r in readers:
                prior.wait(r, "ready")
            prior.go(p)
            assert prior.done(p) == "created"
            for r in readers:
                prior.wait(r, "visible")
            (path / "stop").touch()
            assert [prior.done(r) for r in readers] == ["complete"] * 2
            return check(a[1], "READERS_VERIFIED")
        if code == "V02":
            q = start("b")
            prior.wait(q, "verified")
            prior.go(q)
            prior.wait(q, "released")
            for child in ((q, p) if n % 2 else (p, q)):
                prior.go(child)
            replies = [prior.done(p), prior.done(q)]
            assert sorted(replies) == ["created", "refused 183"]
            winner = replies.index("created")
            return check((a, b)[winner][1], "WIN_" + "ab"[winner])
        if code == "V03":
            assert act("init") == "initialized"
            writer = prior.inventory(path / "project")
            prior.go(p)
            assert prior.done(p) == "refused 183"
            assert writer == prior.inventory(path / "project")
            return check(["occupied", ["marker"]], "WRITER_PRESERVED")
        if code == "V04":
            assert act("parent") == "denied"
        if code == "F03":
            prior.go(p)
            try:
                p.kill()
            except ProcessLookupError:
                pass
            out, err = p.communicate(timeout=10)
            assert not err and out.strip() in ("", "created")
            state = prior.verify(path)
            assert state in ("absent", a[1])
            if out.strip():
                assert state == a[1]
                return "ACK_BEFORE_KILL"
            assert p.returncode
            return check(state, "KILLED_ABSENT" if state == "absent" else "KILLED_COMPLETE")
        prior.go(p)
        if code == "F05":
            prior.wait(p, "published")
            prior.terminate(p)
            return check(a[1], "RECONCILED_NO_RETRY")
        assert prior.done(p) == "created"
        return check(a[1], "VERIFIED")


def main():
    smoke = "--smoke" in sys.argv
    with tempfile.TemporaryDirectory(prefix="ontogen-d1b-bin-") as temp:
        root = Path(temp)
        binaries = [Path(shutil.copyfile(f, root / Path(f).name)) for f in sys.argv[1:4]]
        artifacts = binaries + [Path(__file__), Path(prior.__file__)]
        pins = [prior.sha(p.read_bytes()) for p in artifacts]
        print(json.dumps(dict(build=sys.getwindowsversion().build, pins=pins, smoke=smoke)), flush=True)
        samples = []
        for code in ("W02", "W05"):
            with tempfile.TemporaryDirectory(prefix="ontogen-d1b-src-") as d:
                detail, sample = prior.backup_trial(Path(d), code, *binaries[:2])
                assert detail[0] == "VERIFIED"
                samples.append(sample)
        assert samples[0][1] != samples[1][1]

        def execute(job):
            code, arm, n = job
            try:
                with tempfile.TemporaryDirectory(prefix="ontogen-d1b-") as folder:
                    verdict = trial(Path(folder), code, arm, n, samples, *binaries[1:])
                return [code, arm, n, verdict]
            except Exception as exc:
                import traceback
                if smoke:
                    traceback.print_exc(limit=4)
                return [code, arm, n, "FAILED", type(exc).__name__, traceback.extract_tb(exc.__traceback__)[-1].lineno]

        blocked = failed = 0
        with ThreadPoolExecutor(max_workers=4) as pool:
            for group, size in (("T", 6), ("V", 5), ("F", 5)):
                for index in range(1, size + 1):
                    code = f"{group}{index:02}"
                    arms = {"T04": ["reference", "cooperative", "direct", "refusal"],
                            "T06": ["early", "late"]}.get(code, ["candidate"])
                    count = 1 if smoke else 10 if group == "F" else 30
                    jobs = [(code, arm, i) for i in range(count) for arm in arms]
                    batch = list(pool.map(execute, jobs))
                    blocked += sum(row[3].startswith("BLOCKED") for row in batch)
                    failed += sum(row[3] == "FAILED" for row in batch)
                    print(json.dumps(batch), flush=True)
        assert pins == [prior.sha(p.read_bytes()) for p in artifacts]
        print(json.dumps(dict(blocked=blocked, failed=failed)))
        sys.exit(int(bool(blocked or failed)))


if __name__ == "__main__":
    if sys.platform != "win32" or not __debug__:
        raise SystemExit("Windows with assertions required")
    if len(sys.argv) == 2:
        if sys.argv[1] == "check_extra":
            assert sorted(x.name for x in TARGET.iterdir()) == [REG, "unexpected"]
            assert (TARGET / REG).read_bytes() == Path("a.db").read_bytes()
            assert (TARGET / "unexpected").read_bytes() == b"unexpected"
            print("extra_visible")
        else:
            actor(sys.argv[1])
    else:
        main()
