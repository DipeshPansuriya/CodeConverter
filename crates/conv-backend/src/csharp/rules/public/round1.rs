use super::*;

fn scopes() -> Vec<Attack> {
    let note = format!("int Note => Disk(); static int Disk() {{ {W} return 1; }}");
    let s = |name: &'static str, body: &str| attack(name, body, &note, "");
    vec![
        s(
            "out var in an if without a block",
            "if (1 > 0) int.TryParse(\"1\", out var Note); return Note;",
        ),
        s(
            "out var in an else without a block",
            "if (1 > 0) return 1; else int.TryParse(\"1\", out var Note); return Note;",
        ),
        s(
            "foreach variable inside if",
            "if (1 > 0) foreach (var Note in new[] { 1 }) { } return Note;",
        ),
        s(
            "lambda out var",
            "var f = () => int.TryParse(\"1\", out var Note); return Note;",
        ),
        s(
            "local function local",
            "int F() { var Note = 1; return Note; } return Note + F();",
        ),
        s("nested block", "{ var Note = 1; } return Note;"),
        s(
            "for condition pattern",
            "for (; new object() is Note Note;) { break; } return Note;",
        ),
        s(
            "switch expression arm type",
            "var a = new object() switch { Note { } => 1, _ => 2 }; return Note;",
        ),
        s(
            "list pattern beside",
            "var a = new[] { 1 } is [var x]; return Note;",
        ),
        s("typeof beside", "var t = typeof(Note); return Note;"),
        s("cast beside", "var t = (object)1 as Note; return Note;"),
    ]
}

fn registrations() -> Vec<Attack> {
    const BOX: &str = "public class Box { public string N { get; set; } }\n";
    let take = |name: &'static str, call: &str| {
        let rest = format!(
            "{BOX}public class Take {{ public object Read(Box b) => b.N; }}\n\
public static class Setup {{ public static void Add(IServiceCollection x, Box made) {{ {call} }} }}\n"
        );
        attack(name, "return new Take().Read(null);", "", &rest)
    };
    vec![
        take(
            "target typed descriptor",
            "ServiceDescriptor d = new(typeof(Box), made); x.Add(d);",
        ),
        take(
            "method group of a registration",
            "Func<Box, IServiceCollection> add = x.AddSingleton; add(made);",
        ),
        take(
            "another container",
            "x.ConfigureContainer<ContainerBuilder>(b => b.For<Box>().Use(made));",
        ),
        take(
            "instance after a comment",
            "x.AddSingleton(/* one */ made);",
        ),
        take(
            "named argument",
            "x.AddSingleton(implementationInstance: made);",
        ),
        take("conditional call", "x?.AddSingleton(made);"),
        take("instance chosen", "x.AddSingleton(made ?? new Box());"),
        take("instance in an array", "x.AddSingleton(new[] { made }[0]);"),
        take("static method group", "x.AddSingleton<Box>(Setup.Make);"),
        take(
            "factory cast",
            "x.AddSingleton<Box>(p => (Box)p.GetService(typeof(Box)));",
        ),
        take(
            "replace",
            "x.Replace(ServiceDescriptor.Singleton<Box>(made));",
        ),
        take("hosted", "x.AddHostedService(p => Make());"),
    ]
}

fn state() -> Vec<Attack> {
    let s = |name: &'static str, class: &str| {
        attack(
            name,
            "return s.B.Get();",
            "",
            &format!(
                "public class S {{ public static readonly Box X = new Box(\"a\"); public readonly Box B = X; }}\n{class}\n"
            ),
        )
    };
    let h = |name: &'static str, class: &str| attack(name, "return H.B.Get();", "", class);
    vec![
        h(
            "static box set through a parameter",
            "public class Box(string t) { public string Get() => t; public void Set(string v) => t = v; }\npublic static class H { public static readonly Box B = new(\"a\"); }\n",
        ),
        h(
            "parameter handed to a base",
            "public class Base(string t) { protected string T = t; public string Get() => T; }\npublic class Box(string t) : Base(t) { }\npublic static class H { public static readonly Box B = new Box(\"a\"); }\n",
        ),
        h(
            "parameter in a property initialiser",
            "public class Box(string t) { public string N { get; set; } = t; public string Get() => N; }\npublic static class H { public static readonly Box B = new Box(\"a\"); }\n",
        ),
        h(
            "parameter that is a list",
            "public class Box(List<string> l) { public string Get() => l[0]; }\npublic static class H { public static readonly Box B = new Box(new List<string>()); }\n",
        ),
        h(
            "record with a method that keeps",
            "public record Box(int[] A) { public int Get() => A[0]; }\npublic static class H { public static readonly Box B = new Box(new int[1]); }\n",
        ),
        h(
            "record parameter redeclared settable",
            "public record Box(string T) { public string T { get; set; } = T; public string Get() => T; }\npublic static class H { public static readonly Box B = new Box(\"a\"); }\n",
        ),
        h(
            "delegate parameter",
            "public class Box(Func<int> f) { public int Get() => f(); }\npublic static class H { public static readonly Box B = new Box(Make()); static Func<int> Make() { var n = 0; return () => ++n; } }\n",
        ),
        s(
            "instance field from a static box",
            "public class Box(string t) { public string Get() => t; public void Set(string v) => t = v; }",
        ),
        h(
            "lambda captures a pattern variable",
            "public class Box { public Func<int> Get; public Box() { if (new object() is int n) { } Get = () => n++; } }\npublic static class H { public static readonly Box B = new Box(); }\n",
        ),
        h(
            "lambda in a block lambda of a static",
            "public static class H { public static readonly Box B = new Box(); }\npublic class Box { public static readonly Func<int> Get = new[] { 0 }.Select(n => (Func<int>)(() => ++n)).First(); }\n",
        ),
    ]
}

