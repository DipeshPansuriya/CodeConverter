//! V3: a made-up old app and a made-up new app answer the same requests, each in
//! its own box with its own copy of the same database. Five differences are
//! planted in the new one. Neither names a package: SQLite is the system's.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use conv_runner::boxed::Consent;
use conv_runner::compare::{Ask, Comparison, Route, Side, Verdict, compare};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup>
</Project>
"#;

/// The `//1` to `//5` lines are where the new app is changed.
const PROGRAM: &str = r#"using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

var builder = WebApplication.CreateBuilder(args);
var key = Encoding.UTF8.GetBytes(builder.Configuration["Made:SigningKey"]!);
var file = builder.Configuration.GetConnectionString("Made")!.Replace("Data Source=", "");
Db.Run(file, "create table if not exists Items(Id integer primary key, Name text, Price integer)");
Db.Run(file, "create table if not exists Notes(Id integer primary key, Text text, At text, Ref text)");
Db.Run(file, "create table if not exists Users(Id integer primary key, Name text)");
Db.Run(file, "insert into Items(Id, Name, Price) select 1, 'made-up', 5 where not exists (select 1 from Items)");

string Sign(string name) => name + "." + Convert.ToHexString(HMACSHA256.HashData(key, Encoding.UTF8.GetBytes(name)));
bool LoggedIn(HttpRequest r)
{
    var parts = r.Headers.Authorization.ToString().Replace("Bearer ", "").Split('.');
    return parts.Length == 2 && Sign(parts[0]) == parts[0] + "." + parts[1];
}

var app = builder.Build();
app.MapPost("/api/register", (Login l) =>
{
    Db.Run(file, $"insert into Users(Name) values ('{Db.Safe(l.username)}')");
    return Results.Ok(new { token = Sign(Db.Safe(l.username)) });
});
app.MapGet("/api/same", () => Results.Ok(new { id = Guid.NewGuid(), at = DateTime.UtcNow, name = "made-up" }));
app.MapGet("/api/items", () => Results.Ok(Db.Read(file, "select Name from Items where Id = 1")
    .Select(n => new { name = n })));                                            //2
app.MapGet("/api/items/{id:int}", (int id) => id == 1
    ? Results.Ok(new { id, name = "made-up", price = 5 })                        //3
    : Results.NotFound());
app.MapPost("/api/items", (Item i) =>
{
    Db.Run(file, $"insert into Items(Name, Price) values ('{Db.Safe(i.name)}', 1)");
    return Results.Json(new { saved = true }, statusCode: 201);                  //1
});
app.MapPost("/api/notes", (Note n) =>
{
    Db.Run(file, $"insert into Notes(Text, At, Ref) values ('{Db.Safe(n.text)}', '{DateTime.UtcNow:O}', '{Guid.NewGuid()}')"); //4
    return Results.Ok(new { saved = true });
});
app.MapGet("/api/me", (HttpRequest r) => LoggedIn(r)                            //5
    ? Results.Ok(new { me = true })
    : Results.Unauthorized());
app.MapGet("/api/own", (HttpRequest r) => LoggedIn(r)                           //6
    ? Results.Ok(new { own = true })
    : Results.Unauthorized());
app.MapGet("/api/later", () => Results.Ok(new { later = true }));                //501
app.MapGet("/api/random", () => Results.Ok(new { n = Random.Shared.Next() }));
app.Run();

record Login(string username, string password);
record Item(string name);
record Note(string text);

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
"#;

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

fn route(method: &str, path: &str, guarded: bool) -> Route {
    Route {
        method: method.into(),
        path: path.into(),
        guarded,
    }
}

fn routes() -> Vec<Route> {
    vec![
        route("GET", "/api/same", false),
        route("GET", "/api/items", false),
        route("GET", "/api/items/{id:int}", false),
        route("POST", "/api/items", false),
        route("POST", "/api/notes", false),
        route("GET", "/api/me", true),
        route("GET", "/api/own", true),
        route("GET", "/api/later", false),
        route("GET", "/api/random", false),
        route("POST", "/api/register", false),
    ]
}

