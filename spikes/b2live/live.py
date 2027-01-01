"""Row 2988: live checks of the converted RealWorld app. cases.json holds the cases and where
each expected answer comes from. Usage: live.py APP_BINARY WORK_DIR [GROUP ...]
Loopback only, synthetic data; keys, names and passwords are made here, in the run."""
import base64, collections, concurrent.futures, datetime, hashlib, hmac, http.client, json
import os, re, secrets, socket, sqlite3, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
APP, WORK, ONLY = sys.argv[1], sys.argv[2], sys.argv[3:]
DB = os.path.join(WORK, "live.db")
KEY = secrets.token_bytes(48)
NAMES = {"u1": "u1" + secrets.token_hex(3), "u2": "u2" + secrets.token_hex(3),
         "u4": "u4" + secrets.token_hex(3), "secret": secrets.token_urlsafe(18)}

text = open(os.path.join(HERE, "cases.json")).read()
for k, v in NAMES.items():
    text = text.replace("{%s}" % k, v)
C = json.loads(text)
WRITES = {w["id"]: w for w in C["writes"]}

COLUMNS = {
    "Persons": "PersonId,Username,Email,Bio,Image",
    "Articles": "ArticleId,Slug,Title,Description,Body,AuthorPersonId,CreatedAt,UpdatedAt",
    "Tags": "TagId", "ArticleTags": "ArticleId,TagId", "ArticleFavorites": "ArticleId,PersonId",
    "FollowedPeople": "ObserverId,TargetId", "Comments": "CommentId,Body,AuthorId,ArticleId,CreatedAt,UpdatedAt",
}

def now():
    return datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None)

# ---- tokens -------------------------------------------------------------------
def b64(x):
    return base64.urlsafe_b64encode(x).rstrip(b"=").decode()

def jwt(sub="user:1", ver="2", iss="issuer", aud="audience", exp=900, nbf=-5, key=KEY, alg="HS256"):
    t = int(time.time())
    claims = {"sub": sub, "conduit_token_version": ver, "iss": iss, "aud": aud, "nbf": t + nbf}
    if exp is not None:
        claims["exp"] = t + exp
    head = b64(json.dumps({"alg": alg, "typ": "JWT"}).encode()) + "." + b64(json.dumps(claims).encode())
    return head + "." + ("" if alg == "none" else b64(hmac.new(key, head.encode(), hashlib.sha256).digest()))

def authorization(name):
    good = jwt()
    head, mark = good.rsplit(".", 1)
    changed = head + "." + ("A" if mark[0] != "A" else "B") + mark[1:]
    other = {
        "none": lambda: None, "good": lambda: "Token " + good, "good-lower": lambda: "token " + good,
        "bearer": lambda: "Bearer " + good, "bearer-lower": lambda: "bearer " + good,
        "u2": lambda: "Token " + jwt("user:2"), "bad": lambda: "Token " + changed,
        "otherkey": lambda: "Token " + jwt(key=secrets.token_bytes(48)),
        "expired": lambda: "Token " + jwt(exp=-60, nbf=-120), "notyet": lambda: "Token " + jwt(nbf=600),
        "noexp": lambda: "Token " + jwt(exp=None), "deleted": lambda: "Token " + jwt("user:3"),
        "neverwas": lambda: "Token " + jwt("user:999"), "basic": lambda: "Basic " + good,
        "empty": lambda: "Token ", "garbage": lambda: "Token !!", "alg-none": lambda: "Token " + jwt(alg="none"),
        "issuer": lambda: "Token " + jwt(iss="x"), "audience": lambda: "Token " + jwt(aud="x"),
        "version": lambda: "Token " + jwt(ver="1"), "sub-zero": lambda: "Token " + jwt("user:0"),
        "sub-plain": lambda: "Token " + jwt("1"),
    }
    if name.startswith("user:"):
        return "Token " + jwt(name)
    return other[name]()

# ---- database -----------------------------------------------------------------
def connect():
    c = sqlite3.connect(DB, timeout=30, isolation_level=None)
    c.execute("PRAGMA busy_timeout = 30000")
    return c

def insert(c, table, row):
    columns = COLUMNS[table]
    values = list(row)
    if table == "Persons":
        columns += ",Hash,Salt"
        values += [secrets.token_bytes(64), secrets.token_bytes(16)]
    c.execute(f"INSERT INTO {table} ({columns}) VALUES ({','.join('?' * len(values))})", values)

def reset(extra=None):
    if SERVER:
        return server_reset(extra)
    c = connect()
    for (name,) in c.execute("SELECT name FROM sqlite_master WHERE type='trigger'").fetchall():
        c.execute(f"DROP TRIGGER {name}")
    c.execute("BEGIN IMMEDIATE")
    for table in ("ArticleFavorites", "ArticleTags", "FollowedPeople", "Comments", "Articles", "Tags", "Persons"):
        c.execute(f"DELETE FROM {table}")
    c.execute("DELETE FROM sqlite_sequence")
    for table in ("Persons", "Articles", "Tags", "ArticleTags", "ArticleFavorites", "FollowedPeople", "Comments"):
        for row in C["seed"][table] + (extra or {}).get(table, []):
            insert(c, table, row)
    c.execute("COMMIT")
    c.close()

def sql(statement):
    c = connect()
    c.execute(statement)
    c.close()

def dump():
    """All rows. Takes the write lock first, so no request is in the middle of a write."""
    if SERVER:
        return server_dump()
    c = connect()
    c.execute("BEGIN IMMEDIATE")
    rows = {t: [list(r) for r in c.execute(f"SELECT {cols} FROM {t}")] for t, cols in COLUMNS.items()}
    c.execute("COMMIT")
    c.close()
    return rows

def stamp(value, started):
    """A date written during this run, in EF Core's SQLite form."""
    if isinstance(value, str) and re.fullmatch(r"\d{4}-\d\d-\d\d \d\d:\d\d:\d\d(\.\d{1,7})?", value):
        when = datetime.datetime.fromisoformat(value[:26])
        if started - datetime.timedelta(seconds=5) <= when <= now() + datetime.timedelta(seconds=5):
            return "<db-now>"
    return value

def normal(rows, started):
    return {t: sorted((json.dumps([stamp(v, started) for v in r]) for r in rows[t])) for t in rows}

