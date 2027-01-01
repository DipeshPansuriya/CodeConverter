//! Routes, checks, calls and engines of minimal API projects.

use std::collections::BTreeSet;

use conv_core::graph::{Certainty, EdgeKind, Graph, NodeKind};
use conv_core::model::{Project, SourceFile};

use super::analyze;

fn graph(files: &[(&str, &str)]) -> Graph {
    analyze(&Project {
        root: "/x".into(),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    })
    .value
}

/// `route name | handlers | tables written | names of the checks`.
fn routes(graph: &Graph) -> BTreeSet<String> {
    let name = |id: &String| graph.node(id).unwrap().name.clone();
    graph
        .route_traces()
        .iter()
        .map(|t| {
            let node = graph.node(&t.route).unwrap();
            let handlers: Vec<String> = t.handlers.iter().map(name).collect();
            let tables: Vec<String> = t.writes.iter().map(name).collect();
            let checks: Vec<&str> = node
                .route
                .as_ref()
                .unwrap()
                .guards
                .iter()
                .map(|g| g.name.as_str())
                .collect();
            format!(
                "{} | {} | {} | {}",
                node.name,
                handlers.join(","),
                tables.join(","),
                checks.join(",")
            )
        })
        .collect()
}

/// `caller>callee` by node name, of the calls that are not unknown.
fn calls(graph: &Graph) -> BTreeSet<String> {
    let short = |id: &str| {
        let name = id.split_once('#').unwrap().1;
        name.rsplit_once('~').map_or(name, |(n, _)| n).to_owned()
    };
    graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.certainty != Certainty::Unknown)
        .map(|e| format!("{}>{}", short(&e.from), short(&e.to)))
        .collect()
}

const APP: &str = r#"var app = WebApplication.CreateBuilder(args).Build();
var group = app.MapGroup("/api/notes").RequireAuthorization();
group.MapPost(NoteRoutes.Add);
app.MapPost("/api/open", NoteRoutes.Add);
app.MapHealthChecks("/health");
app.Run();
"#;
const WRAP: &str = r#"public static class Wrap {
    public static RouteHandlerBuilder MapPost(this IEndpointRouteBuilder b, Delegate handler, string pattern = "")
    {
        return b.MapPost(pattern, handler);
    }
}"#;
const NOTES: &str = r#"public class Note { public int Id { get; set; } }
public class Store : DbContext { public DbSet<Note> Notes { get; set; } }
public static class NoteRoutes {
    public static void Add(Store store) { store.Notes.Add(new Note()); store.SaveChanges(); }
    public static void Map(RouteGroupBuilder g) { g.MapPost(Add, "add"); }
}"#;

#[test]
fn minimal_routes_have_their_path_handler_tables_and_own_checks() {
    let graph = graph(&[("Program.cs", APP), ("Wrap.cs", WRAP), ("Notes.cs", NOTES)]);
    let found = routes(&graph);
    let expected = [
        "POST /api/notes | NoteRoutes.Add | Notes | RequireAuthorization",
        "POST /api/open | NoteRoutes.Add | Notes | ",
        // `NoteRoutes.Map` is never called: listed with the unknown part.
        "POST /{?}/add | NoteRoutes.Add | Notes | ",
    ];
    for route in expected {
        assert!(found.contains(route), "{route}\n{found:#?}");
    }
    assert_eq!(found.len(), 3, "{found:#?}");
    // A mapping is no function, and a method passed as a value is no call.
    let functions: Vec<&str> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Function)
        .map(|n| n.name.as_str())
        .collect();
    assert!(functions.iter().all(|n| !n.contains(' ')), "{functions:?}");
    let calls = calls(&graph);
    assert!(
        !calls.contains("NoteRoutes.Map>NoteRoutes.Add"),
        "{calls:?}"
    );
    assert!(calls.contains("NoteRoutes.Map>Wrap.MapPost"), "{calls:?}");
    let listed = |name: &str| {
        graph
            .nodes
            .iter()
            .any(|n| n.kind == NodeKind::Unknown && n.name.contains(name))
    };
    assert!(listed("MapHealthChecks"));
}

#[test]
fn checks_that_are_not_on_the_mapping_are_not_known_checks() {
    let program = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddAuthorization(o => o.FallbackPolicy = o.DefaultPolicy);
var app = builder.Build();
app.MapPost("/x", () => 1);
app.MapControllers().RequireAuthorization();
"#;
    let behaviour = r#"public class Guarded<T, R> : IPipelineBehavior<T, R> {
    public R Handle(T request) { var a = request.GetType().GetCustomAttributes<AuthorizeAttribute>(); return default; }
}"#;
    let controller = r#"[ApiController][Route("c")] public class C : ControllerBase {
    [HttpGet] public int Get() => 1; }"#;
    let graph = graph(&[
        ("Program.cs", program),
        ("B.cs", behaviour),
        ("C.cs", controller),
    ]);
    for node in graph.nodes.iter().filter(|n| n.kind == NodeKind::Route) {
        let guards = &node.route.as_ref().unwrap().guards;
        let names: Vec<&str> = guards.iter().map(|g| g.name.as_str()).collect();
        // A step before every route is not a check on one, and a mediator
        // behaviour checks nothing where nothing is sent.
        assert!(
            !names
                .iter()
                .any(|n| *n == "fallback policy" || n.contains("mediator")),
            "{names:?}"
        );
        assert_eq!(
            node.facts["not_known"].split(':').next(),
            Some("fallback policy")
        );
        assert_eq!(
            names.contains(&"RequireAuthorization"),
            node.name.starts_with("GET"),
            "{} {names:?}",
            node.name
        );
    }
}

