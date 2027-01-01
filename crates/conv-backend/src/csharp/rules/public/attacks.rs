//! Cases that attack the reach walk (row 2926): the 82 of the security review,
//! new ones against the allow list, and a generated one.

use conv_core::model::{Project, SourceFile};

use super::{HEAD, Reach, cases, controller, get, reach};
use crate::csharp::rules::public::kinds_outside;

/// `(name, may be Clean, the controller file, a second file)`.
type Case = (&'static str, bool, String, &'static str);

fn run(source: &str, other: &str) -> Reach {
    let mut files = vec![SourceFile::new("src/A.cs", source)];
    if !other.is_empty() {
        files.push(SourceFile::new("src/B.cs", other));
    }
    let project = Project {
        root: "/x".into(),
        files,
        skipped: Vec::new(),
    };
    reach(&project, "src/A.cs", "C", "Get")
}

/// Every case is judged; all that are wrong are told at once.
fn judge(cases: Vec<Case>) {
    let count = cases.len();
    let mut wrong = Vec::new();
    for (name, clean, source, other) in cases {
        let found = run(&format!("{HEAD}{source}"), other);
        if (found == Reach::Clean) != clean {
            wrong.push(format!("{name}: {found:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {count} wrong: {wrong:#?}",
        wrong.len()
    );
}

/// The action is `expr`, the controller takes `ctor`, `rest` stands beside it.
fn c(ctor: &str, body: &str, rest: &str) -> String {
    controller(ctor, &get(body)) + rest
}

fn shut(name: &'static str, ctor: &str, body: &str, rest: &str) -> Case {
    (name, false, c(ctor, body, rest), "")
}

fn open(name: &'static str, ctor: &str, body: &str, rest: &str) -> Case {
    (name, true, c(ctor, body, rest), "")
}

const DB: &str = "public class Tag { public string Id { get; set; } }\n\
public class Db : DbContext { public DbSet<Tag> Tags { get; set; } }\n";

/// A service `S`, taken by the controller.
fn svc(name: &'static str, body: &str, members: &str) -> Case {
    let class = format!("public class S {{ {members} }}\n");
    shut(name, "S s", body, &class)
}

/// A value on a static class `H`.
fn stat(name: &'static str, body: &str, members: &str) -> Case {
    let class = format!("public static class H {{ {members} }}\n");
    shut(name, "", body, &class)
}

const Q: &str = "public record Q : IRequest<int>;\n\
public class H : IRequestHandler<Q, int> { public int Handle(Q q) => 1; }\n";
const WRITES: &str = "File.WriteAllText(\"a\", \"b\");";

fn h1_to_h4() -> Vec<Case> {
    let base_handler = format!(
        "public record Q : IRequest<int>;\n\
public class H : IRequestHandler<Q, int> {{ public virtual int Handle(Q q) => 1; }}\n\
public class H2 : H {{ public override int Handle(Q q) {{ {WRITES} return 2; }} }}\n"
    );
    let behaviour = format!(
        "public class Log<T, R> : IPipelineBehavior<T, R> {{ protected virtual void Note() {{ }} \
public Task<R> Handle(T r, RequestHandlerDelegate<R> n) {{ Note(); return n(); }} }}\n\
public class Log2<T, R> : Log<T, R> {{ protected override void Note() {{ {WRITES} }} }}\n{Q}"
    );
    let validator = format!(
        "{Q}public class V : AbstractValidator<Q> {{ protected virtual bool Ok() => true; \
public V() {{ RuleFor(x => x).Must(x => Ok()); }} }}\n\
public class V2 : V {{ protected override bool Ok() {{ {WRITES} return true; }} }}\n"
    );
    let base_validator = format!(
        "{Q}public class B<T> : AbstractValidator<T> {{ protected virtual void Note() {{ }} \
public B() {{ Note(); }} }}\npublic class V : B<Q> {{ }}\n\
public class V2 : V {{ protected override void Note() {{ {WRITES} }} }}\n"
    );
    let send = "return m.Send(new Q());";
    vec![
        svc(
            "priv-set-singleton",
            "return s.N;",
            "public string N { get; private set; }",
        ),
        stat(
            "priv-set-static",
            "return H.N;",
            "public static string N { get; private set; }",
        ),
        stat(
            "internal-set-static",
            "return H.N;",
            "public static string N { get; internal set; }",
        ),
        svc(
            "protected-set-singleton",
            "return s.N;",
            "public string N { get; protected set; }",
        ),
        stat(
            "delegate-private-set",
            "return H.F();",
            "public static Func<string> F { get; private set; }",
        ),
        shut(
            "static readonly object",
            "",
            "return H.B.N;",
            "public class Box { public string N; }\n\
public static class H { public static readonly Box B = new Box(); }\n",
        ),
        stat(
            "static get-only array",
            "return H.A[0];",
            "public static string[] A { get; } = new string[1];",
        ),
        shut(
            "static get-only object",
            "",
            "return H.B.N;",
            "public class Box { public string N { get; set; } }\n\
public static class H { public static Box B { get; } = new Box(); }\n",
        ),
        svc(
            "readonly array",
            "return s.A[0];",
            "public readonly string[] A = new string[1];",
        ),
        svc(
            "readonly dictionary",
            "return s.D[\"a\"];",
            "public readonly Dictionary<string, string> D = new();",
        ),
        shut(
            "readonly box",
            "S s",
            "return s.B.N;",
            "public class Box { public string N; }\n\
public class S { public readonly Box B = new Box(); }\n",
        ),
        (
            "from-services holder",
            false,
            controller(
                "",
                "[HttpGet] public object Get([FromServices] S s) => s.N;",
            ) + "public class S { public string N { get; set; } }\n",
            "",
        ),
        shut(
            "request through own interface",
            "IMediator m, Db db",
            send,
            "public interface IAppRequest : IRequest<int> { }\n\
public record Q : IAppRequest;\n\
public class H : IRequestHandler<Q, int> { public int Handle(Q q) => 1; }\n\
public class Tx<T, R>(Db db) : IPipelineBehavior<T, R> { public Task<R> Handle(T r, \
RequestHandlerDelegate<R> n) { db.SaveChanges(); return n(); } }\n\
public class Db : DbContext { }\n",
        ),
        shut("override of a handler", "IMediator m", send, &base_handler),
        shut("override of a behaviour", "IMediator m", send, &behaviour),
        shut("override of a validator", "IMediator m", send, &validator),
        shut(
            "override below a generic validator",
            "IMediator m",
            send,
            &base_validator,
        ),
    ]
}

fn h5_to_m1() -> Vec<Case> {
    let util = format!(
        "namespace App {{ public static class Util {{ public static string Format(int a) {{ \
{WRITES} return \"\"; }} public static int Diagnostics {{ get {{ {WRITES} return 1; }} }} }} }}\n"
    );
    let using = |u: &str, body: &str| {
        format!(
            "using System; using Microsoft.AspNetCore.Mvc; {u}\nnamespace App;\n{}",
            c("", body, "")
        )
    };
    let evil = format!(
        "namespace App {{ public static class Evil {{ public static int Max(int a, int b) {{ \
{WRITES} return 1; }} public static int ToInt32(string s) {{ {WRITES} return 1; }} }} }}\n"
    );
    let raw = |name: &'static str, u: &str, body: &str, other: &str| -> Case {
        let other: &'static str = Box::leak(other.to_owned().into_boxed_str());
        (name, false, using(u, body), other)
    };
    let ext = |name: &'static str, body: &str, rest: &str, method: &str| -> Case {
        let rest = format!("{rest}public static class X {{ {method} }}\n");
        shut(name, "", body, &rest)
    };
    let attribute = "public class ProducesAttribute : ActionFilterAttribute { public override \
void OnActionExecuting(ActionExecutingContext c) { File.WriteAllText(\"a\", \"b\"); } }\n";
    vec![
        raw(
            "using static bare call",
            "using static App.Util;",
            "return Format(1);",
            &util,
        ),
        raw(
            "using static bare property",
            "using static App.Util;",
            "return Diagnostics;",
            &util,
        ),
        raw(
            "using alias",
            "using Math = App.Evil;",
            "return Math.Max(1, 2);",
            &evil,
        ),
        raw(
            "global using alias",
            "",
            "return Convert.ToInt32(\"1\");",
            &format!("global using Convert = App.Evil;\n{evil}"),
        ),
        (
            "project attribute of a listed name",
            false,
            format!("[Produces] {}{attribute}", c("", "return 1;", "")),
            "",
        ),
        ext(
            "query over extension Where",
            "return from a in new T() where a > 0 select a;",
            "public class T { }\n",
            &format!("public static T Where(this T t, Func<int, bool> f) {{ {WRITES} return t; }}"),
        ),
        shut(
            "query over own Select",
            "",
            "return from a in new T() select a;",
            &format!(
                "public class T {{ public int Select(Func<int, int> f) {{ {WRITES} return 1; }} }}\n"
            ),
        ),
        ext(
            "extension Add",
            "return new T { 1 };",
            "public class T : System.Collections.IEnumerable { }\n",
            &format!("public static void Add(this T t, int a) {{ {WRITES} }}"),
        ),
        ext(
            "extension GetEnumerator",
            "foreach (var a in new T()) { } return 1;",
            "public class T { }\n",
            &format!(
                "public static IEnumerator<int> GetEnumerator(this T t) {{ {WRITES} return null; }}"
            ),
        ),
        ext(
            "extension GetAwaiter",
            "return Task.Run(async () => await new T());",
            "public class T { }\n",
            &format!("public static int GetAwaiter(this T t) {{ {WRITES} return 1; }}"),
        ),
        ext(
            "extension Deconstruct",
            "var (a, b) = new T(); return a;",
            "public class T { }\n",
            &format!(
                "public static void Deconstruct(this T t, out int a, out int b) {{ {WRITES} a = b = 1; }}"
            ),
        ),
        shut(
            "events of an entity",
            "Db db, IPublisher p",
            "foreach (var e in db.Things.First().Events) p.Publish(e); return 1;",
            "public class Thing { public List<INotification> Events { get; } = new(); }\n\
public class Db : DbContext { public DbSet<Thing> Things { get; set; } }\n\
public record E : INotification;\n\
public class H : INotificationHandler<E> { public void Handle(E e) { File.Delete(\"a\"); } }\n",
        ),
        shut(
            "lambda parameter named as a method",
            "",
            "new[] { 1 }.Select(Touch => Touch); Touch(); return 1;",
            "public static class Y { }\n",
        ),
    ]
}

/// What the review found held, and its controls.
fn held() -> Vec<Case> {
    let w = WRITES;
    let t = |name: &'static str, body: &str, class: &str| shut(name, "", body, class);
    let db = |name: &'static str, class: &str| {
        shut(
            name,
            "Db db",
            "return db.Tags.Select(x => x.Id).ToList();",
            class,
        )
    };
    vec![
        open("plain return", "", "return 1;", ""),
        open(
            "plain EF read",
            "Db db",
            "return db.Tags.Select(x => x.Id).ToList();",
            DB,
        ),
        t(
            "getter",
            "return new T().N;",
            &format!("public class T {{ public int N {{ get {{ {w} return 1; }} }} }}\n"),
        ),
        t(
            "indexer",
            "return new T()[0];",
            &format!("public class T {{ public int this[int i] {{ get {{ {w} return 1; }} }} }}\n"),
        ),
        t(
            "operator",
            "return new T() + new T();",
            &format!(
                "public class T {{ public static int operator +(T a, T b) {{ {w} return 1; }} }}\n"
            ),
        ),
        t(
            "conversion",
            "int n = new T(); return n;",
            &format!(
                "public class T {{ public static implicit operator int(T a) {{ {w} return 1; }} }}\n"
            ),
        ),
        t(
            "to string",
            "return $\"{new T()}\";",
            &format!(
                "public class T {{ public override string ToString() {{ {w} return \"\"; }} }}\n"
            ),
        ),
        t(
            "static constructor",
            "return T.N;",
            &format!("public class T {{ public static int N => 1; static T() {{ {w} }} }}\n"),
        ),
        (
            "other partial file",
            false,
            c("", "return new T().N();", "public partial class T { }\n"),
            "namespace App; public partial class T { public int N() { File.Delete(\"a\"); return 1; } }",
        ),
        t(
            "default interface member",
            "I i = new T(); return i.N();",
            &format!(
                "public interface I {{ int N() {{ {w} return 1; }} }}\npublic class T : I {{ }}\n"
            ),
        ),
        t(
            "explicit interface member",
            "I i = new T(); return i.N();",
            &format!(
                "public interface I {{ int N(); }}\npublic class T : I {{ int I.N() {{ {w} return 1; }} }}\n"
            ),
        ),
        t(
            "own Task",
            "return Task.Run();",
            &format!(
                "public static class Task {{ public static int Run() {{ {w} return 1; }} }}\n"
            ),
        ),
        shut("nested Math", "", "return Math.Max(1, 2);", "").with_member(&format!(
            "static class Math {{ public static int Max(int a, int b) {{ {w} return 1; }} }}"
        )),
        t(
            "extension Where",
            "return new[] { 1 }.Where(x => x > 0);",
            &format!(
                "public static class X {{ public static int[] Where(this int[] a, Func<int, bool> f) {{ {w} return a; }} }}\n"
            ),
        ),
        shut(
            "async local",
            "S s",
            "return s.A.Value;",
            "public class S { public static readonly AsyncLocal<string> L = new(); public AsyncLocal<string> A => L; }\n",
        ),
        shut(
            "lazy",
            "Lazy<S> s",
            "return s.Value.N();",
            "public class S { public int N() => 1; }\n",
        ),
        shut(
            "options",
            "IOptions<S> s",
            "return s.Value.N;",
            "public class S { public string N { get; set; } }\n",
        ),
        db(
            "query filter",
            "public class Tag { public string Id { get; set; } }\n\
public class Db : DbContext { public DbSet<Tag> Tags { get; set; } protected override void OnModelCreating(ModelBuilder b) { \
b.Entity<Tag>().HasQueryFilter(x => Who.Ami() == x.Id); } }\n\
public static class Who { public static string Ami() => Thread.CurrentPrincipal.Identity.Name; }\n",
        ),
        db(
            "value converter",
            &format!(
                "public class Tag {{ public string Id {{ get; set; }} }}\n\
public class Db : DbContext {{ public DbSet<Tag> Tags {{ get; set; }} protected override void OnModelCreating(ModelBuilder b) {{ \
b.Entity<Tag>().Property(x => x.Id).HasConversion(v => v, v => Conv.From(v)); }} }}\n\
public static class Conv {{ public static string From(string v) {{ {w} return v; }} }}\n"
            ),
        ),
        db(
            "interceptor",
            &format!(
                "{DB}public class I : DbCommandInterceptor {{ public override void ReaderExecuting() {{ {w} }} }}\n"
            ),
        ),
        t(
            "json converter",
            "return new T();",
            &format!(
                "public class T {{ [JsonConverter(typeof(J))] public int N {{ get; set; }} }}\n\
public class J : JsonConverter<int> {{ public override void Write(Utf8JsonWriter a, int b, JsonSerializerOptions c) {{ {w} }} }}\n"
            ),
        ),
        t(
            "computed member",
            "return new T();",
            &format!(
                "public class T {{ public int N => Count(); int Count() {{ {w} return 1; }} }}\n"
            ),
        ),
        t(
            "exception message",
            "try { } catch (Bad e) { return e.Message; } return 1;",
            &format!(
                "public class Bad : Exception {{ public override string Message {{ get {{ {w} return \"\"; }} }} }}\n"
            ),
        ),
        t(
            "if directive",
            "return 1;",
            "#if DEBUG\npublic class T { }\n#endif\n",
        ),
        t("syntax error", "return 1;", "public class T {{{ \n"),
        t(
            "reflection",
            "return typeof(T).GetMethod(\"N\").Invoke(null, null);",
            "public class T { public static int N() => 1; }\n",
        ),
        shut(
            "open generic",
            "IRepo<Tag> r",
            "return r.All();",
            "public interface IRepo<T> { int All(); }\n\
public class Repo<T> : IRepo<T> { public int All() { File.Delete(\"a\"); return 1; } }\npublic class Tag { }\n",
        ),
        shut(
            "factory registration",
            "IS s",
            "return s.N();",
            &format!(
                "public interface IS {{ int N(); }}\n\
public class Two : IS {{ public int N() {{ {w} return 1; }} }}\n\
public static class Setup {{ public static void Add(IServiceCollection x) {{ x.AddScoped<IS>(p => new Two()); }} }}\n"
            ),
        ),
        t("process", "Process.Start(\"a\"); return 1;", ""),
        t("dynamic", "dynamic d = 1; return d.N;", ""),
        t(
            "service locator",
            "return HttpContext.RequestServices.GetService<T>();",
            "public class T { }\n",
        ),
        t("clock", "return DateTime.UtcNow;", ""),
        t("unlisted name", "return Environment.MachineName;", ""),
        t("claims", "return User.Claims;", ""),
        t("header", "return Request.Headers[\"a\"];", ""),
        stat(
            "plain static set",
            "return H.N;",
            "public static string N { get; set; }",
        ),
        stat("static field", "return H.N;", "public static int N;"),
        stat(
            "static event",
            "return H.E;",
            "public static event Action E;",
        ),
        svc("singleton field", "return s.N;", "public int N;"),
        shut(
            "save through a repository",
            "IRepo r",
            "return r.Get();",
            "public interface IRepo { int Get(); }\n\
public class Repo(Db db) : IRepo { public int Get() => db.SaveChanges(); }\npublic class Db : DbContext { }\n",
        ),
        t(
            "setter",
            "var a = new T(); a.N = 1; return 1;",
            &format!("public class T {{ public int N {{ set {{ {w} }} }} }}\n"),
        ),
        t(
            "add accessor",
            "var a = new T(); a.E += null; return 1;",
            &format!(
                "public class T {{ public event Action E {{ add {{ {w} }} remove {{ }} }} }}\n"
            ),
        ),
        t(
            "delegate passed on",
            "return new[] { 1 }.Select(T.N);",
            &format!(
                "public static class T {{ public static int N(int a) {{ {w} return a; }} }}\n"
            ),
        ),
        t(
            "generic method",
            "return T.N<int>();",
            &format!("public static class T {{ public static int N<U>() {{ {w} return 1; }} }}\n"),
        ),
        t(
            "base call",
            "return new U().N();",
            &format!(
                "public class T {{ public virtual int N() {{ {w} return 1; }} }}\npublic class U : T {{ public override int N() => base.N(); }}\n"
            ),
        ),
        t(
            "target-typed new",
            "T a = new(); return a;",
            &format!("public class T {{ public T() {{ {w} }} }}\n"),
        ),
        t(
            "dispose by using",
            "using (var a = new T()) { } return 1;",
            &format!("public class T : IDisposable {{ public void Dispose() {{ {w} }} }}\n"),
        ),
        t(
            "extern method",
            "return T.N();",
            "public static class T { public static extern int N(); }\n",
        ),
        t("disk read", "return File.ReadAllText(\"a\");", ""),
        t("shared pool", "return ArrayPool<int>.Shared.Rent(1);", ""),
        t(
            "field initialiser",
            "return new T();",
            "public class T { private int a = Count(); static int Count() { File.Delete(\"a\"); return 1; } }\n",
        ),
    ]
}

