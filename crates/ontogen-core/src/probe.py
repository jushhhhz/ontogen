"""Explicit trusted-workspace probe. Project code runs only in child interpreters."""
import ast
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(sys.argv[1])
LIMIT = 8
RUN = """
import contextlib, io, json, sys, unittest
sys.path.insert(0, '.')
with contextlib.redirect_stdout(io.StringIO()):
    suite = unittest.defaultTestLoader.discover('tests')
    found = suite.countTestCases()
    class Observed(unittest.TestResult):
        def __init__(self):
            super().__init__()
            self.ids = []
        def startTest(self, test):
            self.ids.append(test.id())
            super().startTest(test)
    result = Observed()
    suite.run(result)
import hashlib
print(json.dumps(dict(test_identity=hashlib.sha256(json.dumps(result.ids).encode()).hexdigest(), discovered=found, run=result.testsRun, skipped=len(result.skipped),
    expected_failures=len(result.expectedFailures), errors=len(result.errors),
    failures=len(result.failures), passed=result.wasSuccessful())))
"""


def snapshot():
    files = {}
    for folder, dirs, names in os.walk(ROOT, onerror=lambda exc: raise_error(exc)):
        dirs[:] = sorted(d for d in dirs if not d.startswith('.') and d not in
                         ('target', 'node_modules', '__pycache__', 'venv', 'build', 'dist'))
        for name in dirs + names:
            path = Path(folder) / name
            if path.is_symlink() or getattr(path, 'is_junction', lambda: False)():
                raise ValueError("linked paths are unsupported")
        for name in sorted(names):
            if not name.endswith('.py'):
                continue
            path = Path(folder) / name
            if len(files) >= 100 or not path.is_file() or path.stat().st_size > 262144:
                raise ValueError("source exceeds probe limits")
            files[path.relative_to(ROOT)] = path.read_bytes().decode('utf-8-sig')
    return files


def raise_error(exc):
    raise exc


def execute(files):
    with tempfile.TemporaryDirectory() as temp:
        for rel, text in files.items():
            path = Path(temp) / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(text.encode('utf8'))
        result = subprocess.run([sys.executable, '-I', '-B', '-S', '-c', RUN],
                                cwd=temp, stdin=subprocess.DEVNULL, capture_output=True,
                                timeout=5, check=True)
        return json.loads(result.stdout)


def variants(files):
    swap = {ast.Lt: ast.Gt, ast.Gt: ast.Lt, ast.LtE: ast.GtE, ast.GtE: ast.LtE,
            ast.Eq: ast.NotEq, ast.NotEq: ast.Eq, ast.Add: ast.Sub, ast.Sub: ast.Add}
    for path, text in files.items():
        if 'tests' in path.parts or path.name.startswith('test') or path.name.endswith('_test.py'):
            continue
        tree = ast.parse(text)
        for node in ast.walk(tree):
            if isinstance(node, ast.Compare) and len(node.ops) == 1:
                old = node.ops[0]
            elif isinstance(node, ast.BinOp):
                old = node.op
            else:
                continue
            if type(old) not in swap:
                continue
            new = swap[type(old)]()
            if isinstance(node, ast.Compare):
                node.ops[0] = new
            else:
                node.op = new
            changed = ast.unparse(tree)
            if isinstance(node, ast.Compare):
                node.ops[0] = old
            else:
                node.op = old
            yield path, changed, dict(path=path.as_posix(), line=node.lineno,
                                      before=type(old).__name__, after=type(new).__name__)


def probe():
    files = snapshot()
    baseline = execute(files)
    out = dict(baseline=baseline, mutations=[], decision='passed' if baseline['passed'] else 'failed')
    if not baseline['passed']:
        return dict(out, verification_confidence='failed', reason='baseline_failure')
    if not baseline['run'] or baseline['skipped'] or baseline['expected_failures'] or baseline['run'] != baseline['discovered']:
        return dict(out, verification_confidence='insufficient_evidence', reason='incomplete_execution')
    for path, changed, item in variants(files):
        if len(out['mutations']) == LIMIT:
            return dict(out, verification_confidence='inconclusive', reason='mutation_limit')
        result = execute({**files, path: changed})
        comparable = (all(result[k] == baseline[k] for k in ('test_identity','discovered','run','skipped','expected_failures'))
                      and not result['errors'])
        item['outcome'] = ('detected' if result['failures'] else 'survived') if comparable else 'inconclusive'
        out['mutations'].append(item)
    if any(m['outcome']=='inconclusive' for m in out['mutations']):
        return dict(out, verification_confidence='inconclusive', reason='incomparable_execution')
    if not out['mutations'] or any(m['outcome']=='survived' for m in out['mutations']):
        return dict(out, verification_confidence='insufficient_evidence', reason='no_mutants_or_survivors')
    if execute(files) != baseline:
        return dict(out, verification_confidence='inconclusive', reason='unstable_control')
    if snapshot() != files:
        return dict(out, verification_confidence='inconclusive', reason='inputs_changed')
    return dict(out, verification_confidence='verified', reason='all_enumerated_mutations_detected')


try:
    print(json.dumps(probe()))
except Exception as exc:
    print(json.dumps(dict(decision='inconclusive', verification_confidence='inconclusive',
                          reason=type(exc).__name__)))
