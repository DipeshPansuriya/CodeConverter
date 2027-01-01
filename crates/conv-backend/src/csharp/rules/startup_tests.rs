//! Row 2890: the statements of `Program.cs` that are known by an exact shape.

use conv_core::model::{RouteAccess, SourceFile};

use super::tests::convert;

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddLocalization(x => x.ResourcesPath = "Resources");
builder.Services.AddSwaggerGen(x =>
{
    x.AddSecurityDefinition("Bearer", new OpenApiSecurityScheme { In = ParameterLocation.Header, Name = "Authorization" });
    x.SupportNonNullableReferenceTypes();
    x.AddSecurityRequirement(document => new OpenApiSecurityRequirement { [new OpenApiSecuritySchemeReference("Bearer", document)] = new List<string>() });
    x.SwaggerDoc("v1", new OpenApiInfo { Title = "A", Version = "v1" });
    x.DocInclusionPredicate((_, _) => true);
    x.TagActionsBy(y => new List<string> { y.GroupName ?? throw new InvalidOperationException() });
    x.CustomSchemaIds(s => s.FullName?.Replace("+", "."));
});
var app = builder.Build();
app.Services.GetRequiredService<ILoggerFactory>().AddLog();
app.UseSwagger(c => c.RouteTemplate = "swagger/{documentName}/swagger.json");
app.UseSwaggerUI(x => x.SwaggerEndpoint("/swagger/v1/swagger.json", "A V1"));
app.MapControllers();
if (builder.Configuration.GetValue("Database:ApplyMigrations", true))
{
    using var scope = app.Services.CreateScope();
    var db = scope.ServiceProvider.GetRequiredService<Store>();
    await Start.InitializeAsync(db);
}
app.Run();
"#;

const OWN: &str = r#"public static class Log
{
    public static void AddLog(this ILoggerFactory factory)
    {
        var log = new LoggerConfiguration()
            .MinimumLevel.Verbose()
            .Enrich.FromLogContext()
            .WriteTo.Console(outputTemplate: "{Message}", theme: AnsiConsoleTheme.Code)
            .CreateLogger();
        factory.AddSerilog(log, dispose: true);
    }
}
public class Store : DbContext { }
public static class Start
{
    public static async Task InitializeAsync(Store context, CancellationToken token = default)
    {
        var applied = await context.Database.GetAppliedMigrationsAsync(token);
        await using var command = context.Database.GetDbConnection().CreateCommand();
        command.CommandText = "SELECT 1";
        await context.Database.MigrateAsync(token);
    }
}
"#;

const APP: &str = r#"using Microsoft.AspNetCore.Mvc;
[Route("c")]
public class C : ControllerBase
{
    [HttpGet] public int Get() => 1;
}
"#;

pub(super) fn route(files: &[(&str, &str)], path: &str) -> RouteAccess {
    let files: Vec<SourceFile> = files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect();
    let c = convert(&files);
    let all: Vec<RouteAccess> = c
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .collect();
    let mut found: Vec<RouteAccess> = all.iter().filter(|r| r.path == path).cloned().collect();
    assert_eq!(found.len(), 1, "{all:#?}");
    found.remove(0)
}

fn of(program: &str, own: &str) -> RouteAccess {
    route(
        &[("Program.cs", program), ("S.cs", own), ("C.cs", APP)],
        "/c",
    )
}

#[test]
fn harmless_start_up_lines_of_an_exact_shape_open_the_route() {
    let found = of(PROGRAM, OWN);
    assert!(found.open, "{found:#?}");
}

