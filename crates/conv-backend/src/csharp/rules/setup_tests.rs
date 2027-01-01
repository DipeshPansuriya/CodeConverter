//! Row 2890: aliases and set-up methods of the project.

use conv_core::model::{RouteAccess, SourceFile};

use super::tests::{convert, convert_project};

const PROGRAM: &str = r#"using Shop;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddShop(builder.Configuration);
var app = builder.Build();
app.UseDocs();
app.MapControllers();
app.Run();
"#;

const SETUP: &str = r#"using Marker = Shop.Note;
namespace Shop;
public static class Setup
{
    public static void AddShop(this IServiceCollection services, IConfiguration configuration)
    {
        services.AddMediator(o =>
        {
            o.ServiceLifetime = ServiceLifetime.Scoped;
        });
        services.AddValidatorsFromAssemblyContaining<Marker>();
        services.AddSingleton<Clock>();
        services.AddSingleton<IHttpContextAccessor, HttpContextAccessor>();
    }

    public static void UseDocs(this IApplicationBuilder app)
    {
        app.UseSwagger();
        app.UseSwaggerUI();
    }
}
public class Clock { }
public class Note { }
"#;

const APP: &str = r#"using Microsoft.AspNetCore.Mvc;
[Route("c")]
public class C : ControllerBase
{
    [HttpGet] public int Get() => 1;
}
"#;

fn route(program: &str, setup: &str) -> RouteAccess {
    let c = convert(&[
        SourceFile::new("Program.cs", program),
        SourceFile::new("S.cs", setup),
        SourceFile::new("C.cs", APP),
    ]);
    let mut routes: Vec<RouteAccess> = c
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .filter(|r| r.path == "/c")
        .collect();
    assert_eq!(routes.len(), 1, "{routes:#?}");
    routes.remove(0)
}

#[test]
fn set_up_methods_that_are_understood_in_full_open_the_route() {
    let found = route(PROGRAM, SETUP);
    assert!(found.open, "{found:#?}");
}

#[test]
fn a_set_up_method_with_one_unknown_line_closes() {
    for (from, to) in [
        (
            "services.AddSingleton<Clock>();",
            "services.AddSingleton<Clock>();\n        services.AddHostedService<Clock>();",
        ),
        (
            "services.AddSingleton<Clock>();",
            "Guard.Install(services);",
        ),
        (
            "services.AddSingleton<Clock>();",
            "if (true) services.AddSingleton<Clock>();",
        ),
        (
            "public class Clock { }",
            "public class Clock : IStartupFilter { }",
        ),
        ("app.UseSwaggerUI();", "app.UseMiddleware<Block>();"),
        (
            "o.ServiceLifetime = ServiceLifetime.Scoped;",
            "o.Namespace = Guard.Name();",
        ),
    ] {
        let found = route(PROGRAM, &SETUP.replace(from, to));
        assert!(!found.open, "{to}: {found:#?}");
    }
}

#[test]
fn a_method_that_sets_up_login_or_the_database_is_named_for_each_route() {
    for (line, said) in [
        ("services.AddAuthentication().AddJwtBearer();", "login"),
        ("services.AddDbContext<Store>();", "data layer"),
    ] {
        let found = route(
            PROGRAM,
            &SETUP.replace("services.AddSingleton<Clock>();", line),
        );
        assert!(!found.open, "{found:#?}");
        assert!(
            found
                .around
                .iter()
                .any(|s| s.name == "AddShop" && s.why.contains(said)),
            "{found:#?}"
        );
    }
}

#[test]
fn an_alias_used_for_anything_but_the_assembly_closes() {
    for (from, to) in [
        ("public class Note { }", "[Marker] public class Note { }"),
        ("public class Clock { }", "public class Clock : Marker { }"),
        (
            "services.AddSingleton<Clock>();",
            "services.AddSingleton<Marker>();",
        ),
    ] {
        let found = route(PROGRAM, &SETUP.replace(from, to));
        assert!(!found.open, "{to}: {found:#?}");
    }
    // An alias that would give an access check the name of a harmless one.
    let hidden = format!("using AllowAnonymous = Shop.AdminOnly;\n{APP}");
    let c = convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("S.cs", SETUP),
        SourceFile::new(
            "C.cs",
            hidden
                .replace("[HttpGet]", "[AllowAnonymous] [HttpGet]")
                .as_str(),
        ),
    ]);
    let mut routes = c.drafts.iter().flat_map(|(_, d)| &d.routes);
    assert!(routes.all(|r| !r.open));
}

/// Row 2891, F3: the method that counts is the one C# would call.
#[test]
fn a_method_that_csharp_would_not_call_does_not_count() {
    let hiding = "namespace Unused;\npublic static class Hide\n{\n    public static IApplicationBuilder UseHostFiltering(this IApplicationBuilder app) => app;\n}\n";
    let program = PROGRAM.replace("app.UseDocs();", "app.UseDocs();\napp.UseHostFiltering();");
    let with = |program: &str, setup: &str, other: &str| {
        let c = convert(&[
            SourceFile::new("Program.cs", program),
            SourceFile::new("S.cs", setup),
            SourceFile::new("H.cs", other),
            SourceFile::new("C.cs", APP),
        ]);
        c.drafts
            .iter()
            .flat_map(|(_, d)| d.routes.clone())
            .find(|r| r.path == "/c")
            .expect("route")
            .open
    };
    // The plant of the review, and the same with its namespace imported: a
    // step of the framework has that name.
    assert!(!with(&program, SETUP, hiding));
    assert!(!with(&format!("using Unused;\n{program}"), SETUP, hiding));
    // Not imported where it is called.
    let unimported = PROGRAM.replace("using Shop;\n", "");
    assert!(!with(&unimported, SETUP, ""));
    // Imported for every file of the project.
    assert!(with(&unimported, SETUP, "global using Shop;\n"));
    // Another receiver than the app or the services of the builder.
    assert!(!with(
        &PROGRAM.replace("app.UseDocs();", "host.UseDocs();"),
        SETUP,
        ""
    ));
    assert!(!with(
        &PROGRAM.replace("builder.Services.AddShop", "other.Services.AddShop"),
        SETUP,
        ""
    ));
    // Not callable from outside its class.
    let private = SETUP.replace("public static void UseDocs", "static void UseDocs");
    assert!(!with(PROGRAM, &private, ""));
}

#[test]
fn a_namespace_that_the_web_project_imports_by_itself_counts() {
    let setup = SETUP.replace(
        "namespace Shop;",
        "namespace Microsoft.Extensions.DependencyInjection;",
    );
    let program = PROGRAM.replace("using Shop;\n", "");
    let csproj = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><ImplicitUsings>enable</ImplicitUsings></PropertyGroup></Project>";
    let open = |manifest: &str| {
        let sources = [
            SourceFile::new("Program.cs", &program),
            SourceFile::new("S.cs", &setup),
            SourceFile::new("C.cs", APP),
        ];
        let c = convert_project(&sources, &[("App.csproj", manifest)]);
        c.drafts
            .iter()
            .flat_map(|(_, d)| d.routes.clone())
            .find(|r| r.path == "/c")
            .expect("route")
            .open
    };
    assert!(open(csproj));
    assert!(!open(&csproj.replace("enable", "disable")));
}