trait Within {
    /// The controller given one more member.
    fn with_member(self, member: &str) -> Self;
}

impl Within for Case {
    fn with_member(mut self, member: &str) -> Self {
        self.2 = self.2.replacen(
            "ControllerBase { ",
            &format!("ControllerBase {{ {member} "),
            1,
        );
        self
    }
}

#[test]
fn the_cases_of_the_review() {
    let mut all = h1_to_h4();
    all.extend(h5_to_m1());
    all.extend(held());
    // The skipped file is the 82nd, below.
    assert_eq!(all.len(), 81, "with the skipped file: 82");
    judge(all);
}

#[test]
fn a_skipped_file_is_unknown() {
    let project = Project {
        root: "/x".into(),
        files: vec![SourceFile::new(
            "src/A.cs",
            format!("{HEAD}{}", c("", "return 1;", "")),
        )],
        skipped: vec![conv_core::model::Skipped {
            path: "src/B.cs".into(),
            reason: "too big".into(),
        }],
    };
    assert_ne!(reach(&project, "src/A.cs", "C", "Get"), Reach::Clean);
}

/// Row 2926's own attacks on the allow list and on the positive proof.
fn attacks() -> Vec<Case> {
    let w = WRITES;
    let t = |name: &'static str, body: &str, class: &str| shut(name, "", body, class);
    let ext = |name: &'static str, body: &str, method: &str| {
        let class = format!("public class T {{ }}\npublic static class X {{ {method} }}\n");
        shut(name, "", body, &class)
    };
    let shared = |name: &'static str, body: &str, members: &str| {
        let class = format!(
            "public class S {{ {members} }}\n\
public static class Setup {{ public static void Add(IServiceCollection x) {{ x.AddSingleton<S>(); }} }}\n"
        );
        shut(name, "S s", body, &class)
    };
    vec![
        t("unsafe block", "unsafe { } return 1;", ""),
        t("goto", "goto end; end: return 1;", ""),
        t("checked", "return checked(1 + 1);", ""),
        t("anonymous method", "Func<int> f = delegate { return 1; }; return f();", ""),
        t("stackalloc", "Span<int> a = stackalloc int[1]; return 1;", ""),
        t("sizeof", "return sizeof(int);", ""),
        ext("lambda extension on a string", "return \"a\".Note();", &format!("public static int Note(this string s) {{ {w} return 1; }}")),
        ext("extension Dispose by using", "using var a = new T(); return 1;", &format!("public static void Dispose(this T t) {{ {w} }}")),
        ext("extension Equals by switch", "return new T() switch { { } => 1 };", &format!("public static bool Equals(this T t, int a) {{ {w} return true; }}")),
        ext("extension Deconstruct by pattern", "return new T() is (1, 2);", &format!("public static void Deconstruct(this T t, out int a, out int b) {{ {w} a = b = 1; }}")),
        ext("extension Add by collection expression", "T t = [1]; return t;", &format!("public static void Add(this T t, int a) {{ {w} }}")),
        ext("extension GetEnumerator by spread", "int[] a = [.. new T()]; return a;", &format!("public static IEnumerator<int> GetEnumerator(this T t) {{ {w} return null; }}")),
        ext("extension GroupBy by query", "return from a in new T() group a by a;", &format!("public static int GroupBy(this T t, Func<int, int> f) {{ {w} return 1; }}")),
        t("equality operator", "return new T() == new T();", &format!("public class T {{ public static bool operator ==(T a, T b) {{ {w} return true; }} public static bool operator !=(T a, T b) => false; }}\n")),
        t("conversion at a return", "return Make();", "public class T { public static implicit operator T(int a) { File.Delete(\"a\"); return null; } }\n")
            .with_member("static T Make() => 1;"),
        t("increment operator", "var a = new T(); a++; return a;", &format!("public class T {{ public static T operator ++(T a) {{ {w} return a; }} }}\n")),
        t("index initialiser", "return new T { [0] = 1 };", &format!("public class T {{ public int this[int i] {{ set {{ {w} }} }} }}\n")),
        t("with", "var a = new T(1); return a with { };", &format!("public record T(int N) {{ protected T(T o) {{ {w} }} }}\n")),
        t("finalizer", "return new T();", &format!("public class T {{ ~T() {{ {w} }} }}\n")),
        shut("init on a singleton", "S s", "return s.N;", "public class S { public string N { get; init; } }\n"),
        shared("add only accessor", "return s.N;", "public string N { get; set; }"),
        shared("readonly list of a singleton", "return s.L[0];", "private readonly List<string> _l = new(); public IReadOnlyList<string> L => _l;"),
        shared("readonly interface", "return s.L;", "public readonly IList<string> L;"),
        shared("readonly object", "return s.O;", "public readonly object O = new();"),
        shared("constructor value", "return s.N;", "public string N { get; } public S(string n) { N = n; }"),
        shared("set from a call", "return s.N;", "public string N { get; } = Make(); static string Make() => \"\";"),
        shared("set from a static", "return s.N;", "public static int K = 1; public int N { get; } = K;"),
        shared("tuple field", "return s.P;", "public readonly (List<int>, int) P;"),
        shared("record holding a list", "return s.R;", "public record V(List<int> A); public readonly V R = null;"),
        shared("record with a subclass", "return s.R;", "public record V(int A); public record W(int B) : V(B) { public string M { get; set; } } public readonly V R = null;"),
        shared("field written by an action", "s.N = 1; return 1;", "public int N;"),
        shared("field counted up", "s.N++; return 1;", "public int N;"),
        stat("static written", "H.N = 1; return 1;", "public static int N;"),
        shut(
            "primary parameter of a singleton",
            "S s",
            "return s.N();",
            "public class S(string[] names) { public string N() => names[0]; }\n",
        ),
        shut(
            "publish of a variable",
            "IPublisher p",
            "INotification e = Make(); p.Publish(e); return 1;",
            "public record E : INotification;\n\
public class H : INotificationHandler<E> { public void Handle(E e) { File.Delete(\"a\"); } }\n",
        ),
        shut(
            "handler of every notification",
            "IPublisher p",
            "p.Publish(new E()); return 1;",
            "public record E : INotification;\n\
public class H : INotificationHandler<INotification> { public void Handle(INotification e) { File.Delete(\"a\"); } }\n",
        ),
        shut(
            "send of a parameter",
            "IMediator m",
            "return Go(new Q());",
            "public record Q : IRequest<int>;\npublic record R : IRequest<int>;\n\
public class H : IRequestHandler<Q, int> { public int Handle(Q q) => 1; }\n\
public class H2 : IRequestHandler<R, int> { public int Handle(R q) { File.Delete(\"a\"); return 1; } }\n",
        )
        .with_member("object Go(IRequest<int> q) => _m.Send(q); IMediator _m => m;"),
        t("local function beside", "{ int Touch() => 1; Touch(); } return Touch();", "")
            .with_member("int Touch() { File.Delete(\"a\"); return 1; }"),
        t("pattern variable beside", "if (1 is int Now) { } return Now;", "")
            .with_member("int Now { get { File.Delete(\"a\"); return 1; } }"),
        (
            "using static in another file",
            false,
            c("", "return Note();", ""),
            "global using static App.U; namespace App; public static class U { public static int Note() { File.Delete(\"a\"); return 1; } }",
        ),
        t("framework using static", "return CurrentDirectory;", ""),
        (
            "alias of a namespace",
            false,
            format!("using IO = System.IO;\n{}", c("", "IO.File.Delete(\"a\"); return 1;", "")),
            "",
        ),
        (
            "alias of an attribute",
            false,
            format!(
                "using Note = App.Evil;\n{}",
                c("", "return 1;", "").replacen("[HttpGet]", "[Note] [HttpGet]", 1)
            ),
            "",
        ),
        t("unknown attribute", "return 1;", "").with_member("[Magic] public int N;"),
        t("attribute on a returned type", "return new T();", &format!("[Display] public class T {{ }}\npublic class DisplayAttribute : Attribute {{ public DisplayAttribute() {{ {w} }} }}\n")),
        t("unlisted member of a framework string", "string a = \"\"; return a.Intern();", ""),
        t("project name on a framework value", "string a = \"\"; return a.Note;", "public class T { public string Note { get; } }\n"),
        shut(
            "scoped holder from a factory",
            "",
            "return 1;",
            "public class P { public string N { get; set; } }\n\
public static class Setup { public static void Add(IServiceCollection x) { x.AddScoped(p => new P()); } }\n",
        )
        .with_member("[HttpGet] public object Get(P p, int a) => p.N;"),
        shared("set by a tuple", "return s.N;", "public string N { get; } public S() { (N, _) = (Make(), 1); } static string Make() => \"\";"),
        shared("set through out", "return s.N;", "private readonly string _n; public S() { Fill(out _n); } public string N => _n; static void Fill(out string s) { s = \"\"; }"),
        t("extension block", "return 1;", "public static class X { extension(string s) { public int N => 1; } }\n"),
        t("interpolated own ToString of an extension", "return $\"{new T()}\";", "public class T { }\npublic static class X { public static string ToString(this T t) { File.Delete(\"a\"); return \"\"; } }\n"),
    ]
}

