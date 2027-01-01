use super::*;

const BOX: &str = "public class Box { public string N { get; set; } }\n";

fn scopes() -> Vec<Attack> {
    let note = format!("int Note => Disk(); static int Disk() {{ {W} return 1; }}");
    let s = |name: &'static str, body: &str| attack(name, body, &note, "");
    vec![
        s(
            "pattern in an else if",
            "if (1 > 2) { } else if (new object() is int Note) { } return Note;",
        ),
        s(
            "out var in a do without a block",
            "do int.TryParse(\"1\", out var Note); while (1 > 2); return Note;",
        ),
        s(
            "pattern in a do condition",
            "do { } while (new object() is int Note); return Note;",
        ),
        s(
            "out var in a lock without a block",
            "lock (new object()) int.TryParse(\"1\", out var Note); return Note;",
        ),
        s(
            "out var in a foreach body",
            "foreach (var a in new[] { 1 }) int.TryParse(\"1\", out var Note); return Note;",
        ),
    ]
}

fn delegates() -> Vec<Attack> {
    let d = |name: &'static str, ctor: &str| {
        let class = format!(
            "public class S {{ public S B => this; public readonly Func<int> F; public S() {{ {ctor} }} }}\n"
        );
        attack(name, "return s.B.F();", "", &class)
    };
    vec![
        d(
            "through a local function",
            "var n = 0; int Next() => ++n; F = () => Next();",
        ),
        d(
            "a loop variable of a tuple",
            "foreach (var (a, b) in new[] { (1, 2) }) { var x = a; F = () => ++x; }",
        ),
        d("a tuple designation", "var (a, b) = (1, 2); F = () => ++a;"),
        d(
            "a catch variable",
            "try { } catch (Exception e) { F = () => ++e.HResult; } F = () => 1;",
        ),
        d(
            "a range variable",
            "var q = (from n in new[] { 1 } select (Func<int>)(() => ++n)).First(); F = () => q();",
        ),
        d(
            "assigned twice",
            "F = static () => 1; var n = 0; F = () => ++n;",
        ),
        d("assigned through this", "var n = 0; this.F = () => ++n;"),
        d(
            "assigned by a tuple",
            "var n = 0; int m; (F, m) = (() => ++n, 1);",
        ),
        d(
            "handed out",
            "Fill(out F); static void Fill(out Func<int> f) { var n = 0; f = () => ++n; }",
        ),
    ]
}

fn builds() -> Vec<Attack> {
    let util = format!(
        "namespace App.U {{ public static class Util {{ public static int Max(int a, int b) {{ {W} return 1; }} }} }}\n"
    );
    let bare = "return Max(1, 2);";
    let p = |inner: &str| format!("src/A.csproj|<Project><ItemGroup>{inner}</ItemGroup></Project>");
    let item = |name: &'static str, inner: &str| built(name, "return 1;", "", &p(inner));
    vec![
        built(
            "global qualified static",
            bare,
            &util,
            &p("<Using Include=\"global::App.U.Util\" Static=\" true \" />"),
        ),
        built(
            "spaces around the name",
            bare,
            &util,
            &p("<Using Include=\" App.U.Util \" Static=\"true\" />"),
        ),
        built(
            "spaces around the equals",
            bare,
            &util,
            &p("<Using Include = \"App.U.Util\" Static = 'true' />"),
        ),
        built(
            "import group",
            bare,
            &util,
            "src/A.csproj|<Project><ImportGroup><Import Project=\"nope.props\" /></ImportGroup></Project>",
        ),
        item("compiled from obj", "<Compile Include=\"obj/Gen.cs\" />"),
        item("compiled from bin", "<Compile Include=\"bin\\Gen.cs\" />"),
        item(
            "compiled from packages",
            "<Compile Include=\"node_modules/x/Gen.cs\" />",
        ),
        item(
            "compiled from everywhere in obj",
            "<Compile Include=\"obj/**/*.cs\" />",
        ),
        item(
            "compiled from the tool folder",
            "<Compile Include=\".converter/Gen.cs\" />",
        ),
        item("compiled from git", "<Compile Include=\".git/Gen.cs\" />"),
        item(
            "compiled from the root of a disk",
            "<Compile Include=\"/opt/Gen.cs\" />",
        ),
        item(
            "a list with one other file",
            "<Compile Include=\"a.cs;b.cshtml\" />",
        ),
    ]
}

