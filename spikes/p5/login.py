# GET /api/user of the converted sample. The expected answers are by reading the
# sample, its test_authentication.py and the documentation of FastAPI, Starlette
# and PyJWT, NOT by running Python. The key is made up for one run.
import base64, hashlib, hmac, json, os, sys, time, urllib.error, urllib.request

base, key = sys.argv[1], os.environ["SPIKE_KEY"]
failed = 0


def enc(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def token(claims, secret=None, alg="HS256"):
    head = enc(json.dumps({"typ": "JWT", "alg": alg}).encode())
    signed = head + "." + enc(json.dumps(claims).encode())
    if alg == "none":
        return signed + "."
    mac = hmac.new((secret or key).encode(), signed.encode(), hashlib.sha256)
    return signed + "." + enc(mac.digest())


def ask(name, header, status, detail=None):
    global failed
    request = urllib.request.Request(base + "/api/user")
    if header is not None:
        request.add_header("Authorization", header)
    try:
        with urllib.request.urlopen(request, timeout=20) as answer:
            code, body = answer.status, answer.read().decode()
    except urllib.error.HTTPError as error:
        code, body = error.code, error.read().decode()
    ok = code == status
    if ok and detail:
        ok = json.loads(body) == {"errors": [detail]}
    print("ok  " if ok else "FAIL", "login", name, code, body[:100])
    failed += not ok
    return body


later, earlier = int(time.time()) + 3600, int(time.time()) - 5
good = {"username": "ann ü", "exp": later, "sub": "access"}
prefix = "unsupported authorization type"
bad = "could not validate credentials"
none = "authentication required"

body = ask("right token", "Token " + token(good), 200)
try:
    user = json.loads(body)["user"]
    made = user.pop("token")
    head, claims, signature = made.split(".")
    claims = json.loads(base64.urlsafe_b64decode(claims + "=="))
    want = {"username": "ann ü", "email": "ann@example.test", "bio": "hi", "image": None}
    assert user == want, user
    assert made == token(claims) or signature == enc(
        hmac.new(key.encode(), made.rsplit(".", 1)[0].encode(), hashlib.sha256).digest()
    )
    assert sorted(claims) == ["exp", "sub", "username"] and claims["sub"] == "access"
    assert abs(claims["exp"] - time.time() - 7 * 24 * 3600) < 60
    print("ok   login answer and its new token")
    ask("the new token", "Token " + made, 200)
except Exception as error:
    print("FAIL login answer", error)
    failed += 1

ask("no header", None, 403, none)
ask("empty header", "", 403, none)
ask("wrong prefix", "Bearer " + token(good), 403, prefix)
ask("prefix in other case", "token " + token(good), 403, prefix)
ask("two spaces", "Token  " + token(good), 403, prefix)
ask("one part", "Token", 403, prefix)
# HTTP drops the trailing space, so this is one part.
ask("prefix and a space", "Token ", 403, prefix)
ask("expired", "Token " + token(dict(good, exp=earlier)), 403, bad)
ask("other key", "Token " + token(good, secret="another-made-up-key"), 403, bad)
ask("alg none", "Token " + token(good, alg="none"), 403, bad)
ask("alg HS512 named", "Token " + token(good, alg="HS512"), 403, bad)
ask("no signature", "Token " + token(good).rsplit(".", 1)[0] + ".", 403, bad)
ask("not yet valid", "Token " + token(dict(good, nbf=later)), 403, bad)
ask("an audience", "Token " + token(dict(good, aud="x")), 403, bad)
ask("payload without the name", "Token " + token({"exp": later, "sub": "access"}), 403, bad)
ask("name that is a number", "Token " + token(dict(good, username=1)), 403, bad)
ask("no such user", "Token " + token(dict(good, username="nobody")), 403, bad)
ask("name with a quote", "Token " + token(dict(good, username="x' OR '1'='1")), 403, bad)
sys.exit(1 if failed else 0)
