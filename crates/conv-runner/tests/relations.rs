//! Proof of addresses that any signed-in user may use, and of those that need a
//! relation in the database before they do anything: a made-up old app with
//! follows, favourites, comments and a feed, against itself and against a copy
//! with planted faults. It names no package: SQLite is the system's.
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
Db.Run(file, "create table if not exists Users(Id integer primary key, Name text)");
Db.Run(file, "create table if not exists Posts(Id integer primary key, Slug text, AuthorId integer references Users(Id))");
Db.Run(file, "create table if not exists Comments(Id integer primary key, PostId integer references Posts(Id), AuthorId integer references Users(Id), Body text)");
Db.Run(file, "create table if not exists Favs(PostId integer references Posts(Id), UserId integer references Users(Id), primary key(PostId, UserId))");
Db.Run(file, "create table if not exists Follows(ObserverId integer references Users(Id), TargetId integer references Users(Id), primary key(ObserverId, TargetId))");

// A token as JwtBearer reads one: who made it, for whom and until when.
string B(byte[] b) => Convert.ToBase64String(b).TrimEnd('=').Replace('+', '-').Replace('/', '_');
byte[] U(string t) => Convert.FromBase64String(t.Replace('-', '+').Replace('_', '/').PadRight((t.Length + 3) / 4 * 4, '='));
const long Life = 3600; //life
var SignsIn = true; //signs-in
long Now() => DateTimeOffset.UtcNow.ToUnixTimeSeconds();
string Mac(string signed) => B(HMACSHA256.HashData(key, Encoding.UTF8.GetBytes(signed)));
string Sign(string name)
{
    var signed = B(Encoding.UTF8.GetBytes("{\"alg\":\"HS256\",\"typ\":\"JWT\"}")) + "."
        + B(Encoding.UTF8.GetBytes($"{{\"sub\":\"{name}\",\"iss\":\"made\",\"aud\":\"made\",\"iat\":{Now()},\"exp\":{Now() + Life}}}"));
    return signed + "." + Mac(signed);
}
string Id(string sql) => Db.Read(file, sql).FirstOrDefault() ?? "";
// The id of who calls, or nothing.
string Me(HttpRequest r)
{
    var parts = r.Headers.Authorization.ToString().Replace("Bearer ", "").Split('.');
    if (parts.Length != 3 || Mac(parts[0] + "." + parts[1]) != parts[2]) return "";
    var c = System.Text.Json.JsonDocument.Parse(U(parts[1])).RootElement;
    if (c.GetProperty("iss").GetString() != "made" || c.GetProperty("aud").GetString() != "made") return "";
    if (c.GetProperty("exp").GetInt64() <= Now()) return "";
    return Id($"select Id from Users where Name = '{Db.Safe(c.GetProperty("sub").GetString())}'");
}
string Post(string slug) => Id($"select Id from Posts where Slug = '{Db.Safe(slug)}'");
IResult As(HttpRequest r, Func<string, IResult> then) => Me(r) is { Length: > 0 } me ? then(me) : Results.Unauthorized();
IResult OfPost(HttpRequest r, string slug, Action<string, string> write) => As(r, me =>
{
    var post = Post(slug);
    if (post == "") return Results.NotFound();
    write(me, post);
    return Results.Ok(new { done = true });
});
IResult OfUser(HttpRequest r, string name, Action<string, string> write) => As(r, me =>
{
    var other = Id($"select Id from Users where Name = '{Db.Safe(name)}'");
    if (other == "") return Results.NotFound();
    write(me, other);
    return Results.Ok(new { username = name });
});

var app = builder.Build();
app.MapPost("/api/users", (Login l) =>
{
    if (!SignsIn) return Results.StatusCode(501);
    if (Id($"select Id from Users where Name = '{Db.Safe(l.username)}'") == "")
        Db.Run(file, $"insert into Users(Name) values ('{Db.Safe(l.username)}')");
    return Results.Ok(new { username = l.username, token = Sign(l.username) });
});
app.MapPost("/api/users/login", (Login l) => SignsIn ? Results.Ok(new { token = Sign(l.username) }) : Results.StatusCode(501));
app.MapGet("/api/posts/feed", (HttpRequest r) => As(r, me => Results.Ok(Db.Read(file,
    $"select Slug from Posts where AuthorId in (select TargetId from Follows where ObserverId = {me}) order by Id" //feed
    ))));
app.MapPost("/api/posts", (HttpRequest r, NewPost p) => As(r, me =>
{
    Db.Run(file, $"insert into Posts(Slug, AuthorId) values ('{Db.Safe(p.title)}', {me})");
    return Results.Ok(new { slug = p.title });
}));
app.MapDelete("/api/posts/{slug}", (HttpRequest r, string slug) => As(r, me =>
{
    var post = Post(slug);
    if (post == "") return Results.NotFound();
    if (Id($"select AuthorId from Posts where Id = {post}") != me) return Results.StatusCode(403); //owner
    Db.Run(file, $"delete from Posts where Id = {post}");
    return Results.Ok(new { done = true });
}));
app.MapPost("/api/posts/{slug}/comments", (HttpRequest r, string slug, NewComment c) => OfPost(r, slug, (me, post) =>
    Db.Run(file, $"insert into Comments(PostId, AuthorId, Body) values ({post}, {me}, '{Db.Safe(c.body)}')") //comment
    ));
app.MapPost("/api/posts/{slug}/favorite", (HttpRequest r, string slug) => OfPost(r, slug, (me, post) =>
    Db.Run(file, $"insert or ignore into Favs(PostId, UserId) values ({post}, {me})") //favorite
    ));