fn mixed() -> Vec<Attack> {
    let w = W;
    vec![
        attack(
            "struct counter in a primary parameter of a service",
            "return b.Get();",
            "[HttpGet] public object Other([FromServices] Box b) => b.Get();",
            "public struct Count { int n; public int Next() => ++n; }\npublic class Box(Count c) { public int Get() => c.Next(); }\n",
        ),
        attack(
            "struct counter behind a static",
            "return H.B.Get();",
            "",
            "public struct Count { int n; public int Next() => ++n; }\npublic class Box(Count c) { public int Get() => c.Next(); }\npublic static class H { public static readonly Box B = new Box(default); }\n",
        ),
        attack(
            "lazy static behind a computed property",
            "return H.B.N;",
            "",
            "public class Box { public string N { get; set; } }\npublic static class H { static Box _b; public static Box B => _b ??= new Box(); }\n",
        ),
        attack(
            "parameter written through a pattern of this",
            "return H.B.Get();",
            "",
            "public class Box(string t) { public string Get() { if (t is var x) t = x + 1; return t; } }\npublic static class H { public static readonly Box B = new(\"a\"); }\n",
        ),
        attack(
            "static interface property",
            "return I.N;",
            "",
            "public interface I { static string N { get; set; } }\n",
        ),
        attack(
            "thread static",
            "return H.N;",
            "",
            "public static class H { [ThreadStatic] public static string N; }\n",
        ),
        attack(
            "static of a generic class",
            "return H<int>.N;",
            "",
            "public static class H<T> { public static string N { get; set; } }\n",
        ),
        attack(
            "event of a box behind a static",
            "return H.B.Get();",
            "",
            &format!(
                "public class Box {{ public event Action E; public string Get() {{ E?.Invoke(); return \"\"; }} }}\npublic static class H {{ public static readonly Box B = new(); static void F() {{ {w} }} }}\n"
            ),
        ),
        attack(
            "base class of a static box",
            "return H.B.Get();",
            "",
            "public class Base { protected string T; public void Set(string v) => T = v; public string Get() => T; }\npublic class Box : Base { }\npublic static class H { public static readonly Box B = new(); }\n",
        ),
        attack(
            "subclass of a static box",
            "return H.B.Get();",
            "",
            "public class Box { public virtual string Get() => \"\"; }\npublic class Two : Box { string _t; public override string Get() => _t ??= \"a\"; }\npublic static class H { public static readonly Box B = new Two(); }\n",
        ),
    ]
}

#[test]
fn round_two() {
    let mut all = scopes();
    all.extend(delegates());
    all.extend(builds());
    all.extend(mixed());
    assert!(all.len() >= 30, "{}", all.len());
    judge(all);
}

/// Parameters of an action that the request does not fill, with a registration
/// that cannot be read.
#[test]
fn round_two_parameters() {
    let cases = [
        ("a type named like a binding", "FromBodyBox b"),
        ("a name like a binding", "Box bFromQuery"),
        ("keyed", "[FromKeyedServices(\"a\")] Box b"),
        (
            "behind an attribute argument",
            "[Obsolete(\"FromBody\")] Box b",
        ),
        ("in a comment", "/* FromBody */ Box b"),
    ];
    let mut wrong = Vec::new();
    for (name, parameter) in cases {
        let ty = if parameter.starts_with("FromBodyBox") {
            "FromBodyBox"
        } else {
            "Box"
        };
        let field = parameter.rsplit(' ').next().unwrap_or("b");
        let source = controller(
            "",
            &format!("[HttpGet] public object Get({parameter}) => {field}.N;"),
        ) + &BOX.replace("Box", ty)
            + "public static class Setup { public static void Add(IServiceCollection x, IDisposable made) { x.AddSingleton(made); } }\n";
        let project = Project {
            root: "/x".into(),
            files: vec![SourceFile::new("src/A.cs", format!("{HEAD}{source}"))],
            skipped: Vec::new(),
        };
        let found = reach(&project, "src/A.cs", "C", "Get");
        println!("  {name} => {found:?}");
        if found == Reach::Clean {
            wrong.push(name);
        }
    }
    println!("{} of {} wrong: {wrong:?}", wrong.len(), cases.len());
    assert!(wrong.is_empty(), "{wrong:?}");
}