def apply(rows, delta):
    out = {t: [list(r) for r in rows[t]] for t in rows}
    for key, changes in (delta or {}).items():
        sign, table = key[0], key[1:]
        for change in changes:
            if sign == "+":
                out[table].append(change)
            else:
                out[table] = [r for r in out[table] if r[:len(change)] != change]
    return out

def row_difference(want, got):
    parts = []
    for t in COLUMNS:
        w, g = collections.Counter(want[t]), collections.Counter(got[t])
        for r in (g - w):
            parts.append(f"{t} has extra {r}")
        for r in (w - g):
            parts.append(f"{t} is missing {r}")
    return "; ".join(parts[:4]) + (f" (+{len(parts) - 4} more)" if len(parts) > 4 else "")

# ---- SQL Server (row 3024): B2LIVE_ENGINE=sqlserver -----------------------------
# The same rows through spikes/b2sql's container, asked with its own sqlcmd, so no password
# stands on a command line here. Dates are read back in the text form that SQLite holds.
SERVER = os.environ.get("B2LIVE_ENGINE") == "sqlserver"
IDENTITY = {"Persons", "Articles", "Comments"}
ORDER = ("Persons", "Articles", "Tags", "ArticleTags", "ArticleFavorites", "FollowedPeople", "Comments")

def sqlcmd(batch, database="live"):
    run = ("SQLCMDPASSWORD=$MSSQL_SA_PASSWORD exec /opt/mssql-tools18/bin/sqlcmd -S localhost -U sa "
           "-C -b -I -y 0 -f 65001 -d " + database + " -i /dev/stdin")
    done = subprocess.run(["docker", "exec", "-i", "b2sql-mssql", "sh", "-c", run], capture_output=True,
                          text=True, timeout=120, input="SET NOCOUNT ON;\n" + batch + "\nGO\n")
    if done.returncode != 0:
        sys.exit("sqlcmd failed:\n" + done.stdout[-1500:] + done.stderr[-500:])
    return done.stdout

def literal(v):
    if v is None:
        return "NULL"
    if isinstance(v, bytes):
        return "0x" + v.hex()
    if isinstance(v, str):
        return "N'" + v.replace("'", "''") + "'"
    return str(int(v))

def server_reset(extra=None):
    lines = ["BEGIN TRAN;"]
    lines += [f"DELETE FROM {t};" for t in reversed(ORDER)]
    lines += [f"DBCC CHECKIDENT('{t}', RESEED, 0) WITH NO_INFOMSGS;" for t in IDENTITY]
    for table in ORDER:
        rows = C["seed"][table] + (extra or {}).get(table, [])
        if not rows:
            continue
        columns = COLUMNS[table] + (",Hash,Salt" if table == "Persons" else "")
        if table in IDENTITY:
            lines.append(f"SET IDENTITY_INSERT {table} ON;")
        for row in rows:
            more = [secrets.token_bytes(64), secrets.token_bytes(16)] if table == "Persons" else []
            values = ",".join(literal(v) for v in list(row) + more)
            lines.append(f"INSERT INTO {table} ({columns}) VALUES ({values});")
        if table in IDENTITY:
            lines.append(f"SET IDENTITY_INSERT {table} OFF;")
    sqlcmd("\n".join(lines + ["COMMIT;"]))

def server_dump():
    lines = ["BEGIN TRAN;"]
    for i, (table, columns) in enumerate(COLUMNS.items()):
        chosen = ",".join(f"CONVERT(varchar(27), {c}, 121) AS {c}" if c.endswith("At") else c
                          for c in columns.split(","))
        lines.append(f"DECLARE @j{i} nvarchar(max) = (SELECT {chosen} FROM {table} WITH (TABLOCKX) "
                     f"FOR JSON PATH, INCLUDE_NULL_VALUES);")
        lines.append(f"SELECT '@@{table}=' + ISNULL(@j{i}, N'[]');")
    out = sqlcmd("\n".join(lines + ["COMMIT;"]))
    rows = {}
    for line in out.splitlines():
        found = re.match(r"@@(\w+)=(\[.*\])\s*$", line)
        if found:
            columns = COLUMNS[found.group(1)].split(",")
            rows[found.group(1)] = [[plain(c, r[c]) for c in columns] for r in json.loads(found.group(2))]
    if rows.keys() != COLUMNS.keys():
        sys.exit("the rows were not read:\n" + out[-1500:])
    return rows

def plain(column, value):
    if column.endswith("At") and value and "." in value:
        return value.rstrip("0").rstrip(".")
    return value

# ---- the app ------------------------------------------------------------------
def start():
    address = f"Data Source={DB}"
    if SERVER:
        sqlcmd("IF DB_ID('live') IS NULL CREATE DATABASE live;", "master")
        sqlcmd(open(os.path.join(HERE, "schema.mssql.sql")).read())
        address = os.environ["B2SQL_CONNECTION"] + ";Database=live"
    else:
        c = sqlite3.connect(DB)
        c.executescript(open(os.path.join(HERE, "schema.sql")).read())
        c.close()
    env = {"PATH": os.environ.get("PATH", ""), "ADDR": "127.0.0.1:0",
           "Jwt__SigningKey": base64.b64encode(KEY).decode(),
           "PasswordHasher__LegacyKey": secrets.token_urlsafe(24),
           "ConnectionStrings__Conduit": address}
    log = os.path.join(WORK, "app.log")
    process = subprocess.Popen([APP], env=env, stdout=open(log, "w"), stderr=subprocess.STDOUT, cwd=WORK)
    for _ in range(400):
        found = re.search(r"Listening on http://127\.0\.0\.1:(\d+)", open(log).read())
        if found:
            return process, int(found.group(1))
        if process.poll() is not None:
            break
        time.sleep(0.05)
    process.kill()
    sys.exit("the app did not start:\n" + open(log).read()[-2000:])

def headers_for(who, body, ctype):
    h = {}
    auth = authorization(who)
    if auth is not None:
        h["Authorization"] = auth
    if body is not None and ctype is not None:
        h["Content-Type"] = ctype
    return h

