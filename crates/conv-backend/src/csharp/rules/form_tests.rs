//! A form body on a route whose action takes no body: ASP.NET reads it only
//! for the values it binds.

use conv_core::model::SourceFile;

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

const CONTROLLER: &str = "#nullable enable\nusing Microsoft.AspNetCore.Mvc;\nusing System.Threading;\nnamespace Shop;\n\n\
[Route(\"api\")]\npublic class AController\n{\n\
    [HttpDelete(\"none\")] public string None(CancellationToken token) => \"n\";\n\
    [HttpDelete(\"one/{slug}\")] public string One(string slug) => slug;\n\
    [HttpGet(\"two/{slug}\")] public string Read(string slug) => slug;\n}\n";

#[test]
fn a_form_is_refused_only_where_it_could_bind_a_value() {
    let converted = convert(&[
        SourceFile::new("AController.cs", CONTROLLER),
        SourceFile::new("F.cs", FILTER),
        SourceFile::new("Program.cs", PROGRAM),
    ]);
    let routes = converted.files["src/conv_routes.rs"].render().text;
    let of = |name: &str| {
        let at = routes.find(&format!("async fn {name}(")).unwrap();
        let rest = &routes[at..];
        rest[..rest.find("\n}\n").unwrap()].to_owned()
    };
    let name = |end: &str| {
        let at = routes
            .match_indices("async fn route_")
            .find(|(at, _)| routes[*at..].split('(').next().unwrap_or("").ends_with(end));
        let (at, _) = at.unwrap_or_else(|| panic!("{end}: {routes}"));
        routes[at + "async fn ".len()..]
            .split('(')
            .next()
            .unwrap()
            .to_owned()
    };
    assert!(!of(&name("_None")).contains("form"), "{routes}");
    let one = of(&name("_One"));
    assert!(
        one.contains("form_binds(&headers, &conv_form, &[\"slug\"])"),
        "{routes}"
    );
    // A read keeps the check it had.
    let read = of(&name("_Read"));
    assert!(read.contains("is_form(&headers)"), "{routes}");
}
