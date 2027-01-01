"""Row 3025, set "users": the same requests to RealWorld's own user handlers (host/) and to
the converted app; status, body (a token by its claims) and the Persons rows are compared.
Usage: users.py APP_BINARY HOST_DLL RUN_DIR <sqlite|postgres|sqlserver>; the server's address
is in B2W_BASIS. Keys and passwords are made here and never printed. RW_ONLY: a case name part."""
import base64, hashlib, hmac, http.client, json, os, re, secrets, subprocess, sys, time

APP, HOST, RUN, ENGINE = sys.argv[1:5]
BASIS = os.environ["B2W_BASIS"]
KEY = secrets.token_bytes(48)
OLD_KEY = "realworld"  # the constant of PasswordHasher.cs, which the new app takes as a setting
SECRETS = []
USED = {}  # label -> password, to say what a stored hash verifies
processes = []


def word(label, value=None):
    USED[label] = value if value is not None else "Aa1-" + secrets.token_urlsafe(18)
    if value is None:
        SECRETS.append(USED[label])
    return USED[label]


A, B, O, L, V, H, N, S = (word(x) for x in "ABOLVHNS")
UNI = word("uni", "pässwörd-€-\U0001F511-" + secrets.token_hex(4))
LONG = word("long", "x" * 100000)
EIGHT = word("eight", "8chars!!")
SPACED = word("spaced", "  spaced password  ")


def v3(secret_word, prf=2, iterations=210_000):
    name = ["sha1", "sha256", "sha512"][prf]
    salt = secrets.token_bytes(16)
    head = b"\x01" + prf.to_bytes(4, "big") + iterations.to_bytes(4, "big") + (16).to_bytes(4, "big")
    return head + salt + hashlib.pbkdf2_hmac(name, secret_word.encode(), salt, iterations, 32)


def v2(secret_word):
    salt = secrets.token_bytes(16)
    return b"\x00" + salt + hashlib.pbkdf2_hmac("sha1", secret_word.encode(), salt, 1000, 32)


def start(command, env):
    log = open(os.path.join(RUN, f"server{len(processes)}.log"), "w+")
    p = subprocess.Popen(command, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=RUN)
    processes.append(p)
    for _ in range(600):
        found = re.search(r"Listening on http://127\.0\.0\.1:(\d+)", open(log.name).read())
        if found:
            return int(found.group(1)), log.name
        if p.poll() is not None:
            break
        time.sleep(0.05)
    raise SystemExit(f"{command[0]} did not start:\n{open(log.name).read()[-2000:]}")


db_process = subprocess.Popen(["dotnet", HOST, "db", ENGINE, BASIS], stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, text=True)


def ask(**command):
    db_process.stdin.write(json.dumps(command) + "\n")
    db_process.stdin.flush()
    said = json.loads(db_process.stdout.readline())
    if "error" in said:
        raise SystemExit(f"db: {command.get('sql', command['op'])}: {said['error']}")
    return said


def sql(db, query, *args):
    values = [{"hex": a.hex()} if isinstance(a, bytes) else a for a in args]
    return ask(op="sql", db=db, sql=query, args=values).get("rows", [])


SELECT = 'SELECT "PersonId","Username","Email","Bio","Image","Hash","Salt" FROM "Persons" ORDER BY "PersonId"'
INSERT = ('INSERT INTO "Persons"("PersonId","Username","Email","Bio","Image","Hash","Salt") '
          "VALUES(@p0,@p1,@p2,@p3,@p4,@p5,@p6)")


def raw_rows(db):
    return [[bytes.fromhex(v["hex"]) if isinstance(v, dict) else v for v in r] for r in sql(db, SELECT)]


def put(db, rows):
    sql(db, 'DELETE FROM "Persons"')
    for r in rows:
        sql(db, ('SET IDENTITY_INSERT "Persons" ON; ' if ENGINE == "sqlserver" else "") + INSERT, *r)
    if ENGINE == "sqlserver":
        sql(db, """DBCC CHECKIDENT('Persons', RESEED, 20)""")
    elif ENGINE == "sqlite":
        sql(db, "UPDATE sqlite_sequence SET seq=20 WHERE name='Persons'")
    else:
        sql(db, """SELECT setval(pg_get_serial_sequence('"Persons"','PersonId'), 20)""")


