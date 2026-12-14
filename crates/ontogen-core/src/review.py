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
tests = assertions = count = trivial = boundary = negative = eligible = 0

def meaningful(node):
    if not isinstance(node,ast.Call): return False
    label = getattr(node.func,'id',getattr(node.func,'attr',''))
    return label not in ('callable','hasattr','isinstance','len','type','bool','str','int','list','dict','sum','print','range','raises') and not label.startswith('assert')

def edge_case(node):
    return ((isinstance(node,ast.Constant) and node.value in (None,0,-1,"",b"")) or
            (isinstance(node,(ast.List,ast.Tuple,ast.Set)) and not node.elts) or
            (isinstance(node,ast.Dict) and not node.keys))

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
            for cls in tree.body:
                suite=isinstance(cls,ast.ClassDef) and any(getattr(b,'attr',getattr(b,'id','')) in ('TestCase','IsolatedAsyncioTestCase') for b in cls.bases)
                for fn in (cls.body if isinstance(cls,ast.ClassDef) else [cls]):
                    if not isinstance(fn,(ast.FunctionDef,ast.AsyncFunctionDef)) or not fn.name.startswith('test'):continue
                    tests += 1
                    skipped=any('skip' in ast.dump(d) for d in fn.decorator_list + getattr(cls,'decorator_list',[]))
                    for node in ast.walk(fn):
                        label=getattr(getattr(node,'func',None),'attr','')
                        if not (isinstance(node,ast.Assert) or label.startswith('assert') or label=='raises'):continue
                        raises=label in ('assertRaises','assertRaisesRegex','raises')
                        subtree=node
                        if raises:
                            subtree=next((v for v in ast.walk(fn) if isinstance(v,ast.With) and any(a.context_expr is node for a in v.items)),node)
                        calls=[x for x in ast.walk(subtree) if meaningful(x)]
                        if not calls or skipped:
                            trivial+=1
                            continue
                        assertions+=1
                        if suite and rel.parts[0]=='tests' and name.startswith('test'):
                            eligible+=1
                            boundary+=int(any(edge_case(v) for c in calls for v in ast.walk(c)))
                            negative+=int(raises or label in ('assertFalse','assertIsNone') or isinstance(node,ast.Assert) and isinstance(node.test,ast.UnaryOp) and isinstance(node.test.op,ast.Not))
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
    trivial_assertions=trivial,eligible_assertions=eligible,boundary_checks=boundary,negative_checks=negative,
    gaps=[key for key,n in [('behavior',eligible),('boundary',boundary),('negative',negative)] if not n],
    layer=violations[:50],cycle=cycles[:50],suggested_checks=sorted(hints))))
