# Row 2966: what the tracker driver sent, answered and left against ../expected/<engine>.txt.
#   python3 -I compare.py <engine> <expected.txt> <dir with NAME.said and NAME.tables> <names file>
import re, sys

engine, expected, folder, names = sys.argv[1:5]
blocks = {}
for chunk in re.split(r'^## ', open(expected).read(), flags=re.M)[1:]:
    blocks[chunk.split('\n', 1)[0]] = chunk.rstrip('\n').split('\n')[1:]
run = open(names).read().split()

GUID = re.compile(r'[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}')

def guids(events, tables):
    seen = {}
    def name(m):
        v = m.group(0).lower()
        if v[8:24] == '-0000-0000-0000-':
            return v
        return seen.setdefault(v, f'<guid{len(seen) + 1}>')
    return [GUID.sub(name, e) for e in events], [GUID.sub(name, t) for t in tables]

def statement(sql, values):
    u = re.match(r'UPDATE "(\w+)" SET (.*) WHERE (.*?)(?: RETURNING 1)?;?$', sql)
    if u:
        cols = [re.findall(r'"(\w+)" = [@$?]\w*', part) for part in (u.group(2), u.group(3))]
        sets = sorted(f'{c}={v}' for c, v in zip(cols[0], values))
        keys = sorted(f'{c}={v}' for c, v in zip(cols[1], values[len(cols[0]):]))
        return f'UPDATE {u.group(1)} ' + ' '.join(sets) + ' WHERE ' + ' '.join(keys)
    d = re.match(r'DELETE FROM "(\w+)" WHERE (.*?);?$', sql)
    if d:
        cols = re.findall(r'"(\w+)" = [@$?]\w*', d.group(2))
        verb, table = 'DELETE', d.group(1)
    else:
        i = re.match(r'INSERT INTO "(\w+)" \((.*?)\)', sql)
        if not i:
            return sql
        verb, table, cols = 'INSERT', i.group(1), re.findall(r'"(\w+)"', i.group(2))
    return f'{verb} {table} ' + ' '.join(sorted(f'{c}={v}' for c, v in zip(cols, values)))

# "order only" (row 2966): the same rows, the same answers and the same statements, but
# inserts of one table inside one transaction go in the ordinal order of a string key,
# where EF sorts by culture. Only tables of ../judge/Model.cs with a string in the key;
# every key value sent by the application (nothing generated); that model has no trigger
# and no hook that could see the order.
TEXT_KEY = {'Code': ['Id'], 'Label': ['Id'], 'Seat': ['Hall', 'Num'], 'ArticleLabel': ['ArticlesId', 'LabelsId']}

def key_of(statement, table):
    values = dict(p.split('=', 1) for p in re.split(r' (?=\w+=)', statement.split(' ', 2)[2]))
    if any(values.get(c, '?') in ('?', 'null') for c in TEXT_KEY[table]):
        return None
    # A quoted value is text (ordinal), anything else a number.
    return [v[1:-1] if v.startswith("'") else int(v) for v in (values[c] for c in TEXT_KEY[table])]

def order_only(we, wt, ge, gt):
    if wt != gt or len(we) != len(ge):
        return False
    at, inside, moved = 0, False, False
    while at < len(we):
        table = we[at].split(' ')[1] if we[at].startswith('INSERT ') else None
        if table not in TEXT_KEY:
            if we[at] != ge[at]:
                return False
            inside = True if we[at] == 'BEGIN' else False if we[at] in ('COMMIT', 'ROLLBACK') else inside
            at += 1
            continue
        end = at
        while end < len(we) and we[end].startswith(f'INSERT {table} '):
            end += 1
        want, got = we[at:end], ge[at:end]
        if want != got:
            if not inside or sorted(want) != sorted(got):
                return False
            keys = [key_of(s, table) for s in got]
            if None in keys or keys != sorted(keys):
                return False
            moved = True
        at = end
    return moved

# "batch rest": EF on PostgreSQL sends the statements of a save in one batch, so those after
# the one that fails run too (and use up generated keys) before the rollback; the converted
# side stops at it. Same rows, same exception, and only that tail is missing.
def batch_rest(we, ge):
    fails = [n for n, e in enumerate(ge) if e.startswith('threw ')]
    if not fails or 'BEGIN' not in ge:
        return False
    head, tail = ge[:fails[0]], ge[fails[0]:]
    extra = len(we) - len(ge)
    return (extra > 0 and we[:len(head)] == head and we[len(head) + extra:] == tail
            and all(e.startswith(('INSERT', 'UPDATE', 'DELETE')) for e in we[len(head):len(head) + extra]))

