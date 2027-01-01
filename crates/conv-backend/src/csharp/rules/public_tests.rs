//! Planted cases of the reach walk: each rule, both ways.

use std::collections::BTreeMap;

use conv_core::model::{Project, SourceFile};

use super::public::{Reach, reach, reach_at};

const HEAD: &str = "using System; using System.Linq; using System.Collections.Generic;\n\
using Microsoft.AspNetCore.Mvc; using MediatR;\nnamespace App;\n";

/// The controller `C`: `ctor` are its primary parameters, `body` its members.
fn controller(ctor: &str, body: &str) -> String {
    format!("[Route(\"x\")] public class C({ctor}) : ControllerBase {{ {body} }}\n")
}

fn get(expr: &str) -> String {
    format!("[HttpGet] public object Get() {{ {expr} }}")
}

fn run(source: &str) -> Reach {
    let project = Project {
        root: "/x".into(),
        files: vec![SourceFile::new("src/A.cs", format!("{HEAD}{source}"))],
        skipped: Vec::new(),
    };
    reach(&project, "src/A.cs", "C", "Get")
}

/// The reading of a route that writes (row 2983).
fn run_write(source: &str) -> Reach {
    let project = Project {
        root: "/x".into(),
        files: vec![SourceFile::new("src/A.cs", format!("{HEAD}{source}"))],
        skipped: Vec::new(),
    };
    let writes: &[String] = &[];
    let regexes = Default::default();
    let reading = (&[][..], Some(writes), &regexes);
    reach_at(&project, "src/A.cs", "C", "Get", None, &[], reading)
}

/// Row 2983: reading the clock changes nothing, when it is System's own.
#[test]
fn a_write_may_read_the_system_clock_and_nothing_like_it() {
    let c = |expr: &str, rest: &str| controller("", &get(expr)) + rest;
    let own = "public class Base : Vendor.Clock {}\n";
    for expr in [
        "return DateTime.UtcNow;",
        "return DateTimeOffset.UtcNow;",
        "return Guid.NewGuid();",
    ] {
        assert_eq!(run_write(&c(expr, "")), Reach::Clean, "{expr}");
    }
    for (name, source) in [
        ("local time", c("return DateTime.Now;", "")),
        ("today", c("return DateTime.Today;", "")),
        ("local offset", c("return DateTimeOffset.Now;", "")),
        ("another shared", c("return Guid.Shared;", "")),
        (
            "a project DateTime",
            c(
                "return DateTime.UtcNow;",
                &format!("{own}public class DateTime : Base {{}}\n"),
            ),
        ),
        (
            "a project DateTimeOffset",
            c(
                "return DateTimeOffset.UtcNow;",
                "public static class DateTimeOffset { }\n",
            ),
        ),
        (
            "a member called DateTime",
            c("return DateTime.UtcNow;", "")
                + "public class O { public Vendor.Clock DateTime { get; set; } }\n",
        ),
        (
            "a local called DateTime",
            c("var DateTime = 1; return DateTime.UtcNow;", ""),
        ),
    ] {
        let found = run_write(&source);
        assert!(matches!(found, Reach::Unknown(_)), "{name}: {found:?}");
    }
}

fn level(found: &Reach) -> &'static str {
    match found {
        Reach::Clean => "Clean",
        Reach::Saves(_) => "Saves",
        // `Request` is the reading of more than the caller.
        Reach::User(_) | Reach::Request(_) => "User",
        Reach::Unknown(_) => "Unknown",
    }
}

const DB: &str = "public class Tag { public string Id { get; set; } }\n\
public class Db : DbContext { public DbSet<Tag> Tags { get; set; } }\n";

/// A service `S` behind `IS`, used by the action.
fn service(members: &str) -> String {
    controller("IS s", &get("return s.Read();"))
        + "public interface IS { string Read(); }\n"
        + &format!("public class S : IS {{ {members} }}\n")
}

const ME: &str = "public class Me { private readonly IHttpContextAccessor _a; \
public Me(IHttpContextAccessor a) { _a = a; } \
public string Name() => _a.HttpContext.Request.Headers[\"x\"]; }\n";

