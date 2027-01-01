"""Row 3025: live checks of login, registration and the change of one's own user in the
converted RealWorld app. Usage: accounts.py APP_BINARY WORK_DIR
Loopback and SQLite only; keys, names and passwords are made here, in the run, and never printed.
Expected answers are read from the C# (Features/Users/{Login,Create,Edit}.cs, User.cs); hashes
follow ASP.NET Core Identity's version 3 layout and the app's own old HMACSHA512 rows."""
import base64, concurrent.futures, hashlib, hmac, http.client, json, os, re, secrets, sqlite3
import subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
APP, WORK = sys.argv[1], sys.argv[2]
DB = os.path.join(WORK, "accounts.db")
LOG = os.path.join(WORK, "accounts.log")
KEY = secrets.token_bytes(48)
OLD_KEY = secrets.token_urlsafe(24)
ITERATIONS = 210_000
SECRETS = [OLD_KEY]
failed, checked = [], 0


def secret(n=18):
    s = secrets.token_urlsafe(n)
    SECRETS.append(s)
    return s


def check(name, ok, said=""):
    global checked
    checked += 1
    if not ok:
        failed.append(name)
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else f"  {said}"))


def dotnet_hash(word, iterations=ITERATIONS):
    salt = secrets.token_bytes(16)
    head = b"\x01" + (2).to_bytes(4, "big") + iterations.to_bytes(4, "big") + (16).to_bytes(4, "big")
    return head + salt + hashlib.pbkdf2_hmac("sha512", word.encode(), salt, iterations, 32)


def verifies(word, stored):
    if len(stored) < 13 or stored[0] != 1:
        return False
    iterations = int.from_bytes(stored[5:9], "big")
    size = int.from_bytes(stored[9:13], "big")
    salt, key = stored[13:13 + size], stored[13 + size:]
    return iterations == ITERATIONS and hmac.compare_digest(
        key, hashlib.pbkdf2_hmac("sha512", word.encode(), salt, iterations, len(key)))


def old_hash(word, salt):
    return hmac.new(OLD_KEY.encode(), word.encode() + salt, hashlib.sha512).digest()


def sql(query, *args):
    with sqlite3.connect(DB) as c:
        rows = c.execute(query, args).fetchall()
    c.close()
    return rows


# what row() says of a name that is not there, so that a check of it fails and does not raise
NOBODY = (None, None, None, None, None, b"", None)


def row(name):
    found = sql('SELECT PersonId,Username,Email,Bio,Image,Hash,Salt FROM Persons WHERE Username=?', name)
    return found[0] if found else NOBODY


def rows():
    return sql('SELECT * FROM Persons ORDER BY PersonId')


def claims(token):
    head, body, mark = token.split(".")
    good = base64.urlsafe_b64encode(
        hmac.new(KEY, f"{head}.{body}".encode(), hashlib.sha256).digest()).rstrip(b"=").decode()
    if not hmac.compare_digest(good, mark):
        return None
    return json.loads(base64.urlsafe_b64decode(body + "=" * (-len(body) % 4)))


def send(method, path, body=None, token=None):
    c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=60)
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = "Token " + token
    c.request(method, path, None if body is None else json.dumps(body), headers)
    r = c.getresponse()
    text = r.read().decode()
    c.close()
    try:
        return r.status, json.loads(text)
    except ValueError:
        return r.status, text


def login(mail, word):
    return send("POST", "/api/users/login", {"user": {"email": mail, "password": word}})


def register(name, mail, word, **more):
    return send("POST", "/api/users", {"user": {"username": name, "email": mail, "password": word, **more}})


def edit(auth, **fields):
    return send("PUT", "/api/user", {"user": fields}, auth)


def user_of(said):
    return said.get("user", {}) if isinstance(said, dict) else {}


def shown(answer, name, mail, bio=None, image=None):
    """The user as the C# shows it, with a token of this person."""
    user = user_of(answer)
    token = user.get("token") or ""
    mine = claims(token) if token.count(".") == 2 else None
    person = row(name)
    return (set(user) == {"username", "email", "bio", "image", "token"}
            and [user["username"], user["email"], user["bio"], user["image"]] == [name, mail, bio, image]
            and mine is not None and person[0] is not None and mine["sub"].endswith(str(person[0])))


if os.path.exists(DB):
    os.remove(DB)
with sqlite3.connect(DB) as c:
    c.executescript(open(os.path.join(HERE, "schema.sql")).read())
c.close()

tag = secrets.token_hex(3)
ana, ben, cid, old = (f"{n}{tag}" for n in ("ana", "ben", "cid", "old"))
mail = {n: f"{n}@example.test" for n in (ana, ben, cid, old)}
word = {n: secret() for n in (ana, ben, cid, old)}
salt = secrets.token_bytes(16)
# A row as .NET wrote it, and a row of the old scheme.
sql('INSERT INTO Persons(Username,Email,Bio,Image,Hash,Salt) VALUES(?,?,?,?,?,?)',
    ben, mail[ben], "bio b", "http://example.test/b.png", dotnet_hash(word[ben]), b"")
