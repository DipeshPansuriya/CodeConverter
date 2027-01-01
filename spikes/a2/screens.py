# Row 3050: one line per screen of look/screens.jsonl.
import json

for line in open('look/screens.jsonl'):
    if not line.startswith('{'):
        print(line.strip())
        continue
    d = json.loads(line)
    errors = [e for e in d['errors'] if 'Content Security' not in e]
    print(d['name'], d['url'], '|', d['text'][:90], '| not converted', d['notConverted'], '| errors', errors[:2])
