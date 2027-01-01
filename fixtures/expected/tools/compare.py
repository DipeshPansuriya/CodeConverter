#!/usr/bin/env python3
"""Show entries found by only one of two methods. Run: python3 -I compare.py A.json B.json"""
import json, sys
from collections import Counter

def flat(p):
    c = Counter()
    for f in json.load(open(p)):
        c[("file", f["path"])] += 1
        for t in f["types"]:
            c[(t["kind"], f["path"], t["name"], tuple(t.get("primaryConstructor", [])), tuple(t.get("members", [])))] += 1
            for k in ("methods", "constructors"):
                for m in t[k]:
                    c[(k[:-1], f["path"], t["name"], m["name"], tuple(m["params"]))] += 1
        for l in f["localFunctions"]:
            c[("local", f["path"], l["inside"], l["name"], tuple(l["params"]))] += 1
    return c

a, b = flat(sys.argv[1]), flat(sys.argv[2])
for label, only in (("only in A", a - b), ("only in B", b - a)):
    print(label, sum(only.values()))
    for e in sorted(only, key=str): print("  ", e)
for label, c in (("A", a), ("B", b)):
    n = Counter()
    for e, v in c.items(): n[e[0]] += v
    print(label, dict(sorted(n.items())))