/// The bodies of the POST routes: the planted app has no OpenAPI document.
const DOCUMENT: &str = r##"app.MapGet("/openapi/v1.json", () => Results.Text("""
{"openapi":"3.0.1","paths":{
"/api/register":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Login"}}}}}},
"/api/items":{"post":{"requestBody":{"content":{"application/json":{"schema":{"type":"object","properties":{"name":{"type":"string"}}}}}}}},
"/api/notes":{"post":{"requestBody":{"content":{"application/json":{"schema":{"type":"object","properties":{"text":{"type":"string"}}}}}}}}
},"components":{"schemas":{"Login":{"type":"object","properties":{"username":{"type":"string"},"password":{"type":"string"}}}}}}
""", "application/json"));
app.Run();"##;

fn program() -> String {
    PROGRAM.replace("app.Run();", DOCUMENT)
}

fn run(old: &Path, new: Side<'_>) -> (Comparison, String) {
    run_with(&routes(), old, new)
}

/// As [`run`], with these routes of the graph beside the app's own document.
fn run_with(routes: &[Route], old: &Path, new: Side<'_>) -> (Comparison, String) {
    let consent = Consent::from_option(true).unwrap();
    let ask = Ask {
        app: None,
        new,
        routes,
    };
    let mut said = String::new();
    let done = compare(consent, old, &ask, &AtomicBool::new(false), &mut |line| {
        said.push_str(line);
        said.push('\n');
    });
    (done, said)
}

fn of<'a>(done: &'a Comparison, method: &str, path: &str) -> (&'a Verdict, String) {
    let found = done
        .routes
        .iter()
        .find(|r| r.method == method && r.path == path)
        .unwrap_or_else(|| panic!("{method} {path} is missing: {done:#?}"));
    (
        &found.verdict,
        format!("{} | {}", found.why, found.differences.join(" | ")),
    )
}

#[test]
fn five_planted_differences_are_found() {
    let old = source(&program());
    let mut changed = program();
    for (mark, with) in [
        (
            "//1",
            r#"    return Results.Json(new { saved = true }, statusCode: 200);"#,
        ),
        (
            "//2",
            r#"    .Select(n => new { name = n.ToUpperInvariant() })));"#,
        ),
        ("//3", r#"    ? Results.Ok(new { id, name = "made-up" })"#),
        ("//4", ""),
        ("//5", r#"app.MapGet("/api/me", (HttpRequest r) => true"#),
        // Takes a token without looking at its signature.
        (
            "//6",
            r#"app.MapGet("/api/own", (HttpRequest r) => r.Headers.Authorization.ToString().Contains('.')"#,
        ),
        (
            "//501",
            r#"app.MapGet("/api/later", () => Results.StatusCode(501));"#,
        ),
    ] {
        changed = planted(&changed, mark, with);
    }
    let new = source(&changed);
    let (done, said) = run(
        old.path(),
        Side::DotNet {
            source: new.path(),
            app: None,
        },
    );
    assert_eq!(done.failed, None, "{said}");
    for (method, path, word) in [
        ("POST", "/api/items", "status: old 201, new 200"),
        ("GET", "/api/items", r#"old "made-up", new "MADE-UP""#),
        ("GET", "/api/items/{id:int}", "new has no key `price`"),
        ("POST", "/api/notes", "a row was not written"),
        ("GET", "/api/me", "no login: status: old 401, new 200"),
        (
            "GET",
            "/api/own",
            "a changed login: status: old 401, new 200",
        ),
    ] {
        let (verdict, why) = of(&done, method, path);
        assert_eq!(
            *verdict,
            Verdict::Different,
            "{method} {path}: {why}\n{said}"
        );
        assert!(why.contains(word), "{method} {path}: {why}\n{said}");
    }
    let (verdict, why) = of(&done, "GET", "/api/same");
    assert_eq!(*verdict, Verdict::Same, "{why}\n{said}");
    // Anonymous, a user, another user and a changed login.
    let same = done.routes.iter().find(|r| r.path == "/api/same").unwrap();
    assert_eq!(same.requests, 4, "{why}");
    let (verdict, why) = of(&done, "GET", "/api/later");
    assert_eq!(*verdict, Verdict::NotCompared, "{why}");
    assert!(why.contains("501"), "{why}");
    let (verdict, why) = of(&done, "GET", "/api/random");
    assert_eq!(*verdict, Verdict::NotCompared, "{why}");
    assert!(why.contains("does not answer the same twice"), "{why}");
}

#[test]
fn the_old_app_against_itself_shows_no_difference() {
    let old = source(&program());
    let (done, said) = run(
        old.path(),
        Side::DotNet {
            source: old.path(),
            app: None,
        },
    );
    assert_eq!(done.failed, None, "{said}");
    assert!(
        done.routes.iter().all(|r| r.verdict != Verdict::Different),
        "{done:#?}"
    );
    for (method, path) in [
        ("GET", "/api/same"),
        ("GET", "/api/items"),
        ("GET", "/api/items/{id:int}"),
        ("POST", "/api/items"),
        ("POST", "/api/notes"),
        ("GET", "/api/me"),
    ] {
        let (verdict, why) = of(&done, method, path);
        assert_eq!(*verdict, Verdict::Same, "{method} {path}: {why}\n{said}");
    }
}

/// A new app that only answers 501, built here as `convert` builds its own.
#[test]
fn a_new_app_that_answers_501_is_not_compared() {
    let old = source(&program());
    let made = tempfile::tempdir().unwrap();
    let code = made.path().join("stub.rs");
    fs::write(
        &code,
        r#"use std::io::{Read, Write};
fn main() {
    let listener = std::net::TcpListener::bind(std::env::var("ADDR").unwrap()).unwrap();
    for mut to in listener.incoming().flatten() {
        let _ = to.read(&mut [0; 4096]);
        let _ = to.write_all(b"HTTP/1.1 501 -\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
}"#,
    )
    .unwrap();
    let program = made.path().join("stub");
    let built = Command::new("rustc")
        .arg(&code)
        .arg("-o")
        .arg(&program)
        .status()
        .unwrap();
    assert!(built.success());
    let (done, said) = run(old.path(), Side::Program(&program));
    assert_eq!(done.failed, None, "{said}");
    assert!(
        done.routes
            .iter()
            .all(|r| r.verdict == Verdict::NotCompared),
        "{done:#?}"
    );
    let (_, why) = of(&done, "GET", "/api/items");
    assert!(why.contains("501"), "{why}");
}

const WITH_FILES: &str = r#"var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();
app.UseStaticFiles();
app.MapGet("/", () => "made-up");
app.Run();
"#;

/// Row 2917. The build writes down where the web files are, as whole paths of
/// the box that built, some below `obj`: the next box has to start all the same.
#[test]
fn an_app_with_web_files_starts_in_the_second_box() {
    let old = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "App/App.csproj",
            r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup>
  <ItemGroup><ProjectReference Include="../Lib/Lib.csproj" /></ItemGroup>
</Project>
"#,
        ),
        ("App/Program.cs", WITH_FILES),
        ("App/wwwroot/favicon.ico", "made-up icon"),
        ("App/wwwroot/left/made-up.pfx", "made-up, not a key"),
        (
            "Lib/Lib.csproj",
            r#"<Project Sdk="Microsoft.NET.Sdk.Razor">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#,
        ),
        ("Lib/wwwroot/lib.txt", "made-up library file"),
        // A style of one page: the build writes its file below `obj`.
        ("App/Pages/Made.cshtml", "@page\n<p>made-up</p>\n"),
        ("App/Pages/Made.cshtml.css", "p { color: red; }\n"),
    ] {
        let path = old.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let routes = vec![
        route("GET", "/favicon.ico", false),
        route("GET", "/_content/Lib/lib.txt", false),
        route("GET", "/App.styles.css", false),
    ];
    let ask = Ask {
        app: Some("App/App.csproj"),
        new: Side::DotNet {
            source: old.path(),
            app: Some("App/App.csproj"),
        },
        routes: &routes,
    };
    let consent = Consent::from_option(true).unwrap();
    let mut said = String::new();
    let done = compare(
        consent,
        old.path(),
        &ask,
        &AtomicBool::new(false),
        &mut |l| {
            said.push_str(l);
            said.push('\n');
        },
    );
    assert_eq!(done.failed, None, "{said}");
    for path in ["/favicon.ico", "/_content/Lib/lib.txt", "/App.styles.css"] {
        let (verdict, why) = of(&done, "GET", path);
        assert_eq!(*verdict, Verdict::Same, "{path}: {why}\n{said}");
    }
    // What was not copied is said.
    let notes = done.notes.join("\n");
    assert!(
        notes.contains("App/wwwroot/left/made-up.pfx: may hold real secrets"),
        "{notes}"
    );
}

/// Row 2917: no OpenAPI document, so the body comes from the types of the
/// controller.
const ORDERS: &str = r#"using Microsoft.AspNetCore.Mvc;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.Run();

public record Line(string Sku, int Quantity);
public record Order(string CustomerName, List<Line> Lines);

[ApiController]
[Route("api/orders")]
public class OrdersController : ControllerBase
{
    [HttpPost]
    public IActionResult Create([FromBody] Order order) => Ok(new { count = order.Lines.Count });
}
"#;

#[test]
fn a_body_is_made_from_the_types_where_there_is_no_document() {
    let old = source(ORDERS);
    let routes = vec![route("POST", "/api/orders", false)];
    let ask = Ask {
        app: None,
        new: Side::DotNet {
            source: old.path(),
            app: None,
        },
        routes: &routes,
    };
    let consent = Consent::from_option(true).unwrap();
    let mut said = String::new();
    let done = compare(
        consent,
        old.path(),
        &ask,
        &AtomicBool::new(false),
        &mut |l| {
            said.push_str(l);
            said.push('\n');
        },
    );
    assert_eq!(done.failed, None, "{said}");
    let (verdict, why) = of(&done, "POST", "/api/orders");
    assert_eq!(*verdict, Verdict::Same, "{why}\n{said}");
    // The good body, one without a field and one with a wrong type.
    assert!(why.contains("a body without `customerName`"), "{why}");
    assert!(why.contains("a wrong type for `lines`"), "{why}");
}

/// Like CleanArchitecture: the database is made again at each start, the seeded
/// user's hash is new each time, a user is made by `register` and signs in by a
/// cookie only when `useCookies` says so.
const AGAIN: &str = r##"using System.Runtime.InteropServices;
using System.Security.Cryptography;

var builder = WebApplication.CreateBuilder(args);
var file = builder.Configuration.GetConnectionString("Named")!.Replace("Data Source=", "");
Db.Run(file, "drop table if exists Users");
Db.Run(file, "drop table if exists Things");
Db.Run(file, "create table Users(Id integer primary key, Name text, PasswordHash text)");
Db.Run(file, "create table Things(Id integer primary key, Name text, Stamp text)");
Db.Run(file, $"insert into Users(Name, PasswordHash) values ('made-up-admin', '{Hash()}')");
Db.Run(file, $"insert into Things(Name, Stamp) values ('first', '{Guid.NewGuid()}')");

string Hash() => Convert.ToHexString(RandomNumberGenerator.GetBytes(32));
var sessions = new HashSet<string>();
bool LoggedIn(HttpRequest r) => r.Cookies.TryGetValue("made", out var v) && sessions.Contains(v);     //word

var app = builder.Build();
app.MapPost("/api/register", (Login l) =>
{
    if (Db.Read(file, $"select Name from Users where Name = '{Db.Safe(l.email)}'").Count > 0) return Results.Conflict();
    Db.Run(file, $"insert into Users(Name, PasswordHash) values ('{Db.Safe(l.email)}', '{Hash()}')");
    return Results.Ok();
});
app.MapPost("/api/login", (Login l, bool? useCookies, HttpResponse answer) =>
{
    if (Db.Read(file, $"select Name from Users where Name = '{Db.Safe(l.email)}'").Count == 0) return Results.Unauthorized();
    var session = Hash();
    sessions.Add(session);
    if (useCookies != true) return Results.StatusCode(500);                     //login
    answer.Cookies.Append("made", session);
    return Results.Ok();
});
app.MapPost("/api/things", (HttpRequest r, Thing t) =>
{
    if (!LoggedIn(r)) return Results.Unauthorized();
    Db.Run(file, $"insert into Things(Name, Stamp) values ('{Db.Safe(t.name)}', 'x')");  //add
    return Results.Ok(new { saved = true });
});
app.MapDelete("/api/things/1", (HttpRequest r) =>
{
    if (!LoggedIn(r)) return Results.Unauthorized();
    Db.Run(file, "delete from Things where Id = 1");
    return Results.Ok(new { saved = true });
});
app.MapGet("/api/me", (HttpRequest r) => LoggedIn(r) ? Results.Ok(new { me = true }) : Results.Unauthorized());
// Like the developer's error page, which writes the headers of the request.
app.MapGet("/api/echo", (HttpRequest r) => Results.Text($"made-up page\nCookie: {r.Headers.Cookie}\nend"));
app.MapGet("/openapi/v1.json", () => Results.Text("""
{"openapi":"3.0.1","paths":{
"/api/register":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Login"}}}}}},
"/api/login":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Login"}}}}}},
"/api/things":{"post":{"security":[{"made":[]}],"requestBody":{"content":{"application/json":{"schema":{"type":"object","properties":{"name":{"type":"string"}}}}}}}},
"/api/things/1":{"delete":{"security":[{"made":[]}]}},
"/api/me":{"get":{"security":[{"made":[]}]}},
"/api/echo":{"get":{"security":[{"made":[]}]}}
},"components":{"schemas":{"Login":{"type":"object","properties":{"email":{"type":"string"},"password":{"type":"string"}}}}}}
""", "application/json"));
app.Run();

record Login(string email, string password);
record Thing(string name);

"##;

/// The planted app with its database named in the code only.
fn again(program: &str) -> tempfile::TempDir {
    let dir = source(&format!(
        "{program}{}",
        &PROGRAM[PROGRAM.find("static class Db").unwrap()..]
    ));
    fs::remove_file(dir.path().join("App/appsettings.json")).unwrap();
    dir
}

#[test]
fn a_start_that_makes_values_anew_does_not_hide_what_a_request_does() {
    let old = again(AGAIN);
    let (done, said) = run_with(
        &[],
        old.path(),
        Side::DotNet {
            source: old.path(),
            app: None,
        },
    );
    assert_eq!(done.failed, None, "{said}");
    for (method, path) in [
        ("GET", "/api/me"),
        ("GET", "/api/echo"),
        ("POST", "/api/things"),
        ("DELETE", "/api/things/1"),
        ("POST", "/api/register"),
        ("POST", "/api/login"),
    ] {
        let (verdict, why) = of(&done, method, path);
        // The login route answers 500 to all without `useCookies`.
        let wanted = match path {
            "/api/login" => Verdict::NotCompared,
            _ => Verdict::Same,
        };
        assert_eq!(*verdict, wanted, "{method} {path}: {why}\n{said}");
    }
    let (_, why) = of(&done, "POST", "/api/register");
    assert!(why.contains("value not compared"), "{why}");
    let text = done.to_json().to_string();
    assert!(
        !text.contains("Made-up-Passw0rd") && !text.contains("made="),
        "{text}"
    );
    assert!(text.contains("with and without a login"), "{text}");

    let changed = planted(AGAIN, "//add", r#"    Db.Run(file, "select 1");"#);
    let new = again(&changed);
    let (done, said) = run_with(
        &[],
        old.path(),
        Side::DotNet {
            source: new.path(),
            app: None,
        },
    );
    let (verdict, why) = of(&done, "POST", "/api/things");
    assert_eq!(*verdict, Verdict::Different, "{why}\n{said}");
    assert!(why.contains("a row was not written"), "{why}");
}

/// [`AGAIN`] taking `Token x` and not `Bearer x`, its login answering one.
fn takes_a_token() -> String {
    let program = planted(
        AGAIN,
        "//word",
        r#"bool LoggedIn(HttpRequest r) => r.Headers.Authorization.ToString().StartsWith("Token ") && sessions.Contains(r.Headers.Authorization.ToString()[6..]);"#,
    );
    planted(
        &program,
        "//login",
        r#"    sessions.Add("made-up-session"); return Results.Ok(new { user = new { token = "made-up-session" } });"#,
    )
}

/// The app takes `Token x` and not `Bearer x`: seen from its own answer.
#[test]
fn a_token_is_written_the_way_the_app_takes_it() {
    let old = again(&takes_a_token());
    let (done, said) = run_with(
        &[],
        old.path(),
        Side::DotNet {
            source: old.path(),
            app: None,
        },
    );
    let (verdict, why) = of(&done, "POST", "/api/things");
    assert_eq!(*verdict, Verdict::Same, "{why}\n{said}");
    // The login route is asked for a user that is there.
    let (verdict, why) = of(&done, "POST", "/api/login");
    assert_eq!(*verdict, Verdict::Same, "{why}\n{said}");
}

/// No route behind a login tells `Token` from `Bearer`: the result says that the
/// word was guessed, and does not leave a route turned down without a reason.
#[test]
fn a_token_word_that_no_route_shows_is_said_to_be_a_guess() {
    let mut program = takes_a_token();
    for path in ["/api/me", "/api/echo"] {
        let guarded = format!(r#""{path}":{{"get":{{"security":[{{"made":[]}}]}}}}"#);
        assert!(program.contains(&guarded), "{path}");
        program = program.replace(&guarded, &format!(r#""{path}":{{"get":{{}}}}"#));
    }
    let old = again(&program);
    let (done, said) = run_with(
        &[],
        old.path(),
        Side::DotNet {
            source: old.path(),
            app: None,
        },
    );
    let (verdict, why) = of(&done, "POST", "/api/things");
    assert_eq!(*verdict, Verdict::NotCompared, "{why}\n{said}");
    assert!(why.contains("`Bearer`, which is a guess"), "{why}\n{said}");
    let notes = done.notes.join("\n");
    assert!(notes.contains("`Bearer`, which is a guess"), "{notes}");
    let things = done
        .routes
        .iter()
        .find(|r| r.path == "/api/things")
        .unwrap();
    assert!(
        things.in_words().contains("a guess"),
        "{}",
        things.in_words()
    );
}

/// A converted app can ask for a key that the source holds in its code. It is
/// given a test one, and the result says so.
#[test]
fn a_new_app_that_asks_for_a_key_is_given_a_test_one() {
    let builder = "var builder = WebApplication.CreateBuilder(args);";
    let asks = format!(
        r#"{builder}
if (Environment.GetEnvironmentVariable(string.Join("__", "Made", "LegacyKey")) is null)
{{
    Console.Error.WriteLine("Start stopped: the setting Made:LegacyKey is not set");
    Environment.Exit(1);
}}"#
    );
    assert!(program().contains(builder));
    let old = source(&program());
    let new = source(&program().replacen(builder, &asks, 1));
    let (done, said) = run(
        old.path(),
        Side::DotNet {
            source: new.path(),
            app: None,
        },
    );
    assert_eq!(done.failed, None, "{said}");
    let (verdict, why) = of(&done, "GET", "/api/items");
    assert_eq!(*verdict, Verdict::Same, "{why}\n{said}");
    assert!(
        done.notes.iter().any(|n| n.contains("Made:LegacyKey")),
        "{:#?}",
        done.notes
    );
}