fn cases() -> Vec<(&'static str, &'static str, String)> {
    let c = |ctor: &str, expr: &str, rest: &str| controller(ctor, &get(expr)) + rest;
    let tags = |expr: &str| c("Db db", expr, DB);
    let send = |rest: &str| {
        c("IMediator m", "return m.Send(new Q());", rest) + "public record Q : IRequest<int>;\n"
    };
    let handler = "public class H : IRequestHandler<Q, int> { public int Handle(Q q) => 1; }\n";
    let behaviour = "public interface IRead {}\n\
public class Tx<T, R>(Db db) : IPipelineBehavior<T, R> { public async Task<R> Handle(T request, \
RequestHandlerDelegate<R> next) { if (request is IRead) { return await next(); } \
db.Database.BeginTransaction(); return await next(); } }\n";
    vec![
        ("constant", "Clean", c("", "return 1;", "")),
        (
            "ef read",
            "Clean",
            tags("return db.Tags.OrderBy(x => x.Id).AsNoTracking().Select(x => x.Id).ToList();"),
        ),
        ("save changes", "Saves", tags("db.SaveChanges(); return 1;")),
        ("add", "Saves", tags("db.Tags.Add(new Tag()); return 1;")),
        ("remove", "Saves", tags("db.Remove(1); return 1;")),
        ("execute", "Saves", tags("return db.Tags.ExecuteDelete();")),
        (
            "raw sql",
            "Saves",
            tags("return db.Database.ExecuteSqlRaw(\"x\");"),
        ),
        (
            "tracker",
            "Saves",
            tags("return db.ChangeTracker.HasChanges();"),
        ),
        (
            "file write",
            "Saves",
            c("", "File.WriteAllText(\"a\", \"b\"); return 1;", ""),
        ),
        (
            "process",
            "Saves",
            c("", "Process.Start(\"a\"); return 1;", ""),
        ),
        (
            "cache",
            "Saves",
            c("IMemoryCache k", "return k.Get(\"a\");", ""),
        ),
        (
            "http client",
            "Saves",
            c("HttpClient h", "return h.GetStringAsync(\"a\");", ""),
        ),
        (
            "user property",
            "User",
            c("", "return User.Identity.Name;", ""),
        ),
        (
            "http context",
            "User",
            c("", "return HttpContext.TraceIdentifier;", ""),
        ),
        (
            "request header",
            "User",
            c("", "return Request.Headers[\"a\"];", ""),
        ),
        (
            "from header",
            "User",
            controller(
                "",
                "[HttpGet] public object Get([FromHeader] string a) => a;",
            ),
        ),
        (
            "authorize class",
            "User",
            "[Authorize] ".to_string() + &c("", "return 1;", ""),
        ),
        (
            "authorize base",
            "User",
            "[Route(\"x\")] public class C : B { [HttpGet] public object Get() => 1; }\n\
             [Authorize] public class B : ControllerBase {}\n"
                .into(),
        ),
        (
            "three calls deep through an interface",
            "User",
            service(
                "private readonly Me _me = new Me(null); public string Read() => One(); \
                     string One() => Two(); string Two() => _me.Name();",
            ) + ME,
        ),
        (
            "property of a base class",
            "User",
            c(
                "S s",
                "return s.Who;",
                "public class S : B {}\n\
               public class B { private readonly Me _me; public string Who => _me.Name(); }\n",
            ) + ME,
        ),
        (
            "static helper",
            "User",
            c(
                "",
                "return Help.Who(null);",
                "public static class Help { \
               public static string Who(IHttpContextAccessor a) => null; }\n",
            ),
        ),
        (
            "validator",
            "User",
            send(handler)
                + "public class V : AbstractValidator<Q> { public V(Me me) { \
               RuleFor(x => x).Must(x => me.Name() != null); } }\n"
                + ME,
        ),
        (
            "event handler",
            "User",
            send(
                "public class H(IMediator m) : IRequestHandler<Q, int> { public int Handle(Q q) \
                  { m.Publish(new E()); return 1; } }\n",
            ) + "public record E : INotification;\n\
                   public class Seen(Me me) : INotificationHandler<E> { public void Handle(E e) \
                   { me.Name(); } }\n"
                + ME,
        ),
        (
            "to string",
            "User",
            c(
                "",
                "return $\"{new T()}\";",
                "public class T { public override string ToString() \
               => Thread.CurrentPrincipal.Identity.Name; }\n",
            ),
        ),
        (
            "delegate in a field",
            "User",
            c(
                "S s",
                "return s.F();",
                "public class S { private readonly Me _me; public readonly Func<string> F; \
               public S() { F = () => _me.Name(); } }\n",
            ) + ME,
        ),
        (
            "save in dispose",
            "Saves",
            c(
                "Db db",
                "using var t = new T(db); return 1;",
                "public class T(Db db) : IDisposable \
               { public void Dispose() => db.SaveChanges(); }\n",
            ) + DB,
        ),
        (
            "same method name, the safe class",
            "Clean",
            c(
                "A a",
                "return a.Run();",
                "public class A { public int Run() => 1; }\n\
               public class B(Db db) { public int Run() => db.SaveChanges(); }\n",
            ) + DB,
        ),
        (
            "same method name, receiver not settled",
            "Saves",
            c(
                "A a",
                "return a.Make().Run();",
                "public class A { public int Run() => 1; \
               public A Make() => this; }\npublic class B(Db db) { public int Run() => \
               db.SaveChanges(); }\n",
            ) + DB,
        ),
        (
            "extension method",
            "Saves",
            c(
                "Db db",
                "return db.Tags.Where(x => x.Id == null).Count();",
                "public static class X { public static IQueryable<Tag> Where(this DbSet<Tag> s, \
               Func<Tag, bool> f) { File.Delete(\"a\"); return s; } }\n",
            ) + DB,
        ),
        (
            "second implementation elsewhere",
            "User",
            service("public string Read() => \"a\";")
                + "namespace Other { public class S2 : App.IS { private readonly App.Me _m; \
                   public string Read() => _m.Name(); } }\n"
                + ME,
        ),
        (
            "override of a virtual",
            "Saves",
            c(
                "B b",
                "return b.Run();",
                "public class B { public virtual int Run() => 1; }\n\
               public class D : B { public override int Run() { File.Delete(\"a\"); return 1; } }\n",
            ),
        ),
        (
            "one safe implementation",
            "Clean",
            service("public string Read() => \"a\";"),
        ),
        (
            "no implementation",
            "Unknown",
            c(
                "IS s",
                "return s.Read();",
                "public interface IS { string Read(); }\n",
            ),
        ),
        (
            "registered package implementation",
            "Unknown",
            service("public string Read() => \"a\";")
                + "public static class Set { public static void Up(IServiceCollection x) \
                   { x.AddScoped<IS, Vendor.Thing>(); } }\n",
        ),
        (
            "unknown package call",
            "Unknown",
            c("", "return Vendor.Thing.Do();", ""),
        ),
        (
            "unknown injected package",
            "Unknown",
            c("IMapper p", "return p.Map(1);", ""),
        ),
        (
            "unknown base class",
            "Unknown",
            c("", "return new T();", "public class T : VendorBase {}\n"),
        ),
        (
            "unknown attribute",
            "Unknown",
            "[Vendor] ".to_string() + &c("", "return 1;", ""),
        ),
        ("clock", "Unknown", c("", "return DateTime.UtcNow;", "")),
        (
            "reflection",
            "Unknown",
            c("", "return 1.GetType().GetProperties();", ""),
        ),
        (
            "activator",
            "Unknown",
            c("", "return Activator.CreateInstance(typeof(int));", ""),
        ),
        (
            "dynamic",
            "Unknown",
            c("", "dynamic d = 1; return d.Go();", ""),
        ),
        (
            "service provider",
            "Unknown",
            c("IServiceProvider p", "return p.GetService(null);", ""),
        ),
        (
            "compiled tree",
            "Unknown",
            c(
                "",
                "Expression<Func<int>> e = () => 1; return e.Compile()();",
                "",
            ),
        ),
        (
            "unsafe",
            "Unknown",
            c("", "unsafe { int* p = null; } return 1;", ""),
        ),
        (
            "native",
            "Unknown",
            c(
                "",
                "return N.F();",
                "public static class N { [DllImport(\"x\")] \
               public static extern int F(); }\n",
            ),
        ),
        (
            "source generated",
            "Unknown",
            c(
                "M m",
                "return m.Go();",
                "public partial class M { public partial int Go(); }\n",
            ),
        ),
        (
            "if block",
            "Unknown",
            c("", "\n#if DEBUG\nreturn 2;\n#endif\nreturn 1;", ""),
        ),
        (
            "syntax error",
            "Unknown",
            c("", "return 1;", "public class Z { void (( }\n"),
        ),
        (
            "cycle ends",
            "Clean",
            c("", "return A();", "").replace(
                "public object Get()",
                "int A() => B(); int B() => A(); public object Get()",
            ),
        ),
        (
            "too large",
            "Unknown",
            c("", "return F0();", "").replace(
                "public object Get()",
                &((0..4000)
                    .map(|i| format!("int F{i}() => F{}(); ", i + 1))
                    .collect::<String>()
                    + "int F4000() => 1; public object Get()"),
            ),
        ),
        ("request and handler", "Clean", send(handler)),
        ("request without handler", "Unknown", send("")),
        (
            "handler saves",
            "Saves",
            send(
                "public class H(Db db) : IRequestHandler<Q, int> { public int Handle(Q q) \
                  => db.SaveChanges(); }\n",
            ) + DB,
        ),
        (
            "behaviour begins a transaction",
            "Saves",
            send(handler) + behaviour + DB,
        ),
        (
            "behaviour read through",
            "Clean",
            c("IMediator m", "return m.Send(new Q());", handler)
                + "public record Q : IRequest<int>, IRead;\n"
                + behaviour
                + DB,
        ),
        (
            "marked request reading the user",
            "User",
            c("IMediator m", "return m.Send(new Q());", "")
                + "public record Q : IRequest<int>, IRead;\n\
                   public class H(Me me) : IRequestHandler<Q, int> { public string Handle(Q q) \
                   => me.Name(); }\n"
                + behaviour
                + DB
                + ME,
        ),
        (
            "getter of the result",
            "User",
            c(
                "",
                "return new T();",
                "public class T { private readonly Me _m; \
               public string Name => _m.Name(); }\n",
            ) + ME,
        ),
        (
            "setter of a parameter",
            "Saves",
            controller("", "[HttpGet] public object Get(P p) => 1;")
                + "public class P { public int A { set { File.Delete(\"a\"); } } }\n",
        ),
        (
            "validatable parameter",
            "Saves",
            controller("", "[HttpGet] public object Get(P p) => 1;")
                + "public class P : IValidatableObject { public IEnumerable<object> \
                   Validate(object c) { File.Delete(\"a\"); yield break; } }\n",
        ),
        (
            "static constructor",
            "Saves",
            c(
                "",
                "return T.A;",
                "public static class T { public const int B = 1; \
               static T() { File.Delete(\"a\"); } public static readonly int A = 1; }\n",
            ),
        ),
        (
            "operator",
            "Saves",
            c(
                "",
                "return new T() + new T();",
                "public class T { public static T operator +(T a, \
               T b) { File.Delete(\"a\"); return a; } }\n",
            ),
        ),
        (
            "local function",
            "Saves",
            c(
                "",
                "int F() { File.Delete(\"a\"); return 1; } return F();",
                "",
            ),
        ),
        (
            "filter on the class",
            "User",
            "[TypeFilter(typeof(F))] ".to_string()
                + &c(
                    "",
                    "return 1;",
                    "public class F : IActionFilter { public void \
                     OnActionExecuting(ActionExecutingContext c) { var u = c.HttpContext; } }\n",
                ),
        ),
        (
            "partial part",
            "Saves",
            c(
                "T t",
                "return 1;",
                "public partial class T {}\npublic partial class T \
               { public T() { File.Delete(\"a\"); } }\n",
            ),
        ),
        (
            "state set elsewhere",
            "Unknown",
            c(
                "Who w",
                "return w.Id;",
                "public class Who { public int Id { get; set; } }\n",
            ),
        ),
        (
            "mutable static",
            "Unknown",
            c(
                "",
                "return T.A;",
                "public static class T { public static int A; }\n",
            ),
        ),
        (
            "same request name in another class",
            "Clean",
            c(
                "IMediator m",
                "return m.Send(new One.Query());",
                "public class One { \
               public record Query : IRequest<int>; public class H : IRequestHandler<Query, int> \
               { public int Handle(Query q) => 1; } }\n\
               public class Two { public record Query : IRequest<int>; public class H(Db db) : \
               IRequestHandler<Query, int> { public int Handle(Query q) => db.SaveChanges(); } }\n",
            ) + DB,
        ),
        (
            "overload named like a library method",
            "Saves",
            c(
                "Db db",
                "return db.Add(1);",
                "public class Db : DbContext { public int Add(int a) => a; }\n",
            ),
        ),
        (
            "override that calls its base",
            "Saves",
            c(
                "Db db",
                "return db.Add(1);",
                "public class Db : DbContext { public override object Add(object a) => base.Add(a); }\n",
            ),
        ),
        (
            "save override read by a read",
            "Clean",
            c(
                "Db db",
                "return 1;",
                "public class Db : DbContext { public override int SaveChanges() => _who.Name(); }\n",
            ),
        ),
        (
            "save override when saving",
            "Saves",
            c(
                "Db db",
                "return db.SaveChanges();",
                "public class Db : DbContext { public override int SaveChanges() => base.SaveChanges(); }\n",
            ),
        ),
        (
            "design time factory",
            "Clean",
            tags("return 1;")
                + "public class F : IDesignTimeDbContextFactory<Db> { public Db \
                   CreateDbContext(string[] a) => new Vendor.Thing(); }\n",
        ),
        (
            "another request with the same answer",
            "Clean",
            c("IMediator m", "return m.Send(new Q());", handler)
                + "public record Q : IRequest<Dto>; public class Dto {}\n\
                   public record W : IRequest<Dto>;\n\
                   public class WH(Db db) : IRequestHandler<W, Dto> { public Dto Handle(W w) \
                   { db.SaveChanges(); return null; } }\n"
                + DB,
        ),
        (
            "a constant of a class runs nothing of it",
            "Clean",
            c(
                "",
                "return O.Name;",
                "public class O { public const string Name = \"a\"; \
               public DateTime At => DateTime.UtcNow; }\n",
            ),
        ),
        (
            "a static field of a class runs its static constructor",
            "Saves",
            c(
                "",
                "return O.Name;",
                "public class O { public static readonly string Name = \"a\"; \
               static O() { File.Delete(\"a\"); } }\n",
            ),
        ),
        (
            "other action of the controller",
            "Clean",
            controller(
                "Db db",
                &(get("return 1;") + " [HttpPost] public int Post() => db.SaveChanges();"),
            ) + DB,
        ),
    ]
}