#[test]
fn one_thing_more_in_such_a_line_closes() {
    for (from, to) in [
        (
            "x.ResourcesPath = \"Resources\"",
            "x.ResourcesPath = Guard.Path()",
        ),
        ("x.SupportNonNullableReferenceTypes();", "Guard.Open();"),
        (
            "x.SupportNonNullableReferenceTypes();",
            "State.Open = true;",
        ),
        ("=> true);", "=> { State.Open = true; return true; });"),
        ("s.FullName?.Replace(\"+\", \".\")", "Guard.Id(s)"),
        ("Name = \"Authorization\"", "Name = Guard.Name()"),
        ("new OpenApiInfo {", "new Sneaky {"),
        (
            "\"swagger/{documentName}/swagger.json\"",
            "\"c/{documentName}.json\"",
        ),
        (
            "x.SwaggerEndpoint(\"/swagger/v1/swagger.json\", \"A V1\")",
            "x.RoutePrefix = \"c\"",
        ),
        (
            "await Start.InitializeAsync(db);",
            "await Start.InitializeAsync(db);\n    Guard.Run();",
        ),
        (
            "await Start.InitializeAsync(db);",
            "app.UseMiddleware<Block>();",
        ),
        (".MinimumLevel.Verbose()", ".WriteTo.Sink(new Mine())"),
        (
            "factory.AddSerilog(log, dispose: true);",
            "factory.AddSerilog(log, dispose: true);\n        State.Open = true;",
        ),
        ("command.CommandText = \"SELECT 1\";", "State.Open = true;"),
        (
            "await context.Database.MigrateAsync(token);",
            "Guard.Fill(context);",
        ),
    ] {
        let program = PROGRAM.replace(from, to);
        let own = OWN.replace(from, to);
        assert!(program != PROGRAM || own != OWN, "{from}");
        let found = of(&program, &own);
        assert!(!found.open, "{to}: {found:#?}");
    }
}

const JSON: &str = "builder.Services.AddControllers().AddJsonOptions(o => o.JsonSerializerOptions.DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.Never);";

#[test]
fn the_default_json_option_changes_nothing_and_any_other_closes() {
    let with = |line: &str| {
        let program = PROGRAM.replace("builder.Services.AddControllers();", line);
        of(&program, OWN)
    };
    let found = with(JSON);
    assert!(found.open, "{found:#?}");
    for (from, to) in [
        (
            "JsonIgnoreCondition.Never",
            "JsonIgnoreCondition.WhenWritingNull",
        ),
        (
            "DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.Never",
            "PropertyNamingPolicy = null",
        ),
        (
            "DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.Never",
            "ReferenceHandler = ReferenceHandler.IgnoreCycles",
        ),
        (
            "DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.Never",
            "NumberHandling = JsonNumberHandling.WriteAsString",
        ),
        (
            "o => o.JsonSerializerOptions.DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.Never",
            "o => o.JsonSerializerOptions.Converters.Add(new MoneyConverter())",
        ),
        (
            "o => o.JsonSerializerOptions.DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.Never",
            "o => o.JsonSerializerOptions.Converters.Add(new JsonStringEnumConverter())",
        ),
    ] {
        let found = with(&JSON.replace(from, to));
        assert!(!found.open, "{to}: {found:#?}");
    }
}

const PREFIX: &str = r#"public class Rooted(string prefix) : IApplicationModelConvention
{
    private readonly AttributeRouteModel _prefix = new(new RouteAttribute(prefix));
    public void Apply(ApplicationModel application)
    {
        foreach (var selector in application.Controllers.SelectMany(c => c.Selectors))
        {
            selector.AttributeRouteModel =
                selector.AttributeRouteModel == null
                    ? _prefix
                    : AttributeRouteModel.CombineAttributeRouteModel(_prefix, selector.AttributeRouteModel);
        }
    }
}
"#;

const GROUPS: &str = r#"public class Grouped : IControllerModelConvention
{
    public void Apply(ControllerModel controller)
    {
        var found = controller.Attributes.OfType<RouteAttribute>().FirstOrDefault();
        var version = found?.Template?.Split('/').First().ToLowerInvariant() ?? "default";
        controller.ApiExplorer.GroupName = version;
    }
}
"#;

const CONVENTIONS: &str = r#"builder.Services.AddControllers(o =>
{
    o.Conventions.Add(new Grouped());
    o.Conventions.Add(new Rooted(builder.Configuration["Prefix"] ?? "api"));
});"#;

fn conventions(program: &str, prefix: &str, groups: &str, path: &str) -> RouteAccess {
    let program = PROGRAM.replace("builder.Services.AddControllers();", program);
    let files = [
        ("Program.cs", program.as_str()),
        ("S.cs", OWN),
        ("C.cs", APP),
        ("P.cs", prefix),
        ("G.cs", groups),
    ];
    route(&files, path)
}

