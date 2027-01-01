"""Asks both sides the same and compares. argv: the probe binary, the judge dll."""

import base64
import hashlib
import hmac
import json
import os
import re
import secrets
import struct
import subprocess
import sys
import time

KEY = os.urandom(48)
OLD = secrets.token_hex(24)
B64 = lambda raw: base64.b64encode(raw).decode()


def side(command, extra):
    env = {**os.environ, **extra}
    child = subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def ask(**what):
        child.stdin.write(json.dumps(what) + "\n")
        child.stdin.flush()
        return json.loads(child.stdout.readline())

    ask.child = child
    return ask


rust_env = {"Jwt__SigningKey": B64(KEY)}
rust = side([sys.argv[1], "probe"], {**rust_env, "PasswordHasher__LegacyKey": OLD})
bare = side([sys.argv[1], "probe"], rust_env)
net = side(["dotnet", sys.argv[2]], {"JUDGE_KEY": B64(KEY), "JUDGE_OLD": OLD})

# group -> [same, different, more lenient, stricter]
totals = {}


def count(group, ours, theirs, label, lenient=False, stricter=False):
    row = totals.setdefault(group, [0, 0, 0, 0])
    if ours == theirs:
        row[0] += 1
        return
    row[2 if lenient else 3 if stricter else 1] += 1
    if sum(row[1:]) <= 6:
        print(f"  {group}: {label}: rust={ours!r} net={theirs!r}")


def url(raw):
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def part(token, at):
    text = token.split(".")[at]
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def signed(payload, key=KEY, header='{"alg":"HS256","typ":"JWT"}'):
    head = url(header.encode()) + "." + url(payload.encode())
    return head + "." + url(hmac.new(key, head.encode(), hashlib.sha256).digest())


UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")


def shape(made, group):
    """What a written token says, without the values that differ by nature."""
    body = json.loads(part(made["token"], 1))
    low, high = made["before"] // 1000, made["after"] // 1000
    in_time = all(low <= body[n] <= high for n in ("iat", "nbf")) and low <= body["exp"] - 300 <= high
    edges[group].add((body["nbf"] - body["iat"], body["exp"] - body["nbf"]))
    types = [(n, type(v).__name__) for n, v in body.items()]
    fixed = {n: v for n, v in body.items() if n not in ("jti", "iat", "nbf", "exp")}
    return part(made["token"], 0), types, fixed, bool(UUID.match(body["jti"])), in_time


def both_read(group, token, label, now=None):
    theirs = net(op="read", token=token)
    ours = rust(op="read", token=token, now=now or theirs["now"])
    a = sorted(map(tuple, ours.get("claims") or []))
    b = sorted(map(tuple, theirs.get("claims") or []))
    count(group, (ours["ok"], a), (theirs["ok"], b), label,
          lenient=ours["ok"] and not theirs["ok"], stricter=theirs["ok"] and not ours["ok"])
    return theirs["ok"]


edges = {"rust": set(), "net": set()}
ids = [1, 2, 7, 42, 1000000, 2147483647]
jtis = set()
for id in ids:
    r, n = rust(op="make", id=id), net(op="make", id=id)
    count("written token", shape(r, "rust"), shape(n, "net"), id)
    both_read("made by Rust, read by both", r["token"], id)
    both_read("made by .NET, read by both", n["token"], id)
    count("made by Rust, .NET accepts", True, net(op="read", token=r["token"])["ok"], id)
    count("made by .NET, Rust accepts", rust(op="read", token=n["token"])["ok"], True, id)
for id in [0, -1, -2147483648]:
    count("no token for a bad id", rust(op="make", id=id).get("error"), net(op="make", id=id).get("error"), id)

# Writing around second edges: both say the same three times.
for i in range(150):
    time.sleep(max(0.0, (0.999 - time.time() % 1.0) % 1.0 - 0.0005) if i % 3 == 0 else 0.0)
    r, n = rust(op="make", id=1), net(op="make", id=1)
    count("written at second edges", shape(r, "rust"), shape(n, "net"), i)
    jtis.add(json.loads(part(r["token"], 1))["jti"])