def ask(method, path, who="good", body=None, ctype="application/json"):
    conn = http.client.HTTPConnection("127.0.0.1", PORT, timeout=40)
    try:
        try:
            conn.request(method, path, body=None if body is None else body.encode(), headers=headers_for(who, body, ctype))
        except (BrokenPipeError, ConnectionResetError):
            pass  # the app may answer before it has read a large body
        r = conn.getresponse()
        return r.status, {k.lower(): v for k, v in r.getheaders()}, r.read().decode("utf-8", "replace")
    except (OSError, http.client.HTTPException) as e:
        return 0, {}, f"no answer: {type(e).__name__}"
    finally:
        conn.close()

# ---- comparing ----------------------------------------------------------------
def token_ok(token):
    try:
        head, claims, mark = token.split(".")
        good = b64(hmac.new(KEY, f"{head}.{claims}".encode(), hashlib.sha256).digest())
        claims = json.loads(base64.urlsafe_b64decode(claims + "=" * (-len(claims) % 4)))
        return mark == good and claims["sub"] == "user:1" and claims["conduit_token_version"] == "2"
    except (ValueError, KeyError, AttributeError):
        return False

def matches(want, got):
    if want == "<token>":
        return token_ok(got)
    if want == "<now>":
        if not (isinstance(got, str) and re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d{1,7})?Z", got)):
            return False
        return abs((now() - datetime.datetime.fromisoformat(got[:-1][:26])).total_seconds()) < 300
    if isinstance(want, dict):
        return isinstance(got, dict) and want.keys() == got.keys() and all(matches(want[k], got[k]) for k in want)
    if isinstance(want, list):
        return isinstance(got, list) and len(want) == len(got) and all(map(matches, want, got))
    return type(want) is type(got) and want == got

RESULTS = []  # (group, name, verdict, detail)

def record(group, name, problems, lenient=False, source=""):
    verdict = "lenient" if lenient else ("different" if problems else "same")
    RESULTS.append((group, name, verdict, ("; ".join(problems) + (f"  [{source}]" if source else "")) if problems else ""))

def judge(want, answer):
    """Problems with an answer, and whether the app took what the source refuses."""
    status, headers, body = answer
    problems = []
    if status != want["status"]:
        problems.append(f"status want {want['status']} got {status} {body[:90]}")
    elif want.get("json") is not None:
        try:
            got = json.loads(body)
        except ValueError:
            got = body
        if not matches(want["json"], got):
            problems.append(f"body want {json.dumps(want['json'])[:120]} got {body[:160]}")
    elif status == 204 and body:
        problems.append("a body on 204")
    if status == 401 and want["status"] == 401 and "www-authenticate" in headers:
        problems.append("WWW-Authenticate sent, the source's OnChallenge sends none")
    return problems, 200 <= status < 300 and want["status"] >= 300

ACCEPTED = set(C["accepted"]["names"])

def step(group, name, want, who="good"):
    """One request, its answer and every row after it."""
    started = now()
    before = dump()
    method, path = want["req"]
    answer = ask(method, path, who, want.get("body"), want.get("ctype", "application/json"))
    problems, lenient = judge(want, answer)
    expected = normal(apply(before, want.get("rows")), started)
    got = normal(dump(), started)
    if expected != got:
        problems.append("rows: " + row_difference(expected, got))
        unchanged = normal(before, started)
        # more written than the source writes
        lenient = lenient or any(collections.Counter(got[t]) - collections.Counter(unchanged[t]) -
                                 collections.Counter(expected[t]) for t in COLUMNS) or not want.get("rows") and got != unchanged
    # accepted only as exactly the listed refusal: 501 and every row as before
    if f"{group}: {name}" in ACCEPTED and answer[0] == 501 and got == normal(before, started):
        RESULTS.append((group, name, "accepted" if problems else "same", ""))
        return answer
    record(group, name, problems, lenient, want.get("source", ""))
    return answer

def merged(spec):
    base = dict(WRITES[spec["use"]]) if "use" in spec else {}
    base.update({k: v for k, v in spec.items() if k not in ("use", "id")})
    return base

# ---- groups -------------------------------------------------------------------
def group_writes():
    for w in C["writes"]:
        reset()
        step("writes", w["id"], w)

def group_reads():
    for r in C["reads"]:
        reset()
        step("reads", r["id"], r, r["as"])

def group_tokens():
    t = C["tokens"]
    targets = C["writes"] + [r for r in C["reads"] if r["id"] in t["protected_reads"]]
    for target in targets:
        for who in t["refused"]:
            reset()
            want = dict(t["refusal"], req=target["req"], body=target.get("body"))
            step("tokens", f"{target['id']} as {who}", want, who)
        for who in t["accepted"]:
            if target["id"] == "feed":
                continue  # the feed case above is user 2's
            reset()
            step("tokens", f"{target['id']} as {who}", target, who)
    for who in t["accepted"]:
        reset()
        step("tokens", f"feed as {who} (user 1 follows u4, who wrote nothing)",
             {"req": ["GET", "/api/articles/feed"], "status": 200, "json": {"articles": [], "articlesCount": 0},
              "source": "Articles/List.cs:35-47"}, who)

def group_flows():
    for flow in C["flows"]:
        reset()
        for n, spec in enumerate(flow["steps"], 1):
            step("flows", f"{flow['id']}#{n}", merged(spec))

def group_bodies():
    path = "/api/articles/one/comments"
    for b in C["comment_bodies"]:
        reset()
        want = merged(b)
        want["req"] = ["POST", b.get("path", path)]
        want["body"] = b["body"]
        step("bodies", f"comment {b['id']}", want)
    for b in C["bodyless_bodies"]:
        for w in C["writes"]:
            if w["id"] in ("com-add", "art-create", "art-edit"):  # these bind a body
                continue
            reset()
            want = dict(w, body=b["body"], ctype=b["ctype"], source=b["source"])
            step("bodies", f"{w['id']} with {b['id']}", want)
    for b in C["form_binds"]:
        reset()
        step("bodies", b["id"], dict(b, ctype="application/x-www-form-urlencoded"))

def group_halfway():
    for h in C["halfway"]:
        reset()
        write = WRITES[h["write"]]
        sql(f"CREATE TRIGGER planted {h['trigger']}")
        want = dict(C["halfway_answer"], req=write["req"], body=write.get("body"))
        want.update({k: h[k] for k in ("status", "json") if k in h})
        if "status" in h and "json" not in h:
            want.pop("json")
        step("halfway", h["id"], want)
        sql("DROP TRIGGER planted")
        step("halfway", h["id"] + " then the same again", write)