#[test]
fn planted_cases() {
    let cases = cases();
    assert!(cases.len() >= 40);
    let mut wrong = BTreeMap::new();
    for (name, want, source) in &cases {
        let got = run(source);
        if level(&got) != *want {
            wrong.insert(*name, (*want, got));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}: {wrong:#?}",
        wrong.len(),
        cases.len()
    );
}

#[test]
fn the_chain_names_the_way() {
    let source = controller("Db db", &get("db.SaveChanges(); return 1;")) + DB;
    assert_eq!(run(&source), Reach::Saves("C.Get calls SaveChanges".into()));
}

#[test]
fn a_missing_action_is_unknown() {
    assert_eq!(level(&run("public class C {}")), "Unknown");
}

/// Prints each route of the samples that are there; the samples are only read.
#[test]
#[ignore = "report: needs fixtures/cache"]
fn print_the_samples() {
    let cache = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/cache");
    let root = std::env::var("SAMPLES").unwrap_or_else(|_| cache.into());
    let mut samples: Vec<_> = std::fs::read_dir(root).unwrap().flatten().collect();
    samples.sort_by_key(|e| e.file_name());
    for sample in samples {
        super::public::print(&sample.path());
    }
}

/// Karan F1: what writes, what reads the caller and what is not followed are
/// each kept; a higher one never hides that something writes.
#[test]
fn writing_and_reading_the_caller_do_not_hide_each_other() {
    let read = "var who = User.Identity;";
    let write = "File.AppendAllText(\"log\", \"x\");";
    let unread = "dynamic d = 1;";
    let session = "HttpContext.Session.SetString(\"a\", \"b\");";
    let cookie = "HttpContext.Response.Cookies.Append(\"a\", \"b\");";
    let out = "var m = SignInManager.SignOutAsync();";
    let direct = |a: &str, b: &str| controller("", &get(&format!("{a} {b} return 1;")));
    let served = |a: &str, b: &str| {
        controller("IS s", &get(&format!("{a} s.Run(); return 1;")))
            + "public interface IS { void Run(); }\n"
            + &format!("public class S : IS {{ public void Run() {{ {b} }} }}\n")
    };
    let mut wrong = Vec::new();
    for (one, two, want) in [
        (read, write, "Saves"),
        (read, unread, "Unknown"),
        (write, unread, "Unknown"),
        (read, session, "Request"),
        (read, cookie, "Request"),
        (read, out, "Request"),
    ] {
        for (a, b) in [(one, two), (two, one)] {
            for source in [direct(a, b), served(a, b)] {
                let found = run(&source);
                let got = match found {
                    Reach::Request(_) => "Request",
                    _ => level(&found),
                };
                if got != want {
                    wrong.push(format!("{a} {b}: {found:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Security review part 3, F2: the project's own method of that name can give
/// any object, so such a factory is not read.
#[test]
fn a_factory_that_asks_by_a_name_the_project_declares_is_not_read() {
    for name in ["GetRequiredService", "GetService"] {
        let source = controller("", "[HttpGet] public object Get(Box b) => b.N;")
            + "public class Box { public string N { get; set; } }\n"
            + &format!(
                "public static class Setup {{ public static void Add(IServiceCollection x) {{ \
x.AddScoped<IDisposable>(p => p.{name}<MemoryStream>()); }} \
public static T {name}<T>(this object o) => default; }}\n"
            );
        let found = run(&source);
        assert_ne!(level(&found), "Clean", "{name}: {found:?}");
    }
}

#[path = "public/attacks.rs"]
mod attacks;

#[test]
fn a_parameter_sent_on_reaches_its_one_handler_alone() {
    let types = "public record Q : IRequest<int>;\n\
public record P : IRequest<int>;\n\
public class Db : DbContext { }\n\
public class Reads : IRequestHandler<Q, int> { public int Handle(Q q) => 1; }\n\
public class Writes(Db db) : IRequestHandler<P, int> { public int Handle(P p) => db.SaveChanges(); }\n";
    let action = |body: &str| {
        controller(
            "IMediator m",
            &format!("[HttpGet] public object Get(Q q) {{ {body} }}"),
        )
    };
    let narrowed = action("return m.Send(q);");
    assert_eq!(level(&run(&format!("{narrowed}{types}"))), "Clean");
    // Not proven: every handler can be the one.
    for (body, more) in [
        ("q = null; return m.Send(q);", ""),
        ("return m.Send(q);", "public record Sub : Q;\n"),
        (
            "return m.Send(q);",
            "public class Too : IRequestHandler<Q, int> { public int Handle(Q q) => 2; }\n",
        ),
        (
            "return m.Send(q);",
            "public class Any<T> : IRequestHandler<T, int> { public int Handle(T t) => 2; }\n",
        ),
        ("object o = q; return m.Send(o);", ""),
    ] {
        let source = format!("{}{types}{more}", action(body));
        assert_ne!(level(&run(&source)), "Clean", "{body} {more}");
    }
}

/// Row 2989, L2: a second handler whose request or interface is spelled
/// through an alias is not told apart, so no send is followed.
#[test]
fn a_handler_spelled_through_an_alias_closes_the_send() {
    let types = "namespace App {\n\
public record Q : IRequest<int>;\n\
public class Db : DbContext { }\n\
public class Reads : IRequestHandler<Q, int> { public int Handle(Q q) => 1; }\n\
}\n";
    let second = |using: &str, base: &str| {
        format!(
            "namespace Other {{ {using} public class Writes(Db db) : {base} {{ public int Handle(Q q) => db.SaveChanges(); }} }}\n"
        )
    };
    for send in ["return m.Send(q);", "return m.Send(new Q());"] {
        let action = controller(
            "IMediator m",
            &format!("[HttpGet] public object Get(Q q) {{ {send} }}"),
        );
        let clean = run(&format!("{action}{types}"));
        assert_eq!(level(&clean), "Clean", "{send}: {clean:?}");
        for (using, base) in [
            ("using A = App.Q;", "IRequestHandler<A, int>"),
            ("using IH = MediatR.IRequestHandler<App.Q, int>;", "IH"),
            (
                "global using IH = MediatR.IRequestHandler<App.Q, int>;",
                "IH",
            ),
        ] {
            let source = format!("{action}{types}{}", second(using, base));
            assert_ne!(level(&run(&source)), "Clean", "{send} {using}");
        }
    }
}

/// Row 2983, ownership: that a write reads the caller is not hidden by that it
/// saves, and more of the request than the caller still closes it.
#[test]
fn a_write_that_saves_still_says_it_reads_the_caller() {
    let types = "public class Db : DbContext { }\n";
    let get = |body: &str| {
        let action = controller("Db db", &get(body));
        run_write(&format!("{action}{types}"))
    };
    let reads = get("var name = User.Identity.Name; return db.SaveChanges();");
    assert!(
        matches!(&reads, Reach::Saves(way) if way.ends_with(super::public::AND_READS)),
        "{reads:?}"
    );
    let plain = get("return db.SaveChanges();");
    assert!(
        matches!(&plain, Reach::Saves(way) if !way.ends_with(super::public::AND_READS)),
        "{plain:?}"
    );
    let more = get("var key = Request.Headers[\"K\"]; return db.SaveChanges();");
    assert!(matches!(more, Reach::Request(_)), "{more:?}");
}

/// Row 3025: a name in a property pattern is read, and two enums of libraries.
#[test]
fn a_property_pattern_reads_and_library_enums_are_known() {
    let c = |expr: &str, rest: &str| controller("", &get(expr)) + rest;
    let plain = "public class Flags { public bool On { get; private set; } }\n";
    let runs = "public class Flags { public bool On => Vendor.Gate.Open(); }\n";
    let ask = "Flags f = new Flags(); return f is { On: true };";
    assert_eq!(run(&c(ask, plain)), Reach::Clean);
    assert_ne!(run(&c(ask, runs)), Reach::Clean);
    for expr in [
        "return CascadeMode.Stop;",
        "return PasswordVerificationResult.SuccessRehashNeeded;",
    ] {
        assert_eq!(run(&c(expr, "")), Reach::Clean, "{expr}");
    }
    let own =
        "public static class CascadeMode { public static object Stop => Vendor.Gate.Open(); }\n";
    assert_ne!(run(&c("return CascadeMode.Stop;", own)), Reach::Clean);
}

/// Row 3025: `request.User` of a request class is not who calls.
#[test]
fn a_user_property_of_a_request_is_not_the_caller() {
    use super::accounts::with_accounts;
    let c = |ctor: &str, get: &str, rest: &str| controller(ctor, get) + rest;
    let request = "public class Ask { public string User { get; set; } }\n";
    let asked = "[HttpGet] public object Get(Ask ask) { return ask.User; }";
    let found = with_accounts(true, || run(&c("", asked, request)));
    assert_eq!(found, Reach::Clean);
    let off = with_accounts(false, || run(&c("", asked, request)));
    assert_ne!(off, Reach::Clean);
    // The controller's own, and one of a class of a library, still are.
    for (get, rest) in [
        (
            "[HttpGet] public object Get() { return this.User; }",
            request,
        ),
        ("[HttpGet] public object Get() { return User; }", request),
        (
            "[HttpGet] public object Get(Vendor.Context ask) { return ask.User; }",
            request,
        ),
        (
            asked,
            "public class Ask : Vendor.Hub { public string User { get; set; } }\n",
        ),
    ] {
        let found = with_accounts(true, || run(&c("", get, rest)));
        assert_ne!(found, Reach::Clean, "{get} {rest}");
    }
}

/// Row 3014: a value of EF's `EntityState` is a constant, and nothing else by
/// that name is.
#[test]
fn a_state_of_ef_is_no_call() {
    let ef = "using Microsoft.EntityFrameworkCore;\n";
    let asked = controller("", &get("return EntityState.Modified;"));
    let under = |using: &str, source: &str| {
        let project = Project {
            root: "/x".into(),
            files: vec![SourceFile::new(
                "src/A.cs",
                format!("{using}{HEAD}{source}"),
            )],
            skipped: Vec::new(),
        };
        reach(&project, "src/A.cs", "C", "Get")
    };
    assert_eq!(under(ef, &asked), Reach::Clean);
    for (name, using, source) in [
        ("without EF", "", asked.clone()),
        (
            "a class of the project",
            ef,
            asked.clone() + "public class EntityState : Vendor.State {}\n",
        ),
        (
            "not a state",
            ef,
            controller("", &get("return EntityState.Anything;")),
        ),
    ] {
        let found = under(using, &source);
        assert!(matches!(found, Reach::Unknown(_)), "{name}: {found:?}");
    }
}