count("jti never repeats", len(jtis), 150, "jti")


def payload(**change):
    now = int(time.time())
    body = {"conduit_token_version": "2", "sub": "user:1", "jti": "a", "iat": now, "nbf": now,
            "exp": now + 300, "iss": "issuer", "aud": "audience"}
    body.update(change)
    return json.dumps({k: v for k, v in body.items() if v is not None}, separators=(",", ":"))


# Reading around second edges, at three places inside a second.
for at in (0.02, 0.5, 0.97):
    for claim in ("exp", "nbf"):
        for k in (-2, -1, 0, 1, 2):
            time.sleep((at - time.time() % 1.0) % 1.0)
            second = int(time.time())
            change = {claim: second + k}
            both_read("clock around second edges", signed(payload(**change)), f"{claim}{k:+} at {at}")

good = signed(payload())
head, body, sign = good.split(".")
bad = {
    "other key": signed(payload(), key=os.urandom(48)),
    "changed signature": head + "." + body + "." + ("A" if sign[0] != "A" else "B") + sign[1:],
    "cut signature": good[:-3],
    "no signature": head + "." + body + ".",
    "alg none": url(b'{"alg":"none","typ":"JWT"}') + "." + body + ".",
    "issuer": signed(payload(iss="other")),
    "audience": signed(payload(aud="other")),
    "no issuer": signed(payload(iss=None)),
    "no audience": signed(payload(aud=None)),
    "no exp": signed(payload(exp=None)),
    "two parts": head + "." + body,
    "empty": "",
}
for label, token in bad.items():
    both_read("changed tokens", token, label)

words = {
    "plain": "Passw0rd!",
    "empty": "",
    "non-ascii": "pässwörd-पासवर्ड-密码-🔑",
    "quotes": "a\"b'c\\d`e",
    "very long": "x" * 100000,
    "spaces": "  lead and trail  ",
    "nul": "a\0b",
    "composed": "caf\u00e9",
    "decomposed": "cafe\u0301",
    "newline": "a\r\nb",
}


def check(group, word, stored, salt, label):
    what = dict(op="verify", word=word, hash=B64(stored), salt=B64(salt))
    ours, theirs = rust(**what), net(**what)
    a, b = ours.get("result", "refused:" + ours.get("error", "")), theirs.get("result", "refused:" + theirs.get("error", ""))
    took = lambda x: x.startswith("Success")
    count(group, a, b, label, lenient=took(a) and not took(b), stricter=took(b) and not took(a))
    return b


def layout(stored):
    prf, rounds, salt = struct.unpack(">III", stored[1:13])
    return len(stored), stored[0], prf, rounds, salt, len(stored) - 13 - salt


made = {}
salts = []
for label, word in words.items():
    ours = base64.b64decode(rust(op="hash", word=word)["hash"])
    theirs = base64.b64decode(net(op="hash", word=word)["hash"])
    made[label] = theirs
    salts.append(ours[13:29])
    count("layout of a new value", layout(ours), layout(theirs), label)
    count("Rust hash, .NET verifies", "Success",
          net(op="verify", word=word, hash=B64(ours), salt="")["result"], label)
    count(".NET hash, Rust verifies",
          rust(op="verify", word=word, hash=B64(theirs), salt="").get("result"), "Success", label)
    check("wrong password", word + "x", ours, b"", label)
    check("wrong password", word + "x", theirs, b"", label)
count("salts never repeat", len(set(salts)), len(words), "salt")
check("wrong password", words["composed"], made["decomposed"], b"", "other form of the letter")
check("wrong password", words["spaces"].strip(), made["spaces"], b"", "trimmed")

good = made["plain"]
for at in list(range(0, 14)) + [20, 28, 29, 45, len(good) - 1]:
    for flip in (1, 0x80):
        changed = bytearray(good)
        changed[at] ^= flip
        check("changed byte", "Passw0rd!", bytes(changed), b"", f"byte {at} ^ {flip}")