def send_and_leave(write, wait):
    """Sends the request, waits, closes the connection without reading."""
    method, path = write["req"]
    body = (write.get("body") or "").encode()
    h = headers_for("good", write.get("body"), "application/json")
    head = f"{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {len(body)}\r\n"
    head += "".join(f"{k}: {v}\r\n" for k, v in h.items()) + "\r\n"
    s = socket.create_connection(("127.0.0.1", PORT), timeout=10)
    s.sendall(head.encode() + body)
    time.sleep(wait)
    s.shutdown(socket.SHUT_RDWR)
    s.close()

SPIN = ("SELECT (WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<{}) "
        "SELECT count(*) FROM n);")

def group_hangup():
    # how many rows of the spin make about 1.2 s here; the fastest of five tries, so that a busy
    # moment now does not make the spin too short later (the app's SQLite may also be faster)
    c = sqlite3.connect(":memory:")
    took = []
    for _ in range(5):
        began = time.time()
        c.execute(SPIN.format(1_000_000)).fetchall()
        took.append(time.time() - began)
    spin = SPIN.format(int(1_000_000 * 1.2 / max(min(took), 0.01)))
    c.close()
    source = C["hangup"]["source"]
    for ident, event in C["hangup"]["slow"].items():
        write = WRITES[ident]
        for where in ("inside the statement", "waiting for the lock"):
            for leaves in (False, True):
                reset()
                lock = None
                started = now()
                before = dump()
                if where == "inside the statement":
                    sql(f"CREATE TRIGGER planted {event} BEGIN {spin} END")
                else:
                    lock = connect()
                    lock.execute("BEGIN IMMEDIATE")
                name = f"{ident} {where}, " + ("caller leaves" if leaves else "control: caller stays")
                problems, lenient = [], False
                if leaves:
                    send_and_leave(write, 0.15)
                    if lock:
                        time.sleep(0.2)
                        lock.execute("ROLLBACK")
                    time.sleep(1.2)
                    expected = normal(before, started)
                else:
                    with concurrent.futures.ThreadPoolExecutor(1) as pool:
                        sent = time.time()
                        future = pool.submit(ask, *write["req"], "good", write.get("body"))
                        if lock:
                            time.sleep(0.4)
                            lock.execute("ROLLBACK")
                        answer = future.result()
                        took = time.time() - sent
                    problems, lenient = judge(write, answer)
                    if took < 0.3:
                        problems.append(f"the control was not held ({took:.2f} s): the leaving case proves nothing")
                    expected = normal(apply(before, write["rows"]), started)
                if lock:
                    lock.close()
                got = normal(dump(), started)
                if got != expected:
                    problems.append("rows: " + row_difference(expected, got))
                    lenient = lenient or leaves
                record("hangup", name, problems, lenient, source)
                sql("DROP TRIGGER IF EXISTS planted")
                if leaves:
                    step("hangup", f"{ident} {where}, the next request", write)

def parallel_request(k, kind):
    """One request of a user of its own: (request, body, status, rows added, rows removed)."""
    u, name, art, comment = 100 + k, f"p{k}", 100 + k, 1000 + k
    if kind == 0:
        return ("POST", f"/api/profiles/{NAMES['u1']}/follow"), None, 200, {"FollowedPeople": [[u, 1]]}, {}
    if kind == 1:
        return ("DELETE", f"/api/profiles/{NAMES['u2']}/follow"), None, 200, {}, {"FollowedPeople": [[u, 2]]}
    if kind == 2:
        return ("POST", "/api/articles/one/favorite"), None, 200, {"ArticleFavorites": [[1, u]]}, {}
    if kind == 3:
        return ("DELETE", "/api/articles/two/favorite"), None, 200, {}, {"ArticleFavorites": [[2, u]]}
    if kind == 4:
        return (("POST", "/api/articles/two/comments"), json.dumps({"comment": {"body": name}}), 201,
                {"Comments": [[name, u, 2]]}, {})
    if kind == 5:
        return ("DELETE", f"/api/articles/one/comments/{comment}"), None, 204, {}, {"Comments": [[name, u, 1]]}
    return (("DELETE", f"/api/articles/{name}"), None, 204, {},
            {"Articles": [[art]], "Comments": [], "ArticleTags": [[art]]})

def group_parallel():
    n = C["parallel"]["requests"]
    stamp0 = "2026-01-06 00:00:00"
    extra = {
        "Persons": [[100 + k, f"p{k}", f"p{k}@example.test", None, None] for k in range(n)],
        "FollowedPeople": [[100 + k, 2] for k in range(n)],
        "ArticleFavorites": [[2, 100 + k] for k in range(n)],
        "Comments": [[1000 + k, f"p{k}", 100 + k, 1, stamp0, stamp0] for k in range(n)],
        "Articles": [[100 + k, f"p{k}", "t", "d", "b", 100 + k, stamp0, stamp0] for k in range(n)],
        "ArticleTags": [[100 + k, "alpha"] for k in range(n)],
    }
    def comments_without_ids(rows):
        out = dict(rows)
        out["Comments"] = [r[1:4] for r in rows["Comments"]]
        return {t: sorted(json.dumps(r) for r in out[t]) for t in out}
    for round_ in range(1, C["parallel"]["rounds"] + 1):
        reset(extra)
        want_rows = dump()
        want_rows["Comments"] = [r for r in want_rows["Comments"]]
        jobs, wanted = [], []
        for k in range(n):
            if round_ <= 3:
                req, body, status, plus, minus = parallel_request(k, (k + round_) % 7)
                jobs.append((req, f"user:{100 + k}", body)); wanted.append(status)
                for t, rows in plus.items():
                    for r in rows:
                        want_rows[t].append([None, *r, None, None] if t == "Comments" else r)
                for t, rows in minus.items():
                    for r in rows:
                        if t == "Comments":
                            want_rows[t] = [x for x in want_rows[t] if x[1:4] != r]
                        else:
                            want_rows[t] = [x for x in want_rows[t] if x[:len(r)] != r]
            elif round_ == 4:  # the same follow and the same favourite, fifty times
                req = ("POST", f"/api/profiles/{NAMES['u2']}/follow") if k % 2 else ("POST", "/api/articles/one/favorite")
                jobs.append((req, "good", None)); wanted.append(200)
            else:  # the same delete, fifty times
                jobs.append((("DELETE", "/api/articles/one"), "good", None)); wanted.append(None)
        if round_ == 4:
            want_rows["FollowedPeople"].append([1, 2])
            want_rows["ArticleFavorites"].append([1, 1])
        if round_ == 5:
            want_rows = apply(want_rows, {"-Articles": [[1]], "-ArticleTags": [[1]], "-ArticleFavorites": [[1]]})
            want_rows["Comments"] = [r for r in want_rows["Comments"] if r[3] != 1]
        with concurrent.futures.ThreadPoolExecutor(n) as pool:
            answers = list(pool.map(lambda j: ask(j[0][0], j[0][1], j[1], j[2]), jobs))
        problems, lenient = [], False
        if round_ == 5:
            seen = collections.Counter(a[0] for a in answers)
            if seen != {204: 1, 404: n - 1}:
                problems.append(f"statuses want {{204: 1, 404: {n - 1}}} got {dict(seen)}")
        else:
            bad = [(j[0], a[0], a[2][:60]) for j, a, w in zip(jobs, answers, wanted) if a[0] != w]
            if bad:
                problems.append(f"{len(bad)} of {n} wrong, first {bad[0]}")
        expected, got = comments_without_ids(want_rows), comments_without_ids(dump())
        if expected != got:
            problems.append("rows: " + row_difference(expected, got))
        record("parallel", f"round {round_}, {n} at once", problems, lenient, C["parallel"]["source"])

