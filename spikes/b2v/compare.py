# same / different / more lenient / stricter, per type. More lenient than .NET
# (it is accepted here and not there, or fewer failures) ends with status 1.
import collections, json, sys

cases, dotnet, rust = (open(p, encoding="utf-8").read().split("\n") for p in sys.argv[1:4])
total = collections.Counter()
by_type = collections.defaultdict(collections.Counter)
shown = 0
for case, a, b in zip(cases, dotnet, rust):
    if not case:
        continue
    # What was bound is compared as values: the escapes differ.
    value = lambda s: json.loads(s) if s.startswith("{") else s
    if value(a) == value(b):
        kind = "same"
    else:
        accepted = lambda s: s == "[]"
        fewer = a.startswith("[") and b.startswith("[") and \
            any(e not in json.loads(b) for e in json.loads(a))
        taken = a == "unread" and b.startswith("{")
        if (accepted(b) and not accepted(a)) or fewer or taken:
            kind = "more lenient"
        elif (accepted(a) and not accepted(b)) or b in ("unread", "null reference"):
            kind = "stricter"
        else:
            kind = "different"
        if shown < 12:
            shown += 1
            print(f"{kind}: {case[:200]}\n  .NET {a[:200]}\n  here {b[:200]}")
    total[kind] += 1
    by_type[case.split("\t")[0]][kind] += 1
for name, counts in sorted(by_type.items()):
    print(name, ", ".join(f"{k} {v}" for k, v in sorted(counts.items())))
print(", ".join(f"{k} {total[k]}" for k in ("same", "different", "more lenient", "stricter")))
assert len(dotnet) == len(rust) == len(cases), (len(cases), len(dotnet), len(rust))
sys.exit(1 if total["more lenient"] else 0)
