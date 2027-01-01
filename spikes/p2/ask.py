# The same requests to the Python sample and to the converted app. The answer of
# Python is the expected one: nothing here was written from reading the source.
import base64, hashlib, hmac, http.client, json, os, re, sys, time, urllib.parse

python, rust, phase = sys.argv[1], sys.argv[2], sys.argv[3]
key = os.environ["SPIKE_KEY"]
HEADERS = ["content-type", "content-length", "allow", "location", "www-authenticate",
           "access-control-allow-origin", "access-control-allow-credentials",
           "access-control-allow-methods", "vary"]
count = {}
failed = 0


def enc(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def dec(text):
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def sign(head, claims, secret=None):
    signed = head + "." + claims
    return signed + "." + enc(hmac.new((secret or key).encode(), signed.encode(), hashlib.sha256).digest())


def token(claims, secret=None, alg="HS256", head=None):
    head = enc(json.dumps(head or {"typ": "JWT", "alg": alg}).encode())
    body = enc(claims if isinstance(claims, bytes) else json.dumps(claims).encode())
    return head + "." + body + "." if alg == "none" else sign(head, body, secret)


def ask(base, method, path, headers, data=None):
    host = urllib.parse.urlsplit(base)
    link = http.client.HTTPConnection(host.hostname, host.port, timeout=30)
    link.putrequest(method, path, skip_accept_encoding=True)
    for name, value in headers:
        link.putheader(name, value)
    if data is not None:
        link.putheader("Content-Length", str(len(data)))
    link.endheaders(data)
    answer = link.getresponse()
    body = answer.read()
    got = {name: ", ".join(answer.headers.get_all(name)) for name in HEADERS if answer.headers.get_all(name)}
    link.close()
    return answer.status, body, got


def made(body):
    """The new token of an answer, and the answer without it."""
    try:
        new = json.loads(body)["user"]["token"]
    except Exception:
        return None, body
    return new, body.replace(new.encode(), b"<token>")


def claims_of(new):
    head, body, signature = new.split(".")
    assert sign(head, body) == new, "signature"
    return dec(head), json.loads(dec(body)), list(json.loads(dec(body)))


def same_token(one, other):
    (h1, c1, k1), (h2, c2, k2) = claims_of(one), claims_of(other)
    assert h1 == h2, ("token header", h1, h2)
    assert k1 == k2, ("claim names and order", k1, k2)
    assert abs(c1.pop("exp") - c2.pop("exp")) <= 2, "exp"
    assert c1 == c2, ("claims", c1, c2)
    b1, b2 = (dec(t.split(".")[1]) for t in (one, other))
    assert re.sub(rb'"exp":\d+', b"", b1) == re.sub(rb'"exp":\d+', b"", b2), ("claim bytes", b1, b2)


def classify(p, r, group):
    """same; closed (501); stricter (refused where Python answers or fails);
    nocors (only the CORS headers are missing); or DIFF, to be looked at."""
    if p == r:
        return "same"
    if r[0] == 501:
        return "closed"
    if r[0] in (403, 404, 405) and (p[0] < 400 or p[0] == 500):
        return "stricter"
    cors = {k: v for k, v in p[2].items() if not k.startswith("access-control-")}
    if (p[0], p[1], cors) == r:
        return "nocors"
    return "DIFF"


def case(group, name, method="GET", path="/api/user", headers=(), auth=None, data=None):
    global failed
    headers = list(headers) + ([("Authorization", auth)] if auth is not None else [])
    p, r = ask(python, method, path, headers, data), ask(rust, method, path, headers, data)
    pt, p1 = made(p[1])
    rt, r1 = made(r[1])
    note = ""
    if pt and rt:
        try:
            same_token(pt, rt)
        except AssertionError as error:
            note = "token: %s" % (error,)
        p, r = (p[0], p1, p[2]), (r[0], r1, r[2])
    kind = "DIFF" if note else classify(p, r, group)
    count.setdefault(group, {}).setdefault(kind, []).append(name)
    if kind != "same":
        print("%-6s %s | %s: python %s %r %s | rust %s %r %s %s" % (
            kind, group, name, p[0], p[1][:120], p[2], r[0], r[1][:120], r[2], note))
    failed += kind == "DIFF"
    return pt, rt


def common(group, path):
    for method in ["HEAD", "POST", "PUT", "DELETE", "PATCH", "OPTIONS", "TRACE", "FOO"]:
        case(group, "method " + method, method, path)
    case(group, "slash at the end", path=path + "/")
    case(group, "query", path=path + "?a=1&a=%ff")
    case(group, "origin", headers=[("Origin", "http://example.test")])  if group == "/api/user" else \
        case(group, "origin", path=path, headers=[("Origin", "http://example.test")])
    case(group, "preflight", "OPTIONS", path, [("Origin", "http://example.test"),
         ("Access-Control-Request-Method", "GET"), ("Access-Control-Request-Headers", "authorization")])


if phase in ("empty", "unicode", "many"):
    case("/api/tags", phase, path="/api/tags")
if phase == "empty":
    common("/api/tags", "/api/tags")
    for path in ["/", "/api", "/api/", "/nope", "/api/nope", "/api/tags/x", "/API/tags", "//api/tags",
                 "/api//tags", "/api/%74ags", "/api/tags%2F", "/api/./tags", "/docs", "/openapi.json"]:
        case("unknown address", path, path=path)

if phase == "login":
    now = int(time.time())
    later, earlier = now + 3600, now - 5
    good = {"username": "ann ü", "exp": later, "sub": "access"}
    t = token(good)
    group = "/api/user"

    def auth(name, value):
        return case(group, name, auth=value)

    def claims(name, **change):
        value = dict(good, **change)
        return auth(name, "Token " + token({k: v for k, v in value.items() if v != "gone"}))

    pt, rt = auth("right token", "Token " + t)
    # The new token of each app, asked of both.
    for name, new in [("token signed by python", pt), ("token signed by rust", rt)]:
        if new:
            auth(name, "Token " + new)
        else:
            print("DIFF  ", group, "|", name, ": no token made")
            failed += 1
    for user in ["bo", "", "bad mail", "15", "True"]:
        claims("user " + repr(user), username=user)
    case(group, "no header")
    for name, value in [
        ("empty header", ""), ("spaces only", "   "), ("wrong prefix", "Bearer " + t),
        ("prefix in other case", "token " + t), ("two spaces", "Token  " + t), ("one part", "Token"),
        ("prefix and a space", "Token "), ("space after", "Token " + t + " "), ("space before", " Token " + t),
        ("tab for space", "Token\t" + t), ("tab after", "Token " + t + "\t"), ("only the token", t),
        ("three parts", "Token a b"), ("not a token", "Token abc"), ("two dots only", "Token .."),
        ("four parts of token", "Token " + t + ".x"), ("latin-1 byte", "Token \xe9" + t),
        ("no-break space", "Token\xa0" + t), ("padded signature", "Token " + t + "="),
        ("padding too long", "Token " + t + "===="), ("junk in signature", "Token " + t + "!"),
        ("signature one short", "Token " + t[:-1]), ("last letter of signature", "Token " + t[:-1] + chr(ord(t[-1]) ^ 1)),
    ]:
        auth(name, value)
    case(group, "header name in other case", headers=[("aUtHoRiZaTiOn", "Token " + t)])
    case(group, "two headers, good first", headers=[("Authorization", "Token " + t), ("Authorization", "Token x")])
    case(group, "two headers, bad first", headers=[("Authorization", "Token x"), ("Authorization", "Token " + t)])
    case(group, "two headers, empty first", headers=[("Authorization", ""), ("Authorization", "Token " + t)])

    head, body, signature = t.split(".")
    pad = lambda s: s + "=" * (-len(s) % 4)
    auth("all parts padded", "Token " + sign(pad(head), pad(body)))
    auth("junk in header part", "Token " + sign(head + "!!!!", body))
    auth("junk in payload part", "Token " + sign(head, body + "!!!!"))
    auth("plus and slash in signature", "Token " + t.replace("-", "+").replace("_", "/"))
    auth("expired", "Token " + token(dict(good, exp=earlier)))
    claims("exp now", exp=now)
    claims("no exp", exp="gone")
    claims("exp null", exp=None)
    claims("exp text", exp=str(later))
    claims("exp text with spaces", exp=" %d " % later)
    claims("exp text with underscore", exp="1_" + str(later))
    claims("exp text decimal", exp="%d.5" % later)
    claims("exp fraction", exp=later + 0.5)
    claims("exp huge", exp=10 ** 30)
    claims("exp true", exp=True)
    claims("exp list", exp=[later])
    auth("exp infinity", "Token " + token(b'{"username":"ann \\u00fc","sub":"access","exp":Infinity}'))
    auth("exp 1e400", "Token " + token(b'{"username":"ann \\u00fc","sub":"access","exp":1e400}'))
    claims("nbf in the future", nbf=later)
    claims("nbf in the past", nbf=earlier)
    claims("nbf null", nbf=None)
    claims("iat in the future", iat=later)
    claims("iat text", iat="x")
    claims("iat null", iat=None)
    claims("iat list", iat=[1])
    claims("aud present", aud="x")
    claims("aud empty text", aud="")
    claims("aud empty list", aud=[])
    claims("aud null", aud=None)
    claims("aud zero", aud=0)
    claims("aud false", aud=False)
    claims("aud object", aud={})
    claims("an issuer", iss="x")
    claims("jti and more", jti=1, other={"a": [1]})
    claims("no sub", sub="gone")
    claims("other sub", sub="refresh")
    claims("sub number", sub=1)
    claims("no name", username="gone")
    claims("name null", username=None)
    claims("name number", username=15)
    claims("name true", username=True)
    claims("name list", username=["bo"])
    claims("no such user", username="nobody")
    claims("name with a quote", username="x' OR '1'='1")
    claims("name with a zero byte", username="a\x00b")
    claims("name with a lone surrogate", username="\ud800")
    claims("name in other case", username="BO")
    claims("name with space after", username="bo ")
    auth("name twice, last wins", "Token " + token(
        b'{"username":"nobody","username":"bo","exp":%d,"sub":"access"}' % later))
    auth("payload is a list", "Token " + token(b"[1]"))
    auth("payload is not json", "Token " + token(b"{"))
    auth("payload with bytes before", "Token " + token(b"\xef\xbb\xbf" + json.dumps(good).encode()))
    auth("payload in utf-16", "Token " + token(json.dumps(good).encode("utf-16")))
    auth("payload with NaN", "Token " + token(b'{"username":"bo","sub":"access","x":NaN,"exp":%d}' % later))
    auth("other key", "Token " + token(good, secret="another-made-up-key"))
    for alg in ["none", "None", "HS512", "HS384", "RS256", "hs256"]:
        auth("alg " + alg, "Token " + token(good, alg=alg))
    auth("no signature", "Token " + t.rsplit(".", 1)[0] + ".")
    for name, extra in [("no typ", {}), ("other typ", {"typ": "x"}), ("kid text", {"kid": "1"}),
                        ("kid number", {"kid": 1}), ("kid null", {"kid": None}), ("b64 false", {"b64": False}),
                        ("b64 true", {"b64": True}), ("b64 zero", {"b64": 0}), ("crit", {"crit": ["x"]}),
                        ("jwk", {"jwk": {}})]:
        auth("header " + name, "Token " + token(good, head=dict({"alg": "HS256"}, **extra)))
    auth("header without alg", "Token " + token(good, head={"typ": "JWT"}))
    common(group, "/api/user")
    # Wrong inputs. No open address of the converted sample takes one.
    json_type = [("Content-Type", "application/json")]
    for name, data in [("no body", b""), ("empty object", b"{}"), ("not json", b"{"),
                       ("wrong types", b'{"user":{"email":1,"password":[]}}'),
                       ("bad mail", b'{"user":{"email":"x","password":"y"}}')]:
        case("wrong input", "login " + name, "POST", "/api/users/login", json_type, data=data)
    for query in ["limit=x", "limit=0&offset=-1", "limit=1.5"]:
        case("wrong input", query, path="/api/articles?" + query)

for group, kinds in count.items():
    print("%s %s: %s" % (phase, group, ", ".join("%s %d" % (k, len(v)) for k, v in sorted(kinds.items()))))
sys.exit(1 if failed else 0)
