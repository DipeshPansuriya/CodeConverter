# Row 3067: the kinds of difference over all screens, most frequent first.
#   python3 -I summary.py report.json [lines per category]
import collections
import json
import sys

report = json.load(open(sys.argv[1]))
limit = int(sys.argv[2]) if len(sys.argv) > 2 else 25
for kind in ('dom', 'requests', 'navigation', 'errors'):
    seen = collections.defaultdict(list)
    for name, parts in report.items():
        for line in parts[kind]:
            seen[line[0] + ' ' + line[1:].strip()].append(name)
    print(f'== {kind}: {len(seen)} different lines')
    for line, names in sorted(seen.items(), key=lambda x: -len(x[1]))[:limit]:
        print(f'{len(names):3} {line[:230]}  [{names[0][:45]}]')