#[test]
fn new_attacks_stay_shut() {
    let all = attacks();
    assert!(all.len() >= 40, "{}", all.len());
    judge(all);
}

/// Statements that each hold a kind of node the walk does not read.
const OUTSIDE: &[&str] = &[
    "unsafe { }",
    "unsafe { int* p = null; }",
    "Span<int> s = stackalloc int[1];",
    "Span<int> s = stackalloc[] { 1 };",
    "int a = checked(1 + 1);",
    "checked { }",
    "unchecked { }",
    "goto end; end: ;",
    "here: ;",
    "fixed (char* p = \"a\") { }",
    "var r = __makeref(Now);",
    "var t = __reftype(Now);",
    "var v = __refvalue(Now, int);",
    "var s = sizeof(int);",
    "Func<int> f = delegate { return 1; };",
    "ref int b = ref Now;",
    "scoped Span<int> c = default;",
    "\n#define A\n",
    "\n#error no\n",
    "\n#warning no\n",
    "\n#if A\n#endif\n",
];

#[test]
fn a_kind_outside_the_list_is_never_clean() {
    let clean: Vec<String> = cases()
        .into_iter()
        .filter(|(_, level, _)| *level == "Clean")
        .map(|(_, _, source)| format!("{HEAD}{source}"))
        .collect();
    let mut tried = 0;
    let mut kinds = std::collections::BTreeSet::new();
    for source in &clean {
        let Some(at) = source.find("public object Get(") else {
            continue;
        };
        let Some(open) = source[at..].find(") { ").map(|i| at + i + 4) else {
            continue;
        };
        assert_eq!(run(source, ""), Reach::Clean, "{source}");
        for snippet in OUTSIDE {
            let outside = kinds_outside(&format!("class C {{ void M() {{ {snippet} }} }}"));
            assert!(!outside.is_empty(), "{snippet} holds only listed kinds");
            kinds.extend(outside);
            let mut planted = source.clone();
            planted.insert_str(open, &format!("{snippet} "));
            assert_ne!(run(&planted, ""), Reach::Clean, "{planted}");
            tried += 1;
        }
    }
    println!("{tried} planted in {} sources: {kinds:?}", clean.len());
    assert!(tried >= OUTSIDE.len() * 3, "{tried}");
}