app.MapDelete("/api/posts/{slug}/favorite", (HttpRequest r, string slug) => OfPost(r, slug, (me, post) =>
    Db.Run(file, $"delete from Favs where PostId = {post} and UserId = {me}") //unfavorite
    ));
app.MapGet("/api/profiles/{username}", (HttpRequest r, string username) => As(r, me =>
{
    var other = Id($"select Id from Users where Name = '{Db.Safe(username)}'");
    if (other == "") return Results.NotFound();
    var following = Id($"select 1 from Follows where ObserverId = {me} and TargetId = {other}") != "";
    return Results.Ok(new { username, following }); //following
}));
app.MapPost("/api/profiles/{username}/follow", (HttpRequest r, string username) => OfUser(r, username, (me, other) =>
    Db.Run(file, $"insert or ignore into Follows(ObserverId, TargetId) values ({me}, {other})")
    ));
app.MapDelete("/api/profiles/{username}/follow", (HttpRequest r, string username) => OfUser(r, username, (me, other) =>
    Db.Run(file, $"delete from Follows where ObserverId = {me} and TargetId = {other}") //unfollow
    ));
app.MapGet("/openapi/v1.json", () => Results.Text("""
{"openapi":"3.0.1","paths":{
"/api/users":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Login"}}}}}},
"/api/users/login":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Login"}}}}}},
"/api/posts":{"post":{"requestBody":{"content":{"application/json":{"schema":{"type":"object","properties":{"title":{"type":"string"}}}}}}}},
"/api/posts/{slug}/comments":{"post":{"requestBody":{"content":{"application/json":{"schema":{"type":"object","properties":{"body":{"type":"string"}}}}}}}},
"/api/posts/{slug}/favorite":{"post":{},"delete":{}},
"/api/profiles/{username}/follow":{"post":{},"delete":{}},
"/api/profiles/{username}":{"get":{}}
},"components":{"schemas":{"Login":{"type":"object","properties":{"username":{"type":"string"},"password":{"type":"string"}}}}}}
""", "application/json"));
app.Run();

record Login(string username, string password);
record NewPost(string title);
record NewComment(string body);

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

const ADDRESSES: [(&str, &str); 9] = [
    ("GET", "/api/profiles/{username}"),
    ("GET", "/api/posts/feed"),
    ("POST", "/api/posts"),
    ("DELETE", "/api/posts/{slug}"),
    ("POST", "/api/posts/{slug}/comments"),
    ("POST", "/api/posts/{slug}/favorite"),
    ("DELETE", "/api/posts/{slug}/favorite"),
    ("POST", "/api/profiles/{username}/follow"),
    ("DELETE", "/api/profiles/{username}/follow"),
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
        .map(|(method, path)| Route {
            method: (*method).into(),
            path: (*path).into(),
            guarded: true,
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
fn what_any_user_may_do_and_what_needs_a_relation_is_proven() {
    let old = source(PROGRAM);
    let done = run(old.path(), old.path());
    let all: Vec<_> = ADDRESSES
        .iter()
        .map(|(m, p)| (*m, *p, of(&done, m, p)))
        .collect();
    for (method, path, (state, why)) in all {
        assert_eq!(state, State::Proven, "{method} {path}: {why}");
    }
}

#[test]
fn planted_faults_of_relations_are_found() {
    let old = source(PROGRAM);
    let mut changed = PROGRAM.to_string();
    for (mark, with) in [
        // Shows authors that are not followed, to who follows anyone.
        (
            "//feed",
            r#"    $"select Slug from Posts where exists (select 1 from Follows where ObserverId = {me}) order by Id""#,
        ),
        // The first user's id for every comment.
        (
            "//comment",
            r#"    Db.Run(file, $"insert into Comments(PostId, AuthorId, Body) values ({post}, (select min(Id) from Users), '{Db.Safe(c.body)}')")"#,
        ),
        // Answers right, writes no row.
        ("//favorite", r#"    { }"#),
        // Each removes the other's row: the sum of both requests is the same.
        (
            "//unfavorite",
            r#"    Db.Run(file, $"delete from Favs where PostId = {post} and UserId <> {me}")"#,
        ),
        // Removes the relation of another user too.
        (
            "//unfollow",
            r#"    Db.Run(file, $"delete from Follows where TargetId = {other}")"#,
        ),
        // Nobody is ever followed.
        (
            "//following",
            r#"    return Results.Ok(new { username, following = false }); //"#,
        ),
        // The check of the owner is gone.
        ("//owner", ""),
    ] {
        changed = planted(&changed, mark, with);
    }
    let new = source(&changed);
    let done = run(old.path(), new.path());
    for (method, path) in [
        ("GET", "/api/profiles/{username}"),
        ("GET", "/api/posts/feed"),
        ("DELETE", "/api/posts/{slug}"),
        ("POST", "/api/posts/{slug}/comments"),
        ("POST", "/api/posts/{slug}/favorite"),
        ("DELETE", "/api/posts/{slug}/favorite"),
        ("DELETE", "/api/profiles/{username}/follow"),
    ] {
        let (state, why) = of(&done, method, path);
        assert_eq!(state, State::Different, "{method} {path}: {why}");
    }
}

/// The logins end after some seconds and the new app cannot sign anyone in, so
/// it is asked with the old app's: a fresh one each time.
#[test]
fn logins_that_end_soon_do_not_show_as_differences() {
    let short = planted(PROGRAM, "//life", "const long Life = 20; //life");
    let without = planted(&short, "//signs-in", "var SignsIn = false; //signs-in");
    let (old, new) = (source(&short), source(&without));
    let done = run(old.path(), new.path());
    for (method, path) in ADDRESSES {
        let (state, why) = of(&done, method, path);
        assert_eq!(state, State::Proven, "{method} {path}: {why}");
    }
}