#[test]
fn an_extension_on_a_framework_value_needs_one_candidate_that_fits() {
    let code = r#"namespace N;
public static class A {
    public static void Setup(this IHostApplicationBuilder b) { }
    public static void Twice(this IServiceCollection s) { }
    public static void Shape(this IEndpointRouteBuilder b, Delegate d, string p = "") { }
}
public static class B { public static void Twice(this ILoggingBuilder s) { } }
public class Start {
    public void Run(WebApplication app) {
        var builder = WebApplication.CreateBuilder();
        builder.Setup();
        builder.Services.Twice();
        app.Shape("text", 1);
        app.Shape(Handle, "p");
    }
    public void Handle() { }
}"#;
    let graph = graph(&[("a.cs", code)]);
    assert_eq!(
        calls(&graph),
        BTreeSet::from([
            "Start.Run>A.Setup".to_owned(),
            "Start.Run>A.Shape".to_owned()
        ])
    );
}

#[test]
fn every_engine_is_listed_and_an_interface_is_not_done_by_itself() {
    let code = r#"public class Note { }
public interface IStore { DbSet<Note> Notes { get; } }
public class Store : DbContext, IStore { public DbSet<Note> Notes { get; set; } }
public class Use {
    public Use(IStore store) { }
    public void Add(IStore store) { store.Notes.Add(new Note()); }
}
public static class Setup {
    public static void Add(IServiceCollection services, string c) {
        services.AddDbContext<Store>(options => {
#if (Pg)
            options.UseNpgsql(c);
#elif (Ms)
            options.UseSqlServer(c);
#else
            options.UseSqlite(c);
#endif
        });
        services.AddScoped<IStore>(provider => provider.GetRequiredService<Store>());
    }
}"#;
    let graph = graph(&[("a.cs", code)]);
    let table = graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Table)
        .unwrap();
    assert_eq!(table.facts["store"], "postgresql,sqlite,sqlserver");
    // A set read through the interface of the context is the same table.
    assert!(graph.edges.iter().any(|e| e.kind == EdgeKind::Writes));
    let done_by: Vec<&str> = graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::ImplementedBy)
        .filter(|e| graph.node(&e.from).unwrap().name == "IStore")
        .map(|e| graph.node(&e.to).unwrap().name.as_str())
        .collect();
    assert_eq!(done_by, ["Store"]);
}

/// What is said of the checks of one route: the checks, and why it is not
/// known whether there are others.
fn checks(graph: &Graph, name: &str) -> (Vec<String>, String) {
    let node = graph.nodes.iter().find(|n| n.name == name).unwrap();
    let guards = &node.route.as_ref().unwrap().guards;
    (
        guards.iter().map(|g| g.name.clone()).collect(),
        node.facts.get("not_known").cloned().unwrap_or_default(),
    )
}

const SENDS: &str = r#"var app = WebApplication.CreateBuilder(args).Build();
app.Map("/", () => Results.Redirect("/scalar"));
app.MapPost("/secret", async (ISender sender, Secret command) => await sender.Send(command));
app.MapPost("/open", async (ISender sender) => await sender.Send(new Open()));
app.MapPost("/blind", async (ISender sender, object o) => await sender.Send(o));
app.MapPost("/helper", async (Helper h) => await h.Forward());
app.Run();
"#;
const REQUESTS: &str = r#"[Authorize] public record Secret : IRequest;
public record Open : IRequest;
public class Guarding<T> : IPipelineBehavior<T> { public void Handle() { var a = typeof(AuthorizeAttribute); } }
public class Helper { ISender s; public Task Forward() => s.Send(new Secret()); }"#;

#[test]
fn a_mediator_behaviour_is_a_check_only_where_it_can_refuse_what_is_sent() {
    let graph = graph(&[("Program.cs", SENDS), ("Requests.cs", REQUESTS)]);
    let none = (Vec::new(), String::new());
    assert_eq!(checks(&graph, "ANY /"), none);
    assert_eq!(checks(&graph, "POST /open"), none);
    let (secret, why) = checks(&graph, "POST /secret");
    assert_eq!(
        secret,
        ["[Authorize] on Secret, checked by a mediator behaviour"]
    );
    assert_eq!(why, "");
    for name in ["POST /blind", "POST /helper"] {
        let (guards, why) = checks(&graph, name);
        assert!(guards.is_empty(), "{name}: {guards:?}");
        assert!(why.contains("sends"), "{name}: {why}");
    }
}

#[test]
fn a_step_before_every_route_is_not_a_check_and_leaves_it_not_known() {
    let start = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers(o => o.Filters.Add<Log>());
var app = builder.Build();
app.UseMiddleware<Errors>();
app.MapGet("/", () => "a");
app.Run();
"#;
    let graph = graph(&[("Program.cs", start)]);
    let (guards, why) = checks(&graph, "GET /");
    assert!(guards.is_empty(), "{guards:?}");
    assert!(
        why.contains("middleware") && why.contains("global filter"),
        "{why}"
    );
}