#[test]
fn a_prefix_convention_of_the_exact_shape_stands_before_the_route() {
    let found = conventions(CONVENTIONS, PREFIX, GROUPS, "/api/c");
    assert!(found.open, "{found:#?}");
}

#[test]
fn a_convention_that_does_more_closes() {
    for (from, to, path) in [
        (
            "controller.ApiExplorer.GroupName = version;",
            "controller.Filters.Clear();\n        controller.ApiExplorer.GroupName = version;",
            "/c",
        ),
        (
            "var found = controller.Attributes.OfType<RouteAttribute>().FirstOrDefault();",
            "var found = controller.Attributes.OfType<RouteAttribute>().FirstOrDefault();\n        var gone = controller.Actions.Remove(null);",
            "/c",
        ),
        (
            "controller.ApiExplorer.GroupName = version;",
            "controller.Selectors[0] = null;",
            "/c",
        ),
        (
            "foreach (var selector",
            "application.Controllers.Clear();\n        foreach (var selector",
            "/c",
        ),
        (
            "selector.AttributeRouteModel == null",
            "selector.AttributeRouteModel != null",
            "/c",
        ),
        (
            "new Rooted(builder.Configuration[\"Prefix\"] ?? \"api\")",
            "new Rooted(Guard.Prefix())",
            "/c",
        ),
    ] {
        let found = conventions(
            &CONVENTIONS.replace(from, to),
            &PREFIX.replace(from, to),
            &GROUPS.replace(from, to),
            path,
        );
        assert!(!found.open, "{to}: {found:#?}");
    }
}

const CORS: &str = "app.UseCors(x => x.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod());";

fn cors(add: &str, used: &str, app: &str) -> RouteAccess {
    let program = PROGRAM
        .replace(
            "builder.Services.AddControllers();",
            &format!("builder.Services.AddControllers();\n{add}"),
        )
        .replace(
            "app.MapControllers();",
            &format!("{used}\napp.MapControllers();"),
        );
    route(
        &[("Program.cs", &program), ("S.cs", OWN), ("C.cs", app)],
        "/c",
    )
}

#[test]
fn any_origin_header_and_method_is_converted_and_anything_else_closes() {
    let add = "builder.Services.AddCors();";
    let found = cors(add, CORS, APP);
    assert!(found.open, "{found:#?}");
    for (add, used) in [
        (
            add,
            "app.UseCors(x => x.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod().AllowCredentials());",
        ),
        (
            add,
            "app.UseCors(x => x.WithOrigins(\"https://a.example\").AllowAnyHeader().AllowAnyMethod());",
        ),
        (add, "app.UseCors(\"missing\");"),
        (add, "app.UseCors();"),
        (
            "builder.Services.AddCors(o => o.AddPolicy(\"a\", p => p.AllowAnyOrigin()));",
            CORS,
        ),
        ("", CORS),
    ] {
        let found = cors(add, used, APP);
        assert!(!found.open, "{add} {used}: {found:#?}");
    }
    let named = APP.replace("[HttpGet]", "[EnableCors(\"missing\")] [HttpGet]");
    assert!(!cors(add, CORS, &named).open);
}

#[test]
fn a_global_filter_closes_and_is_named_beside_a_prefix_that_still_stands() {
    let lines = CONVENTIONS.replace(
        "o.Conventions.Add(new Grouped());",
        "o.Filters.Add<AccessCheck>();",
    );
    let found = conventions(&lines, PREFIX, "", "/api/c");
    assert!(!found.open, "{found:#?}");
    let said: Vec<&str> = found
        .around
        .iter()
        .filter(|s| s.state != conv_core::model::AroundState::Converted)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(said, ["AccessCheck"], "{found:#?}");
}

#[test]
fn a_member_named_like_a_type_of_the_project_is_still_a_member() {
    let own = format!(
        "{OWN}public class Header {{ }}\npublic class Name {{ }}\npublic class Title {{ }}\n"
    );
    let found = of(PROGRAM, &own);
    assert!(found.open, "{found:#?}");
    let found = of(
        &PROGRAM.replace("Title = \"A\"", "Title = Header.Text"),
        &own,
    );
    assert!(!found.open, "{found:#?}");
}