ask(op="create", db="cs")
ask(op="create", db="rs")
made = lambda w: bytes.fromhex(ask(op="hash", password=w)["hex"])
salt = secrets.token_bytes(16)
SEED = [
    [1, "ann", "ann@x.test", "a bio", "http://x.test/a.png", made(A), b""],
    [2, "bob", "bob@x.test", None, None, made(B), b""],
    [3, "old", "old@x.test", None, None, hmac.new(OLD_KEY.encode(), O.encode() + salt, hashlib.sha512).digest(), salt],
    [4, "low", "low@x.test", None, None, v3(L, iterations=10_000), b""],
    [5, "two", "two@x.test", None, None, v2(V), b""],
    [6, "none", "none@x.test", None, None, b"", b""],
    [7, "junk", "junk@x.test", None, None, b"\x01" + secrets.token_bytes(60), b""],
    [8, "odd", "odd@x.test", None, None, secrets.token_bytes(64), b""],
    [9, "sha", "sha@x.test", None, None, v3(H, prf=0), b""],
    [10, "more", "more@x.test", None, None, v3(N, iterations=300_000), b""],
    [11, "uni", "Üni@x.test", None, None, made(UNI), b""],
    [12, "long", "long@x.test", None, None, made(LONG), b""],
    [13, "spaced", "spaced@x.test", None, None, made(SPACED), b""],
]
KEPT = {bytes(r[5]): r[1] for r in SEED if r[5]}


def stored(value):
    """A stored hash by what it is, since a new one is salted."""
    if value in KEPT:
        return "kept:" + KEPT[value]
    if len(value) > 13 and value[0] == 1:
        prf, rounds, size = (int.from_bytes(value[i:i + 4], "big") for i in (1, 5, 9))
        given, key = value[13:13 + size], value[13 + size:]
        name = {0: "sha1", 1: "sha256", 2: "sha512"}.get(prf)
        found = [k for k, w in USED.items()
                 if name and hmac.compare_digest(key, hashlib.pbkdf2_hmac(name, w.encode(), given, rounds, len(key)))]
        return f"new v3 prf={prf} rounds={rounds} salt={size} key={len(key)} of={','.join(found) or '?'}"
    return f"other len={len(value)}"


def table(db):
    return [r[:5] + [stored(r[5]), r[6].hex() if r[0] != 3 or r[6] != salt else "seed-salt"] for r in raw_rows(db)]