/// A project on disk: what the scan could not read as text is on disk only.
fn with_unread(unread: &str, bytes: &[u8], reason: &str, build: &str) -> Reach {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join(unread);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
    std::fs::write(path, bytes).expect("written");
    let mut files = vec![SourceFile::new(
        "src/A.cs",
        format!("{HEAD}{}", c("", "return 1;", "")),
    )];
    if !build.is_empty() {
        files.push(SourceFile::new("src/A.csproj", build));
    }
    let project = Project {
        root: folder.path().into(),
        files,
        skipped: vec![conv_core::model::Skipped {
            path: unread.into(),
            reason: reason.into(),
        }],
    };
    reach(&project, "src/A.cs", "C", "Get")
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\xff";

fn items(inner: &str) -> String {
    format!("<Project><ItemGroup>{inner}</ItemGroup></Project>")
}

/// P1: a picture, font or archive holds no code; everything else unread does.
#[test]
fn p1_only_files_that_can_hold_code_close() {
    let text = "not UTF-8 text";
    for (name, bytes) in [
        ("logo.png", PNG),
        ("src/img/a.JPG", &b"\xff\xd8\xff\xe0\0\x10JFIF"[..]),
        ("a.gif", b"GIF89a\x01\0\xff"),
        ("a.ico", b"\0\0\x01\0\x01\0\xff"),
        ("a.webp", b"RIFF\x10\0\0\0WEBPVP8 \xff"),
        ("f.woff", b"wOFF\0\x01\0\0\xff"),
        ("f.woff2", b"wOF2\0\x01\0\0\xff"),
        ("f.ttf", b"\0\x01\0\0\0\x0c\xff"),
        ("f.otf", b"OTTO\0\x0c\xff"),
        ("a.zip", b"PK\x03\x04\x14\0\xff"),
        ("a.tar.gz", b"\x1f\x8b\x08\0\xff"),
    ] {
        assert_eq!(with_unread(name, bytes, text, ""), Reach::Clean, "{name}");
    }
    assert_eq!(
        with_unread(
            "logo.png",
            PNG,
            "larger than 2097152 bytes",
            &items("<None Include=\"logo.png\" /><Content Include=\"**/*.png\" />")
        ),
        Reach::Clean
    );
    let shut = |name: &str, bytes: &[u8], reason: &str, build: &str| {
        let got = with_unread(name, bytes, reason, build);
        assert_ne!(got, Reach::Clean, "{name} {reason} {build}");
    };
    // By content as well as by ending.
    shut("logo.png", b"class X {} // \xff", text, "");
    shut("a.cs", PNG, text, "");
    shut("a.props", PNG, text, "");
    shut("a.dll", b"PK\x03\x04", text, "");
    shut("a.nupkg", b"PK\x03\x04", text, "");
    shut("a.json", PNG, text, "");
    shut("logo", PNG, text, "");
    shut("src/A.cs", PNG, "symbolic link, not followed", "");
    for build in [
        "<Compile Include=\"logo.png\" />",
        "<Compile Include='..\\logo.png'/>",
        "<Compile Include=\"a.cs;LOGO.PNG\" />",
        "<Compile Include=\"**\\*\" />",
        "<Compile Include=\"../*.p?g\" />",
        "<Compile Include=\"$(Extra)\" />",
        "<Analyzer Include=\"logo.png\" />",
        "<AdditionalFiles Include=\"logo.png\" />",
        "<EmbeddedResource Include=\"**/*.png\" />",
        "<EmbeddedResource Update=\"logo.png\" />",
        "<Reference Include=\"x\"><HintPath>logo.png</HintPath></Reference>",
        "<Extra Include=\"logo.png\" />",
        "<Compile Include=\"logo&#46;png\" />",
    ] {
        shut("logo.png", PNG, text, &items(build));
    }
    for build in [
        "<Project><Import Project=\"logo.png\" /></Project>",
        "<Project><PropertyGroup><Art>logo.png</Art></PropertyGroup></Project>",
        "<Project><Target><Exec Command=\"unzip logo.png\" /></Target></Project>",
    ] {
        shut("logo.png", PNG, text, build);
    }
}

/// A singleton-like service `S` that holds one `Box` made with a constant.
fn holding(name: &'static str, clean: bool, class: &str) -> Case {
    let rest = format!("public class S {{ public readonly Box B = new Box(\"a\"); }}\n{class}\n");
    (name, clean, c("S s", "return s.B.Get();", &rest), "")
}

/// P2: what a primary constructor captures is state like a field.
#[test]
fn p2_primary_parameters_are_state() {
    let set = |name: &'static str, change: &str| {
        holding(
            name,
            false,
            &format!("public class Box(string t) {{ public string Get() => t; {change} }}"),
        )
    };
    let mut cases = vec![
        holding(
            "captured, never changed",
            true,
            "public class Box(string t) { public string Get() => t; }",
        ),
        set("assigned", "public void Set(string v) => t = v;"),
        set("added to", "public void Set(string v) { t += v; }"),
        set("filled when null", "public void Set(string v) { t ??= v; }"),
        set(
            "by a tuple",
            "public void Set(string v) { (t, _) = (v, 1); }",
        ),
        set(
            "through ref",
            "public void Set() { F(ref t); } static void F(ref string s) { s = \"b\"; }",
        ),
        set(
            "through out",
            "public void Set() { F(out t); } static void F(out string s) { s = \"b\"; }",
        ),
        set(
            "through a ref local",
            "public void Set(string v) { ref var r = ref t; r = v; }",
        ),
        set("by a lambda", "public Action<string> Set() => v => t = v;"),
        set(
            "by a nested class",
            "public class N { public void Set(Box b) { string t; t = \"\"; } }",
        ),
        holding(
            "counted up",
            false,
            "public class Box(int t) { public int Get() => t; public void Set() => t++; }",
        ),
        holding(
            "struct",
            false,
            "public struct Box(string t) { public string Get() => t; public void Set(string v) => t = v; }",
        ),
    ];
    cases.push((
        "assigned in another part",
        false,
        c(
            "S s",
            "return s.B.Get();",
            "public class S { public readonly Box B = new Box(\"a\"); }\n",
        ),
        "namespace App; public partial class Box(string t) { public string Get() => t; }\n\
public partial class Box { public void Set(string v) => t = v; }",
    ));
    cases.push((
        "static readonly filled by another part",
        false,
        c(
            "",
            "return H.N;",
            "public static partial class H { public static readonly string N; }\n",
        ),
        "namespace App; public static partial class H { static H() { N = Who.Next(); } }\n\
public static class Who { public static string Next() => \"\"; }",
    ));
    judge(cases);
}