def group_closed():
    spec = C["closed"]
    for route in spec["routes"]:
        for who in spec["as"]:
            reset()
            step("closed", f"{route['id']} as {who}",
                 {"req": route["req"], "body": route["body"], "status": 501, "source": spec["source"]}, who)

# ---- POST /api/articles -------------------------------------------------------
BLANK = "can't be blank"
CREATE = "Articles/Create.cs:21-104; Infrastructure/Slug.cs; ErrorHandlingMiddleware.cs"
SERVER_ERROR = {"errors": "InternalServerError"}

def author(n):
    return {1: {"username": NAMES["u1"], "bio": "bio one", "image": None, "following": False},
            2: {"username": NAMES["u2"], "bio": None, "image": "http://example.test/2.png", "following": False}}[n]

def created(title, slug, tags=(), desc="d", body="b", who=1, ident=4):
    """The C#'s 201 answer and rows: tags once each (ordinal), in the order given."""
    distinct = list(dict.fromkeys(tags))
    return {"status": 201,
            "rows": {"+Articles": [[ident, slug, title, desc, body, who, "<db-now>", "<db-now>"]],
                     "+Tags": [[t] for t in distinct if t not in ("zeta", "alpha")],
                     "+ArticleTags": [[ident, t] for t in distinct]},
            "json": {"article": {"slug": slug, "title": title, "description": desc, "body": body, "author": author(who),
                                 "favorited": False, "favoritesCount": 0, "tagList": distinct,
                                 "createdAt": "<now>", "updatedAt": "<now>"}}}

def article(**fields):
    return json.dumps({"article": fields}, ensure_ascii=False)

def refused(status, errors=None):
    return {"status": status, "json": None if errors is None else {"errors": errors}}

def create_cases():
    """(name, body, expected, content type)"""
    ok = dict(title="T t", description="d", body="b")
    j = "application/json"
    out = []
    def add(name, body, want, ctype=j):
        out.append((name, body, want, ctype))
    # tags
    for name, tags in (("new and existing tags", ["new1", "zeta", "new2", "alpha"]), ("existing tags only", ["alpha", "zeta"]),
                       ("same tag twice", ["x", "x", "zeta", "zeta"]), ("tags differing in case", ["Alpha", "alpha", "ALPHA"]),
                       ("empty tag list", []), ("empty string tag", [""]), ("blank tag", ["  "]),
                       ("non-ascii tags", ["\u00e9", "e\u0301", "\u65e5\u672c", "\U0001F600"]), ("long tag", ["g" * 5000]),
                       ("200 tags", [f"t{n:03}" for n in range(200)])):
        add(name, article(**ok, tagList=tags), created("T t", "t-t", tags))
    add("no tag list", article(**ok), created("T t", "t-t"))
    add("tag list null", article(**ok, tagList=None), created("T t", "t-t"))
    add("tag list with null", article(**ok, tagList=["fresh1", None]), refused(500) | {"json": SERVER_ERROR})
    add("tag list a string", article(**ok, tagList="x"), refused(422))
    add("tag a number", article(**ok, tagList=[5]), refused(422))
    # titles and the slug (Slug.cs)
    for name, title, slug in (
            ("punctuation and spaces", "  --Hello,  World!!--  ", "--hello-world--"),
            ("upper case", "HELLO World 42", "hello-world-42"),
            ("non-ascii", "Cr\u00e8me Br\u00fbl\u00e9e \u2014 \u00fcn\u00efcode \u65e5\u672c \u00df", "crme-brle-ncode"),
            ("unicode spaces", "a\u00a0\tb\u2003c\nd\u3000e", "a-b-c-d-e"),
            ("dotted capital I and kelvin", "\u0130stanbul \u212aelvin", "stanbul-kelvin"),
            ("over 45 characters", "abcdefghij " * 6, "abcdefghij-abcdefghij-abcdefghij-abcdefghij-a"),
            ("cut at a space", "a" * 44 + " b", "a" * 44),
            ("very long title", "x" * 100000, "x" * 45),
            ("no letters", "!!! ???", ""), ("only non-ascii letters", "\u65e5\u672c", ""),
            ("zero width space only", "\u200b", ""), ("title like a route", "Feed", "feed"),
            ("title equals a slug", "One", "one-1"), ("sql in the title", "x'); DROP TABLE Articles;--", "x-drop-table-articles--")):
        add(f"title {name}", json.dumps({"article": dict(ok, title=title)}), created(title, slug))
    for name, field in (("non-ascii", "h\u00e9 \u65e5\u672c \U0001F600 \u202e \u0000 end"), ("very long", "y" * 500000),
                        ("3 MB", "z" * 3_000_000), ("spaces around", "  padded \n")):
        add(f"description and body {name}", article(title="T t", description=field, body=field),
            created("T t", "t-t", desc=field, body=field))
    add("body with fields naming others", json.dumps({"article": dict(ok, author={"username": NAMES["u2"]}, authorPersonId=2,
        AuthorId=2, personId=2, userId=2, articleId=1, id=1, slug="two", createdAt="2001-01-01T00:00:00Z",
        updatedAt="2001-01-01T00:00:00Z", favoritesCount=9), "authorId": 2, "userId": 2, "slug": "two"}), created("T t", "t-t"))
    add("capital keys", json.dumps({"Article": {"Title": "T t", "Description": "d", "Body": "b", "TagList": ["k"]}}),
        created("T t", "t-t", ["k"]))
    add("suffix json content type", article(**ok), created("T t", "t-t"), "application/vnd.x+json; charset=utf-8")
    # validation
    for field in ("title", "description", "body"):
        for name, value in (("empty", ""), ("blank", " \t\n\u00a0"), ("null", None)):
            add(f"{field} {name}", article(**dict(ok, **{field: value}), tagList=["never"]), refused(422, {field: [BLANK]}))
        add(f"{field} missing", article(**{k: v for k, v in ok.items() if k != field}), refused(422, {field: [BLANK]}))
        for name, value in (("number", 5), ("list", ["a"]), ("object", {}), ("bool", True)):
            add(f"{field} {name}", article(**dict(ok, **{field: value})), refused(422))
    add("all three missing", "{\"article\":{}}", refused(422, {"title": [BLANK], "description": [BLANK], "body": [BLANK]}))
    for name, body in (("empty object", "{}"), ("article null", "{\"article\":null}"), ("article a string", "{\"article\":\"x\"}"),
                       ("article a list", "{\"article\":[]}"), ("a list", "[]"), ("a number", "5"), ("null", "null"),
                       ("broken", "{\"article\":"), ("trailing comma", "{\"article\":{\"title\":\"a\",}}"), ("empty", ""),
                       ("lone surrogate", "{\"article\":{\"title\":\"\\ud800\",\"description\":\"d\",\"body\":\"b\"}}"),
                       ("deeply nested", "{\"x\":" + "[" * 100 + "]" * 100 + "}")):
        add(f"request {name}", body, refused(422))
    add("form content type", "title=a", refused(415), "application/x-www-form-urlencoded")
    add("text content type", article(**ok), refused(415), "text/plain")
    add("no content type", article(**ok), refused(415), None)
    return out

