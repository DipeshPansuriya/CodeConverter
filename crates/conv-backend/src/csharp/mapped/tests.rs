use super::{Mapped, Mapping, read};

fn mapped(files: &[(&str, &str)]) -> Mapped {
    read(files)
}

/// `VERB path` of every route, sorted.
fn routes(found: &Mapped) -> Vec<String> {
    let mut all: Vec<String> = found
        .routes
        .iter()
        .map(|r| format!("{} {}", r.verb, r.path))
        .collect();
    all.sort();
    all
}

fn one<'a>(found: &'a Mapped, verb: &str, path: &str) -> &'a Mapping {
    found
        .routes
        .iter()
        .find(|r| r.verb == verb && r.path == path)
        .unwrap_or_else(|| panic!("no {verb} {path}: {:?}", routes(found)))
}

/// Names of the checks of a route.
fn checks(found: &Mapped, verb: &str, path: &str) -> Vec<String> {
    one(found, verb, path)
        .guards
        .iter()
        .map(|g| g.name.clone())
        .collect()
}

const HELPERS: &str = r#"
public static class Ext {
    public static RouteHandlerBuilder MapGet(this IEndpointRouteBuilder b, Delegate handler, string pattern = "")
    {
        return b.MapGet(pattern, handler).WithName(handler.Method.Name);
    }
    public static RouteHandlerBuilder MapPut(this IEndpointRouteBuilder b, Delegate handler, string pattern)
        => b.MapPut(pattern, handler).WithName("x");
}
public static class Handlers {
    public static int GetItems() => 1;
    public static int Change(int id) => id;
}
"#;

#[test]
fn a_helper_with_the_handler_first_and_an_empty_default_pattern() {
    let program = r#"var app = WebApplication.CreateBuilder(args).Build();
var group = app.MapGroup("/api/items").RequireAuthorization();
group.MapGet(Handlers.GetItems);
group.MapPut(Handlers.Change, "{id}");
app.Run();
"#;
    let found = mapped(&[("Program.cs", program), ("Ext.cs", HELPERS)]);
    assert_eq!(routes(&found), ["GET /api/items", "PUT /api/items/{id}"]);
    let get = one(&found, "GET", "/api/items");
    assert_eq!(get.handler, "Handlers.GetItems");
    assert_eq!(get.file, "Program.cs");
    assert_eq!(get.line, 3);
    assert!(get.unknown.is_none() && !get.lambda);
    assert_eq!(get.templates, ["/api/items", ""]);
    assert_eq!(checks(&found, "PUT", "/api/items/{id}").len(), 1);
}

const GROUPS: &str = r#"using System.Reflection;
public interface IGroup {
    static virtual string? Prefix => null;
    static abstract void Map(RouteGroupBuilder g);
}
public static class Discover {
    public static WebApplication MapGroups(this WebApplication app, Assembly assembly)
    {
        var found = assembly.GetExportedTypes()
            .Where(t => t is { IsAbstract: false } && t.IsAssignableTo(typeof(IGroup)));
        foreach (var type in found)
        {
            var name = type.Name;
            var prefix = type.GetProperty(nameof(IGroup.Prefix))?.GetValue(null) as string ?? $"/api/{name}";
            var group = app.MapGroup(prefix).WithTags(name);
            type.GetMethod(nameof(IGroup.Map))!.Invoke(null, [group]);
        }
        return app;
    }
}
public class Orders : IGroup {
    public static void Map(RouteGroupBuilder g) {
        g.MapGet("", List);
        g.RequireAuthorization();
    }
    static int List() => 1;
}
public class Logins : IGroup {
    public static string? Prefix => "/account";
    public static void Map(RouteGroupBuilder g) {
        g.MapIdentityApi<User>();
        g.MapPost("out", Out).RequireAuthorization();
        g.MapPost("in", In);
    }
    static int Out() => 1;
    static int In() => 1;
}
"#;

