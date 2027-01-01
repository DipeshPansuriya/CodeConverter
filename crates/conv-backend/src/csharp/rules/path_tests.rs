//! Row 2890: what stands around a request.

use conv_core::model::{AroundState, RouteAccess, SourceFile};

use super::tests::{Converted, convert};

fn project(files: &[(&str, &str)]) -> Converted {
    let files: Vec<SourceFile> = files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect();
    convert(&files)
}

fn steps_before_the_body(route: &RouteAccess) -> Vec<&str> {
    let steps = route.around.iter().filter(|s| s.kind != "request body");
    steps.map(|s| s.name.as_str()).collect()
}

fn routes(c: &Converted) -> Vec<RouteAccess> {
    c.drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .collect()
}

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

#[test]
fn a_documentation_comment_is_read_the_same_both_ways() {
    let controller = r#"using Microsoft.AspNetCore.Mvc;
[Route("c")]
public class C : ControllerBase
{
    [HttpGet]
    public int Get() => 1;

    /// <summary>
    /// Said in a documentation comment.
    /// </summary>
    private static int One() => 1;
}
"#;
    let c = project(&[("Program.cs", PROGRAM), ("C.cs", controller)]);
    let routes = routes(&c);
    assert!(
        !routes.is_empty() && routes.iter().all(|r| r.open),
        "{routes:#?}"
    );
}

const CONTROLLER: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
namespace Shop;
[ApiController]
[Route("c")]
public class C : ControllerBase
{
    [HttpPost] public int Post([FromBody] Note note) => 1;
}
"#;
const NOTE: &str =
    "#nullable enable\nnamespace Shop;\npublic class Note { public string Text { get; set; } }\n";

fn one(program: &str, extra: &[(&str, &str)]) -> (RouteAccess, String) {
    let mut files = vec![("Program.cs", program)];
    if !extra.iter().any(|(p, _)| *p == "C.cs") {
        files.push(("C.cs", CONTROLLER));
    }
    if !extra.iter().any(|(p, _)| *p == "Note.cs") {
        files.push(("Note.cs", NOTE));
    }
    files.extend_from_slice(extra);
    let c = project(&files);
    let text = c
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    let route = routes(&c).into_iter().find(|r| r.path == "/c").unwrap();
    (route, text)
}

/// The route is closed, in the list and in the code, and the list names `what`.
fn closed_by(program: &str, extra: &[(&str, &str)], what: &str) {
    let (route, text) = one(program, extra);
    assert!(!route.open, "{what}: {route:#?}");
    assert!(
        route
            .around
            .iter()
            .any(|s| s.state != AroundState::Converted && s.name.contains(what)),
        "{what}: {:#?}",
        route.around
    );
    assert!(!text.contains("controller.Post("), "{what}: {text}");
}

fn program(before: &str, after: &str) -> String {
    format!(
        "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\n{before}\nvar app = builder.Build();\n{after}\napp.MapControllers();\napp.Run();\n"
    )
}

#[test]
fn a_plain_route_is_open_and_lists_its_middleware_in_order() {
    let (route, text) = one(
        &program("", "app.UseRouting();\napp.UseAuthorization();"),
        &[],
    );
    assert!(route.open, "{route:#?}");
    let names = steps_before_the_body(&route);
    assert_eq!(names, ["UseRouting", "UseAuthorization"]);
    assert!(text.contains("controller.Post("), "{text}");
}

#[test]
fn a_middleware_between_two_known_ones_is_named_in_its_place() {
    let p = program(
        "",
        "app.UseRouting();\napp.UseMiddleware<Audit>();\napp.UseAuthorization();",
    );
    closed_by(&p, &[], "Audit");
    let (route, _) = one(&p, &[]);
    let names = steps_before_the_body(&route);
    assert_eq!(
        names,
        ["UseRouting", "UseMiddleware<Audit>", "UseAuthorization"]
    );
}