for length in range(0, len(good)):
    check("truncated", "Passw0rd!", good[:length], b"", length)


def v3(word, prf, rounds, salt_len=16, sub_len=32, marker=1):
    name = {0: "sha1", 1: "sha256", 2: "sha512"}[prf]
    salt = os.urandom(salt_len)
    sub = hashlib.pbkdf2_hmac(name, word.encode(), salt, rounds, sub_len) if sub_len else b""
    return bytes([marker]) + struct.pack(">III", prf, rounds, salt_len) + salt + sub


forged = {
    "sha1": v3("pw", 0, 1000), "sha256": v3("pw", 1, 210000), "fewer rounds": v3("pw", 2, 1000),
    "more rounds": v3("pw", 2, 220000), "one round": v3("pw", 2, 1), "salt 15": v3("pw", 2, 1000, 15),
    "salt 64": v3("pw", 2, 1000, 64), "salt 0": v3("pw", 2, 1000, 0), "key 15": v3("pw", 2, 1000, 16, 15),
    "key 16": v3("pw", 2, 1000, 16, 16), "key 1024": v3("pw", 2, 1000, 16, 1024),
    "key 1025": v3("pw", 2, 1000, 16, 1025), "marker 2": v3("pw", 2, 1000, marker=2),
    "prf 3": b"\x01" + struct.pack(">III", 3, 1000, 16) + bytes(48),
    "rounds 0": b"\x01" + struct.pack(">III", 2, 0, 16) + bytes(48),
    "rounds 2^31": b"\x01" + struct.pack(">III", 2, 2**31, 16) + bytes(48),
    "salt 2^32-1": b"\x01" + struct.pack(">III", 2, 1000, 2**32 - 1) + bytes(48),
    "version 2": b"\x00" + (s := os.urandom(16)) + hashlib.pbkdf2_hmac("sha1", b"pw", s, 1000, 32),
    "version 2 short": b"\x00" + os.urandom(47),
    "zeros": bytes(61), "noise": os.urandom(61), "one byte": b"\x01",
}
for label, stored in forged.items():
    check("forged and older values", "pw", stored, b"", label)

# Old rows: 64 bytes beside 16 bytes of salt.
for label, word in words.items():
    salt = os.urandom(16)
    stored = hmac.new(OLD.encode(), word.encode() + salt, hashlib.sha512).digest()
    check("old rows", word, stored, salt, label)
    check("old rows", word + "x", stored, salt, label + " wrong")
    check("old rows", word, bytes([stored[0] ^ 1]) + stored[1:], salt, label + " changed hash")
    check("old rows", word, stored, bytes([salt[0] ^ 1]) + salt[1:], label + " changed salt")
    for cut, spice in ((stored[:63], salt), (stored + b"\0", salt), (stored, salt[:15]), (stored, salt + b"\0"), (stored, b"")):
        check("old rows", word, cut, spice, f"{label} {len(cut)}/{len(spice)}")

# Without the key: an old row is refused with the reason, never judged.
salt = os.urandom(16)
stored = hmac.new(OLD.encode(), b"pw" + salt, hashlib.sha512).digest()
for word in ("pw", "wrong"):
    got = bare(op="verify", word=word, hash=B64(stored), salt=B64(salt))
    count("old row, key not set: refused", got.get("error"), "PasswordHasher:LegacyKey is not set", word)
got = bare(op="verify", word="Passw0rd!", hash=B64(made["plain"]), salt="")
count("new row, key not set", got.get("result"), "Success", "new row")

for p in (rust, bare, net):
    p.child.stdin.close()
    p.child.wait(timeout=30)
print(f"{'group':34} same diff lenient stricter")
for group, row in totals.items():
    print(f"{group:34} {row[0]:4} {row[1]:4} {row[2]:7} {row[3]:8}")
print("all", [sum(r[i] for r in totals.values()) for i in range(4)])
print("(nbf-iat, exp-nbf) seen:", {k: sorted(v) for k, v in edges.items()})