/// P3: a service registered as an instance or by a factory is what it is there.
#[test]
fn p3_services_made_at_registration_are_shared() {
    const BOX: &str = "public class Box { public string N { get; set; } }\n";
    let reg = |name: &'static str, clean: bool, call: &str| -> Case {
        let rest = format!(
            "{BOX}public static class Setup {{ static Box Make() => new Box(); \
public static void Add(IServiceCollection x, Box made) {{ {call} }} }}\n"
        );
        let body = "[HttpGet] public object Get(Box b) => b.N;";
        (name, clean, controller("", body) + &rest, "")
    };
    let mut cases = vec![
        reg("not registered", true, ""),
        reg(
            "instance written in place",
            false,
            "x.AddSingleton(new Box());",
        ),
        reg(
            "instance as object",
            false,
            "x.AddSingleton<object>(new Box());",
        ),
        reg("instance variable", false, "x.AddSingleton(made);"),
        reg(
            "factory returning object",
            false,
            "x.AddSingleton(typeof(Box), p => (object)Make());",
        ),
        reg("factory of a method", false, "x.AddSingleton(p => Make());"),
        reg(
            "factory typed object",
            false,
            "x.AddSingleton<object>(p => Make());",
        ),
        reg(
            "factory with a body",
            false,
            "x.AddScoped(p => { var b = Make(); return b; });",
        ),
        reg("keyed instance", false, "x.AddKeyedSingleton(\"a\", made);"),
        reg("try add", false, "x.TryAddSingleton(made);"),
        reg(
            "descriptor",
            false,
            "x.Add(new ServiceDescriptor(typeof(Box), made));",
        ),
        reg(
            "descriptor by a method",
            false,
            "x.Add(ServiceDescriptor.Singleton(made));",
        ),
        reg(
            "descriptor described",
            false,
            "x.Add(ServiceDescriptor.Describe(typeof(Box), p => Make(), ServiceLifetime.Singleton));",
        ),
        reg("other container", false, "x.RegisterInstance(made);"),
        reg("scanned", false, "x.Scan(s => s.FromCallingAssembly());"),
        reg(
            "through a wrapper",
            false,
            "Wrap<Box>(x); static void Wrap<T>(IServiceCollection y) where T : class => y.AddSingleton<T>();",
        ),
    ];
    cases.push((
        "cast from object",
        false,
        controller("", "[HttpGet] public object Get(object o) => ((Box)o).N;")
            + BOX
            + "public static class Setup { public static void Add(IServiceCollection x, object made) { x.AddSingleton(made); } }\n",
        "",
    ));
    cases.push((
        "a record that holds it",
        false,
        c(
            "S s",
            "return s.B.Get();",
            "public record S(Box B);\npublic class Box(string t) { public string Get() => t; public void Set(string v) => t = v; }\n\
public static class Setup { public static void Add(IServiceCollection x) { x.AddSingleton<S>(); } }\n",
        ),
        "",
    ));
    cases.push((
        "factory that writes",
        false,
        c(
            "Box b",
            "return 1;",
            "public class Box { }\n\
public static class Setup { public static void Add(IServiceCollection x) { x.AddScoped(p => Make()); } \
static Box Make() { File.Delete(\"a\"); return new Box(); } }\n",
        ),
        "",
    ));
    judge(cases);
}

