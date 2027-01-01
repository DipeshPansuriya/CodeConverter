//! Accounts: a made-up old app where a user registers, signs in and changes
//! their own name, mail and password, with salted hashes; against itself and
//! against copies with one planted fault each. SQLite is the system's.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use conv_core::front::State;
use conv_runner::boxed::Consent;
use conv_runner::compare::{Ask, Comparison, Route, Side, compare};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup>
</Project>
"#;

/// The `//name` lines are where the new app is changed.
const PROGRAM: &str = r##"using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

var builder = WebApplication.CreateBuilder(args);
var key = Encoding.UTF8.GetBytes(builder.Configuration["Made:SigningKey"]!);
var file = builder.Configuration.GetConnectionString("Made")!.Replace("Data Source=", "");
Db.Run(file, "create table if not exists Users(Id integer primary key, Name text, Email text, Salt text, Hash text)");

string B(byte[] b) => Convert.ToBase64String(b).TrimEnd('=').Replace('+', '-').Replace('/', '_');
byte[] U(string t) => Convert.FromBase64String(t.Replace('-', '+').Replace('_', '/').PadRight((t.Length + 3) / 4 * 4, '='));
string Mac(string signed) => B(HMACSHA256.HashData(key, Encoding.UTF8.GetBytes(signed)));
long Now() => DateTimeOffset.UtcNow.ToUnixTimeSeconds();
string Sign(string id)
{
    var signed = B(Encoding.UTF8.GetBytes("{\"alg\":\"HS256\",\"typ\":\"JWT\"}")) + "."
        + B(Encoding.UTF8.GetBytes($"{{\"sub\":\"{id}\",\"iss\":\"made\",\"aud\":\"made\",\"iat\":{Now()},\"exp\":{Now() + 3600}}}"));
    return signed + "." + Mac(signed);
}
string Me(HttpRequest r)
{
    var parts = r.Headers.Authorization.ToString().Replace("Bearer ", "").Split('.');
    if (parts.Length != 3 || Mac(parts[0] + "." + parts[1]) != parts[2]) return "";
    var c = System.Text.Json.JsonDocument.Parse(U(parts[1])).RootElement;
    if (c.GetProperty("iss").GetString() != "made" || c.GetProperty("aud").GetString() != "made") return "";
    if (c.GetProperty("exp").GetInt64() <= Now()) return "";
    return Db.Read(file, $"select Id from Users where Id = {Db.Safe(c.GetProperty("sub").GetString())}").FirstOrDefault() ?? "";
}
string Hashed(string password, string salt) => Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(salt + password)));
string Stored(string password, string salt) =>
    Hashed(password, salt); //stored
bool Taken(string name, string email, string but) => Db.Read(file,
    $"select Id from Users where (Name = '{Db.Safe(name)}' or Email = '{Db.Safe(email)}') and Id <> {but}").Count > 0;

var app = builder.Build();
app.MapPost("/api/users", (Account a) =>
{
    if (Taken(a.username, a.email, "0")) return Results.Conflict(new { error = "taken" }); //register-taken
    var salt = Convert.ToHexString(RandomNumberGenerator.GetBytes(8));
    Db.Run(file, $"insert into Users(Name, Email, Salt, Hash) values ('{Db.Safe(a.username)}', '{Db.Safe(a.email)}', '{salt}', '{Stored(a.password, salt)}')");
    var id = Db.Read(file, "select max(Id) from Users")[0];
    return Results.Ok(new { username = a.username, token = Sign(id) });
});
app.MapPost("/api/users/login", (Login l) =>
{
    var row = Db.Read(file, $"select Id || ':' || Salt || ':' || Hash from Users where Email = '{Db.Safe(l.email)}'").FirstOrDefault()?.Split(':');
    if (row is null || row.Length != 3 || Hashed(l.password, row[1]) != row[2]) return Results.Unauthorized();
    return Results.Ok(new { token = Sign(row[0]) });
});
app.MapPut("/api/user", (HttpRequest r, Account a) =>
{
    var me = Me(r);
    if (me == "") return Results.Unauthorized();
    if (Taken(a.username, a.email, me)) return Results.Conflict(new { error = "taken" }); //change-taken
    var salt = Convert.ToHexString(RandomNumberGenerator.GetBytes(8));
    var row = me; //row
    Db.Run(file, $"update Users set Name = '{Db.Safe(a.username)}', Email = '{Db.Safe(a.email)}', Salt = '{salt}', Hash = '{Stored(a.password, salt)}' where Id = {row}"); //change
    return Results.Ok(new { username = a.username });
});
app.MapGet("/api/user", (HttpRequest r) =>
{
    var me = Me(r);
    return me == "" ? Results.Unauthorized() : Results.Ok(new { username = Db.Read(file, $"select Name from Users where Id = {me}")[0] });
});
app.MapGet("/openapi/v1.json", () => Results.Text("""
{"openapi":"3.0.1","paths":{
"/api/users":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Account"}}}}}},
"/api/users/login":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Login"}}}}}},
"/api/user":{"get":{"security":[{"b":[]}]},"put":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Account"}}}}}}
},"components":{"schemas":{
"Account":{"type":"object","properties":{"username":{"type":"string"},"email":{"type":"string"},"password":{"type":"string"}}},
"Login":{"type":"object","properties":{"email":{"type":"string"},"password":{"type":"string"}}}}}}
""", "application/json"));
app.Run();

