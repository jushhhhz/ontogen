"""Independent controller. Only opens generated fixtures. No production restore."""
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess as sp
import sys
from contextlib import ExitStack, closing
import tempfile

REG = "registry.sqlite3"
SELF = [sys.executable, "-I", "-B", "-S", str(Path(__file__).resolve())]


def sha(data):
    return hashlib.sha256(data).hexdigest()


def snapshot(p):
    with closing(sqlite3.connect(p.resolve().as_uri()+"?mode=ro", uri=True)) as db:
        assert db.execute("pragma integrity_check").fetchall() == [("ok",)]
        schema = db.execute("select type,name,tbl_name,sql from sqlite_schema order by type,name").fetchall()
        records = db.execute("select * from events order by sequence").fetchall()
        assert db.execute("pragma user_version").fetchone() == (2,)
        return [sha(repr(schema).encode()), sha(repr(records).encode()), len(records)]


def inventory(root):
    return {str(p.relative_to(root)): (p.stat().st_ino, None if p.is_dir() else sha(p.read_bytes()))
            for p in root.rglob("*") if not p.name.endswith("-shm")}


def oracle(root):
    p = root / REG
    if not root.exists():
        return "absent"
    if not p.exists():
        return ["occupied", sorted(x.name for x in root.iterdir())]
    assert list(root.iterdir()) == [p]
    before = p.read_bytes()
    assert before[18:20] == bytes([1, 1])
    result = [sha(before), *snapshot(p)]
    assert before == p.read_bytes() and list(root.iterdir()) == [p]
    return result


def verify(folder):
    return json.loads(sp.check_output(SELF+["oracle"], cwd=folder, timeout=20))


def setup(folder):
    (folder/"project/recovery").mkdir(parents=True)
    (folder/"private").mkdir()
    (folder/".disposable").write_text("44H.6D.1A")