def group_create():
    for name, body, want, ctype in create_cases():
        reset()
        want = dict(want, req=["POST", "/api/articles"], body=body, ctype=ctype, source=CREATE)
        answer = step("create", name, want)
        if want["status"] == 201 and answer[0] == 201:
            # the dates by rule: the answer's are the row's, and the change is not before the making
            got = json.loads(answer[2])["article"]
            c = connect()
            row = c.execute("SELECT CreatedAt,UpdatedAt FROM Articles WHERE ArticleId=4").fetchone()
            c.close()
            when = lambda s: datetime.datetime.fromisoformat(s.rstrip("Z").replace(" ", "T")[:26])
            problems = []
            if row is None or [when(got["createdAt"]), when(got["updatedAt"])] != [when(v) for v in row]:
                problems.append(f"dates of the answer {got['createdAt']} {got['updatedAt']} are not the row's {row}")
            elif when(got["updatedAt"]) < when(got["createdAt"]):
                problems.append("updatedAt before createdAt")
            record("create", name + ", dates", problems, False, "Articles/Create.cs:83-84")
    # no login: refused before the body is looked at
    for name, body in (("broken body", "{"), ("empty body", ""), ("good body", article(title="a", description="d", body="b"))):
        for who in ("none", "bad", "expired", "deleted"):
            reset()
            step("create", f"{name} as {who}", dict(C["tokens"]["refusal"], req=["POST", "/api/articles"], body=body), who)
    # the same title again and again, and a title without letters twice
    for title, slugs in (("Same Title", ["same-title", "same-title-1", "same-title-2", "same-title-3"]), ("!!!", ["", "-1", "-2"])):
        reset()
        for n, slug in enumerate(slugs):
            want = dict(created(title, slug, ["rep"], ident=4 + n), req=["POST", "/api/articles"],
                        body=article(title=title, description="d", body="b", tagList=["rep"]), source=CREATE)
            if n:
                want["rows"]["+Tags"] = []
            step("create", f"title {title!r} number {n + 1}", want)
    reset()
    step("create", "extra headers naming another user", dict(created("T t", "t-t"), req=["POST", "/api/articles?userId=2&author=x&slug=two"],
         body=article(title="T t", description="d", body="b"), source=CREATE))

