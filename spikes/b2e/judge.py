"""Sends the same requests to the C# app and to the converted one and compares."""

import base64, hashlib, hmac, json, os, secrets, shutil, socket, sqlite3, subprocess, sys, time
import http.client

work, dll, binary = sys.argv[1:4]
KEY = secrets.token_hex(32)


def part(value):
    return base64.urlsafe_b64encode(value).rstrip(b"=").decode()


def token(key=KEY, **over):
    claims = {"iss": "planted", "aud": "planted", "exp": int(time.time()) + 600, "name": "a"}
    claims.update(over)
    claims = {k: v for k, v in claims.items() if v is not None}
    head = part(json.dumps({"alg": "HS256", "typ": "JWT"}).encode())
    body = head + "." + part(json.dumps(claims).encode())
    return body + "." + part(hmac.new(key.encode(), body.encode(), hashlib.sha256).digest())


good = token()
WHO = {
    "nobody": None,
    "user": "Bearer " + good,
    "admin": "Bearer " + token(role="admin"),
    "wrong role": "Bearer " + token(role="clerk"),
    "changed": "Bearer " + good[:-4] + ("AAAA" if good[-4:] != "AAAA" else "BBBB"),
    "other key": "Bearer " + token(key="0" * 64, role="admin"),
    "expired": "Bearer " + token(exp=int(time.time()) - 3600, role="admin"),
    "issuer": "Bearer " + token(iss="other", role="admin"),
    "audience": "Bearer " + token(aud="other", role="admin"),
    "no scheme": good,
    "basic": "Basic YTpi",
}
ASKED = [
    ("GET", "/api/products", None),
    ("GET", "/api/products/1", None),
    ("GET", "/api/products/99", None),
    ("GET", "/api/products/x", None),
    ("HEAD", "/api/products", None),
    ("GET", "/api/products/count?least=2", None),
    ("GET", "/api/products/count?least=x", None),
    ("GET", "/api/orders", None),
    ("DELETE", "/api/orders", None),
    ("OPTIONS", "/api/orders", None),
    ("GET", "/nothing", None),
    ("GET", "/health", None),
    ("POST", "/api/auth/login", b'{"user":"a","password":"wrong"}'),
    ("POST", "/api/orders", b'{"productId":1,"quantity":2}'),
]


def database(folder):
    os.makedirs(folder)
    shutil.copy(os.path.join(work, "app", "appsettings.json"), folder)
    db = sqlite3.connect(os.path.join(folder, "shop.db"))
    db.executescript(
        "CREATE TABLE Products(Id INTEGER PRIMARY KEY, Name TEXT NOT NULL, Stock INTEGER NOT NULL, Note TEXT);"
        "CREATE TABLE Orders(Id INTEGER PRIMARY KEY, ProductId INTEGER NOT NULL, Quantity INTEGER NOT NULL);"
        "INSERT INTO Products VALUES (1,'pen',5,NULL),(2,'ink',1,'blue');"
        "INSERT INTO Orders VALUES (1,1,3);"
    )
    db.commit()
    db.close()


def free():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def start(name, command, port):
    folder = os.path.join(work, "run-" + name)
    shutil.rmtree(folder, ignore_errors=True)
    database(folder)
    env = dict(os.environ)
    env.update(
        ASPNETCORE_ENVIRONMENT="Production",
        ASPNETCORE_URLS=f"http://127.0.0.1:{port}",
        ADDR=f"127.0.0.1:{port}",
        Jwt__Key=KEY,
        Jwt__Password=secrets.token_hex(16),
        ConnectionStrings__Shop="Data Source=" + os.path.join(folder, "shop.db"),
    )
    log = open(os.path.join(work, name + ".log"), "w")
    process = subprocess.Popen(command, cwd=folder, env=env, stdout=log, stderr=log)
    for _ in range(200):
        try:
            socket.create_connection(("127.0.0.1", port), 1).close()
            return process
        except OSError:
            if process.poll() is not None:
                break
            time.sleep(0.1)
    process.kill()
    sys.exit(f"{name} did not start, see {work}/{name}.log")


def ask(port, verb, path, who, body):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
    headers = {"Origin": "https://a.example"}
    if verb == "OPTIONS":
        headers["Access-Control-Request-Method"] = "GET"
    if who:
        headers["Authorization"] = who
    if body:
        headers["Content-Type"] = "application/json"
    c.request(verb, path, body, headers)
    r = c.getresponse()
    text = r.read()
    seen = (r.status, r.getheader("Content-Type"), r.getheader("Access-Control-Allow-Origin"))
    if r.status >= 400:
        try:
            value = json.loads(text)
            value.pop("traceId", None)
            text = json.dumps(value, sort_keys=True).encode()
        except (ValueError, AttributeError):
            pass
    c.close()
    return seen + (text,)


ports = free(), free()
old = start("cs", ["dotnet", dll], ports[0])
try:
    new = start("new", [binary], ports[1])
except BaseException:
    old.kill()
    raise
same = closed = lenient = different = 0
try:
    for verb, path, body in ASKED:
        for name, who in WHO.items():
            a = ask(ports[0], verb, path, who, body)
            b = ask(ports[1], verb, path, who, body)
            if a == b:
                same += 1
            elif b[0] == 501 or (path == "/health" and b[0] == 404):
                closed += 1
            else:
                worse = b[0] < 400 <= a[0] or (a[0] in (401, 403) and b[0] not in (401, 403))
                lenient += worse
                different += not worse
                print("MORE LENIENT" if worse else "DIFFERENT", verb, path, name, "\n  C#  ", a, "\n  new ", b)
finally:
    old.kill()
    new.kill()
    old.wait()
    new.wait()
print(f"{same} equal, {closed} not answered by the new app, {different} different, {lenient} more lenient")
sys.exit(1 if different or lenient else 0)