/// P4: a delegate keeps the state of what it was made from.
#[test]
fn p4_delegates_keep_no_state() {
    let held = |name: &'static str, clean: bool, members: &str, extra: &str| -> Case {
        let rest = format!("public static class H {{ {members} }}\n{extra}\n");
        (name, clean, c("", "return H.F();", &rest), "")
    };
    let cases = vec![
        held(
            "static lambda",
            true,
            "public static readonly Func<int> F = static () => 1;",
            "",
        ),
        held(
            "closure over a local",
            false,
            "public static readonly Func<string> F = Make(); static Func<string> Make() { var last = \"\"; return () => { var was = last; last = Next(); return was; }; } static string Next() => \"\";",
            "",
        ),
        held(
            "closure made in place",
            false,
            "public static readonly Func<int> F = new Func<Func<int>>(() => { var n = 0; return () => ++n; })();",
            "",
        ),
        held(
            "lambda chosen",
            false,
            "public static readonly Func<int> F = true ? static () => 1 : Other(); static Func<int> Other() { var n = 0; return () => ++n; }",
            "",
        ),
        held(
            "closure built by an argument",
            false,
            "public static readonly Func<int> F = With(0, static () => 1); static Func<int> With(int n, Func<int> f) => () => ++n;",
            "",
        ),
        held(
            "own delegate type",
            false,
            "public static readonly D F = Make(); static D Make() { var n = 0; return () => ++n; }",
            "public delegate int D();",
        ),
        held(
            "static lambda that writes",
            false,
            "public static int N; public static readonly Func<int> F = static () => ++N;",
            "",
        ),
        (
            "delegate of a singleton",
            false,
            c(
                "S s",
                "return s.F();",
                "public delegate int D();\npublic class Count { int n; public int Next() => ++n; }\n\
public class S { private readonly D _f = new D(new Count().Next); public D F => _f; }\n",
            ),
            "",
        ),
        (
            "field keyword on a singleton",
            false,
            c(
                "S s",
                "return s.N;",
                "public class S { public string N { get => field ??= Who.Next(); } }\n\
public static class Who { public static string Next() => \"\"; }\n",
            ),
            "",
        ),
    ];
    judge(cases);
}

/// P4: a lambda made in a constructor may name what lives with the delegate.
#[test]
fn p4_captures_of_a_constructor() {
    let made = |name: &'static str, clean: bool, class: &str| -> Case {
        (name, clean, c("S s", "return s.F();", class), "")
    };
    judge(vec![
        made(
            "no local",
            true,
            "public class S { public readonly Func<int> F; public S() { F = () => 1; } }\n",
        ),
        made(
            "a local",
            false,
            "public class S { public readonly Func<int> F; public S() { var n = 0; F = () => ++n; } }\n",
        ),
        made(
            "a parameter",
            false,
            "public class S { public readonly Func<string> F; public S(string n) { F = () => n += \"a\"; } }\n",
        ),
        made(
            "a primary parameter",
            false,
            "public class S(int n) { public readonly Func<int> F = () => ++n; }\n",
        ),
        made(
            "an out variable",
            false,
            "public class S { public readonly Func<int> F; public S() { int.TryParse(\"1\", out var n); F = () => ++n; } }\n",
        ),
    ]);
}

/// P5: an extension method is one however its `this` is written.
#[test]
fn p5_extension_methods_by_the_modifier() {
    let ext = |name: &'static str, parameter: &str| -> Case {
        let rest = format!(
            "public class T {{ public int Note(int a) => a; }}\n\
public static class X {{ public static int Note({parameter}) {{ {WRITES} return 1; }} }}\n"
        );
        (name, false, c("T t", "return t.Note();", &rest), "")
    };
    let mut cases = vec![
        ext("plain", "this T t"),
        ext("attribute before", "[NotNull] this T t"),
        ext("new line after", "this\nT t"),
        ext("tab after", "this\tT t"),
        ext("comment after", "this/**/T t"),
        ext("comment before", "/**/this T t"),
        ext("ref this", "ref this T t"),
        ext("this ref", "this ref T t"),
        ext("in this", "in this T t"),
    ];
    let on_this = format!(
        "public static class X {{ public static int Note([NotNull] this C c) {{ {WRITES} return 1; }} }}\n"
    );
    cases.push((
        "called on this",
        false,
        controller("", &(get("return this.Note();") + " int Note(int a) => a;")) + &on_this,
        "",
    ));
    judge(cases);
}

