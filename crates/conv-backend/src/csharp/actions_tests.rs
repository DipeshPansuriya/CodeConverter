//! `analyze` and `convert` count the same routes: same verb and address twice,
//! `ANY` routes, several verbs or routes on one action, conditional code,
//! inherited and not convertible controllers.

use conv_core::convert::Converter;
use conv_core::graph::NodeKind;
use conv_core::model::{Options, Project, RouteAccess, SourceFile};

use super::{CSharp, analyze};

const PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\" />";
const PROGRAM: &str = r#"var app = WebApplication.CreateBuilder(args).Build();
app.MapControllers();
app.MapGet("/twice", () => "a");
app.MapGet("/twice", () => "b");
app.Map("/any", () => "c");
app.MapMethods("/several", new[] { "GET", "POST" }, () => "d");
#if DEBUG
app.MapGet("/debug", () => "e");
#else
app.MapGet("/release", () => "f");
#endif
app.Run();
"#;
const CONTROLLERS: &str = r#"namespace Shop;
[ApiController]
[Route("api/[controller]")]
[Route("v2/[controller]")]
public class ItemsController : ControllerBase
{
    [HttpGet("{id?}")] public string Get(int id) => "";
    [HttpPost, HttpPut] public string Save() => "";
    [AcceptVerbs("GET", "HEAD")] public string Verbs() => "";
    [Route("a"), Route("b")] public string Two() => "";
    public string Plain() => "";
    [HttpGet("same")] public string One() => "";
    [HttpGet("same")] public string Other() => "";
    [HttpGet("[area]/x")] public string Area() => "";
    [NonAction] public string Not() => "";
}
public abstract class BaseController : ControllerBase
{
    [HttpGet("inherited")] public string Inherited() => "";
}
[Route("sub")]
public class SubController : BaseController
{
    [HttpGet("own")] public string Own() => "";
}
"#;

fn counts(files: &[(&str, &str)]) -> (Vec<String>, Vec<RouteAccess>) {
    let project = Project {
        root: "/x".into(),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    };
    let graph = analyze(&project).value;
    let drawn = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Route)
        .map(|n| n.name.clone())
        .collect();

    let found = CSharp.detect(&project).unwrap();
    let mut settings = CSharp.settings(&project);
    let indexes: Vec<_> = project
        .files
        .iter()
        .filter(|f| found.sources.contains(&f.path))
        .map(|f| {
            let mut index = CSharp.index(f).value;
            index.settings = settings.remove(&f.path).unwrap_or_default();
            index
        })
        .collect();
    let plan = CSharp
        .plan(
            &indexes,
            &Options {
                name: "x".into(),
                llm: false,
            },
        )
        .value;
    let mut routes = Vec::new();
    for index in &indexes {
        let file = project.files.iter().find(|f| f.path == index.path).unwrap();
        routes.extend(CSharp.convert(file, index, &plan).value.routes);
    }
    routes.retain(|r| !r.verb.is_empty());
    (drawn, routes)
}

#[test]
fn analyze_and_convert_count_the_same_routes() {
    let (drawn, reported) = counts(&[
        ("App.csproj", PROJECT),
        ("Program.cs", PROGRAM),
        ("Controllers.cs", CONTROLLERS),
    ]);
    let said: Vec<String> = reported
        .iter()
        .map(|r| format!("{} {} ({})", r.verb, r.path, r.line))
        .collect();
    assert_eq!(drawn.len(), reported.len(), "{drawn:#?}\n{said:#?}");

    let of = |path: &str| reported.iter().filter(|r| r.path == path).count();
    assert_eq!(of("/twice"), 2, "{said:#?}");
    assert_eq!(of("/api/Items/same"), 2, "{said:#?}");
    // Listed, though the new app has no route for them.
    for path in ["/api/Items/[area]/x", "/sub/inherited", "/sub/own"] {
        let found = reported.iter().find(|r| r.path == path);
        let found = found.unwrap_or_else(|| panic!("{path}: {said:#?}"));
        assert!(!found.open, "{found:?}");
        assert!(found.why.starts_with("found, not converted"), "{found:?}");
    }
    assert!(!said.iter().any(|r| r.contains("Not")), "{said:#?}");
}