def group_create_race():
    """20 creates of the same title, the same new tag, at once."""
    n = 20
    for round_ in range(1, 6):
        reset()
        before = dump()
        body = article(title="Race", description="d", body="b", tagList=["racetag", "zeta"])
        with concurrent.futures.ThreadPoolExecutor(n) as pool:
            answers = list(pool.map(lambda k: ask("POST", "/api/articles", "good" if k % 2 else "u2", body), range(n)))
        problems = []
        bad = [(a[0], a[2][:80]) for a in answers if a[0] != 201]
        if bad:
            problems.append(f"{len(bad)} of {n} not 201, first {bad[0]}")
        rows = dump()
        new = [r for r in rows["Articles"] if r[0] > 3]
        slugs = sorted(r[1] for r in new)
        if slugs != sorted(["race"] + [f"race-{k}" for k in range(1, n)]):
            problems.append(f"slugs {slugs}")
        if collections.Counter(r[5] for r in new) != {1: n // 2, 2: n // 2}:
            problems.append("authors: " + str(collections.Counter(r[5] for r in new)))
        if sorted(r[0] for r in rows["Tags"]) != ["alpha", "racetag", "zeta"]:
            problems.append(f"tags {rows['Tags']}")
        links = sorted(tuple(r) for r in rows["ArticleTags"] if r[0] > 3)
        if links != sorted((r[0], t) for r in new for t in ("racetag", "zeta")):
            problems.append("article tags do not match the new articles")
        if not bad:
            answered = sorted(json.loads(a[2])["article"]["slug"] for a in answers)
            if answered != slugs:
                problems.append("answered slugs are not the stored ones")
        others = [t for t in COLUMNS if t not in ("Articles", "Tags", "ArticleTags") and rows[t] != before[t]]
        if others or [r for r in rows["Articles"] if r[0] <= 3] != before["Articles"]:
            problems.append(f"other rows changed {others}")
        record("create-race", f"round {round_}, {n} at once", problems, False, "DBContextTransactionPipelineBehavior.cs; " + CREATE)

# ---- ownership: user 2 against the rows of others -----------------------------
def forbidden(what):
    return {"status": 403, "json": {"errors": {what: ["forbidden"]}}}

def not_found(what):
    return {"status": 404, "json": {"errors": {what: ["not found"]}}}

def shown(slug, favorited, count):
    other = {"one": ("One", "d1", "b1", 1, ["alpha", "zeta"], "01"), "two": ("Two", "d2", "b2", 2, ["zeta"], "02")}[slug]
    who = dict(author(other[3]))
    who["following"] = other[3] == 1  # user 2 follows user 1
    date = f"2026-01-{other[5]}T00:00:00Z"
    return {"status": 200, "json": {"article": {"slug": slug, "title": other[0], "description": other[1], "body": other[2],
            "author": who, "favorited": favorited, "favoritesCount": count, "tagList": other[4],
            "createdAt": date, "updatedAt": date}}}

def profile(n, following):
    who = {1: author(1), 2: author(2), 4: {"username": NAMES["u4"], "bio": None, "image": None}}[n]
    return {"status": 200, "json": {"profile": dict(who, following=following)}}

def ownership():
    """Per route: the attack of user 2 (request, what the C# answers), more targets, the
    route field a form would name, the other value of it and what the C# does with that value."""
    u1, u2, u4 = NAMES["u1"], NAMES["u2"], NAMES["u4"]
    comment = json.dumps({"comment": {"body": "hello"}})
    def com_row(article_id):
        return {"+Comments": [[4, "hello", 2, article_id, "<db-now>", "<db-now>"]]}
    com_json = {"status": 201, "json": {"comment": {"id": 4, "body": "hello", "author": author(2),
                "createdAt": "<now>", "updatedAt": "<now>"}}}
    return [
        {"route": "art-del", "req": ("DELETE", "/api/articles/one"), "want": forbidden("article"),
         "more": [("another author's, by id as slug", ("DELETE", "/api/articles/1"), not_found("article")),
                  ("an article with no author", ("DELETE", "/api/articles/orphan"), forbidden("article")),
                  ("slug in other case", ("DELETE", "/api/articles/ONE"), not_found("article"))],
         "form": ("slug", "one", ("DELETE", "/api/articles/two"), forbidden("article"))},
        {"route": "com-del", "req": ("DELETE", "/api/articles/one/comments/2"), "want": forbidden("comment"),
         "more": [("comment of u1 on u1's article through u2's address", ("DELETE", "/api/articles/two/comments/2"), not_found("comment")),
                  ("own comment through another article", ("DELETE", "/api/articles/two/comments/1"), not_found("comment")),
                  ("comment of u1 on u2's own article", ("DELETE", "/api/articles/two/comments/3"), forbidden("comment")),
                  ("comment of another article through the address", ("DELETE", "/api/articles/one/comments/3"), not_found("comment"))],
         "form": ("id", "2", ("DELETE", "/api/articles/one/comments/1"), forbidden("comment"))},
        {"route": "com-add", "req": ("POST", "/api/articles/one/comments"), "body": comment,
         "want": dict(com_json, rows=com_row(1)), "more": []},
        {"route": "fav-add", "req": ("POST", "/api/articles/two/favorite"),
         "want": dict(shown("two", True, 2), rows={"+ArticleFavorites": [[2, 2]]}), "more": [],
         "form": ("slug", "one", ("POST", "/api/articles/two/favorite"), dict(shown("one", True, 1), rows={}))},
        {"route": "fav-del", "req": ("DELETE", "/api/articles/two/favorite"), "want": dict(shown("two", False, 1), rows={}),
         "more": [], "form": ("slug", "one", ("DELETE", "/api/articles/two/favorite"),
                              dict(shown("one", False, 0), rows={"-ArticleFavorites": [[1, 2]]}))},
        {"route": "follow", "req": ("POST", f"/api/profiles/{u4}/follow"),
         "want": dict(profile(4, True), rows={"+FollowedPeople": [[2, 4]]}), "more": [],
         "form": ("username", u1, ("POST", f"/api/profiles/{u4}/follow"), dict(profile(1, True), rows={}))},
        {"route": "unfollow", "req": ("DELETE", f"/api/profiles/{u4}/follow"),
         "want": dict(profile(4, False), rows={}), "more": [],
         "form": ("username", u1, ("DELETE", f"/api/profiles/{u4}/follow"),
                  dict(profile(1, False), rows={"-FollowedPeople": [[2, 1]]}))},
        {"route": "art-create", "req": ("POST", "/api/articles"), "body": article(title="T t", description="d", body="b"),
         "want": created("T t", "t-t", who=2), "more": []},
    ]

def unfollowed_author(want):
    """Favorites/Delete.cs sets Favorited only: IsFollowedByCurrentUser of the author stays false."""
    want["json"]["article"]["author"]["following"] = False
    return want

def server_others(routes):
    """SQL Server compares names and slugs without case and trailing spaces, so the C# finds
    the row under another spelling: the checks on who calls have to hold there too."""
    u1, u4 = NAMES["u1"], NAMES["u4"]
    comment = json.dumps({"comment": {"body": "hello"}})
    by = {r["route"]: r for r in routes}
    by["art-del"]["more"][2] = ("slug in other case", ("DELETE", "/api/articles/ONE"), forbidden("article"))
    by["art-del"]["more"].append(("slug with a trailing space", ("DELETE", "/api/articles/one%20"), forbidden("article")))
    by["com-del"]["more"] += [
        ("comment of u1 on u1's article, slug in other case", ("DELETE", "/api/articles/ONE/comments/2"), forbidden("comment")),
        ("comment of u1 on u2's article, slug with a space", ("DELETE", "/api/articles/two%20/comments/3"), forbidden("comment"))]
    by["com-add"]["more"] += [(f"slug {s}", ("POST", f"/api/articles/{s}/comments"), by["com-add"]["want"], comment)
                              for s in ("ONE", "one%20")]
    by["fav-add"]["more"] += [(f"slug {s}", ("POST", f"/api/articles/{s}/favorite"), by["fav-add"]["want"])
                              for s in ("TWO", "two%20")]
    by["fav-del"]["more"] += [
        ("another's favourite, slug in other case", ("DELETE", "/api/articles/TWO/favorite"), by["fav-del"]["want"]),
        ("own favourite, slug with a space", ("DELETE", "/api/articles/one%20/favorite"),
         dict(unfollowed_author(shown("one", False, 0)), rows={"-ArticleFavorites": [[1, 2]]}))]
    for spelled in (u4.upper(), u4 + "%20"):
        by["follow"]["more"].append((f"name {'in other case' if spelled.isupper() else 'with a space'}",
                                     ("POST", f"/api/profiles/{spelled}/follow"), by["follow"]["want"]))
        by["unfollow"]["more"].append((f"another's follow, name {'in other case' if spelled.isupper() else 'with a space'}",
                                       ("DELETE", f"/api/profiles/{spelled}/follow"), by["unfollow"]["want"]))
    for spelled in (u1.upper(), u1 + "%20"):
        by["unfollow"]["more"].append((f"own follow of u1, name {'in other case' if spelled.isupper() else 'with a space'}",
                                       ("DELETE", f"/api/profiles/{spelled}/follow"),
                                       dict(profile(1, False), rows={"-FollowedPeople": [[2, 1]]})))
    return routes

def group_ownership():
    u1 = NAMES["u1"]
    tricks = {"author": u1, "userId": "1", "personId": "1", "authorId": "1", "authorPersonId": "1",
              "observerId": "1", "targetId": "4", "currentUserId": "1", "sub": "user:1", "commentId": "2", "articleId": "1"}
    named = dict(tricks, id="1", slug="one", username=u1)  # route names too, where the route has no say in them
    query = "&".join(f"{k}={v}" for k, v in named.items())
    urlencoded, multipart = "application/x-www-form-urlencoded", "multipart/form-data; boundary=BB"
    def parts(fields):
        return "".join(f"--BB\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n" for k, v in fields.items()) + "--BB--\r\n"
    for route in server_others(ownership()) if SERVER else ownership():
        ident = route["route"]
        method, path = route["req"]
        def run(name, req, want, body=None, ctype="application/json"):
            reset()
            step("ownership", f"{ident}: {name}", dict(want, req=list(req), body=body, ctype=ctype,
                 source="Features/*: the C#'s own check or the caller's person"), "u2")
        body = route.get("body")
        run("second user", route["req"], route["want"], body)
        run("second user, query tricks", (method, f"{path}?{query}"), route["want"], body)
        for name, req, want, *sent in route["more"]:
            run(name, req, want, *sent)
        if body is None:
            run("second user, json body tricks", route["req"], route["want"], json.dumps(dict(named, user=named, article=named)))
            run("second user, form tricks", route["req"], route["want"], "&".join(f"{k}={v}" for k, v in tricks.items()), urlencoded)
            run("second user, multipart other names", route["req"], route["want"], parts(tricks), multipart)
        else:
            extra = json.loads(body)
            for inner in extra.values():
                inner.update(named, author={"username": u1}, id=1)
            extra.update(named)
            run("second user, json body tricks", route["req"], route["want"], json.dumps(extra))
            run("second user, form body", route["req"], refused(415), "&".join(f"{k}={v}" for k, v in named.items()), urlencoded)
        if "form" in route:
            field, value, req, want = route["form"]
            encoded = "%{:02x}{}".format(ord(field[0]), field[1:])
            run("form-route-name", req, want, f"{field}={value}", urlencoded)
            run("form-route-name-upper", req, want, f"{field.upper()}={value}", "Application/X-WWW-Form-Urlencoded")
            run("form-route-name-encoded", req, want, f"a=1&{encoded}={value}", urlencoded)
            run("multipart-route-name", req, want, parts({field: value}), multipart)

# ---- closed routes against the same tricks ------------------------------------
def group_closed_tricks():
    named = {"author": NAMES["u1"], "userId": "1", "id": "1", "slug": "one", "username": NAMES["u1"], "email": "x@example.test"}
    query = "&".join(f"{k}={v}" for k, v in named.items())
    for route in C["closed"]["routes"]:
        method, path = route["req"]
        both = json.loads(route["body"])
        for inner in both.values():
            inner.update(named)
        both.update(named)
        for name, p, body, ctype in (("query", f"{path}?{query}", route["body"], "application/json"),
                                     ("json body", path, json.dumps(both), "application/json"),
                                     ("form", path, query, "application/x-www-form-urlencoded")):
            for who in ("u2", "good", "none"):
                reset()
                step("closed-tricks", f"{route['id']} {name} tricks as {who}",
                     {"req": [method, p], "body": body, "ctype": ctype, "status": 501, "source": C["closed"]["source"]}, who)

GROUPS = {"writes": group_writes, "reads": group_reads, "tokens": group_tokens, "flows": group_flows,
          "bodies": group_bodies, "halfway": group_halfway, "hangup": group_hangup,
          "parallel": group_parallel, "closed": group_closed,
          "create": group_create, "create-race": group_create_race, "ownership": group_ownership,
          "closed-tricks": group_closed_tricks}

process, PORT = start()
began = time.time()
try:
    for name, run in GROUPS.items():
        if not ONLY or name in ONLY:
            run()
    alive = process.poll() is None
finally:
    process.terminate()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()

total = collections.Counter(r[2] for r in RESULTS)
for group, name, verdict, detail in RESULTS:
    if verdict == "accepted":
        print(f"ACCEPTED {group}: {name}")
    elif verdict != "same":
        print(f"{verdict.upper()} {group}: {name}: {detail}")
for group in GROUPS:
    part = collections.Counter(r[2] for r in RESULTS if r[0] == group)
    if part:
        print(f"  {group}: {sum(part.values())} checks, {part['same']} same, {part['accepted']} accepted, {part['different']} different, {part['lenient']} more lenient")
print(f"total {len(RESULTS)} checks: {total['same']} same, {total['accepted']} accepted, {total['different']} different, "
      f"{total['lenient']} more lenient ({time.time() - began:.0f} s)")
if not alive:
    print("the app stopped during the run")
sys.exit(0 if alive and total["same"] + total["accepted"] == len(RESULTS) and RESULTS else 1)
