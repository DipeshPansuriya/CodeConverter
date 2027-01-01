//! What a conversion registers and reports for the mappings.

use conv_core::convert::Converter;
use conv_core::model::{Draft, Options, Outcome, Project, SourceFile};

use super::CSharp;

/// The draft of `Program.cs`, with the project's settings as the pipeline
/// gives them.
pub(super) fn converted(files: &[(&str, &str)]) -> (Draft, Project) {
    let (outcome, project) = outcome(files);
    (outcome.value, project)
}

pub(super) fn outcome(files: &[(&str, &str)]) -> (Outcome<Draft>, Project) {
    outcome_of(files, "Program.cs")
}

pub(super) fn outcome_of(files: &[(&str, &str)], of: &str) -> (Outcome<Draft>, Project) {
    let project = Project {
        root: "/x".into(),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    };
    let settings = CSharp.settings(&project);
    let indexes: Vec<_> = project
        .files
        .iter()
        .filter(|f| f.path.ends_with(".cs"))
        .map(|f| {
            let mut index = CSharp.index(f).value;
            index.settings = settings.get(&f.path).cloned().unwrap_or_default();
            index
        })
        .collect();
    let options = Options {
        name: "app".into(),
        llm: false,
    };
    let plan = CSharp.plan(&indexes, &options).value;
    let at = indexes.iter().position(|i| i.path == of).unwrap();
    let source = project.files.iter().find(|f| f.path == of).unwrap();
    (CSharp.convert(source, &indexes[at], &plan), project)
}

fn router(draft: &Draft) -> String {
    let file = draft.files.iter().find(|f| f.path == "src/conv_routes.rs");
    file.unwrap().render().text
}

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();
var group = app.MapGroup("/api/notes").RequireAuthorization();
group.MapGet(Notes.All);
group.MapPut(Notes.One, "{id}");
app.MapPost("/api/inline", () => 1);
app.MapGet(Paths.Secret, () => 1);
app.Map("/any", () => 1);
app.MapHealthChecks("/health");
app.Run();
"#;
const HELPERS: &str = r#"public static class Wrap {
    public static RouteHandlerBuilder MapGet(this IEndpointRouteBuilder b, Delegate h, string p = "")
        => b.MapGet(p, h);
    public static RouteHandlerBuilder MapPut(this IEndpointRouteBuilder b, Delegate h, string p)
        => b.MapPut(p, h);
}
public static class Notes { public static int All() => 1; public static int One(int id) => id; }
"#;

#[test]
fn every_route_read_is_registered_closed_and_the_rest_is_named() {
    let (draft, _) = converted(&[
        ("Program.cs", PROGRAM),
        ("Helpers.cs", HELPERS),
        ("Pages/Index.cshtml", "@page\n<h1/>"),
        ("Views/Home/Index.cshtml", "<h1/>"),
        ("Views/_ViewStart.cshtml", ""),
        ("Client/App.razor", "@page \"/\""),
    ]);
    let router = router(&draft);
    for path in [
        "\"/api/notes\"",
        "\"/api/notes/{p2}\"",
        "\"/api/inline\"",
        "\"/any\"",
    ] {
        assert!(router.contains(&format!(".route({path}, ")), "{router}");
    }
    assert!(draft.routes.iter().all(|r| !r.open), "{:#?}", draft.routes);
    let said: Vec<String> = draft
        .routes
        .iter()
        .map(|r| format!("{} {} | {}", r.verb, r.path, r.why))
        .collect();
    let has = |start: &str, why: &str| said.iter().any(|s| s.starts_with(start) && s.contains(why));
    assert!(has("GET /api/notes |", "answers 501"), "{said:#?}");
    assert!(has("PUT /api/notes/{id} |", "answers 501"), "{said:#?}");
    assert!(has("GET /{?} |", "could not be read"), "{said:#?}");
    assert!(
        has(" MapHealthChecks at /health |", "found, not converted"),
        "{said:#?}"
    );
    for what in ["1 Razor Pages", "1 MVC views", "1 Blazor components"] {
        assert!(
            has(
                &format!(" {what} |"),
                "a user interface is outside an API conversion"
            ),
            "{what}: {said:#?}"
        );
    }
}

#[test]
fn a_mapping_on_the_route_of_an_open_action_closes_it() {
    let program = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.MapGet("/c", Notes.All);
app.Run();
"#;
    let controller = r#"using Microsoft.AspNetCore.Mvc;
[ApiController] [Route("c")] public class C : ControllerBase { [HttpGet] public int Get() => 1; }
public static class Notes { public static int All() => 1; }"#;
    let (draft, _) = converted(&[("Program.cs", program), ("C.cs", controller)]);
    assert!(draft.routes.iter().all(|r| !r.open), "{:#?}", draft.routes);
}