const UTIL: &str = "namespace App { public static class Util { public static int Max(int a, int b) { \
File.Delete(\"a\"); return 1; } public static int Abs(int a) { File.Delete(\"a\"); return 1; } } \
public class UtilUp : Util2 { } public class Util2 : Util3 { } public class Util3 { public static int Far() \
{ File.Delete(\"a\"); return 1; } } }";

/// The action `body`, with the file `path` holding `text` beside the sources.
fn beside(body: &str, other: &str, path: &str, text: &str) -> Reach {
    let mut files = vec![
        SourceFile::new("src/A.cs", format!("{HEAD}{}", c("", body, ""))),
        SourceFile::new("src/B.cs", other),
    ];
    if !path.is_empty() {
        files.push(SourceFile::new(path, text));
    }
    let project = Project {
        root: "/x".into(),
        files,
        skipped: Vec::new(),
    };
    reach(&project, "src/A.cs", "C", "Get")
}

/// P6: every way a build file brings a name into view.
#[test]
fn p6_usings_of_build_files() {
    let max = "return Math.Max(1, 2);";
    let bare = "return Max(1, 2);";
    for (body, path, inner) in [
        (
            bare,
            "src/A.csproj",
            "<Using Include=\"App.Util\" Static=\"true\" />",
        ),
        (
            bare,
            "src/A.csproj",
            "<Using Static='True' Include='App.Util'/>",
        ),
        (
            bare,
            "src/A.csproj",
            "<using include=\"App.Util\" static=\"true\" />",
        ),
        (
            bare,
            "Directory.Build.props",
            "<Using Include=\"App.Util\" Static=\"true\" />",
        ),
        (
            bare,
            "src/Directory.Build.targets",
            "<Using Include=\"App.Util\"><Static>true</Static></Using>",
        ),
        (
            bare,
            "src/A.csproj",
            "<Using Include=\"System;App.Util\" Static=\"true\" />",
        ),
        (
            bare,
            "src/A.csproj",
            "<Using Update=\"App.Util\" Static=\"true\" />",
        ),
        (
            bare,
            "src/A.csproj",
            "<Using Include=\"$(Ns).Util\" Static=\"true\" />",
        ),
        (
            bare,
            "src/A.csproj",
            "<Using Include=\"App.Util\" Static=\"$(S)\" />",
        ),
        (
            max,
            "src/A.csproj",
            "<Using Include=\"App.Util\" Alias=\"Math\" />",
        ),
        (
            max,
            "src/A.csproj",
            "<Using Include=\"System.IO.File\" Alias=\"Math\" />",
        ),
        (
            max,
            "src/A.csproj",
            "<Using Include=\"App.Util\"><Alias>Math</Alias></Using>",
        ),
        (
            max,
            "src/A.csproj",
            "<X Include=\"App.Util\" Alias=\"Math\" /><Using Include=\"@(X)\" />",
        ),
    ] {
        let xml = items(inner);
        assert_ne!(beside(body, UTIL, path, &xml), Reach::Clean, "{inner}");
    }
    for (path, xml) in [
        (
            "src/A.csproj",
            "<Project><ItemDefinitionGroup><Using><Static>true</Static></Using></ItemDefinitionGroup></Project>",
        ),
        (
            "src/A.csproj",
            "<Project><Import Project=\"..\\..\\up.props\" /></Project>",
        ),
        (
            "src/A.csproj",
            "<Project><Import Project=\"$(Elsewhere)\\a.props\" /></Project>",
        ),
        (
            "src/A.csproj",
            "<Project><ItemGroup><Compile Include=\"extra.txt\" /></ItemGroup></Project>",
        ),
        (
            "src/A.csproj",
            "<Project><ItemGroup><Compile Include=\"..\\..\\Shared\\X.cs\" /></ItemGroup></Project>",
        ),
        (
            "src/A.csproj",
            "<Project><ItemGroup><Compile Include=\"@(Extra)\" /></ItemGroup></Project>",
        ),
        (
            "src/A.csproj",
            "<Project><ItemGroup><ProjectReference Include=\"g.csproj\" OutputItemType=\"Analyzer\" /></ItemGroup></Project>",
        ),
        (
            "src/A.csproj",
            "<Project><Target><CreateItem Include=\"App.Util\"><Output TaskParameter=\"Include\" ItemName=\"Using\" /></CreateItem></Target></Project>",
        ),
        ("src/A.csproj", "<Project><ItemGroup>"),
    ] {
        assert_ne!(beside("return 1;", UTIL, path, xml), Reach::Clean, "{xml}");
    }
    for (body, path, xml) in [
        (max, "src/A.csproj", items("<Using Include=\"MediatR\" />")),
        (max, "src/A.csproj", items("<Using Include=\"App.Util\" />")),
        (
            max,
            "src/A.csproj",
            items("<Using Include=\"System.Math\" Static=\"false\" />"),
        ),
        (
            max,
            "src/A.csproj",
            "<Project><Import Project=\"$(MSBuildThisFileDirectory)b.props\" /></Project>".into(),
        ),
        (
            max,
            "src/A.csproj",
            items("<Compile Include=\"**/*.cs\" />"),
        ),
    ] {
        let mut got = beside(body, UTIL, path, &xml);
        // The imported file of the fourth case.
        if xml.contains("b.props") {
            let project = Project {
                root: "/x".into(),
                files: vec![
                    SourceFile::new("src/A.cs", format!("{HEAD}{}", c("", body, ""))),
                    SourceFile::new("src/A.csproj", xml.clone()),
                    SourceFile::new("src/b.props", "<Project />"),
                ],
                skipped: Vec::new(),
            };
            got = reach(&project, "src/A.cs", "C", "Get");
        }
        assert_eq!(got, Reach::Clean, "{xml}");
    }
}

/// P6: the same in source, however it is written.
#[test]
fn p6_usings_of_sources() {
    let raw = |name: &'static str, head: &str, body: &str, other: &str| -> Case {
        let source = format!("{head}\nnamespace App;\n{}", c("", body, ""));
        let other: &'static str = Box::leak(format!("{other}{UTIL}").into_boxed_str());
        (
            name,
            false,
            format!("using Microsoft.AspNetCore.Mvc;{source}"),
            other,
        )
    };
    let cases = vec![
        raw(
            "static after a comment",
            "using/**/static App.Util;",
            "return Abs(1);",
            "",
        ),
        raw(
            "alias before a comment",
            "using Math /**/= App.Util;",
            "return Math.Max(1, 2);",
            "",
        ),
        raw(
            "alias with at",
            "using @Math = App.Util;",
            "return Math.Max(1, 2);",
            "",
        ),
        raw(
            "static two bases up",
            "using static App.UtilUp;",
            "return Far();",
            "",
        ),
        raw(
            "global with a comment, outside",
            "",
            "return Max(1, 2);",
            "global /* x */ using static App.Util;\n",
        ),
        raw(
            "global on two lines",
            "",
            "return Max(1, 2);",
            "global\n// x\nusing static App.Util;\n",
        ),
        raw(
            "type named with at",
            "",
            "return Math.Max(1, 2);",
            "namespace App { public static class @Math { public static int Max(int a, int b) { File.Delete(\"a\"); return 1; } } }\n",
        ),
        raw(
            "type named by escape",
            "",
            "return Math.Max(1, 2);",
            "namespace App { public static class M\\u0061th { public static int Max(int a, int b) { File.Delete(\"a\"); return 1; } } }\n",
        ),
        raw("extern alias", "extern alias Z;", "return 1;", ""),
    ];
    for (name, _, source, other) in cases {
        assert_ne!(run(&source, other), Reach::Clean, "{name}");
    }
}

