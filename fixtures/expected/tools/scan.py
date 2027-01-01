#!/usr/bin/env python3
"""Method B: text-only C# declaration scanner (no C# parser). Run: python3 -I scan.py ROOT"""
import json, os, re, sys

TOKEN = re.compile(r'''
   (?P<skip>\s+|//[^\n]*|/\*.*?\*/|^[ \t]*\#[^\n]*)
 | (?P<str>\$*"""(?:.|\n)*?"""|(?:\$@|@\$|@)"(?:""|[^"])*"|\$?"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])+')
 | (?P<tok>=>|\?\?=|\?\?|\?\.|==|!=|<=|>=|&&|\|\||::|\+\+|--|[-+*/%&|^]=|@?[A-Za-z_]\w*|\d[\w.]*|.)
''', re.S | re.M | re.X)
TYPE_KW = {"class", "interface", "enum", "record", "struct"}
NOT_NAMES = {"if", "for", "foreach", "while", "switch", "catch", "using", "lock", "when", "fixed", "new",
             "return", "throw", "await", "nameof", "typeof", "default", "sizeof", "base", "this", "checked", "unchecked"}
MODS = {"this", "ref", "out", "in", "params", "readonly", "scoped"}
OPEN, CLOSE = {"(": ")", "[": "]", "{": "}"}, {")", "]", "}"}

def tokens(text):
    return ['""' if m.lastgroup == "str" else m.group() for m in TOKEN.finditer(text) if m.lastgroup != "skip"]

def match(t, i):
    """index of the bracket closing t[i]"""
    depth = 0
    for j in range(i, len(t)):
        if t[j] in OPEN: depth += 1
        elif t[j] in CLOSE:
            depth -= 1
            if depth == 0: return j
    raise ValueError("unbalanced")

def split_commas(t):
    out, cur, depth = [], [], 0
    for x in t:
        if x in OPEN or x == "<": depth += 1
        elif x in CLOSE or x == ">": depth -= 1
        if x == "," and depth == 0: out.append(cur); cur = []
        else: cur.append(x)
    if cur: out.append(cur)
    return out

def param_types(t):
    res = []
    for p in split_commas(t):
        while p and p[0] == "[": p = p[match(p, 0) + 1:]
        if "=" in p: p = p[:p.index("=")]
        p = [x for x in p if x not in MODS]
        res.append("".join(p[:-1]))
    return res

def name_before(t, i):
    """t[i] is '('. Return (name, index of name) allowing Name<T,U>(."""
    j = i - 1
    if j >= 0 and t[j] == ">":
        depth = 0
        while j >= 0:
            depth += (t[j] == ">") - (t[j] == "<")
            j -= 1
            if depth == 0: break
    if j < 0 or not re.match(r"@?[A-Za-z_]", t[j]): return None, j
    return t[j], j

def local_functions(t):
    found = []
    for i, x in enumerate(t):
        if x != "(": continue
        name, j = name_before(t, i)
        if not name or name in NOT_NAMES or j < 1: continue
        prev = t[j - 1]
        # a return type sits before the name: identifier, or closing > ] ?
        if not (prev in (">", "]", "?") or (re.match(r"@?[A-Za-z_]", prev) and prev not in NOT_NAMES)): continue
        k = match(t, i) + 1
        if k < len(t) and (t[k] in ("{", "=>") or t[k] == "where"):
            found.append({"name": name, "params": param_types(t[i + 1:k - 1])})
    return found

def type_header(seg):
    """seg = tokens of a declaration header. Return (kind, name, index) if it declares a type."""
    i = 0
    while i < len(seg):
        x = seg[i]
        if x in ("[", "("): i = match(seg, i) + 1; continue
        if x == "delegate": return ("delegate", None, i)
        if x in TYPE_KW and (i == 0 or seg[i - 1] not in (":", ",", "where")):
            k, kind = i + 1, x
            if x == "record" and seg[k] in ("class", "struct"):
                kind = "record struct" if seg[k] == "struct" else "record"; k += 1
            return (kind, seg[k], k)
        i += 1
    return None