fn usings() -> Vec<Attack> {
    let util = format!(
        "namespace App.U {{ public static class Util {{ public static int Max(int a, int b) {{ {W} return 1; }} }} }}\n"
    );
    let max = "return Math.Max(1, 2);";
    let bare = "return Max(1, 2);";
    let p = |inner: &str| format!("src/A.csproj|<Project><ItemGroup>{inner}</ItemGroup></Project>");
    vec![
        built(
            "alias with an entity",
            max,
            &util,
            &p("<Using Include=\"App.U.Util\" Alias=\"Ma&#116;h\" />"),
        ),
        built(
            "static with cdata",
            bare,
            &util,
            &p("<Using Include=\"App.U.Util\"><Static><![CDATA[true]]></Static></Using>"),
        ),
        built(
            "static after a comment",
            bare,
            &util,
            &p("<Using <!-- --> Include=\"App.U.Util\" Static=\"true\" />"),
        ),
        built(
            "an import of any ending",
            bare,
            &util,
            "src/more.txt|<Project><ItemGroup><Using Include=\"App.U.Util\" Static=\"true\" /></ItemGroup></Project>",
        ),
        built(
            "chosen item",
            bare,
            &util,
            "src/A.csproj|<Project><Choose><When Condition=\"true\"><ItemGroup><Using Include=\"App.U.Util\" Static=\"1\" /></ItemGroup></When></Choose></Project>",
        ),
        built(
            "upper case tags",
            bare,
            &util,
            "src/A.csproj|<PROJECT><ITEMGROUP><USING INCLUDE=\"App.U.Util\" STATIC=\"TRUE\" /></ITEMGROUP></PROJECT>",
        ),
        built(
            "generic static",
            "return Note();",
            &format!(
                "public static class G<T> {{ public static int Note() {{ {W} return 1; }} }}\n"
            ),
            &p("<Using Include=\"App.G&lt;int&gt;\" Static=\"true\" />"),
        ),
        built(
            "property that names a file",
            "return 1;",
            "",
            "src/A.csproj|<Project><PropertyGroup><F>x.txt</F></PropertyGroup><ItemGroup><Compile Include=\"$(F)\" /></ItemGroup></Project>",
        ),
    ]
}

fn mixed() -> Vec<Attack> {
    let ext = |parameter: &str| {
        format!(
            "public static class X {{ public static int Note({parameter}) {{ {W} return 1; }} }}\n"
        )
    };
    let t = "public class T { public int Note(int a) => a; }\n";
    vec![
        attack(
            "extension on a primary parameter box",
            "return new T().Again();",
            "",
            &format!(
                "{t}public static class X {{ public static int Again(this T t) => t.Note(); public static int Note(/*a*/this/*b*/T t) {{ {W} return 1; }} }}\n"
            ),
        ),
        attack(
            "extension after an attribute called in a lambda",
            "return new[] { new T() }.Select(a => a.Note()).ToList();",
            "",
            &format!("{t}{}", ext("[NotNull] this T t")),
        ),
        attack(
            "extension called on a catch variable",
            "try { } catch (Exception e) { return e.Note(); } return 1;",
            "",
            &ext("this\nException e"),
        ),
        attack(
            "extension on a type pattern",
            "object o = 1; return o is T v ? v.Note() : 1;",
            "",
            &format!("{t}{}", ext("in this T t")),
        ),
        attack(
            "conditional extension",
            "T v = null; return v?.Note();",
            "",
            &format!("{t}{}", ext("this T t")),
        ),
        attack(
            "static abstract through a type parameter",
            "return Go<T>();",
            "static int Go<U>() where U : I => U.Make();",
            &format!(
                "public interface I {{ static abstract int Make(); }}\npublic class T : I {{ public static int Make() {{ {W} return 1; }} }}\n"
            ),
        ),
        attack(
            "delegate from a factory registration",
            "return new Take().Read(null);",
            "",
            "public class Box { public Func<int> F; }\npublic class Take { public object Read(Box b) => b.F(); }\npublic static class Setup { public static void Add(IServiceCollection x, Box made) { x.AddSingleton(made); } }\n",
        ),
    ]
}

#[test]
fn round_one() {
    let mut all = scopes();
    all.extend(registrations());
    all.extend(state());
    all.extend(usings());
    all.extend(mixed());
    assert!(all.len() >= 40, "{}", all.len());
    judge(all);
}