record Account(string username, string email, string password);
record Login(string email, string password);

static class Db
{
    const string Lib = "/usr/lib/libsqlite3.dylib";
    [DllImport(Lib)] static extern int sqlite3_open([MarshalAs(UnmanagedType.LPUTF8Str)] string file, out IntPtr db);
    [DllImport(Lib)] static extern int sqlite3_close(IntPtr db);
    [DllImport(Lib)] static extern int sqlite3_prepare_v2(IntPtr db, [MarshalAs(UnmanagedType.LPUTF8Str)] string sql, int n, out IntPtr row, IntPtr tail);
    [DllImport(Lib)] static extern int sqlite3_step(IntPtr row);
    [DllImport(Lib)] static extern IntPtr sqlite3_column_text(IntPtr row, int column);
    [DllImport(Lib)] static extern int sqlite3_finalize(IntPtr row);

    public static string Safe(string? text) => (text ?? "").Replace("'", "''");

    public static List<string> Read(string file, string sql)
    {
        var found = new List<string>();
        if (sqlite3_open(file, out var db) != 0) throw new Exception("made-up: cannot open");
        if (sqlite3_prepare_v2(db, sql, -1, out var row, IntPtr.Zero) != 0) throw new Exception("made-up: bad sql");
        while (sqlite3_step(row) == 100) found.Add(Marshal.PtrToStringUTF8(sqlite3_column_text(row, 0)) ?? "");
        sqlite3_finalize(row);
        sqlite3_close(db);
        return found;
    }
    public static void Run(string file, string sql) => Read(file, sql);
}
"##;

const ADDRESSES: [(&str, &str, bool); 4] = [
    ("GET", "/api/user", true),
    ("POST", "/api/users", false),
    ("POST", "/api/users/login", false),
    ("PUT", "/api/user", true),
];

fn source(program: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("App/App.csproj", PROJECT),
        ("App/Program.cs", program),
        (
            "App/appsettings.json",
            r#"{"ConnectionStrings":{"Made":"Data Source=made.db"},"Made":{"SigningKey":""}}"#,
        ),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

/// Replaces the line that ends in `mark` with `with`.
fn planted(program: &str, mark: &str, with: &str) -> String {
    let mut hit = false;
    let lines: Vec<&str> = program
        .lines()
        .map(|line| {
            if line.ends_with(mark) {
                hit = true;
                with
            } else {
                line
            }
        })
        .collect();
    assert!(hit, "{mark}");
    lines.join("\n")
}

fn run(old: &Path, new: &Path) -> Comparison {
    let routes: Vec<Route> = ADDRESSES
        .iter()
        .map(|(method, path, guarded)| Route {
            method: (*method).into(),
            path: (*path).into(),
            guarded: *guarded,
        })
        .collect();
    let ask = Ask {
        app: None,
        new: Side::DotNet {
            source: new,
            app: None,
        },
        routes: &routes,
    };
    let consent = Consent::from_option(true).unwrap();
    let done = compare(consent, old, &ask, &AtomicBool::new(false), &mut |line| {
        println!("{line}")
    });
    assert_eq!(done.failed, None);
    done
}

fn of(done: &Comparison, method: &str, path: &str) -> (State, String) {
    let found = done
        .routes
        .iter()
        .find(|r| r.method == method && r.path == path)
        .unwrap_or_else(|| panic!("{method} {path} is missing: {done:#?}"));
    println!("{method} {path}: {:?}: {}", found.state, found.proof);
    (found.state, found.proof.clone())
}

#[test]
fn registering_signing_in_and_changing_oneself_are_proven() {
    let old = source(PROGRAM);
    let done = run(old.path(), old.path());
    let all: Vec<_> = ADDRESSES
        .iter()
        .map(|(m, p, _)| (*m, *p, of(&done, m, p)))
        .collect();
    for (method, path, (state, why)) in all {
        assert_eq!(state, State::Proven, "{method} {path}: {why}");
    }
}

/// One fault at a time: each has to show on its own.
#[test]
fn planted_faults_of_accounts_are_found() {
    let old = source(PROGRAM);
    let faults: [(&str, &str, &str, (&str, &str)); 6] = [
        (
            "the first user's row is changed",
            "//row",
            r#"    var row = "1";"#,
            ("PUT", "/api/user"),
        ),
        (
            "answers right, changes nothing",
            "//change",
            "",
            ("PUT", "/api/user"),
        ),
        (
            "takes a name that is used",
            "//register-taken",
            "",
            ("POST", "/api/users"),
        ),
        (
            "clear text",
            "//stored",
            "    password; //stored",
            ("POST", "/api/users"),
        ),
        (
            "a fixed hash",
            "//stored",
            r#"    new string('A', 64); //stored"#,
            ("POST", "/api/users"),
        ),
        (
            "nothing stored",
            "//stored",
            r#"    ""; //stored"#,
            ("POST", "/api/users"),
        ),
    ];
    let mut missed = Vec::new();
    for (name, mark, with, (method, path)) in faults {
        let new = source(&planted(PROGRAM, mark, with));
        let done = run(old.path(), new.path());
        println!("fault: {name}");
        let (state, why) = of(&done, method, path);
        if state != State::Different {
            missed.push(format!("{name}: {method} {path}: {state:?}: {why}"));
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}