#[test]
fn an_attribute_on_the_request_type_closes_the_route() {
    let note =
        "namespace Shop;\npublic class Note { [Required] public string Text { get; set; } }\n";
    closed_by(&program("", ""), &[("Note.cs", note)], "Required");
    let note = "namespace Shop;\npublic class Note { public Inner In { get; set; } }\n[CheckOwner] public class Inner { }\n";
    closed_by(&program("", ""), &[("Note.cs", note)], "CheckOwner");
}

#[test]
fn a_filter_added_by_an_extension_method_or_a_condition_closes_the_route() {
    let extension = r#"using Microsoft.AspNetCore.Mvc;
public static class Setup {
    public static void Hook(this IServiceCollection services, bool on) {
        services.Configure<MvcOptions>(o => { if (on) o.Filters.Add<Gate>(); });
    }
}
"#;
    closed_by(&program("", ""), &[("Setup.cs", extension)], "Gate");
}

#[test]
fn a_behaviour_that_checks_access_closes_the_route_of_a_sender() {
    let app = r#"using Microsoft.AspNetCore.Mvc;
namespace Shop;
public record Ping(int Id) : IRequest<int>;
public class Allow<TRequest, TResponse> : IPipelineBehavior<TRequest, TResponse> { }
public static class Setup {
    public static void Hook(this IServiceCollection services) {
        services.AddTransient(typeof(IPipelineBehavior<,>), typeof(Allow<,>));
    }
}
[Route("d")]
public class D(ISender sender) : ControllerBase
{
    [HttpGet] public Task<int> Get() => sender.Send(new Ping(1));
}
"#;
    let c = project(&[("Program.cs", &program("", "")), ("D.cs", app)]);
    let route = routes(&c).into_iter().find(|r| r.path == "/d").unwrap();
    assert!(!route.open, "{route:#?}");
    assert!(
        route
            .around
            .iter()
            .any(|s| s.kind == "pipeline behaviour" && s.name.contains("Allow")),
        "{route:#?}"
    );
}

#[test]
fn a_save_hook_and_an_event_handler_close_the_route() {
    let db = "public class Db : DbContext { public override int SaveChanges() => 0; }\n";
    let event = "public class Told : INotificationHandler<Said> { }\npublic record Said();\n";
    closed_by(&program("", ""), &[("Told.cs", event)], "Told");
    // Every action is walked: a save hook is lifted only where nothing on the
    // way writes, and holds an action that writes.
    let (route, _) = one(&program("", ""), &[("Db.cs", db)]);
    assert!(route.open, "{route:#?}");
    let writing = CONTROLLER.replace("=> 1;", "{ File.WriteAllText(\"a\", \"b\"); return 1; }");
    let files = [("C.cs", writing.as_str()), ("Db.cs", db)];
    closed_by(&program("", ""), &files, "Db");
}

#[test]
fn a_validator_of_the_request_that_nothing_runs_is_named() {
    let validator = "namespace Shop;\npublic class NoteValidator : AbstractValidator<Note> { public NoteValidator() { RuleFor(x => x.Text).NotEmpty(); } }\n";
    let (route, _) = one(&program("", ""), &[("V.cs", validator)]);
    // Registered nowhere, so the original does not run it either.
    assert!(route.open, "{route:#?}");
    let registered = "public static class Setup { public static void Hook(this IServiceCollection s) { s.AddFluentValidationAutoValidation(); } }\n";
    closed_by(
        &program("", ""),
        &[("V.cs", validator), ("Setup.cs", registered)],
        "NoteValidator",
    );
}

#[test]
fn settings_that_cannot_be_read_close() {
    assert!(
        super::path::read(None)
            .steps
            .iter()
            .any(|s| s.state == AroundState::Unknown)
    );
    assert!(
        super::path::read(Some("{"))
            .steps
            .iter()
            .any(|s| s.state == AroundState::Unknown)
    );
}

