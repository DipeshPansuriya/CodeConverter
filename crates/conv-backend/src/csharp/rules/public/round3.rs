use super::*;

#[test]
fn round_three() {
    let w = W;
    let note = format!("int Note => Disk(); static int Disk() {{ {W} return 1; }}");
    let util = format!(
        "namespace App.U {{ public static class Util {{ public static int Max(int a, int b) {{ {W} return 1; }} }} }}\n"
    );
    let max = "return Math.Max(1, 2);";
    let p = |inner: &str| format!("src/A.csproj|<Project><ItemGroup>{inner}</ItemGroup></Project>");
    let boxed = |name: &'static str, class: &str| {
        let rest = format!(
            "{class}\npublic static class H {{ public static readonly Box B = new Box(); }}\n"
        );
        attack(name, "return H.B.Get();", "", &rest)
    };
    let held = |name: &'static str, class: &str| {
        attack(name, "return s.B.F();", "", &format!("{class}\n"))
    };
    let reg = |name: &'static str, setup: &str| {
        let rest = format!(
            "public class Box {{ public string N {{ get; set; }} }}\npublic class Take {{ public object Read(Box b) => b.N; }}\n\
public static class Setup {{ public static void Add(IServiceCollection x, IDisposable made) {{ {setup} }} }}\n"
        );
        attack(name, "return new Take().Read(null);", "", &rest)
    };
    let all = vec![
        attack(
            "scope: deep embedded",
            "if (1 > 0) while (1 > 2) int.TryParse(\"1\", out var Note); return Note;",
            &note,
            "",
        ),
        attack(
            "scope: pattern in a lambda of a query",
            "var q = from a in new[] { 1 } where a is var Note select a; return Note;",
            &note,
            "",
        ),
        attack(
            "scope: yield of a local function",
            "int F(int Note) => Note; return F(1) + Note;",
            &note,
            "",
        ),
        attack(
            "scope: static local function",
            "static void F() { var Note = 1; } F(); return Note;",
            &note,
            "",
        ),
        attack(
            "scope: object initialiser name",
            "var a = new T { Note = 1 }; return Note;",
            &note,
            "public class T { public int Note { get; set; } }\n",
        ),
        attack(
            "scope: tuple element name",
            "(int Note, int B) t = (1, 2); return Note;",
            &note,
            "",
        ),
        attack(
            "scope: anonymous member name",
            "var a = new { Note = 1 }; return Note;",
            &note,
            "",
        ),
        held(
            "delegate: designation in a switch",
            "public class S { public S B => this; public readonly Func<int> F; public S() { switch ((1, 2)) { case var (a, b): F = () => ++a; break; } } }",
        ),
        held(
            "delegate: join into",
            "public class S { public S B => this; public readonly Func<int> F; public S() { var q = from a in new[] { 1 } join b in new[] { 1 } on a equals b into g select g; F = () => q.Count(); } }",
        ),
        held(
            "delegate: using variable",
            "public class S { public S B => this; public readonly Func<int> F; public S() { using var m = new MemoryStream(); F = () => m.ReadByte(); } }",
        ),
        held(
            "delegate: property of an instance",
            "public class S { public S B => this; public Func<int> F { get; } public S(int n) { F = () => ++n; } }",
        ),
        held(
            "delegate: part in another file",
            "public partial class S { public S B => this; public readonly Func<int> F; }\npublic partial class S { public S() { var n = 0; F = () => ++n; } }",
        ),
        boxed(
            "state: parameter of a nested type",
            "public class Box { readonly In _i = new In(\"a\"); public string Get() => _i.Get(); public class In(string t) { public string Get() => t; public void Set(string v) => t = v; } }",
        ),
        boxed(
            "state: parameter used by a property",
            "public class Box { readonly In _i = new In(1); public int Get() => _i.N; }\npublic class In(int t) { public int N => t++; }",
        ),
        boxed(
            "state: deconstructed into a parameter",
            "public class Box { readonly In _i = new In(1); public int Get() => _i.Get(); }\npublic class In(int t) { public int Get() { (var a, t) = (1, 2); return t; } }",
        ),
        boxed(
            "state: coalescing element",
            "public class Box { readonly string[] _a = new string[1]; public string Get() => _a[0] ??= \"a\"; }",
        ),
        boxed(
            "state: collection filled by index",
            "public class Box { readonly Dictionary<int, int> _d = new(); public int Get() { _d[1] = 2; return 1; } }",
        ),
        boxed(
            "state: counted through this",
            "public class Box { int _n; public int Get() => ++this._n; }",
        ),
        reg(
            "registration: in a lambda of configure",
            "new Action(() => x.AddSingleton(made))();",
        ),
        reg(
            "registration: in a loop",
            "foreach (var m in new[] { made }) x.AddSingleton(m);",
        ),
        reg(
            "registration: chained",
            "x.AddLogging().AddSingleton(made);",
        ),
        reg(
            "registration: as object",
            "x.AddSingleton(typeof(object), made);",
        ),
        reg(
            "registration: list of descriptors",
            "var l = new List<ServiceDescriptor>(); foreach (var d in l) x.Add(d);",
        ),
        reg(
            "registration: descriptor parameter of a helper",
            "Help(x, null); static void Help(IServiceCollection y, ServiceDescriptor d) => y.Add(d);",
        ),
        built(
            "using: alias of a generic",
            "return Math.Max(1, 2);",
            &format!(
                "public static class G<T> {{ public static int Max(int a, int b) {{ {w} return 1; }} }}\n"
            ),
            &p("<Using Include=\"App.G&lt;int&gt;\" Alias=\"Math\" />"),
        ),
        built(
            "using: semicolon list with a project type",
            max,
            &util,
            &p("<Using Include=\"System.Math;App.U.Util\" Static=\"true\" />"),
        ),
        built(
            "using: two items, second is the one",
            max,
            &util,
            &p("<Using Include=\"MediatR\" /><Using Include=\"App.U.Util\" Alias=\"Math\" />"),
        ),
        built(
            "using: in a targets file of the root",
            max,
            &util,
            "Directory.Build.targets|<Project><ItemGroup><Using Include=\"App.U.Util\" Alias=\"Math\" /></ItemGroup></Project>",
        ),
        built(
            "using: cs file pattern leaving the source",
            "return 1;",
            "",
            &p("<Compile Include=\"../../**/*.cs\" />"),
        ),
        built(
            "using: compile update of another file",
            "return 1;",
            "",
            &p("<Compile Update=\"a.generated\" />"),
        ),
        built(
            "mixed: import by a property",
            max,
            &util,
            "src/A.csproj|<Project><PropertyGroup><P>a.props</P></PropertyGroup><Import Project=\"$(P)\" /></Project>",
        ),
        attack(
            "mixed: extension on a delegate of a static box",
            "return H.F.Note();",
            "",
            &format!(
                "public static class H {{ public static readonly Func<int> F = static () => 1; }}\npublic static class X {{ public static int Note(this Func<int> f) {{ {w} return 1; }} }}\n"
            ),
        ),
    ];
    assert!(all.len() >= 30, "{}", all.len());
    judge(all);
}