def ef(lines):
    events, tables, at = [], [], None
    for line in lines:
        if line == ' tables':
            at = 'tables'
        elif at == 'tables':
            tables.append(line)
        elif line.startswith('  threw outside SaveChanges '):
            events.append('threw ' + line.split()[3].rstrip(':'))
        elif re.match(r' \S', line) and 'SaveChanges' in line:
            at = 'save'
        elif at == 'save':
            s = line.strip()
            m = re.match(r's\d+: (.*?)  \[(.*)\]$', s)
            if line.startswith('  tracker after'):
                at = None
            elif m:
                params = dict(p.split('=', 1) for p in re.split(r', (?=@)', m.group(2)) if p)
                order = re.findall(r'@\w+', m.group(1))
                events.append(statement(m.group(1), [params.get(p, '?') for p in order]))
            elif s in ('BEGIN', 'COMMIT'):
                events.append(s)
            elif s.startswith('returned '):
                events.append(s)
            elif s.startswith('threw '):
                events.append(s.split(':')[0])
    return events, tables

def converted(name):
    events, quiet = [], False
    for line in open(f'{folder}/{name}.said').read().split('\n'):
        if line in ('QUIET', 'LOUD'):
            quiet = line == 'QUIET'
        elif quiet or line in ('', 'SAVE', 'ROLLBACK'):
            continue
        elif line.startswith('SQL\t'):
            parts = line.split('\t')
            events.append(statement(parts[1], parts[2:]))
        else:
            events.append(line)
    tables = [t for t in open(f'{folder}/{name}.tables').read().rstrip('\n').split('\n') if t]
    return events, tables

count = {'same': 0, 'order only': 0, 'batch rest': 0, 'different': 0, 'refused': 0, 'not coverable': 0}
group = {}
for name, lines in blocks.items():
    note = ''
    if name not in run:
        verdict = 'not coverable'
    else:
        (we, wt), (ge, gt) = ef(lines), converted(name)
        if name == 'ins-guid-keys-generated-many':
            # EF's file lists only two facts about the order; the keys differ per run.
            keys = [dict(p.split('=', 1) for p in e.split()[2:]) for e in ge if e.startswith('INSERT')]
            sent = [k['Name'] for k in keys]
            facts = (sent == [f"'t{i}'" for i in range(1, 9)], sent == [k['Name'] for k in sorted(keys, key=lambda k: k['Id'].lower())])
            said = tuple(l.rsplit(': ', 1)[1] == 'True' for l in lines if 'order sent equals' in l)
            note = f'order facts (add order, key order): EF {said}, converted {facts}'
            verdict = 'same' if facts == said and len(gt) == len(wt) else 'different'
        else:
            we, wt = guids(we, wt)
            ge, gt = guids(ge, gt)
            sent = [e for e in ge if e.startswith(('INSERT', 'UPDATE', 'DELETE'))]
            refused = not sent and 'threw DbUpdateException' in ge
            if we == ge and wt == gt:
                verdict = 'same'
            elif order_only(we, wt, ge, gt):
                verdict = 'order only'
                note = f'EF {we} | converted {ge}'
            elif engine == 'postgres' and wt == gt and batch_rest(we, ge):
                verdict = 'batch rest'
                note = f'EF {we} | converted {ge}'
            elif refused:
                verdict = 'refused'
                note = 'EF: ' + ', '.join(e for e in we if e.startswith(('returned', 'threw')))
            else:
                verdict = 'different'
                note = ('rows same; ' if wt == gt else 'ROWS DIFFER; ') + f'EF {we} | converted {ge}'
                if wt != gt:
                    note += f' | EF rows {wt} | converted rows {gt}'
    count[verdict] += 1
    group.setdefault(name.split('-')[0], {k: 0 for k in count})[verdict] += 1
    if verdict != 'not coverable':
        print(f'{engine} {name}: {verdict}' + (f' -- {note}' if note and verdict != 'same' else ''))
for g, c in group.items():
    print(f'{engine} group {g}: ' + ', '.join(f'{k} {v}' for k, v in c.items()))
print(f'{engine}: {len(blocks)} cases, ' + ', '.join(f'{k} {v}' for k, v in count.items()))
