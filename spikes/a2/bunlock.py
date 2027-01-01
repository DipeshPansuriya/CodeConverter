# Row 3067: an npm lock from a project's bun.lock, so that `npm ci` fetches the
# very versions bun.lock names, from the npm registry, checked by their hashes.
# Only what the named roots need.
#   python3 -I bunlock.py <project> <out folder> <root package>...
import json
import pathlib
import re
import sys

project, out, roots = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3:]
# bun.lock is JSON with trailing commas.
lock = json.loads(re.sub(r',(\s*[}\]])', r'\1', (project / 'bun.lock').read_text()))
packages = lock['packages']


def parts(key):
    found, rest = [], key.split('/')
    while rest:
        take = 2 if rest[0].startswith('@') else 1
        found.append('/'.join(rest[:take]))
        rest = rest[take:]
    return found


def find(name, below):
    """As node resolves: the nearest folder above that holds the name."""
    chain = parts(below) if below else []
    while True:
        key = '/'.join(chain + [name])
        if key in packages:
            return key
        if not chain:
            return None
        chain.pop()


own = lock['workspaces']['']
declared = {**own.get('dependencies', {}), **own.get('devDependencies', {})}
keep, todo, missing = {}, [(name, '') for name in roots], []
while todo:
    name, below = todo.pop()
    key = find(name, below)
    if key is None:
        missing.append(f'{name} (for {below or "the project"})')
        continue
    if key in keep:
        continue
    spec, _, meta, integrity = (packages[key] + ['', '', ''])[:4]
    keep[key] = (spec, meta if isinstance(meta, dict) else {}, integrity)
    meta = keep[key][1]
    optional_peers = set(meta.get('optionalPeers', []))
    for group in ('dependencies', 'optionalDependencies', 'peerDependencies'):
        for dependency in meta.get(group, {}):
            if group == 'peerDependencies' and dependency in optional_peers:
                continue
            todo.append((dependency, key))

entries = {}
for key, (spec, meta, integrity) in sorted(keep.items()):
    name, version = spec.rsplit('@', 1)
    if not re.fullmatch(r'\d+\.\d+\.\d+([-+][\w.+-]+)?', version) or not integrity.startswith('sha'):
        sys.exit(f'not a registry version: {spec}')
    entry = {
        'version': version,
        'resolved': f'https://registry.npmjs.org/{name}/-/{name.split("/")[-1]}-{version}.tgz',
        'integrity': integrity,
    }
    for field in ('dependencies', 'optionalDependencies', 'peerDependencies', 'bin', 'os', 'cpu'):
        if field in meta:
            entry[field] = [meta[field]] if field in ('os', 'cpu') and isinstance(meta[field], str) else meta[field]
    if 'optionalPeers' in meta:
        entry['peerDependenciesMeta'] = {p: {'optional': True} for p in meta['optionalPeers']}
    if 'os' in meta or 'cpu' in meta:
        entry['optional'] = True
    if parts(key)[-1] != name:
        entry['name'] = name
    entries['node_modules/' + '/node_modules/'.join(parts(key))] = entry

manifest = {'name': own['name'], 'version': '0.0.0', 'private': True,
            'dependencies': {n: keep[n][0].rsplit('@', 1)[1] for n in roots}}
out.mkdir(parents=True, exist_ok=True)
(out / 'package.json').write_text(json.dumps(manifest, indent=2))
(out / 'package-lock.json').write_text(json.dumps(
    {'name': own['name'], 'version': '0.0.0', 'lockfileVersion': 3, 'requires': True,
     'packages': {'': manifest, **entries}}, indent=2))
print(f'{len(entries)} packages; not in bun.lock: {missing or "none"}; ranges declared: {len(declared)}')
