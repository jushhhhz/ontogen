"""Static signals only. No import or execution of project code."""
import ast, json, os, pathlib, re, sys
root = pathlib.Path(sys.argv[1])
rules = []
spec_text=''
contracts, discrepancies, locations, sources = {}, [], {}, {}
for name in ("SPEC.md", "PRD.md", "TRD.md", "SDD.md"):
    p = root / name
    if p.is_file() and not p.is_symlink() and p.stat().st_size < 262144:
        text = p.read_text(encoding="utf-8-sig", errors="replace")
        for number, line in enumerate(text.splitlines(), 1):
            m = re.fullmatch(r"Constant ([A-Z][A-Z_0-9]*)\s*=\s*(-?\d{1,18})", line.strip())
            if m:
                contracts.setdefault(m[1], []).append((name, number, int(m[2])))
        if name=='SPEC.md':spec_text=text
        for owner, target in re.findall(r"Only (?:the )?(\w+)(?: layer)? may import ([\w.]+)", text, re.I):
            rules.append((owner.lower(), target.rstrip(".")))
graph, violations, hints = {}, [], {}
test_sources = []
tests = assertions = count = trivial = boundary = negative = eligible = 0

def meaningful(node):
    if not isinstance(node,ast.Call): return False
    label = getattr(node.func,'id',getattr(node.func,'attr',''))
    return label not in ('callable','hasattr','isinstance','len','type','bool','str','int','list','dict','sum','print','range','raises') and not label.startswith('assert')

def edge_case(node):
    return ((isinstance(node,ast.Constant) and node.value in (None,0,-1,"",b"")) or
            (isinstance(node,(ast.List,ast.Tuple,ast.Set)) and not node.elts) or
            (isinstance(node,ast.Dict) and not node.keys))