def encode(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def mint(person, key=KEY, **changed):
    now = int(time.time())
    claims = {"conduit_token_version": "2", "sub": f"user:{person}", "jti": secrets.token_hex(8), "iat": now,
              "nbf": now, "exp": now + 3600, "iss": "issuer", "aud": "audience", **changed}
    head = encode(json.dumps({"alg": "HS256", "typ": "JWT"}).encode())
    body = encode(json.dumps(claims).encode())
    return f"{head}.{body}.{encode(hmac.new(key, f'{head}.{body}'.encode(), hashlib.sha256).digest())}"


def token_seen(token):
    """A token by its claims: signature checked, the made values by their kind."""
    try:
        head, body, mark = token.split(".")
        claims = json.loads(base64.urlsafe_b64decode(body + "=" * (-len(body) % 4)))
        head_said = json.loads(base64.urlsafe_b64decode(head + "=" * (-len(head) % 4)))
    except (ValueError, AttributeError):
        return f"not a token: {token!r}"
    good = encode(hmac.new(KEY, f"{head}.{body}".encode(), hashlib.sha256).digest())
    now = time.time()
    seen = {k: v for k, v in claims.items() if k not in ("jti", "iat", "nbf", "exp")}
    seen["head"] = head_said
    seen["signed"] = hmac.compare_digest(good, mark)
    seen["jti"] = bool(re.fullmatch(r"[0-9a-fA-F-]{32,36}", str(claims.get("jti"))))
    for k in ("iat", "nbf", "exp"):
        seen[k + " type"] = type(claims.get(k)).__name__
    seen["iat now"] = abs(claims.get("iat", 0) - now) < 120
    seen["nbf near iat"] = abs(claims.get("nbf", 0) - claims.get("iat", 0)) <= 2
    seen["life"] = round((claims.get("exp", 0) - claims.get("nbf", 0)) / 60)
    return seen


PORTS, LOGS, TOKENS = {}, {}, {}


def send(side, method, path, body=None, auth=None, kind="application/json"):
    c = http.client.HTTPConnection("127.0.0.1", PORTS[side], timeout=90)
    headers = {}
    if kind:
        headers["Content-Type"] = kind
    if auth is not None:
        if isinstance(auth, int):
            auth = "Token " + mint(auth)
        elif auth.startswith("issued"):
            # the token of the last answer of this side, or of the other one
            auth = "Token " + TOKENS[side if auth == "issued" else {"cs": "rs", "rs": "cs"}[side]]
        headers["Authorization"] = auth
    data = body.encode() if isinstance(body, str) else None if body is None else json.dumps(body).encode()
    c.request(method, path, data, headers)
    r = c.getresponse()
    text = r.read().decode(errors="replace")
    media = (r.getheader("Content-Type") or "").split(";")[0]
    c.close()
    try:
        said = json.loads(text)
    except ValueError:
        said = text[:300]
    if isinstance(said, dict):
        said.pop("traceId", None)
        user = said.get("user")
        if isinstance(user, dict) and user.get("token"):
            TOKENS[side] = user["token"]
            user["token"] = token_seen(user["token"])
    return [r.status, media, said]


# ---- the cases -------------------------------------------------------------------------
def login(mail=None, pw=None, **more):
    user = {k: v for k, v in (("email", mail), ("password", pw)) if v is not None}
    return ("POST", "/api/users/login", {"user": {**user, **more}})


def raw_login(body, kind="application/json"):
    return ("POST", "/api/users/login", body, None, kind)


def register(name="new", mail="new@x.test", pw=A, **more):
    return ("POST", "/api/users", {"user": {"username": name, "email": mail, "password": pw, **more}})


def raw_register(body):
    return ("POST", "/api/users", body)


def edit(person=1, **fields):
    return ("PUT", "/api/user", {"user": fields}, person)


def raw_edit(body, person=1):
    return ("PUT", "/api/user", body, person)


me = lambda person=1: ("GET", "/api/user", None, person)
SWAP = "swap"
CASES = {}


def case(name, *steps):
    assert name not in CASES, name
    CASES[name] = steps


J = json.dumps
# login
for label, mail, pw in [("right", "ann@x.test", A), ("wrong", "ann@x.test", B), ("unknown", "nobody@x.test", A),
                        ("mail-case", "ANN@x.test", A), ("mail-space", " ann@x.test", A), ("unicode", "Üni@x.test", UNI),
                        ("unicode-case", "üni@x.test", UNI), ("long", "long@x.test", LONG), ("long-wrong", "long@x.test", LONG + "y"),
                        ("spaced", "spaced@x.test", SPACED), ("spaced-trimmed", "spaced@x.test", SPACED.strip()),
                        ("empty-hash", "none@x.test", A), ("junk-hash", "junk@x.test", A), ("odd-hash", "odd@x.test", A),
                        ("empty-mail", "", A), ("bad-mail", "annx.test", A), ("at-first", "@x.test", A), ("at-last", "ann@", A),
                        ("two-at", "a@@x", A), ("short-mail", "a@b", A), ("blank-mail", "   ", A), ("nul-mail", "a\u0000@x.test", A),
                        ("long-mail", "a" * 400 + "@x.test", A), ("empty-password", "ann@x.test", ""),
                        ("blank-password", "ann@x.test", "   "), ("nbsp-password", "ann@x.test", "\u00a0\u2003")]:
    case("login-" + label, login(mail, pw))
for label, mail, pw, wrong in [("old", "old@x.test", O, A), ("low-rounds", "low@x.test", L, A), ("v2", "two@x.test", V, A),
                               ("sha1", "sha@x.test", H, A), ("more-rounds", "more@x.test", N, A)]:
    case(f"login-{label}-wrong", login(mail, wrong))
    case(f"login-{label}", login(mail, pw), login(mail, pw), login(mail, wrong), SWAP, login(mail, pw), login(mail, wrong))
case("login-no-mail", login(None, A))
case("login-no-password", login("ann@x.test"))
case("login-both-missing", login())
case("login-null-mail", raw_login('{"user":{"email":null,"password":"x"}}'))
case("login-null-password", raw_login('{"user":{"email":"ann@x.test","password":null}}'))
for label, body in [("user-null", '{"user":null}'), ("user-missing", "{}"), ("body-null", "null"), ("body-empty", ""),
                    ("body-array", "[]"), ("user-text", '{"user":"x"}'), ("user-array", '{"user":[]}'), ("broken", '{"user":'),
                    ("number-password", '{"user":{"email":"ann@x.test","password":12345678}}'),
                    ("bool-mail", '{"user":{"email":true,"password":"x"}}'),
                    ("trailing-comma", '{"user":{"email":"ann@x.test","password":"x",}}'),
                    ("comment", '{"user":{"email":"ann@x.test","password":"x"}} // c'),
                    ("twice-password", J({"user": {"email": "ann@x.test", "password": "no"}})[:-2] + ',"password":' + J(A) + "}}"),
                    ("twice-user", '{"user":null,"user":' + J({"email": "ann@x.test", "password": A}) + "}"),
                    ("upper-names", J({"User": {"Email": "ann@x.test", "PASSWORD": A}})),
                    ("extra", J({"user": {"email": "ann@x.test", "password": A, "personId": 2, "hash": "AAAA"}, "x": 1})),
                    ("lone-surrogate", '{"user":{"email":"ann@x.test","password":"\\ud800"}}')]:
    case("login-" + label, raw_login(body))
case("login-no-content-type", raw_login(J({"user": {"email": "ann@x.test", "password": A}}), None))
case("login-text-content-type", raw_login(J({"user": {"email": "ann@x.test", "password": A}}), "text/plain"))

# registration, and the new hash taken by the other side
case("reg-right", register(), login("new@x.test", A), login("new@x.test", B), SWAP, login("new@x.test", A), login("new@x.test", B),
     me(21))
case("reg-unicode", register("Zoë \U0001F600", "zoë@x.test", UNI), SWAP, login("zoë@x.test", UNI), login("zoë@x.test", A))
case("reg-long-password", register(pw=LONG), SWAP, login("new@x.test", LONG), login("new@x.test", LONG[:-1]))
case("reg-spaced-password", register(pw=SPACED), SWAP, login("new@x.test", SPACED), login("new@x.test", SPACED.strip()))
case("reg-issued-token", register(), ("GET", "/api/user", None, "issued"), ("GET", "/api/user", None, "issued-other"))
case("reg-taken-name", register("ann", "n@x.test"))
case("reg-taken-mail", register("n", "ann@x.test"))
case("reg-taken-both", register("ann", "ann@x.test"))
case("reg-other-case", register("ANN", "ANN@x.test"))
case("reg-unicode-case", register("üNI", "üni@x.test"))
case("reg-normal-form", register("Zoe\u0308", "a@x.test"), register("Zo\u00eb", "b@x.test"))
case("reg-trailing-space", register("ann ", "ann@x.test "))
for label, fields in [("no-name", dict(name=None)), ("empty-name", dict(name="")), ("blank-name", dict(name="  \t")),
                      ("nbsp-name", dict(name="\u00a0\u2003")), ("zwsp-name", dict(name="\u200b")), ("nel-name", dict(name="\u0085")),
                      ("fs-name", dict(name="\u001c")), ("mvs-name", dict(name="\u180e")), ("bom-name", dict(name="\ufeff")),
                      ("nul-name", dict(name="a\u0000b")), ("name-256", dict(name="n" * 256)), ("name-257", dict(name="n" * 257)),
                      ("name-128-pairs", dict(name="\U0001F600" * 128)), ("name-129-pairs", dict(name="\U0001F600" * 129)),
                      ("name-huge", dict(name="n" * 100000)), ("no-mail", dict(mail=None)), ("empty-mail", dict(mail="")),
                      ("bad-mail", dict(mail="nomail")), ("mail-320", dict(mail="m" * 313 + "@x.test")),
                      ("mail-321", dict(mail="m" * 314 + "@x.test")), ("mail-pairs", dict(mail="\U0001F600" * 158 + "@x.test")),
                      ("at-first", dict(mail="@x")), ("at-last", dict(mail="x@")), ("mail-newline", dict(mail="a@b\nc")),
                      ("no-password", dict(pw=None)), ("empty-password", dict(pw="")), ("blank-password", dict(pw=" " * 9)),
                      ("password-7", dict(pw="7chars!")), ("password-8", dict(pw=EIGHT)),
                      ("password-4-pairs", dict(pw="\U0001F511" * 4)), ("password-3-pairs", dict(pw="\U0001F511" * 3))]:
    case("reg-" + label, register(**{"name": "new", "mail": "new@x.test", "pw": A, **fields}))
for label, body in [("user-null", '{"user":null}'), ("user-missing", "{}"), ("body-null", "null"), ("body-empty", ""),
                    ("all-null", '{"user":{"username":null,"email":null,"password":null}}'), ("user-empty", '{"user":{}}'),
                    ("extra", J({"user": {"username": "new", "email": "new@x.test", "password": A, "personId": 999, "bio": "b",
                                          "image": "i", "hash": "AAAA", "salt": "BBBB", "token": "t", "following": True}})),
                    ("twice-name", J({"user": {"email": "new@x.test", "password": A, "username": "ann"}})[:-2] + ',"username":"new"}}'),
                    ("upper-names", J({"USER": {"UserName": "new", "Email": "new@x.test", "Password": A}})),
                    ("lone-surrogate", '{"user":{"username":"\\ud800","email":"new@x.test","password":"12345678"}}')]:
    case("reg-" + label, raw_register(body))

# one's own user
for label, fields in [("name", dict(username="renamed")), ("mail", dict(email="renamed@x.test")), ("password", dict(password=B)),
                      ("bio", dict(bio="new bio")), ("image", dict(image="http://x.test/n.png")), ("nothing", {}),
                      ("own-name", dict(username="ann")), ("own-mail", dict(email="ann@x.test")),
                      ("name-case", dict(username="ANN")), ("mail-case", dict(email="ANN@x.test")),
                      ("taken-name", dict(username="bob")), ("taken-mail", dict(email="bob@x.test")),
                      ("taken-both", dict(username="bob", email="bob@x.test")),
                      ("new-name-taken-mail", dict(username="renamed", email="bob@x.test")),
                      ("empty-bio", dict(bio="", image="")), ("null-bio", dict(bio=None, image=None)),
                      ("blank-bio", dict(bio=" ", image=" ")), ("long-bio", dict(bio="b" * 200000, image="i" * 200000)),
                      ("unicode-bio", dict(bio="é \U0001F600 \"q\" <s> \u2028", image="ü")), ("nul-bio", dict(bio="a\u0000b")),
                      ("null-name", dict(username=None)), ("empty-name", dict(username="")), ("blank-name", dict(username="  ")),
                      ("long-name", dict(username="n" * 257)), ("name-129-pairs", dict(username="\U0001F600" * 129)),
                      ("null-mail", dict(email=None)), ("empty-mail", dict(email="")), ("bad-mail", dict(email="nomail")),
                      ("long-mail", dict(email="m" * 314 + "@x.test")),
                      ("null-password", dict(password=None)), ("empty-password", dict(password="")),
                      ("blank-password", dict(password=" " * 9)), ("short-password", dict(password="short7!")),
                      ("extra", dict(personId=2, hash="AAAA", salt="BBBB", token="x", following=True, bio="mine")),
                      ("all", dict(username="renamed", email="renamed@x.test", password=B, bio="b", image="i")),
                      ("all-bad", dict(username="", email="x", password="1"))]:
    case("edit-" + label, edit(**fields), me())
for label, body in [("user-null", '{"user":null}'), ("user-missing", "{}"), ("body-null", "null"), ("body-empty", ""),
                    ("user-text", '{"user":"x"}'), ("number-bio", '{"user":{"bio":5}}'),
                    ("twice-bio", '{"user":{"bio":"one","bio":null}}'), ("upper-names", '{"User":{"Bio":"upper"}}'),
                    ("set-flags", '{"user":{"usernameSet":true,"passwordSet":true,"UsernameSet":true}}')]:
    case("edit-" + label, raw_edit(body))
case("edit-password-then-login", edit(password=B), login("ann@x.test", A), login("ann@x.test", B), SWAP,
     login("ann@x.test", B), login("ann@x.test", A))
case("edit-password-of-old", edit(3, password=B), login("old@x.test", O), login("old@x.test", B), SWAP, login("old@x.test", B))
case("edit-old-without-password", edit(3, bio="b"), SWAP, login("old@x.test", O), login("old@x.test", A))
case("edit-token-of-no-one", ("PUT", "/api/user", {"user": {"bio": "x"}}, 99))
case("edit-no-token", ("PUT", "/api/user", {"user": {"bio": "x"}}))
case("edit-bad-token", ("PUT", "/api/user", {"user": {"bio": "x"}}, "Token abc"))
case("edit-bearer", ("PUT", "/api/user", {"user": {"bio": "x"}}, "Bearer " + mint(2)))
case("edit-foreign-key", ("PUT", "/api/user", {"user": {"bio": "x"}}, "Token " + mint(1, secrets.token_bytes(48))))
case("edit-expired", ("PUT", "/api/user", {"user": {"bio": "x"}}, "Token " + mint(1, exp=int(time.time()) - 5)))
case("edit-old-version", ("PUT", "/api/user", {"user": {"bio": "x"}}, "Token " + mint(1, conduit_token_version="1")))
case("edit-other-person", edit(2, bio="bob's"), me(2), me(1))


# Somebody else takes the name or mail between the check and the write.
def rival(column, value, when):
    other = "Email" if column == "Username" else "Username"
    insert = (f'INSERT INTO "Persons"("{column}","{other}","Hash","Salt") '
              f"VALUES('{value}','rival@x.test',{{empty}},{{empty}});")
    if ENGINE == "sqlite":
        return [f'CREATE TRIGGER zz_fault BEFORE {when} ON "Persons" BEGIN {insert.format(empty="x\'\'")} END']
    return [f"CREATE FUNCTION zz_fault() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN IF pg_trigger_depth() = 1 THEN "
            f"{insert.format(empty=chr(39) * 2)} END IF; RETURN NEW; END $f$",
            f'CREATE TRIGGER zz_fault BEFORE {when} ON "Persons" FOR EACH ROW EXECUTE FUNCTION zz_fault()']


for label, column, value, when, step in [
        ("reg-rival-name", "Username", "new", "INSERT", register()),
        ("reg-rival-mail", "Email", "new@x.test", "INSERT", register()),
        ("edit-rival-name", "Username", "renamed", "UPDATE", edit(username="renamed")),
        ("edit-rival-mail", "Email", "renamed@x.test", "UPDATE", edit(email="renamed@x.test"))]:
    # SQL Server has no trigger that runs before the write, and EF cannot save to a table
    # with any trigger it was not told of: these four are not run there.
    if ENGINE == "sqlserver":
        continue
    case(label, ("sql", rival(column, value, when)), step)
for label, when, step in [("reg-write-fails", "INSERT", register()), ("edit-write-fails", "UPDATE", edit(bio="x")),
                          ("login-rehash-fails", "UPDATE", login("old@x.test", O))]:
    if ENGINE == "sqlserver":
        # A check that no new or changed row passes; the rows there already are not looked at.
        fault = ['ALTER TABLE "Persons" WITH NOCHECK ADD CONSTRAINT zz_fault CHECK (1 = 0)']
    elif ENGINE == "sqlite":
        fault = [f"CREATE TRIGGER zz_fault AFTER {when} ON \"Persons\" BEGIN SELECT RAISE(ABORT, 'planted'); END"]
    else:
        fault = ["CREATE FUNCTION zz_fault() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN RAISE EXCEPTION 'planted'; END $f$",
                 f'CREATE TRIGGER zz_fault AFTER {when} ON "Persons" FOR EACH ROW EXECUTE FUNCTION zz_fault()']
    case(label, ("sql", fault), step)

DROP = (["DROP TRIGGER IF EXISTS zz_fault"] if ENGINE == "sqlite"
        else ['ALTER TABLE "Persons" DROP CONSTRAINT IF EXISTS zz_fault'] if ENGINE == "sqlserver"
        else ['DROP TRIGGER IF EXISTS zz_fault ON "Persons"', "DROP FUNCTION IF EXISTS zz_fault()"])


# What is left different, each a refusal of the new app: the request reader is the converted
# one for every address, not of these handlers.
UNREAD = [422, "application/json", {"errors": {"$": ["The request body could not be read."],
                                               "command": ["The command field is required."]}}]


def known(cs, rs):
    if rs != UNREAD:
        return None
    if cs[0] == 422 and isinstance(cs[2], dict) and "command" in cs[2].get("errors", {}):
        return "the text of the 422 for a body that cannot be read"
    if cs[0] in (200, 201):
        return "a field written twice is refused; the C# takes the last"
    return None


def run():
    env = {"PATH": os.environ.get("PATH", ""), "TZ": "UTC", "HOME": os.environ.get("HOME", ""),
           "DOTNET_CLI_TELEMETRY_OPTOUT": "1", "Jwt__SigningKey": base64.b64encode(KEY).decode()}
    address = (lambda db: f"Data Source={RUN}/{db}.db") if ENGINE == "sqlite" else (lambda db: f"{BASIS};Database={db}")
    PORTS["cs"], LOGS["cs"] = start(["dotnet", HOST, "serve", ENGINE, address("cs")], env)
    PORTS["rs"], LOGS["rs"] = start([APP], {**env, "ADDR": "127.0.0.1:0", "PasswordHasher__LegacyKey": OLD_KEY,
                                            "ConnectionStrings__Conduit": address("rs")})
    only = os.environ.get("RW_ONLY", "")
    count, different, left, statuses = 0, [], {}, []
    for name, steps in CASES.items():
        if only not in name:
            continue
        count += 1
        for db in ("cs", "rs"):
            for q in DROP:
                sql(db, q)
            put(db, SEED)
        TOKENS.clear()
        said = []
        for n, step in enumerate(steps):
            if step == SWAP:
                rows = {db: raw_rows(db) for db in ("cs", "rs")}
                put("cs", rows["rs"])
                put("rs", rows["cs"])
                continue
            if step[0] == "sql":
                for db in ("cs", "rs"):
                    for q in step[1]:
                        sql(db, q)
                continue
            before = table("rs")
            answers = {side: send(side, *step) for side in ("cs", "rs")}
            rows = {side: table(side) for side in ("cs", "rs")}
            statuses.append(f"{name}\t{n}\t{answers['cs'][0]}\t{answers['rs'][0]}\t{'changed' if rows['rs'] != before else '-'}")
            why = answers["cs"] != answers["rs"] and known(answers["cs"], answers["rs"])
            if why and rows["rs"] == before:
                left.setdefault(why, []).append(name)
                break
            if answers["cs"] != answers["rs"]:
                said.append((n, "answer", answers["cs"], answers["rs"]))
            if rows["cs"] != rows["rs"]:
                c, r = rows["cs"], rows["rs"]
                said.append((n, "rows", [x for x in c if x not in r], [x for x in r if x not in c]))
        if said:
            different.append(name)
            for n, what, c, r in said:
                print(f"{ENGINE} users {name} step {n} {what}:\n    C#        {json.dumps(c)[:400]}\n    converted {json.dumps(r)[:400]}")
    # A new app set up without the old key: the C# has it in its source, so it needs none.
    if only in "login-old-no-legacy-key":
        name = "login-old-no-legacy-key"
        count += 1
        # Row 3025, A3: with an old password form the app asks for the key at start,
        # so it never answers half of its logins.
        stopped = subprocess.run([APP], env={**env, "ADDR": "127.0.0.1:0", "ConnectionStrings__Conduit": address("rs")},
                                 capture_output=True, text=True, timeout=30)
        if stopped.returncode != 0 and "PasswordHasher:LegacyKey" in stopped.stdout + stopped.stderr:
            left["without PasswordHasher:LegacyKey the new app does not start (the C# has the key in its source)"] = [name]
        else:
            different.append(name)
            print(f"{ENGINE} users {name}: exit {stopped.returncode}")
    held = SECRETS + [base64.b64encode(KEY).decode()]
    log = "".join(open(os.path.join(RUN, f"server{n}.log")).read() for n in range(1, len(processes)))
    leaked = any(k in log for k in held) or "eyJ" in log
    open(os.path.join(RUN, "statuses.tsv"), "w").write("\n".join(statuses) + "\n")
    for why, names in left.items():
        print(f"{ENGINE} users known different ({len(names)}), {why}: {' '.join(names)}")
    counted = sum(len(v) for v in left.values())
    print(f"{ENGINE} users: {count} cases, same {count - len(different) - counted}, known different {counted}, different {len(different)}; "
          f"log of the converted app {'HOLDS a password, key or token' if leaked else 'clean'}")
    print("different: " + (" ".join(different) or "none"))
    return 1 if different or leaked else 0


try:
    code = run()
finally:
    for p in processes:
        p.terminate()
    db_process.stdin.close()
    for p in processes + [db_process]:
        p.wait(20)
sys.exit(code)
