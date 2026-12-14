"""Static signals only. No import or execution of project code."""
import ast, json, os, pathlib, re, sys
root = pathlib.Path(sys.argv[1])
rules = []
for name in ("SPEC.md", "PRD.md", "TRD.md", "SDD.md"):
    p = root / name
    if p.is_file() and not p.is_symlink() and p.stat().st_size < 262144:
        text = p.read_text(encoding="utf-8-sig", errors="replace")
        for owner, target in re.findall(r"Only (?:the )?(\w+)(?: layer)? may import ([\w.]+)", text, re.I):
            rules.append((owner.lower(), target.rstrip(".")))
graph, violations, hints = {}, [], set()
tests = assertions = count = 0
partial = False
for folder, dirs, files in os.walk(root):
    dirs[:] = sorted(d for d in dirs if not d.startswith('.') and d not in
                     ('target','node_modules','__pycache__','venv','build','dist')
                     and not (pathlib.Path(folder)/d).is_symlink() and not getattr(os.path,'isjunction',lambda x:False)(os.path.join(folder,d)))
    if count >= 300:
        partial = True
        break
    for name in sorted(files):
        if not name.endswith('.py'):continue
        p = pathlib.Path(folder)/name
        if count >= 300 or not p.is_file() or p.is_symlink() or p.stat().st_size > 262144:
            partial = True
            continue
        count += 1
        rel = p.relative_to(root)
        key = '.'.join(rel.with_suffix('').parts).removesuffix('.__init__')
        try:
            source = p.read_text(encoding="utf-8-sig")
            tree = ast.parse(source)
        except (ValueError, SyntaxError, OSError, RecursionError):
            partial = True
            continue
        test = 'tests' in rel.parts or name.startswith('test_') or name.endswith('_test.py')
        if test:
            for fn in ast.walk(tree):
                if not isinstance(fn,(ast.FunctionDef,ast.AsyncFunctionDef)) or not fn.name.startswith('test'):continue
                tests += 1
                for node in ast.walk(fn):
                    if isinstance(node,ast.Assert) or (isinstance(node,ast.Call) and isinstance(node.func,ast.Attribute) and node.func.attr.startswith('assert')):
                        if any(isinstance(x,ast.Call) and isinstance(x.func,ast.Name) and x.func.id in ('callable','hasattr','isinstance') for x in ast.walk(node)):continue
                        assertions += 1
            continue
        graph[key] = set()
        for node in ast.walk(tree):
            if isinstance(node,ast.Import): targets = [a.name for a in node.names]
            elif isinstance(node,ast.ImportFrom):
                base = key.split('.') if name=='__init__.py' else key.split('.')[:-1]
                prefix = base[:max(0,len(base)-node.level+1)] if node.level else []
                targets = ['.'.join(prefix+[x]) for x in ([node.module] if node.module else [a.name for a in node.names])]
            else:continue
            for target in targets:
                graph[key].add(target)
                for owner, banned in rules:
                    if (target==banned or target.startswith(banned+'.')) and owner not in key.lower().split('.'):
                        violations.append([rel.as_posix(),node.lineno,target,owner])
        for pattern,tip in [
            (r'\b(sqlite3|execute|executemany|commit)\b','Check actual affected rows under ignored writes, custom row factories and outer transaction rollback.'),
            (r'\b(json|loads|decode)\b','Check invalid nested values, nonfinite constants and preservation of legacy data.'),
            (r'\b(for|yield|iter)\b','Exercise empty, singleton and final items with a one-shot iterator.'),
            (r'\b(path|split|strip)\b','Check empty normalization, root paths and trailing separators.')]:
            if re.search(pattern,source):hints.add(tip)
done, stack, cycles = set(), [], []
def visit(k):
    if k in stack:
        cycles.append(stack[stack.index(k):]+[k])
    elif k not in done:
        stack.append(k)
        for dep in sorted(graph[k] & graph.keys()):visit(dep)
        stack.pop()
        done.add(k)
for k in sorted(graph):visit(k)
status = 'unassessed' if not count else 'no_tests' if not tests else 'smoke_only' if not assertions else 'assertions_observed'
print(json.dumps(dict(status=status,partial=partial,test_functions=tests,assertions=assertions,
    layer=violations[:50],cycle=cycles[:50],suggested_checks=sorted(hints))))
