//! Row 2890: the filter that answers a refused body in its own style, read by
//! its exact shape.

use conv_core::model::{RouteAccess, SourceFile};

use super::tests::convert;

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers(o =>
{
    o.Filters.Add<BodyCheck>();
});
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

const FILTER: &str = r#"using System.Text.Json;
using Microsoft.AspNetCore.Mvc;
using Microsoft.AspNetCore.Mvc.Filters;

namespace Shop.Parts;

public class BodyCheck : IActionFilter
{
    public void OnActionExecuting(ActionExecutingContext context)
    {
        if (!context.ModelState.IsValid)
        {
            var reply = new ContentResult();
            var errors = new Dictionary<string, string[]>();

            foreach (var pair in context.ModelState)
            {
                errors.Add(pair.Key, [.. pair.Value.Errors.Select(e => e.ErrorMessage)]);
            }

            var content = JsonSerializer.Serialize(new { errors });
            reply.Content = content;
            reply.ContentType = "application/json";

            context.HttpContext.Response.StatusCode = 422; // refused
            context.Result = reply;
        }
    }

    public void OnActionExecuted(ActionExecutedContext context) { }
}
"#;

const APP: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
namespace Shop;
public record Order(string Title, int Size);
[Route("orders")]
public class OrdersController
{
    [HttpPost("{slug}")]
    public string Post(string slug, [FromBody] Order order) => slug;
}
"#;

fn run(program: &str, filter: &str, app: &str) -> (RouteAccess, String) {
    let converted = convert(&[
        SourceFile::new("Program.cs", program),
        SourceFile::new("F.cs", filter),
        SourceFile::new("A.cs", app),
    ]);
    let text = converted
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    let mut routes: Vec<_> = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .collect();
    assert_eq!(routes.len(), 1, "{routes:#?}");
    (routes.remove(0), text)
}

#[test]
fn the_filter_of_the_exact_shape_opens_the_route_and_answers_in_its_style() {
    let (found, text) = run(PROGRAM, FILTER, APP);
    assert!(found.open, "{found:#?}");
    assert!(
        text.contains("crate::conv_runtime::ModelState::new()"),
        "{text}"
    );
    assert!(text.contains("state.required_string(\"slug\""), "{text}");
    assert!(text.contains("crate::conv_runtime::BareBody"), "{text}");
}

#[test]
fn a_filter_that_is_not_the_shape_closes() {
    for (from, to) in [
        (
            "if (!context.ModelState.IsValid)",
            "if (!Guard.Allowed(context)) { context.Result = new ForbidResult(); return; }\n        if (!context.ModelState.IsValid)",
        ),
        (
            "if (!context.ModelState.IsValid)",
            "if (context.HttpContext.Request.Headers.ContainsKey(\"x\")) return;\n        if (!context.ModelState.IsValid)",
        ),
        ("!context.ModelState.IsValid", "context.ModelState.IsValid"),
        ("= 422;", "= 200;"),
        ("new { errors }", "new { errors, ok = 1 }"),
        (
            "public void OnActionExecuted(ActionExecutedContext context) { }",
            "public void OnActionExecuted(ActionExecutedContext context) { Guard.After(); }",
        ),
        (
            "public class BodyCheck : IActionFilter",
            "public class BodyCheck : IActionFilter, IOrderedFilter",
        ),
        ("public class BodyCheck", "public partial class BodyCheck"),
        (
            "public class BodyCheck",
            "[Guarded]\npublic class BodyCheck",
        ),
        ("using System.Text.Json;", "using Other.Json;"),
        (
            "namespace Shop.Parts;",
            "namespace Shop.Parts;\n\npublic class ContentResult { }",
        ),
        (
            "namespace Shop.Parts;",
            "namespace Shop.Parts;\n\npublic static class More { public static int Select(this object all, int x) => x; }",
        ),
    ] {
        assert!(FILTER.contains(from), "{from}");
        let (found, _) = run(PROGRAM, &FILTER.replace(from, to), APP);
        assert!(!found.open, "{to}: {found:#?}");
    }
}