#[test]
fn behaviours_are_listed_in_the_order_they_are_registered() {
    let setup = r#"public static class Setup {
    public static void Hook(this IServiceCollection services) {
        services.AddMediatR(c => { c.AddOpenBehavior(typeof(Second<,>)); c.AddOpenBehavior(typeof(First<,>)); });
    }
}
"#;
    let found = super::path::application(
        &conv_core::model::Project {
            root: "/x".into(),
            files: vec![SourceFile::new("S.cs", setup)],
            skipped: Vec::new(),
        },
        &["S.cs".to_owned()].into(),
        Default::default(),
        &Default::default(),
    );
    let names: Vec<&str> = found.steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Second<,>", "First<,>"]);
    assert!(super::path::blocking(&found.steps).is_some());
}

#[test]
fn a_validator_that_is_registered_but_not_found_keeps_the_route_closed() {
    let p = program(
        "builder.Services.AddScoped<IValidator<Shop.Note>, Missing>();",
        "",
    );
    let (route, _) = one(&p, &[]);
    assert!(!route.open, "{route:#?}");
}

#[test]
fn only_the_filter_list_itself_is_a_filter_and_an_alias_is_not_understood() {
    let found = |text: &str| {
        let project = conv_core::model::Project {
            root: "/x".into(),
            files: vec![SourceFile::new("S.cs", text)],
            skipped: Vec::new(),
        };
        super::path::application(
            &project,
            &["S.cs".to_owned()].into(),
            Default::default(),
            &Default::default(),
        )
        .steps
    };
    let steps = found(
        "public static class S { public static void H(IServiceCollection s) { s.AddControllers(o => o.Filters.Add<Gate>()).AddJsonOptions(j => j.X = 1); } }",
    );
    let names: Vec<&str> = steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Gate"]);
    let steps = found(
        "public static class S { public static void H(MvcOptions o) { var all = o.Filters; all.Add(new Gate()); } }",
    );
    assert!(
        steps.iter().any(|s| s.state == AroundState::Unknown),
        "{steps:?}"
    );
}

/// Row 2914: EF's `[NotMapped]` says nothing about a request. One of the
/// project's own with that name may.
#[test]
fn not_mapped_on_a_request_type_does_not_close() {
    let note = "#nullable enable\nusing System.ComponentModel.DataAnnotations.Schema;\nnamespace Shop;\npublic class Note\n{\n    public string Text { get; set; }\n    [NotMapped] public string Shown => Text;\n}\n";
    let (route, _) = one(&program("", ""), &[("Note.cs", note)]);
    let kind = "request type attribute";
    assert!(route.around.iter().all(|s| s.kind != kind), "{route:#?}");
    for own in [
        "namespace Shop;\npublic class NotMappedAttribute : System.Attribute { }\n",
        "global using NotMapped = Shop.CheckAttribute;\n",
    ] {
        let found = one(&program("", ""), &[("Note.cs", note), ("Own.cs", own)]).0;
        assert!(found.around.iter().any(|s| s.kind == kind), "{found:#?}");
    }
}

/// Security review L1: a name written with escapes, or with characters C#
/// drops from names, is read by no check of names. The project stays closed.
#[test]
fn a_name_written_in_escapes_closes_every_route() {
    for code in [
        "class \\u0041bc { }",
        "class A { void Any\\u0041sync() { } }",
        "class A { int x = \\U00000041bc; }",
        "class A { string S => $\"{Cl\\u0061im}\"; }",
        "class Cl\u{200b}aim { }",
        "class Cl\u{ad}aim { }",
    ] {
        closed_by(&program("", ""), &[("Odd.cs", code)], "Odd.cs");
    }
    // In a literal or a comment they are text.
    let text = "// \\u0041\nclass A { string S = \"\\u0041\u{200b}\"; string V = @\"c:\\u\"; char C = '\\u0041'; string I = $\"a\\u0041 {S} \\U00000041\"; }\n#region c:\\users\n#endregion\n";
    let (route, _) = one(&program("", ""), &[("Fine.cs", text)]);
    assert!(route.open, "{route:#?}");
}