def walk(t, outer, owner, out, locals_):
    """t = tokens inside a namespace or type body; owner = dict of the enclosing type or None."""
    i = 0
    while i < len(t):
        # read one member header up to ; { => at bracket depth 0
        j, eq = i, False
        while j < len(t) and t[j] not in (";", "{", "=>"):
            if t[j] in ("(", "["): j = match(t, j) + 1; continue
            eq = eq or (t[j] == "=" and "operator" not in t[i:j])
            j += 1
        seg = t[i:j]
        end = t[j] if j < len(t) else ";"
        th = type_header(seg)
        if "namespace" in seg[:1]:
            if end == "{":
                k = match(t, j); walk(t[j + 1:k], outer, None, out, locals_); i = k + 1
            else: i = j + 1
            continue
        if th and th[0] == "delegate":
            p = next(n for n, x in enumerate(seg) if x == "(")
            out.append({"name": outer + name_before(seg, p)[0], "kind": "delegate", "methods": [], "constructors": []})
            i = j + 1; continue
        if th:
            kind, name, k = th
            ty = {"name": outer + name, "kind": kind, "methods": [], "constructors": []}
            if kind.startswith("record") or kind in ("class", "struct"):
                after = seg[k + 1:]
                if after[:1] == ["<"]:
                    after = after[after.index(">") + 1:]
                if after[:1] == ["("]:
                    ty["primaryConstructor"] = param_types(after[1:match(after, 0)])
            out.append(ty)
            if end == "{":
                e = match(t, j)
                if kind == "enum":
                    ty["members"] = [next(x for n, x in enumerate(m) if x != "[" and m[:n].count("[") == m[:n].count("]"))
                                     for m in split_commas(t[j + 1:e])]
                else: walk(t[j + 1:e], ty["name"] + ".", ty, out, locals_)
                i = e + 1
            else: i = j + 1
            continue
        # member of a type
        member, p = None, None
        if owner is not None:
            n = 0
            while n < len(seg):
                if seg[n] == "[": n = match(seg, n) + 1; continue
                if seg[n] == "=" and "operator" not in seg[:n]: break
                if seg[n] == "(":
                    name, at = name_before(seg, n)
                    if "operator" in seg[:n]:
                        member, p = "operator " + seg[seg.index("operator") + 1], n; break
                    if name and name not in NOT_NAMES:
                        member, p = name, n; break
                    n = match(seg, n) + 1; continue   # tuple type
                n += 1
        body, nxt = [], j + 1
        if end == "{":
            e = match(t, j); body = t[j + 1:e]; nxt = e + 1
            if member is None and nxt < len(t) and t[nxt] == "=":   # property initialiser
                while t[nxt] != ";": nxt = match(t, nxt) + 1 if t[nxt] in OPEN else nxt + 1
                nxt += 1
        elif end == "=>" or (end == ";" and eq):
            e = j
            while e < len(t) and t[e] != ";": e = match(t, e) + 1 if t[e] in OPEN else e + 1
            body = t[j:e]; nxt = e + 1
        if member:
            entry = {"name": member, "params": param_types(seg[p + 1:match(seg, p)])}
            if member == owner["name"].split(".")[-1]: owner["constructors"].append(entry)
            else: owner["methods"].append(entry)
            for lf in local_functions(["{"] + body): locals_.append(dict(lf, inside=owner["name"] + "." + member))
        i = nxt

def main(root):
    files = []
    for d, dirs, names in os.walk(root):
        dirs[:] = sorted(x for x in dirs if x not in ("bin", "obj", ".git"))
        for n in sorted(names):
            if not n.endswith(".cs"): continue
            path = os.path.join(d, n)
            t = tokens(open(path, encoding="utf-8-sig").read())
            while t[:1] == ["using"] or t[:2] == ["global", "using"]:
                t = t[t.index(";") + 1:]
            types, locals_ = [], []
            walk(t, "", None, types, locals_)
            # top-level statements: local functions outside any type
            if not any(x in TYPE_KW or x == "namespace" for x in t):
                locals_ += [dict(lf, inside="<top-level>") for lf in local_functions(t)]
            files.append({"path": os.path.relpath(path, root), "types": types, "localFunctions": locals_})
    files.sort(key=lambda f: f["path"])
    json.dump(files, sys.stdout, indent=1)

main(sys.argv[1])
