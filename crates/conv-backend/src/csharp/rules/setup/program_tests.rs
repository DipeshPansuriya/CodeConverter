//! Row 3009: the planted project of `spikes/b2e` and one counter-example per
//! accepted shape.

use conv_core::model::SourceFile;

use super::super::tests::convert;
use super::program::with_program;

const PROGRAM: &str = include_str!("../../../../../../spikes/b2e/app/Program.cs");
const OTHERS: [(&str, &str); 4] = [
    (
        "Model.cs",
        include_str!("../../../../../../spikes/b2e/app/Model.cs"),
    ),
    (
        "Data.cs",
        include_str!("../../../../../../spikes/b2e/app/Data.cs"),
    ),
    (
        "Controllers.cs",
        include_str!("../../../../../../spikes/b2e/app/Controllers.cs"),
    ),
    (
        "appsettings.json",
        include_str!("../../../../../../spikes/b2e/app/appsettings.json"),
    ),
];

/// The addresses that answer, as `VERB path`.
fn open(on: bool, program: &str, more: &str) -> Vec<String> {
    let mut files: Vec<SourceFile> = OTHERS
        .iter()
        .chain(&[("Program.cs", program), ("More.cs", more)])
        .map(|(path, text)| SourceFile {
            path: (*path).to_owned(),
            text: (*text).to_owned(),
            hash: String::new(),
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let converted = with_program(on, || convert(&files));
    let mut found: Vec<String> = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .filter(|r| r.open)
        .map(|r| format!("{} {}", r.verb, r.path))
        .collect();
    found.sort();
    found
}

#[test]
fn the_planted_program_opens_only_behind_the_switch() {
    assert_eq!(open(false, PROGRAM, ""), Vec::<String>::new());
    let found = open(true, PROGRAM, "");
    assert!(found.len() >= 3, "{found:#?}");
}

#[test]
fn a_changed_statement_keeps_every_route_closed() {
    for (from, to) in [
        // a filter, and options that change an answer
        (
            ".AddJsonOptions(",
            ".AddMvcOptions(o => o.Filters.Add<Own>()).AddJsonOptions(",
        ),
        (
            "ReferenceHandler.IgnoreCycles;",
            "ReferenceHandler.IgnoreCycles; o.JsonSerializerOptions.DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull;",
        ),
        // another provider, and an option that is not known
        ("o.UseSqlite(", "o.UseMySql("),
        ("b.MigrationsAssembly(\"app\")", "b.ExecutionStrategy(Own)"),
        (
            "GetConnectionString(\"Shop\"), b",
            "GetConnectionString(Name()), b",
        ),
        // a CORS policy that is not written
        ("p.AllowAnyOrigin()", "p.WithOrigins(\"https://a.example\")"),
        ("app.UseCors(\"open\")", "app.UseCors(\"other\")"),
        // a fallback policy, a second scheme, an unknown login option
        (
            "AddAuthorization();",
            "AddAuthorization(o => o.FallbackPolicy = o.DefaultPolicy);",
        ),
        (
            "builder.Services.AddHttpContextAccessor();",
            "builder.Services.AddAuthentication().AddCookie();",
        ),
        (
            "o.TokenValidationParameters = new",
            "o.ForwardDefault = \"Other\"; o.TokenValidationParameters = new",
        ),
        // an own middleware, a branch, a rule on every mapped route
        (
            "app.UseCors(\"open\");",
            "app.UseCors(\"open\"); app.Use(Own);",
        ),
        (
            "app.UseCors(\"open\");",
            "app.UseCors(\"open\"); app.UseWhen(c => true, b => b.UseAuthentication());",
        ),
        (
            "app.MapControllers();",
            "app.MapControllers().RequireAuthorization();",
        ),
        // a health check that runs something, and at a computed address
        (
            "AddHealthChecks();",
            "AddHealthChecks().AddCheck<Own>(\"own\");",
        ),
        ("MapHealthChecks(\"/health\")", "MapHealthChecks(Name())"),
    ] {
        assert!(PROGRAM.contains(from), "{from}");
        let changed = PROGRAM.replacen(from, to, 1);
        assert_eq!(open(true, &changed, ""), Vec::<String>::new(), "{to}");
    }
}

#[test]
fn a_registration_that_is_not_a_plain_forward_keeps_routes_closed() {
    let before = open(true, PROGRAM, "");
    let add = |line: &str| PROGRAM.replacen("var app", &format!("{line}\nvar app"), 1);
    let more =
        "namespace Shop;\npublic interface IFace {}\npublic class Has : ShopContext, IFace {}\n";
    let fine = add("builder.Services.AddScoped<IFace>(p => p.GetRequiredService<Has>());");
    assert_eq!(open(true, &fine, more), before);
    for line in [
        "builder.Services.AddScoped<IFace>(p => p.GetRequiredService<ShopContext>());",
        "builder.Services.AddScoped<IFace>(p => Make(p));",
        "builder.Services.AddScoped(typeof(IFace), typeof(Has));",
    ] {
        assert_eq!(open(true, &add(line), more), Vec::<String>::new(), "{line}");
    }
}
