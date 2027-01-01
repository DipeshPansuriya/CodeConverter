//! Only what ASP.NET itself discovers as a controller or an action is a route.

use super::route_convert_tests::outcome;

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

/// The routes and what the report says for one source file of controllers.
fn read(source: &str) -> (Vec<String>, Vec<String>) {
    let source = format!("using Microsoft.AspNetCore.Mvc;\n{source}");
    let (outcome, _) = outcome(&[
        (
            "App.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>",
        ),
        ("Program.cs", PROGRAM),
        ("C.cs", &source),
    ]);
    let routes = outcome
        .value
        .routes
        .iter()
        .map(|r| format!("{} {} {}", r.verb, r.path, r.open))
        .collect();
    let said = outcome
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .filter(|m| m.contains("not served by the original app"))
        .collect();
    (routes, said)
}

const BODY: &str = "{ [HttpGet] public string Get() => \"x\"; }";

fn controller(head: &str) -> String {
    format!("[ApiController] [Route(\"a\")] {head} {BODY}")
}

#[test]
fn a_public_top_level_controller_is_open() {
    for head in [
        "public class AController : ControllerBase",
        "public sealed class AController : ControllerBase",
    ] {
        let (routes, said) = read(&controller(head));
        assert_eq!(routes, ["GET /a true"], "{head}");
        assert!(said.is_empty(), "{head}: {said:?}");
    }
}

#[test]
fn a_class_asp_net_does_not_discover_has_no_route_and_is_named() {
    let body = BODY;
    let attrs = "[ApiController] [Route(\"a\")]";
    let cases = [
        controller("internal class AController : ControllerBase"),
        controller("class AController : ControllerBase"),
        controller("file class AController : ControllerBase"),
        controller("internal sealed class AController : ControllerBase"),
        format!(
            "public static class Holder {{ {} }}",
            controller("public class AController : ControllerBase")
        ),
        format!(
            "public class Holder {{ {} }}",
            controller("public class AController : ControllerBase")
        ),
        controller("public abstract class AController : ControllerBase"),
        controller("public static class AController"),
        controller("public class AController<T> : ControllerBase"),
        format!("{attrs} [NonController] public class AController : ControllerBase {body}"),
        format!(
            "{attrs} [NonControllerAttribute] public class AController : ControllerBase {body}"
        ),
        format!("{attrs} [Mvc.NonController] public class AController : ControllerBase {body}"),
        format!(
            "[NonController] public class Base : ControllerBase {{ }}\n{}",
            controller("public class AController : Base")
        ),
        format!(
            "[NonController] public class Root : ControllerBase {{ }}\npublic class Base : Root {{ }}\n{}",
            controller("public class AController : Base")
        ),
        // The modifiers and the attribute stand on another part.
        format!(
            "{attrs} partial class AController : ControllerBase {body}\ninternal partial class AController {{ }}"
        ),
        format!(
            "{attrs} public partial class AController : ControllerBase {body}\n[NonController] partial class AController {{ }}"
        ),
        format!(
            "{attrs} public partial class AController : ControllerBase {body}\nabstract partial class AController {{ }}"
        ),
    ];
    for source in cases {
        let (routes, said) = read(&source);
        assert!(routes.is_empty(), "{source}: {routes:?}");
        assert!(
            said.iter().any(|s| s.contains("AController")),
            "{source}: {said:?}"
        );
    }
}

#[test]
fn a_part_without_a_modifier_of_a_public_class_is_still_listed_closed() {
    let source = format!(
        "[ApiController] [Route(\"a\")] partial class AController : ControllerBase {BODY}\npublic partial class AController {{ }}"
    );
    let (routes, said) = read(&source);
    assert_eq!(routes, ["GET /a false"]);
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn a_method_asp_net_does_not_take_as_an_action_has_no_route() {
    let head = "[ApiController] [Route(\"a\")] public class AController";
    let methods = [
        "[HttpGet] internal string Get() => \"x\";",
        "[HttpGet] string Get() => \"x\";",
        "[HttpGet] protected internal string Get() => \"x\";",
        "[HttpGet] public static string Get() => \"x\";",
        "[HttpGet] public string Get<T>() => \"x\";",
        "[HttpGet] [NonAction] public string Get() => \"x\";",
        "[HttpGet] public override string ToString() => \"x\";",
        "[HttpGet] public override int GetHashCode() => 1;",
        "[HttpGet] public override bool Equals(object? other) => true;",
        "public string Name { [HttpGet] get; set; } = \"\";",
    ];
    for method in methods {
        let (routes, _) = read(&format!("{head} : ControllerBase {{ {method} }}"));
        assert!(routes.is_empty(), "{method}: {routes:?}");
    }
    for bases in ["ControllerBase, IDisposable", "Controller"] {
        let source = format!("{head} : {bases} {{ [HttpGet] public void Dispose() {{ }} }}");
        let (routes, _) = read(&source);
        assert!(routes.is_empty(), "{bases}: {routes:?}");
    }
}

#[test]
fn non_action_counts_on_the_override_and_on_the_base_method() {
    let cases = [
        ("[HttpGet] public virtual", "[NonAction] public override"),
        ("[NonAction] public virtual", "[HttpGet] public override"),
    ];
    for (base, own) in cases {
        let source = format!(
            "public class Base : ControllerBase {{ {base} string Get() => \"x\"; }}\n[ApiController] [Route(\"a\")] public class AController : Base {{ {own} string Get() => \"y\"; }}"
        );
        let (routes, _) = read(&source);
        assert!(!routes.iter().any(|r| r.ends_with("true")), "{routes:?}");
        assert!(routes.is_empty(), "{base} / {own}: {routes:?}");
    }
}