def launch(stack, folder, cmd):
    import threading
    proc = sp.Popen(cmd, cwd=folder, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
    timer = threading.Timer(35, lambda: proc.kill() if proc.poll() is None else None)
    timer.start()

    def cleanup():
        timer.cancel()
        if proc.poll() is None:
            proc.kill()
        proc.wait()
    stack.callback(cleanup)
    return proc


def wait(p, point):
    label = p.stdout.readline().strip()
    assert label == point, (point, label, p.stderr.read()[-160:] if p.poll() is not None else "")


def go(p):
    p.stdin.write("go\n")
    p.stdin.flush()


def done(p):
    out, err = p.communicate(timeout=35)
    assert p.returncode == 0 and not err, (p.returncode, err[-180:])
    return out.strip()


def terminate(p):
    p.kill()
    out, err = p.communicate(timeout=10)
    assert p.returncode and not out and not err


def backup_trial(folder, probe, cli, rust):
    setup(folder)
    root = folder/"source"
    root.mkdir()
    src = root/".ontogen"/REG

    def run(*args):
        return json.loads(sp.check_output([cli,"--workspace",root,*args], cwd=root, timeout=30))

    if probe == "W01":
        run("init", "--preset", "rust-workspace")
    else:
        for n in range(3):
            event = run("feedback","--summary",f"synthetic {probe} {n}")
            if probe == "W03":
                item = run("remember",event["id"],"--instruction",f"practice {n}")
                if n == 0:
                    run("memory","retire",item["id"])
    with ExitStack() as stack:
        if probe >= "W04":
            db = stack.enter_context(closing(sqlite3.connect(src)))
            assert db.execute("pragma journal_mode=wal").fetchone() == ("wal",)
            db.execute("pragma wal_autocheckpoint=0")
            db.execute("select count(*) from events").fetchone()
            initial = src.read_bytes()
            run("feedback","--summary","committed")
            assert initial == src.read_bytes() and Path(str(src)+"-wal").stat().st_size > 32
        expected = snapshot(src)
        original = folder/"original.db"
        meta = run("backup","--to",original)
        raw = original.read_bytes()
        header = raw[18:20].hex()
        assert sha(raw)==meta["sha256"] and snapshot(original)==expected
        if probe=="W06":
            db.execute("BEGIN IMMEDIATE")
            db.execute("insert into events(id,kind,recorded_at,data) values('pending','feedback','now','{}')")
            assert db.execute("select count(*) from events").fetchone()[0] == expected[-1]+1
        before = inventory(root)
        job = launch(stack,folder,[rust,probe,"a"])
        if probe=="W07":
            wait(job,"snapshot")
            run("feedback","--summary","after cut")
            assert snapshot(src)[-1] == expected[-1]+1
            before = inventory(root)
            go(job)
        result = folder/"normalized.db"
        if probe=="W08":
            wait(job,"unsealed")
            terminate(job)
            assert not result.exists() and (folder/"private/working.db").exists()
        else:
            reply = done(job)
            data = result.read_bytes()
            assert reply == "sealed "+sha(data) and data[18:20] == bytes([1,1])
            assert list(folder.glob("normalized.db*")) == [result]
            assert snapshot(result)==expected and result.read_bytes()==data
            assert list(folder.glob("normalized.db*")) == [result]
        after = inventory(root)
        # SHM reader slots are transient. Record all durable source files independently.
        assert before==after
        assert original.read_bytes()==raw
        if probe=="W06":
            db.rollback()
        if probe!="W07":
            assert snapshot(src)==expected
        if probe=="W08":
            return ["INTERRUPTED",header], None
        fresh = json.loads(sp.check_output(SELF+["reopen"],cwd=folder,timeout=20))
        assert fresh==[sha(data),*expected]
        if probe=="W10":
            (folder/"a.db").write_bytes(data)
            child=launch(stack,folder,[rust,"reopen","a",fresh[0]])
            wait(child,"commit")
            go(child)
            assert done(child)=="created"
            assert verify(folder)==fresh
        return ["VERIFIED",header,"0101",expected[-1]], (data,fresh)


def py_contender():
    stage = Path("private/b")
    stage.mkdir()
    (stage/REG).write_bytes(Path("b.db").read_bytes())
    print("commit",flush=True)
    assert input()=="go"
    try:
        os.rename(stage,"project/recovery/.ontogen")
        print("created")
    except FileExistsError as e:
        print("refused",e.winerror)


def deny_share(path):
    import ctypes as c
    kernel=c.WinDLL("kernel32",use_last_error=True)
    kernel.CreateFileW.restype=c.c_void_p
    h=kernel.CreateFileW(str(path),0x80000000,0,None,3,0,None)
    assert h!=c.c_void_p(-1).value
    return lambda:kernel.CloseHandle(c.c_void_p(h))


def race(folder, probe, n, samples, rust):
    setup(folder)
    root=folder/"project/recovery"
    target=root/".ontogen"
    stage=folder/"private/a"
    a,b=samples[::(-1 if n%2 else 1)]
    source=folder/"a.db"
    source.write_bytes(a[0])
    (folder/"b.db").write_bytes(b[0])
    expected=a[1]
    verdict="VERIFIED"
    if probe in ("N02","N03"):
        target.mkdir()
        if probe=="N03":
            (target/"marker").write_bytes(b"existing")
    with ExitStack() as stack:
        def start(key="a"):
            return launch(stack,folder,[rust,probe,key,(a if key=="a" else b)[1][0]])
        before=inventory(root.parent)
        if probe=="R09":
            release=deny_share(source)
            try:
                locked=start()
                out,err=locked.communicate(timeout=15)
                assert locked.returncode==0 and out.strip()=="sharing_refused" and not err
                assert inventory(root.parent)==before
            finally:
                release()
            verdict="REFUSED_THEN_VERIFIED"
        p=start()
        if probe in ("R01","R02","R04"):
            point="precheck" if probe=="R04" else "capture"
            wait(p,point)
            if probe=="R04":
                (stage/REG).write_bytes(b[0])
                go(p)
                assert done(p)=="changed"
                assert verify(folder)=="absent" and inventory(root.parent)==before
                return ["DETECTED"]
            if probe=="R02":
                (folder/"same").write_bytes(a[0])
            try:
                if probe=="R01":
                    source.write_bytes(b[0])
                else:
                    os.replace(folder/"same",source)
            except PermissionError as e:
                assert e.errno==13 or e.winerror in (5,32),repr(e)
                verdict="PREVENTED"
            else:
                raise AssertionError("unprotected source")
            go(p)
        wait(p,"commit")
        if probe=="R05-gap":
            go(p)
            wait(p,"released")
            (stage/REG).write_bytes(b[0])
            go(p)
            assert done(p)=="indeterminate"
            assert verify(folder)==b[1]
            return ["BLOCKED","substitution_after_handle_release"]
        if probe=="R03":
            source.write_bytes(b[0])
        if probe in ("R05","R06","R07"):
            try:
                if probe=="R05":
                    (stage/REG).write_bytes(b[0])
                else:
                    (stage if probe=="R06" else root).rename(folder/"moved")
            except PermissionError as e:
                assert e.errno==13 or e.winerror in (5,32),repr(e)
                verdict="PREVENTED"
            else:
                raise AssertionError("unprotected after comparison")
        if probe=="R08":
            sp.check_call([sys.executable,"-I","-S","-c",
                           "from pathlib import Path;p=Path('project/recovery/.ontogen');p.mkdir();(p/'marker').write_bytes(b'writer')"],cwd=folder)
            before=inventory(root.parent)
        if probe in ("N04","N05"):
            q=start("b") if probe=="N04" else launch(stack,folder,SELF+["compete"])
            wait(q,"commit")
            for child in ((q,p) if n%2 else (p,q)):
                go(child)
            replies=[done(p),done(q)]
            assert sorted(replies)==["created","refused 183"], replies
            winner=replies.index("created")
            expected=(a,b)[winner][1]
            verdict="WIN_"+"ab"[winner]
        elif probe=="N06" and n%2==0:
            terminate(p)
            expected="absent"
            verdict="KILLED_BEFORE"
        else:
            go(p)
            if probe in ("N06","R10"):
                wait(p,"published")
                terminate(p)
                verdict="RECONCILED"
                if probe=="R10":
                    previous=inventory(root.parent)
                    again=start("b")
                    wait(again,"commit")
                    go(again)
                    assert done(again)=="refused 183"
                    assert previous==inventory(root.parent)
            elif probe in ("N02","N03","R08"):
                refusal=done(p)
                assert refusal=="refused 183",refusal
                expected=["occupied",sorted(x.name for x in target.iterdir())]
                assert inventory(root.parent)==before
                verdict="REFUSED"
            else:
                reply=done(p)
                assert reply=="created",reply
        assert verify(folder)==expected
        assert root.stat().st_ino==before["recovery"][0]
        assert not (folder/"moved").exists()
        return [verdict]


def main():
    with tempfile.TemporaryDirectory(prefix="ontogen-d1a-bin-") as folder:
        paths = []
        for name, original in zip(("ontogen.exe","candidate.exe"),sys.argv[1:3]):
            path = Path(folder)/name
            path.write_bytes(Path(original).read_bytes())
            paths.append(path)
        pins = [sha(p.read_bytes()) for p in paths]
        try:
            suite(*paths)
        finally:
            assert pins == [sha(p.read_bytes()) for p in paths]


def suite(cli, rust):
    from concurrent.futures import ThreadPoolExecutor
    smoke="--smoke" in sys.argv
    print(json.dumps({"build":sys.getwindowsversion().build,"python":sys.version.split()[0],
                      "sha256":[sha(p.read_bytes()) for p in (cli,rust,Path(__file__))],"smoke":smoke}),flush=True)
    errors=[]
    blocked=0
    samples=[]
    def trial(args):
        key,n=args
        try:
            with tempfile.TemporaryDirectory(prefix="ontogen-d1a-") as tmp:
                folder=Path(tmp)
                if key.startswith("W"):
                    detail,artifact=backup_trial(folder,key,cli,rust)
                    if key in ("W02","W05") and n==0:
                        samples.append(artifact)
                else:
                    assert len(samples)==2
                    detail=race(folder,key,n,samples,rust)
                    if key=="R05":
                        with tempfile.TemporaryDirectory(prefix="ontogen-d1a-") as other:
                            late=race(Path(other),"R05-gap",n,samples,rust)
                            detail=late+detail
            return [key,n,*detail]
        except Exception as e:
            import traceback
            errors.append(key)
            return [key,n,"FAILED",type(e).__name__,traceback.extract_tb(e.__traceback__)[-1].lineno,"see local probe assertion"]
    with ThreadPoolExecutor(max_workers=4) as pool:
        for group,total in (("W",10),("R",10),("N",6)):
            for i in range(1,total+1):
                key=f"{group}{i:02}"
                repeats=30 if group=="R" or key in ("W07","N04","N05") else 1
                if key in ("W08","R10","N06"):
                    repeats=20 if key=="N06" else 10
                batch=list(pool.map(trial,[(key,n) for n in range(1 if smoke else repeats)]))
                blocked+=sum(r[2]=="BLOCKED" for r in batch)
                print(json.dumps(batch),flush=True)
    print(json.dumps({"failed":len(errors),"blocked":blocked}))
    sys.exit(int(bool(errors or blocked)))


if __name__=="__main__":
    if sys.platform!="win32" or not __debug__:
        raise SystemExit("Requires Windows with assertions enabled")
    if len(sys.argv)==2:
        assert Path(".disposable").read_text()=="44H.6D.1A"
        if sys.argv[1]=="oracle":
            print(json.dumps(oracle(Path("project/recovery/.ontogen"))))
        elif sys.argv[1]=="reopen":
            p=Path("normalized.db")
            print(json.dumps([sha(p.read_bytes()),*snapshot(p)]))
        elif sys.argv[1]=="compete":
            py_contender()
    else:
        main()
