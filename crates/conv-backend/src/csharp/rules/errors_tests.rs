//! Row 2890: the error handling middleware.

use conv_core::model::SourceFile;

use super::tests::{Converted, convert};

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.UseMiddleware<Errors>();
app.UseRouting();
app.MapControllers();
app.Run();
"#;

const APP: &str = r#"using Microsoft.AspNetCore.Mvc;
[Route("c")]
public class C : ControllerBase
{
    [HttpGet] public int Get() => 1;
}
"#;

const ERRORS: &str = r#"using System.Text.Json;
namespace Shop;
public class Errors(RequestDelegate next, IStringLocalizer<Errors> words, ILogger<Errors> log)
{
    private static readonly Action<ILogger, string, Exception> WRITE =
        LoggerMessage.Define<string>(LogLevel.Error, new EventId(0, "E"), "{Message}");

    public async Task Invoke(HttpContext context)
    {
        try
        {
            await next(context);
        }
        catch (Exception ex)
        {
            await Handle(context, ex, log, words);
        }
    }

    private static async Task Handle(
        HttpContext context,
        Exception exception,
        ILogger<Errors> log,
        IStringLocalizer<Errors> words
    )
    {
        string? result;
        switch (exception)
        {
            case Refused no:
                context.Response.StatusCode = (int)no.Code;
                result = JsonSerializer.Serialize(new { errors = no.Said });
                break;
            case FluentValidation.ValidationException bad:
                context.Response.StatusCode = StatusCodes.Status422UnprocessableEntity;
                result = JsonSerializer.Serialize(
                    new
                    {
                        errors = bad
                            .Errors.GroupBy(e => Field(e.PropertyName))
                            .ToDictionary(
                                g => g.Key,
                                g => g.Select(e => e.ErrorMessage).Distinct().ToArray()
                            ),
                    }
                );
                break;
            default:
                context.Response.StatusCode = (int)HttpStatusCode.InternalServerError;
                WRITE(log, "Unhandled", exception);
                result = JsonSerializer.Serialize(new { errors = words[Texts.Broken].Value });
                break;
        }

        context.Response.ContentType = "application/json";
        await context.Response.WriteAsync(result);
    }

    private static string Field(string property)
    {
        var name = property.Split('.')[^1];
        return name.Length == 0 ? name : char.ToLowerInvariant(name[0]) + name[1..];
    }
}
public class Refused(HttpStatusCode code, object? said = null) : Exception
{
    public object? Said { get; } = said;
    public HttpStatusCode Code { get; } = code;
}
public static class Texts { public const string Broken = nameof(Broken); }
"#;

fn run(program: &str, errors: &str, extra: &[(&str, &str)]) -> (Converted, String, bool) {
    let mut files = vec![
        SourceFile::new("Program.cs", program),
        SourceFile::new("C.cs", APP),
        SourceFile::new("E.cs", errors),
    ];
    files.extend(extra.iter().map(|(p, t)| SourceFile::new(*p, *t)));
    let c = convert(&files);
    let text = c
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    let routes: Vec<_> = c.drafts.iter().flat_map(|(_, d)| &d.routes).collect();
    assert_eq!(routes.len(), 1, "{routes:#?}");
    let open = routes[0].open;
    (c, text, open)
}

fn closes(program: &str, errors: &str, extra: &[(&str, &str)], what: &str) {
    let (_, text, open) = run(program, errors, extra);
    assert!(!open, "{what}");
    assert!(!text.contains("conv_on_error"), "{what}");
}

#[test]
fn an_error_handler_read_in_full_is_written_around_the_routes() {
    let (_, text, open) = run(PROGRAM, ERRORS, &[]);
    assert!(open, "{text}");
    assert!(
        text.contains(".layer(axum::middleware::map_response(conv_on_error))"),
        "{text}"
    );
    assert!(text.contains("\"Refused\" =>"), "{text}");
    assert!(text.contains("camel_field, true)"), "{text}");
    assert!(text.contains("from_u16(422)"), "{text}");
    assert!(
        text.contains("serde_json::Value::from(\"Broken\")"),
        "{text}"
    );
}

#[test]
fn an_error_handler_after_another_middleware_closes() {
    for before in [
        "app.UseRouting();",
        "app.UseCors();",
        "app.UseMiddleware<Other>();",
    ] {
        let program = PROGRAM.replace(
            "app.UseMiddleware<Errors>();",
            &format!("{before}\napp.UseMiddleware<Errors>();"),
        );
        closes(&program, ERRORS, &[], before);
    }
    let program = PROGRAM.replace(
        "app.UseMiddleware<Errors>();",
        "if (app.Environment.IsDevelopment()) app.UseMiddleware<Errors>();",
    );
    closes(&program, ERRORS, &[], "under a condition");
}

#[test]
fn an_error_handler_that_does_more_closes() {
    let cases = [
        (
            "await next(context);",
            "if (!context.User.Identity.IsAuthenticated) return;\n            await next(context);",
        ),
        (
            "catch (Exception ex)",
            "catch (Exception ex) when (Seen(ex))",
        ),
        (
            "new { errors = no.Said }",
            "new { errors = no.Said, trace = no.StackTrace }",
        ),
        (
            "new { errors = words[Texts.Broken].Value }",
            "new { errors = exception.Message }",
        ),
        (
            "context.Response.ContentType = \"application/json\";",
            "context.Response.Headers.Append(\"x\", \"y\");",
        ),
        (".Distinct()", ".Where(m => m != null)"),
        ("name[1..];", "name[1..].Trim();"),
    ];
    for (from, to) in cases {
        assert!(ERRORS.contains(from), "{from}");
        closes(PROGRAM, &ERRORS.replacen(from, to, 1), &[], to);
    }
    closes(PROGRAM, ERRORS, &[("R.resx", "<root/>")], "a resource file");
    let derived = "public class Gone : Refused { public Gone() : base(HttpStatusCode.Gone) { } }\n";
    closes(PROGRAM, ERRORS, &[("G.cs", derived)], "a derived exception");
}

#[test]
fn a_text_with_spaces_is_kept_as_it_is() {
    let errors = ERRORS.replace("words[Texts.Broken].Value", "\"It  broke\"");
    let (_, text, open) = run(PROGRAM, &errors, &[]);
    assert!(open, "{text}");
    assert!(
        text.contains("serde_json::Value::from(\"It  broke\")"),
        "{text}"
    );
}

/// A literal that holds the words `const string` does not make a field constant.
#[test]
fn a_field_that_can_change_is_not_the_constant() {
    for written in [
        "public static string Broken = \"const string\";",
        "public static string Broken = \"a const string\";",
    ] {
        let errors = ERRORS.replace("public const string Broken = nameof(Broken);", written);
        assert!(errors != ERRORS);
        closes(PROGRAM, &errors, &[], written);
    }
}

#[test]
fn a_type_of_the_project_written_with_at_is_that_type() {
    for own in [
        "public static class @JsonSerializer { }",
        "public class Worse(HttpStatusCode c) : @Refused(c) { }",
    ] {
        closes(PROGRAM, ERRORS, &[("X.cs", own)], own);
    }
}
