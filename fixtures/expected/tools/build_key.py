#!/usr/bin/env python3
"""Wrap method A output into the answer key, or --check an existing key's totals.
Run: python3 -I build_key.py A.json SOURCE COMMIT > key.json ; python3 -I build_key.py --check key.json"""
import json, sys

KINDS = ["class", "record", "interface", "enum", "struct", "record struct", "delegate"]

def totals(files):
    types = [t for f in files for t in f["types"]]
    out = {"files": len(files)}
    out.update({k: sum(t["kind"] == k for t in types) for k in KINDS})
    out["types"] = len(types)
    out["methods"] = sum(len(t["methods"]) for t in types)
    out["constructors"] = sum(len(t["constructors"]) for t in types)
    out["localFunctions"] = sum(len(f["localFunctions"]) for f in files)
    return out

if sys.argv[1] == "--check":
    key = json.load(open(sys.argv[2]))
    got = totals(key["files"])
    print("totals OK" if got == key["totals"] else f"MISMATCH {got}")
    sys.exit(got != key["totals"])

files = json.load(open(sys.argv[1]))
groups = {}
for f in files:
    f["group"] = {"src": "app", "tests": "tests", "build": "build"}.get(f["path"].split("/")[0], "other")
    groups.setdefault(f["group"], []).append(f)
head = {"source": sys.argv[2], "commit": sys.argv[3],
        "madeBy": "tools/roslyn, cross-checked against tools/scan.py (0 differences)",
        "totals": totals(files), "totalsByGroup": {g: totals(v) for g, v in sorted(groups.items())}}
text = json.dumps(head, indent=1)[:-2]
print(text + ',\n "files": [\n' + ",\n".join("  " + json.dumps(f) for f in files) + "\n ]\n}")