#[test]
fn groups_found_by_reflection_give_their_prefixes_and_their_own_checks() {
    let program = r#"var app = b.Build();
app.MapOpenApi();
app.MapGroups(typeof(Program).Assembly);
app.MapHealthChecks("/health");
"#;
    let found = mapped(&[("Program.cs", program), ("Groups.cs", GROUPS)]);
    assert_eq!(
        routes(&found),
        ["GET /api/Orders", "POST /account/in", "POST /account/out"]
    );
    // Added after the mapping: a group's check is on all of its routes.
    assert_eq!(checks(&found, "GET", "/api/Orders").len(), 1);
    assert_eq!(checks(&found, "POST", "/account/out").len(), 1);
    assert!(checks(&found, "POST", "/account/in").is_empty());
    let mut framework: Vec<&str> = found.framework.iter().map(|f| f.what.as_str()).collect();
    framework.sort_unstable();
    assert_eq!(
        framework,
        ["MapHealthChecks", "MapIdentityApi", "MapOpenApi"]
    );
    let identity = found
        .framework
        .iter()
        .find(|f| f.what == "MapIdentityApi")
        .unwrap();
    assert_eq!(identity.path, "/account");
}

#[test]
fn a_check_stays_on_the_group_or_chain_it_is_written_on() {
    let program = r#"var app = b.Build();
var group = app.MapGroup("/api/items").RequireAuthorization();
group.MapGet("/", GetItems);
app.MapPost("/api/open", Create);
app.MapPost("/api/one", Create).RequireAuthorization("Admin");
var later = app.MapGroup("/later");
later.MapGet("a", () => 1);
later.RequireAuthorization();
var child = later.MapGroup("child");
child.MapGet("b", () => 1).AllowAnonymous();
app.MapGet("/free", () => 1);
"#;
    let found = mapped(&[("Program.cs", program)]);
    assert!(checks(&found, "POST", "/api/open").is_empty());
    assert!(checks(&found, "GET", "/free").is_empty());
    assert_eq!(checks(&found, "GET", "/api/items").len(), 1);
    assert_eq!(checks(&found, "GET", "/later/a").len(), 1);
    assert!(checks(&found, "GET", "/later/child/b").is_empty());
    let policy = &one(&found, "POST", "/api/one").guards;
    assert!(policy.len() == 1 && !policy[0].known, "{policy:?}");
}

#[test]
fn protection_inside_a_helper_and_a_filter_that_is_not_known() {
    let program = r#"var app = b.Build();
var safe = app.MapGroup("/safe").Secured();
safe.MapGet("a", () => 1);
var odd = app.MapGroup("/odd").AddEndpointFilter<Check>();
odd.MapGet("b", () => 1);
if (flag) app.MapGet("/maybe", () => 1).RequireAuthorization();
app.MapGet("/marked", [Authorize] () => 1);
"#;
    let helper = r#"static class H {
    public static RouteGroupBuilder Secured(this RouteGroupBuilder g) { g.RequireAuthorization(); return g; }
}"#;
    let found = mapped(&[("Program.cs", program), ("H.cs", helper)]);
    assert_eq!(checks(&found, "GET", "/safe/a").len(), 1);
    let odd = &one(&found, "GET", "/odd/b").guards;
    assert!(odd.iter().any(|g| !g.known), "{odd:?}");
    let maybe = &one(&found, "GET", "/maybe").guards;
    assert!(maybe.iter().all(|g| !g.known), "{maybe:?}");
    assert_eq!(checks(&found, "GET", "/marked"), ["Authorize"]);
}

