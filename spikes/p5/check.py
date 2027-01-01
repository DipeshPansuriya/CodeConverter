# The expected answers: by reading the sources and the sample's own test_tags.py,
# not by running Python. Run with `python3 -I`; it reads only what the server answered.
import json, sys, urllib.error, urllib.request

base, address, expected = sys.argv[1], sys.argv[2], sys.argv[3]
status, unordered = sys.argv[4], sys.argv[5:] == ["unordered"]
try:
    with urllib.request.urlopen(base + address, timeout=20) as answer:
        code, body = answer.status, answer.read().decode()
except urllib.error.HTTPError as error:
    code, body = error.code, error.read().decode()
ok = code == int(status)
if expected:
    got = json.loads(body) if ok or body.startswith("{") else body
    want = json.loads(expected)
    if unordered and ok:
        got = {key: sorted(value) for key, value in got.items()}
        want = {key: sorted(value) for key, value in want.items()}
    ok = ok and got == want
print(("ok  " if ok else "FAIL"), address, code, body[:120])
sys.exit(0 if ok else 1)