def active_nodes(node):
    yield node
    if isinstance(node, (ast.Lambda, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
        return
    if isinstance(node, ast.If) and isinstance(node.test, ast.Constant):
        for stmt in (node.body if node.test.value else node.orelse):
            yield from active_nodes(stmt)
        return
    for child in ast.iter_child_nodes(node):
        yield from active_nodes(child)

def tautology(node, label):
    if isinstance(node,ast.Assert):
        expr=node.test
        if isinstance(expr,ast.Compare) and len(expr.ops)==1 and isinstance(expr.ops[0],(ast.Eq,ast.Is)):
            return ast.dump(expr.left)==ast.dump(expr.comparators[0])
    elif label in ('assertEqual','assertIs','assertAlmostEqual') and len(node.args)>=2:
        return ast.dump(node.args[0])==ast.dump(node.args[1])
    return False

partial = False

def scan_error(_):
    global partial
    partial = True

def tokens(tree):
    # Comments and literal text cannot establish use of an API.
    names = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Name):
            value = node.id
        elif isinstance(node, ast.Attribute):
            value = node.attr
        elif isinstance(node, ast.ImportFrom):
            value = node.module or ''
        elif isinstance(node, ast.alias):
            value = node.name
        elif isinstance(node, ast.arg):
            value = node.arg
        elif isinstance(node, (ast.Yield, ast.YieldFrom)):
            value = 'yield'
        else:
            continue
        for word in value.lower().split('.'):
            names[word] = min(names.get(word, node.lineno), node.lineno)
    return names

for folder, dirs, files in os.walk(root, onerror=scan_error):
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
            test_sources.append(rel.as_posix())
            for cls in tree.body:
                suite=isinstance(cls,ast.ClassDef) and any(getattr(b,'attr',getattr(b,'id','')) in ('TestCase','IsolatedAsyncioTestCase') for b in cls.bases)
                for fn in (cls.body if isinstance(cls,ast.ClassDef) else [cls]):
                    if not isinstance(fn,(ast.FunctionDef,ast.AsyncFunctionDef)) or not fn.name.startswith('test'):continue
                    tests += 1
                    skipped=any('skip' in ast.dump(d) for d in fn.decorator_list + getattr(cls,'decorator_list',[]))
                    for node in (n for stmt in fn.body for n in active_nodes(stmt)):
                        label=getattr(getattr(node,'func',None),'attr','')
                        if not (isinstance(node,ast.Assert) or label.startswith('assert') or label=='raises'):continue
                        raises=label in ('assertRaises','assertRaisesRegex','raises')
                        subtree=node
                        if raises:
                            subtree=next((v for v in ast.walk(fn) if isinstance(v,ast.With) and any(a.context_expr is node for a in v.items)),node)
                        calls=[x for x in ast.walk(subtree) if meaningful(x)]
                        if not calls or skipped or tautology(node,label):
                            trivial+=1
                            continue
                        assertions+=1
                        if suite and rel.parts[0]=='tests' and name.startswith('test'):
                            eligible+=1
                            boundary+=int(any(edge_case(v) for c in calls for v in ast.walk(c)))
                            negative+=int(raises or label in ('assertFalse','assertIsNone') or isinstance(node,ast.Assert) and isinstance(node.test,ast.UnaryOp) and isinstance(node.test.op,ast.Not))
            continue
        sources[key] = rel.as_posix()
        for statement in tree.body:
            if not isinstance(statement, (ast.Assign, ast.AnnAssign)):
                continue
            for lhs in (statement.targets if isinstance(statement,ast.Assign) else [statement.target]):
                if not isinstance(lhs,ast.Name) or lhs.id not in contracts:
                    continue
                try:
                    actual=ast.literal_eval(statement.value)
                except (ValueError, TypeError, SyntaxError, RecursionError):
                    continue
                for origin, number, expected in contracts[lhs.id]:
                    if type(actual) is int and expected!=actual:
                        discrepancies.append([rel.as_posix(),statement.lineno,lhs.id,actual,origin,number,expected])
        graph[key] = set()
        for node in ast.walk(tree):
            if isinstance(node,ast.Import): targets = [a.name for a in node.names]
            elif isinstance(node,ast.ImportFrom):
                base = key.split('.') if name=='__init__.py' else key.split('.')[:-1]
                prefix = base[:max(0,len(base)-node.level+1)] if node.level else []
                targets = ['.'.join(prefix+[x]) for x in ([node.module] if node.module else [a.name for a in node.names])]
                if node.module:
                    locations.setdefault((key,None),[]).extend((targets[0],node.lineno,a.name) for a in node.names)
            else:continue
            for target in targets:
                graph[key].add(target)
                locations[key,target]=node.lineno
                for owner, banned in rules:
                    if (target==banned or target.startswith(banned+'.')) and owner not in key.lower().split('.'):
                        violations.append([rel.as_posix(),node.lineno,target,owner])
        identifiers = tokens(tree)
        for pattern,tip in [
            (r'\b(casefold|casefolded)\b','Check Unicode collisions, display spelling and first occurrence order.'),
            (r'\b(revision|revisions|rev)\b','Check numeric ordering, tied revisions and tombstones against the adapter contract.'),
            (r'\b(sqlite3|sqlite|executemany)\b','Check actual affected rows under ignored writes, custom row factories and outer transaction rollback.'),
            (r'\b(json|jsonl|jsondecoder)\b','Check invalid nested values, nonfinite constants and preservation of legacy data.'),
            (r'\b(yield|iter|iterable|iterator|one-shot|single-pass)\b','Exercise empty, singleton and final items with a one-shot iterator.'),
            (r'\b(path|paths|pathlib|dirname|basename)\b','Check empty normalization, root paths and trailing separators.')]:
            spec_match=re.search(pattern,spec_text,re.I)
            if spec_match:
                hints.setdefault(tip,['SPEC.md',spec_text.count(chr(10),0,spec_match.start())+1])
            line = min((n for word,n in identifiers.items() if re.fullmatch(pattern,word)), default=None)
            if line is not None:
                hints.setdefault(tip, [rel.as_posix(),line])
# Resolve explicit submodule aliases only when the module actually exists.
for key in sorted(graph):
    for parent, line, alias in list(locations.get((key,None),[])):
        target=parent+'.'+alias
        if target in graph:
            graph[key].add(target)
            locations[key,target]=line

# Trace disallowed imports backwards, stopping at the declared boundary.
reverse={k:set() for k in graph}
for module,deps in graph.items():
    for dep in deps & graph.keys():
        reverse[dep].add(module)
for owner,banned in rules:
    def outside(module):
        return owner not in module.lower().split('.')
    queue=[(k,[k]) for k in sorted(graph) if outside(k) and any(
        t==banned or t.startswith(banned+'.') for t in graph[k])]
    seen={k for k,_ in queue}
    for module,chain in queue:
        for parent in sorted(reverse[module]-seen):
            if outside(parent):
                seen.add(parent)
                violations.append([sources[parent],locations[parent,module],banned,owner,[parent]+chain])
                queue.append((parent,[parent]+chain))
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
if partial:
    hints.clear()
status = 'unassessed' if not count else 'no_tests' if not tests else 'smoke_only' if not assertions else 'assertions_observed'
print(json.dumps(dict(status=status,partial=partial,test_functions=tests,assertions=assertions,
    trivial_assertions=trivial,eligible_assertions=eligible,boundary_checks=boundary,negative_checks=negative,
    gaps=[key for key,n in [('behavior',eligible),('boundary',boundary),('negative',negative)] if not n],
    check_sources=hints,test_sources=test_sources[:20],
    implementation=discrepancies[:50],
    cycle_edges=[[[sources[a],locations[a,b],b] for a,b in zip(c,c[1:])] for c in cycles[:50]],
    layer=violations[:50],cycle=cycles[:50],suggested_checks=sorted(hints)[:4])))