#[test]
fn a_project_class_named_list_is_not_the_generic_list() {
    let own = format!("{OWN}public class List {{ }}\n");
    let found = of(PROGRAM, &own);
    assert!(found.open, "{found:#?}");
    let found = of(PROGRAM, &format!("{OWN}public class List<T> {{ }}\n"));
    assert!(!found.open, "{found:#?}");
}

#[test]
fn a_settings_file_that_names_the_prefix_key_as_dotnet_reads_it_closes() {
    let spaced = CONVENTIONS.replace("\"Prefix\"", "\"Api Prefix\"");
    let nested = CONVENTIONS.replace("\"Prefix\"", "\"Api:Prefix\"");
    for (program, name, settings) in [
        (CONVENTIONS, "appsettings.json", "{\"prefix\":\"in\"}"),
        (
            CONVENTIONS,
            "appsettings.Development.json",
            "{/* c */\"PREFIX\":\"in\",}",
        ),
        (CONVENTIONS, "appsettings.json", "{\"Prefix\":"),
        (&nested, "appsettings.json", "{\"api\":{\"prefix\":\"in\"}}"),
        (&nested, "appsettings.json", "{\"Api:Prefix\":\"in\"}"),
        (&spaced, "appsettings.json", "{\"Api Prefix\":\"in\"}"),
    ] {
        let program = PROGRAM.replace("builder.Services.AddControllers();", program);
        let files = [
            ("Program.cs", program.as_str()),
            ("S.cs", OWN),
            ("C.cs", APP),
            ("P.cs", PREFIX),
            ("G.cs", GROUPS),
            (name, settings),
        ];
        let found = route(&files, "/c");
        assert!(!found.open, "{name} {settings}: {found:#?}");
    }
}

#[test]
fn allowed_hosts_that_cannot_be_checked_as_aspnet_does_closes() {
    for (name, settings, open) in [
        (
            "appsettings.json",
            "{\"AllowedHosts\":\"only.example\"}",
            true,
        ),
        (
            "appsettings.json",
            "{\"AllowedHosts\":\"b\u{fc}.example\"}",
            false,
        ),
        (
            "appsettings.json",
            "{\"AllowedHosts\":\"a.test; b.test\"}",
            false,
        ),
        ("appsettings.json", "{\"AllowedHosts\":", false),
        (
            "appsettings.Production.json",
            "{\"AllowedHosts\":\"a.test\"}",
            false,
        ),
    ] {
        let files = [
            ("Program.cs", PROGRAM),
            ("S.cs", OWN),
            ("C.cs", APP),
            (name, settings),
        ];
        assert_eq!(route(&files, "/c").open, open, "{name} {settings}");
    }
}

#[test]
fn a_prefix_is_read_with_its_spaces() {
    let spaced = CONVENTIONS.replace("?? \"api\"", "?? \"api v1\"");
    let found = conventions(&spaced, PREFIX, GROUPS, "/c");
    assert!(!found.open, "{found:#?}");
}

#[test]
fn a_question_mark_pair_in_a_literal_is_not_the_operator() {
    let program = PROGRAM.replace(
        "Title = \"A\"",
        "Title = builder.Environment.ApplicationName + \"??\"",
    );
    assert!(program != PROGRAM);
    let found = of(&program, OWN);
    assert!(!found.open, "{found:#?}");
}

/// `@name` is `name`, and `static` is a modifier wherever the text has a `(`.
#[test]
fn a_name_of_the_project_is_seen_however_it_is_written() {
    let taken = "this IServiceCollection services, Action<object> options";
    for own in [
        "public class @OpenApiInfo { public string Title; public string Version; }".to_owned(),
        format!("public static class Mine {{ public static void @AddLocalization({taken}) {{ }} }}"),
        format!(
            "public static class Mine {{ public /* ( */ static void AddLocalization({taken}) {{ }} }}"
        ),
        "namespace Other { public static class @Start { public static Task InitializeAsync(Store context) => null; } }"
            .to_owned(),
    ] {
        let found = of(PROGRAM, &format!("{OWN}{own}\n"));
        assert!(!found.open, "{own}: {found:#?}");
    }
}