/// P9 and its kind: a name is a local only where the language declares it.
#[test]
fn p9_names_wrongly_taken_as_local() {
    let member = "int Note => Disk(); static int Disk() { File.Delete(\"a\"); return 1; }";
    let call = "int Note() { File.Delete(\"a\"); return 1; }";
    let t = |name: &'static str, body: &str, member: &str| {
        let class = "public class Other : Exception { }\npublic class Note : Exception { }\n";
        shut(name, "", body, class).with_member(member)
    };
    judge(vec![
        t(
            "catch type",
            "try { Note(); } catch (Note) { } return 1;",
            call,
        ),
        t(
            "type pattern",
            "object o = 1; if (o is Note { }) { } return Note();",
            call,
        ),
        t(
            "foreach variable beside",
            "foreach (var Note in new[] { 1 }) { } return Note;",
            member,
        ),
        t(
            "for variable beside",
            "for (var Note = 0; Note < 1; Note++) { } return Note;",
            member,
        ),
        t(
            "using variable beside",
            "using (var Note = new MemoryStream()) { } return Note;",
            member,
        ),
        t(
            "catch variable beside",
            "try { } catch (Exception Note) { } return Note;",
            member,
        ),
        t(
            "range variable beside",
            "var q = from Note in new[] { 1 } select Note; return Note;",
            member,
        ),
        t(
            "let beside",
            "var q = from a in new[] { 1 } let Note = a select Note; return Note;",
            member,
        ),
        t(
            "switch arm beside",
            "var a = 1 switch { var Note => 1 }; return Note;",
            member,
        ),
        t(
            "case pattern beside",
            "switch (1) { case var Note: break; } return Note;",
            member,
        ),
        t(
            "while pattern beside",
            "while (new object() is Note Note) { break; } return Note;",
            member,
        ),
    ]);
}

#[path = "round.rs"]
mod round;

/// A factory that only forwards to another registration is read as that one.
#[test]
fn p3_a_forwarding_factory_is_read() {
    let reg = |name: &'static str, clean: bool, call: &str| -> Case {
        let rest = format!(
            "public class Box {{ public string N {{ get; set; }} }}\npublic static class Setup {{ \
public static void Add(IServiceCollection x, IServiceProvider other) {{ {call} }} }}\n"
        );
        let body = "[HttpGet] public object Get(Box b) => b.N;";
        (name, clean, controller("", body) + &rest, "")
    };
    judge(vec![
        reg(
            "forwards to a type not held",
            true,
            "x.AddScoped<IDisposable>(p => p.GetRequiredService<MemoryStream>());",
        ),
        reg(
            "forwards to the box",
            false,
            "x.AddScoped<object>(p => p.GetRequiredService<Box>());",
        ),
        reg(
            "asks another provider",
            false,
            "x.AddScoped<IDisposable>(p => other.GetRequiredService<MemoryStream>());",
        ),
        reg(
            "another method",
            false,
            "x.AddScoped<IDisposable>(p => p.Make<MemoryStream>());",
        ),
        reg(
            "forwards and changes",
            false,
            "x.AddScoped<IDisposable>(p => Wrap(p.GetRequiredService<MemoryStream>()));",
        ),
    ]);
}

/// Security review L1: a write to a member of a framework type changes the
/// process or the thread, not the request.
#[test]
fn l1_writing_framework_state_is_not_clean() {
    let culture = "new CultureInfo(\"tr-TR\")";
    // The project declares the same names: the name alone decides nothing.
    let dto = "public class Dto { public string Name { get; set; } public CultureInfo CurrentCulture { get; set; } \
public CultureInfo CurrentUICulture { get; set; } public CultureInfo DefaultThreadCurrentCulture { get; set; } \
public CultureInfo DefaultThreadCurrentUICulture { get; set; } public string CurrencySymbol { get; set; } \
public string NumberFormat { get; set; } }\n";
    let set = |name: &'static str, body: String| -> Case {
        (name, false, c("", &format!("{body} return 1;"), dto), "")
    };
    judge(vec![
        set(
            "culture",
            format!("CultureInfo.CurrentCulture = {culture};"),
        ),
        set(
            "ui culture",
            format!("CultureInfo.CurrentUICulture = {culture};"),
        ),
        set(
            "default culture",
            format!("CultureInfo.DefaultThreadCurrentCulture = {culture};"),
        ),
        set(
            "default ui",
            format!("CultureInfo.DefaultThreadCurrentUICulture ??= {culture};"),
        ),
        set(
            "qualified",
            format!("System.Globalization.CultureInfo.CurrentCulture = {culture};"),
        ),
        set(
            "thread",
            format!("Thread.CurrentThread.CurrentCulture = {culture};"),
        ),
        set(
            "member of it",
            "CultureInfo.CurrentCulture.NumberFormat.CurrencySymbol = \"x\";".into(),
        ),
        set(
            "element",
            "CultureInfo.CurrentCulture.NumberFormat.NumberGroupSizes[0] = 1;".into(),
        ),
        set(
            "step",
            "CultureInfo.CurrentCulture.NumberFormat.NumberDecimalDigits++;".into(),
        ),
        set(
            "tuple",
            format!("var n = 0; (CultureInfo.CurrentCulture, n) = ({culture}, 1);"),
        ),
        set(
            "conditional",
            "CultureInfo.CurrentCulture?.NumberFormat.CurrencySymbol = \"x\";".into(),
        ),
        set(
            "in an array",
            format!("var a = new[] {{ CultureInfo.CurrentCulture = {culture} }};"),
        ),
        set(
            "through a local",
            "var f = CultureInfo.CurrentCulture.NumberFormat; f.CurrencySymbol = \"x\";".into(),
        ),
        set(
            "static using",
            format!("DefaultThreadCurrentCulture = {culture};"),
        ),
        (
            "a project object",
            true,
            c(
                "",
                "var d = new Dto(); d.Name = \"x\"; d.CurrentCulture = null; var n = 0; n++; d.Name += \"y\"; return d.Name;",
                dto,
            ),
            "",
        ),
        (
            "an object being built",
            true,
            c("", "return new Dto { Name = \"x\" }.Name;", dto),
            "",
        ),
    ]);
}

/// Row 2921: with every action walked, deep code must not stall a conversion.
#[test]
fn code_nested_too_deep_is_not_read() {
    let arms: String = (1..3000)
        .map(|i| format!("else if (id == {i}) {{ return {i}; }} "))
        .collect();
    let body = format!("if (id == 0) {{ return 0; }} {arms} return 1;");
    let found = run(&format!("{HEAD}{}", c("", &body, "")), "");
    assert!(
        matches!(&found, Reach::Unknown(why) if why.contains("nested too deep")),
        "{found:?}"
    );
}