sql('INSERT INTO Persons(Username,Email,Bio,Image,Hash,Salt) VALUES(?,?,NULL,NULL,?,?)',
    old, mail[old], old_hash(word[old], salt), salt)

env = {"PATH": os.environ.get("PATH", ""), "ADDR": "127.0.0.1:0",
       "Jwt__SigningKey": base64.b64encode(KEY).decode(), "PasswordHasher__LegacyKey": OLD_KEY,
       "ConnectionStrings__Conduit": f"Data Source={DB}", "TOKIO_WORKER_THREADS": "1"}
process = subprocess.Popen([APP], env=env, stdout=open(LOG, "w"), stderr=subprocess.STDOUT, cwd=WORK)

def port():
    for _ in range(400):
        found = re.search(r"Listening on http://127\.0\.0\.1:(\d+)", open(LOG).read())
        if found:
            return int(found.group(1))
        time.sleep(0.05)
    raise SystemExit("the app did not start: " + open(LOG).read()[-500:])


def timed(call):
    status = call()[0]
    return status, time.monotonic()


try:
    PORT = port()
    refused = {"errors": {"credentials": ["invalid"]}}

    # login
    s, a = login(mail[ben], word[ben])
    check("login: a hash made the .NET way", s == 200 and shown(a, ben, mail[ben], "bio b", "http://example.test/b.png"), s)
    before = rows()
    s1, a1 = login(mail[ben], secret())
    s2, a2 = login("nobody@example.test", secret())
    check("login: wrong password", s1 == 401 and a1 == refused, (s1, a1))
    check("login: unknown mail answers the same", (s2, a2) == (s1, a1), (s2, a2))
    for label, body in [("no password", {"email": mail[ben]}), ("null password", {"email": mail[ben], "password": None}),
                        ("empty password", {"email": mail[ben], "password": ""}), ("no mail", {"password": secret()})]:
        s, a = send("POST", "/api/users/login", {"user": body})
        check(f"login: {label} is 422", s == 422, (s, a))
    s, a = send("POST", "/api/users/login", {})
    check("login: no user is refused", s in (400, 422), s)
    check("login: refusals change no row", rows() == before)
    s, a = login(mail[old], secret())
    check("login: old row, wrong password", s == 401 and a == refused and rows() == before, (s, a))
    s, a = login(mail[old], word[old])
    check("login: old row is accepted", s == 200 and shown(a, old, mail[old]), s)
    now = row(old)
    check("login: old row is hashed again", verifies(word[old], now[5]) and now[6] == b"" and now[1:5] == before[1][1:5])
    s, _ = login(mail[old], word[old])
    check("login: the new hash is accepted and kept", s == 200 and row(old)[5] == now[5], s)
    with concurrent.futures.ThreadPoolExecutor(10) as pool:
        many = list(pool.map(lambda _: login(mail[ben], word[ben])[0], range(10)))
    check("login: ten at once", many == [200] * 10, many)
    with concurrent.futures.ThreadPoolExecutor(61) as pool:
        began = time.monotonic()
        burst = [pool.submit(timed, lambda: login(mail[ben], word[ben])) for _ in range(60)]
        time.sleep(0.2)
        asked = time.monotonic()
        # refused before any database: these wait for the worker thread alone
        outside = [send("GET", "/api/user")[0] for _ in range(20)]
        soon = time.monotonic()
        waiting = sum(1 for f in burst if not f.done())
        # a read of the database also waits for one of the pool's connections, which the
        # logins hold in their transactions: it is answered, not held to a time
        began_read = time.monotonic()
        status, answered = timed(lambda: send("GET", "/api/tags"))
        ended = [f.result() for f in burst]
    # the logins take turns on SQLite, so this is about the time of one hash
    one = (max(t for _, t in ended) - began) / 60
    print(f"     during 60 logins (one {one:.3f} s): 20 requests with no database {soon - asked:.3f} s with "
          f"{waiting} logins still running, a database read {answered - began_read:.3f} s")
    # on the worker thread each of the 20 would wait for the hash in hand: half of one, 10 in all
    check("login: the server answers while many logins hash",
          outside == [401] * 20 and soon - asked < 4 * one and waiting >= 20, (outside[:1], waiting))
    check("login: a plain read answers during many logins, and all are 200",
          status == 200 and [s for s, _ in ended] == [200] * 60, status)

    # registration
    s, a = register(ana, mail[ana], word[ana], personId=999, hash="AAAA", salt="BBBB", token="x")
    made = row(ana)
    check("register: 201 and the user", s == 201 and shown(a, ana, mail[ana]), s)
    check("register: extra body fields are not taken",
          made[0] is not None and made[0] != 999 and verifies(word[ana], made[5]) and made[6] == b""
          and user_of(a).get("token") != "x")
    s, _ = login(mail[ana], word[ana])
    check("register: then login", s == 200, s)
    before = rows()
    s, a = register(ana, "other@example.test", secret())
    check("register: taken name", s == 409 and a == {"errors": {"username": ["has already been taken"]}}, (s, a))
    s, a = register("other" + tag, mail[ana], secret())
    check("register: taken mail", s == 409 and a == {"errors": {"email": ["has already been taken"]}}, (s, a))
    for label, fields in [("no password", (cid, mail[cid], None)), ("short password", (cid, mail[cid], "short7!")),
                          ("no name", (None, mail[cid], word[cid])), ("no mail", (cid, None, word[cid])),
                          ("bad mail", (cid, "nomail", word[cid])), ("long name", ("n" * 257, mail[cid], word[cid]))]:
        s, a = register(*fields)
        check(f"register: {label} is 422", s == 422, (s, a))
    check("register: refusals add no row", rows() == before)
    s, a = register(ana.upper(), mail[ana].upper(), secret())
    check("register: a name and mail that differ only by case are other ones, as in the C#", s == 201, (s, a))
    cased = secret()
    twice = [(cid, mail[cid], word[cid]), (cid, mail[cid], cased)]
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        codes = sorted(pool.map(lambda f: register(*f)[0], twice))
    check("register: the same name twice at once makes one row",
          codes[0] == 201 and codes[1] in (409, 500) and len(sql('SELECT 1 FROM Persons WHERE Username=?', cid)) == 1, codes)

    # one's own user
    token = user_of(login(mail[ana], word[ana])[1])["token"]
    token_b = user_of(login(mail[ben], word[ben])[1])["token"]
    s, _ = edit(None, bio="x")
    check("edit: no token is 401", s == 401, s)
    others = [r for r in rows() if r[1] != ana]
    s, a = edit(token, bio="new bio", image="http://example.test/a.png")
    check("edit: bio and image", s == 200 and shown(a, ana, mail[ana], "new bio", "http://example.test/a.png"), (s,))
    s, a = edit(token, personId=row(ben)[0], hash="AAAA", salt="BBBB", token="x", bio="mine")
    check("edit: extra body fields are not taken",
          s == 200 and verifies(word[ana], row(ana)[5]) and row(ana)[3] == "mine", s)
    check("edit: only the own row changes", [r for r in rows() if r[1] != ana] == others)
    s, a = edit(token, bio="", image="")
    check("edit: empty bio and image become null", s == 200 and shown(a, ana, mail[ana]) and row(ana)[3:5] == (None, None), s)
    before = rows()
    s, a = edit(token, username=ana, email=mail[ana])
    check("edit: the own name and mail again", s == 200 and rows() == before, s)
    s, a = edit(token)
    check("edit: nothing sent, nothing changed", s == 200 and rows() == before, s)
    s, a = edit(token, username=ben)
    check("edit: taken name", s == 409 and a == {"errors": {"username": ["has already been taken"]}}, (s, a))
    s, a = edit(token, username="new" + tag, email=mail[ben])
    check("edit: taken mail after a new name saves nothing",
          s == 409 and a == {"errors": {"email": ["has already been taken"]}} and rows() == before, (s, a))
    for label, fields in [("null name", {"username": None}), ("empty name", {"username": ""}),
                          ("null mail", {"email": None}), ("bad mail", {"email": "nomail"}),
                          ("null password", {"password": None}), ("empty password", {"password": ""}),
                          ("blank password", {"password": " " * 9}), ("short password", {"password": "short7!"})]:
        s, a = edit(token, **fields)
        check(f"edit: {label} is 422", s == 422 and rows() == before, (s, a))
    changed = secret()
    s, a = edit(token, password=changed)
    check("edit: password", s == 200 and verifies(changed, row(ana)[5]) and row(ana)[6] == b"", s)
    check("edit: the old password ends, the new one works",
          login(mail[ana], word[ana])[0] == 401 and login(mail[ana], changed)[0] == 200)
    s, a = edit(token, username="ren" + tag, email="ren@example.test")
    check("edit: name and mail", s == 200 and shown(a, "ren" + tag, "ren@example.test"), s)
    s, a = edit(token_b, bio="b only")
    check("edit: another user's token changes that user", s == 200 and row(ben)[3] == "b only", s)
    sql('DELETE FROM Persons WHERE Username=?', "ren" + tag)
    before = rows()
    s, a = edit(token, bio="ghost")
    check("edit: the token of a deleted user is 401, as OnTokenValidated fails it", s == 401 and rows() == before, (s, a))
finally:
    process.terminate()
    process.wait(10)

said = open(LOG).read()
kept = SECRETS + [base64.b64encode(KEY).decode()]
check("log holds no password, key or token", not any(k in said for k in kept) and "eyJ" not in said)
print(f"{checked - len(failed)} of {checked} as expected")
sys.exit(1 if failed else 0)