#[test]
fn what_cannot_be_derived_is_listed_with_the_unknown_part() {
    let code = r#"var app = b.Build();
app.MapGet(Paths.Items, () => 1);
var g = app.MapGroup(config["prefix"]);
g.MapGet("/a", () => 1);
public static class Lost {
    public static void Map(IEndpointRouteBuilder b) { b.MapDelete("{id}", (int id) => id); }
}
"#;
    let found = mapped(&[("Program.cs", code)]);
    assert_eq!(found.routes.len(), 3, "{:?}", routes(&found));
    for route in &found.routes {
        assert!(route.unknown.is_some(), "{route:?}");
        assert!(route.templates.is_empty(), "{route:?}");
        assert!(route.path.contains('?'), "{route:?}");
    }
    let said: Vec<&str> = found
        .routes
        .iter()
        .filter_map(|r| r.unknown.as_deref())
        .collect();
    for what in ["Paths.Items", "config[\"prefix\"]", "Lost.Map"] {
        assert!(said.iter().any(|s| s.contains(what)), "{what}: {said:?}");
    }
}

#[test]
fn every_branch_of_a_build_option_is_read_and_a_check_in_one_is_not_sure() {
    let code = r#"var app = b.Build();
var g = app.MapGroup("/g");
#if (ApiOnly)
app.Map("/", () => 1);
g.RequireAuthorization();
#endif
g.MapGet("a", () => 1);
app.MapControllers().RequireAuthorization();
"#;
    let found = mapped(&[("Program.cs", code)]);
    assert_eq!(routes(&found), ["ANY /", "GET /g/a"]);
    assert!(one(&found, "GET", "/g/a").guards.iter().all(|g| !g.known));
    assert_eq!(found.controllers.len(), 1);
}

#[test]
fn recursion_and_junk_end() {
    let code = r#"var app = b.Build();
Ext.Again(app);
static class Ext { public static void Again(this WebApplication a) { a.Again(); Again(a); a.MapGet("/x", () => 1); } }
"#;
    let found = mapped(&[("Program.cs", code)]);
    assert_eq!(routes(&found), ["GET /x"]);
    for junk in [
        "",
        "app.MapGet(",
        "class { void M() => x.MapGet((((",
        "#if A\n#else\n",
    ] {
        mapped(&[("A.cs", junk)]);
    }
}

#[test]
fn fast_endpoints_classes_are_routes_with_their_own_checks() {
    let start = r#"var app = b.Build();
app.UseFastEndpoints(c => { c.Endpoints.RoutePrefix = "v1"; });
"#;
    let code = r#"using FastEndpoints;
public abstract class Base<T> : Endpoint<T> { }
public class Get1 : Base<int> {
    public override void Configure() { Get("api/items/{id}"); AllowAnonymous(); }
    public override Task HandleAsync(int r, CancellationToken c) => null;
}
public class Add : EndpointWithoutRequest {
    public override void Configure() { Post("api/items"); Roles("Admin"); Policies("P"); }
}
public class Both : EndpointWithoutRequest {
    public override void Configure() { Verbs(Http.PUT, Http.PATCH); Routes("api/b"); }
}
public class Grouped : EndpointWithoutRequest {
    public override void Configure() { Delete("x"); Group<AdminGroup>(); PreProcessor<Check>(); }
}
"#;
    let found = mapped(&[("Program.cs", start), ("E.cs", code)]);
    assert_eq!(
        routes(&found),
        [
            "DELETE /v1/{?}/x",
            "GET /v1/api/items/{id}",
            "PATCH /v1/api/b",
            "POST /v1/api/items",
            "PUT /v1/api/b"
        ]
    );
    assert!(checks(&found, "GET", "/v1/api/items/{id}").is_empty());
    assert_eq!(
        one(&found, "GET", "/v1/api/items/{id}").handler,
        "Get1.HandleAsync"
    );
    let add = checks(&found, "POST", "/v1/api/items");
    assert_eq!(add.len(), 3, "{add:?}");
    assert_eq!(checks(&found, "PUT", "/v1/api/b").len(), 1);
    let grouped = &one(&found, "DELETE", "/v1/{?}/x").guards;
    assert!(grouped.iter().any(|g| !g.known), "{grouped:?}");
}