#[test]
fn a_filter_of_the_same_name_in_another_namespace_closes() {
    let other = "namespace Other { public class BodyCheck : IActionFilter { public void OnActionExecuting(ActionExecutingContext c) { } public void OnActionExecuted(ActionExecutedContext c) { } } }";
    let app = format!("{APP}\n{other}");
    let (found, _) = run(PROGRAM, FILTER, &app);
    assert!(!found.open, "{found:#?}");
}

#[test]
fn a_filter_registered_twice_or_beside_another_closes() {
    for (from, to) in [
        (
            "o.Filters.Add<BodyCheck>();",
            "o.Filters.Add<BodyCheck>();\n    o.Filters.Add<BodyCheck>();",
        ),
        (
            "o.Filters.Add<BodyCheck>();",
            "o.Filters.Add<BodyCheck>();\n    o.Filters.Add<AccessCheck>();",
        ),
        (
            "o.Filters.Add<BodyCheck>();",
            "o.Filters.Add(new BodyCheck());",
        ),
        (
            "o.Filters.Add<BodyCheck>();",
            "o.Filters.Add<BodyCheck>(int.MinValue);",
        ),
        (
            "var app = builder.Build();",
            "builder.Services.Configure<MvcOptions>(o => o.Filters.Add<BodyCheck>());\nvar app = builder.Build();",
        ),
    ] {
        let (found, _) = run(&PROGRAM.replace(from, to), FILTER, APP);
        assert!(!found.open, "{to}: {found:#?}");
    }
}

#[test]
fn with_api_controller_the_framework_answers_before_the_filter() {
    let app = APP.replace(
        "[Route(\"orders\")]\npublic class OrdersController",
        "[ApiController]\n[Route(\"orders\")]\npublic class OrdersController : ControllerBase",
    );
    let (found, text) = run(PROGRAM, FILTER, &app);
    assert!(found.open, "{found:#?}");
    assert!(!text.contains("ModelState::new()"), "{text}");
}

#[test]
fn what_the_filter_route_cannot_answer_as_aspnet_does_stays_closed() {
    for (from, to) in [
        ("[FromBody] Order order", "Order order"),
        ("string slug, [FromBody]", "System.Guid slug, [FromBody]"),
        (
            "string slug, [FromBody]",
            "[FromHeader] string slug, [FromBody]",
        ),
        ("string slug, [FromBody]", "string action, [FromBody]"),
        (
            "string slug, [FromBody]",
            "[FromRoute] string other, [FromBody]",
        ),
        (
            "string slug, [FromBody]",
            "string slug, int page = 1, [FromBody]",
        ),
        ("[HttpPost(\"{slug}\")]", "[HttpPost(\"{slug?}\")]"),
        ("int Size", "System.DateTime Size"),
        ("int Size", "System.Guid Size"),
        ("int Size", "byte[] Size"),
    ] {
        assert!(APP.contains(from), "{from}");
        let app = APP.replace(from, to);
        let converted = convert(&[
            SourceFile::new("Program.cs", PROGRAM),
            SourceFile::new("F.cs", FILTER),
            SourceFile::new("A.cs", &app),
        ]);
        let open: Vec<_> = converted
            .drafts
            .iter()
            .flat_map(|(_, d)| d.routes.clone())
            .filter(|r| r.open)
            .collect();
        assert!(open.is_empty(), "{to}: {open:#?}");
    }
}

/// Only a `using` directive brings the namespace into view, not a line of a
/// comment or of a literal.
#[test]
fn a_using_that_is_no_directive_is_not_the_frameworks_json() {
    for written in [
        "/*\nusing System.Text.Json;\n*/\n",
        "class Note { string s = @\"\nusing System.Text.Json;\n\"; }\n",
    ] {
        let filter = FILTER.replacen("using System.Text.Json;\n", "", 1);
        let filter = match written.starts_with("/*") {
            true => format!("{written}{filter}"),
            false => format!("{filter}{written}"),
        };
        let (found, _) = run(PROGRAM, &filter, APP);
        assert!(!found.open, "{written}: {found:#?}");
    }
}
