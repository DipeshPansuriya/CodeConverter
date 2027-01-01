use std::collections::BTreeSet;
use std::path::Path;

use conv_core::graph::{Certainty, EdgeKind, Graph, NodeKind};
use conv_core::model::{Project, SourceFile};

use super::analyze;

const SAMPLE: &str = "../../fixtures/cache/aspnetcore-realworld-example-app";

fn project(files: &[(&str, &str)]) -> Project {
    Project {
        root: "/x".into(),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    }
}

/// The pinned sample; `None` where the cache is not filled.
fn sample() -> Option<Graph> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
    if !root.is_dir() {
        return None;
    }
    Some(analyze(&conv_core::scan::scan(&root).unwrap()).value)
}

/// `(caller, callee)` of every call edge that is not unknown, as
/// `path#Qualified.Name` below `src/Conduit/`.
fn calls(graph: &Graph) -> BTreeSet<(String, String)> {
    let short = |id: &str| {
        let node = graph.node(id).unwrap();
        let name = id.split_once('#').unwrap().1;
        let name = name.rsplit_once('~').map_or(name, |(n, _)| n);
        let name = match node.facts.get("symbol").map(String::as_str) {
            Some("constructor") => {
                let ty = name.rsplit_once('.').map_or(name, |(t, _)| t);
                format!("{ty}.ctor")
            }
            _ => name.to_owned(),
        };
        let path = node.path.as_deref().unwrap();
        format!("{}#{name}", path.trim_start_matches("src/Conduit/"))
    };
    graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.certainty != Certainty::Unknown)
        .map(|e| (short(&e.from), short(&e.to)))
        .collect()
}

#[test]
fn the_sample_has_every_route_with_its_handler_and_tables() {
    let Some(graph) = sample() else { return };
    let traces = graph.route_traces();
    for t in &traces {
        println!(
            "{} | {} | reads {:?} | writes {:?} | unknown {}",
            t.route,
            t.reaches.len(),
            t.reads,
            t.writes,
            t.unknowns
        );
    }
    assert_eq!(traces.len(), 19);
    let unresolved: Vec<&str> = traces
        .iter()
        .filter(|t| {
            let handles = t.reaches.iter().any(|f| f.contains("Handler.Handle~"));
            !handles || (t.reads.is_empty() && t.writes.is_empty())
        })
        .map(|t| t.route.as_str())
        .collect();
    assert_eq!(unresolved, Vec::<&str>::new());
}

/// docs/analysis-accuracy.md: the numbers there come from this test.
#[test]
fn the_calls_of_the_labelled_files_are_measured() {
    let Some(graph) = sample() else { return };
    let mut files = BTreeSet::new();
    let mut labelled = BTreeSet::new();
    let mut late = BTreeSet::new();
    for line in include_str!("sample_calls.txt").lines() {
        if let Some(file) = line.strip_prefix("file ") {
            files.insert(file.to_owned());
        } else if let Some(call) = line.strip_prefix("call ") {
            let (from, to) = call.split_once(" -> ").unwrap();
            labelled.insert((from.to_owned(), to.to_owned()));
        } else if let Some(call) = line.strip_prefix("late ") {
            let (from, to) = call.split_once(" -> ").unwrap();
            late.insert((from.to_owned(), to.to_owned()));
        }
    }
    let found: BTreeSet<_> = calls(&graph)
        .into_iter()
        .filter(|(from, _)| files.contains(from.split('#').next().unwrap()))
        .collect();
    let first = labelled.intersection(&found).count();
    println!(
        "first labels {}: right {first} of {} found",
        labelled.len(),
        found.len()
    );
    labelled.append(&mut late);
    let right = labelled.intersection(&found).count();
    println!(
        "labelled {}, found {}, right {right}",
        labelled.len(),
        found.len()
    );
    for miss in labelled.difference(&found) {
        println!("missed {} -> {}", miss.0, miss.1);
    }
    let wrong: Vec<_> = found.difference(&labelled).collect();
    assert_eq!(wrong, Vec::<&(String, String)>::new());
    assert!(right * 10 >= labelled.len() * 9, "under 90% found");
}

#[test]
fn the_sample_has_its_services_packages_keys_and_the_same_bytes_twice() {
    let Some(graph) = sample() else { return };
    let text = graph.to_json().unwrap();
    assert_eq!(text, sample().unwrap().to_json().unwrap());
    assert_eq!(Graph::from_json(&text).unwrap(), graph);
    let count = |kind| graph.nodes.iter().filter(|n| n.kind == kind).count();
    let mut nodes = std::collections::BTreeMap::new();
    for n in &graph.nodes {
        *nodes.entry(n.kind).or_insert(0) += 1;
    }
    let mut edges = std::collections::BTreeMap::new();
    for e in &graph.edges {
        *edges.entry((e.kind, e.certainty)).or_insert(0) += 1;
    }
    println!("nodes {} {nodes:?}", graph.nodes.len());
    println!("edges {} {edges:?}", graph.edges.len());
    for n in &graph.nodes {
        if matches!(
            n.kind,
            NodeKind::Unknown | NodeKind::Table | NodeKind::ConfigKey
        ) {
            println!("{} {:?}", n.id, n.facts.get("reason"));
        }
    }
    assert_eq!(graph.dropped, 0);
    for n in graph.nodes.iter().filter(|n| n.kind == NodeKind::Table) {
        assert_eq!(n.facts["store"], "sqlite,sqlserver", "{}", n.id);
        assert_eq!(n.facts["family"], "relational", "{}", n.id);
    }
    let guards: BTreeSet<(&str, bool)> = graph
        .nodes
        .iter()
        .filter_map(|n| n.route.as_ref())
        .flat_map(|r| r.guards.iter().map(|g| (g.name.as_str(), g.known)))
        .collect();
    println!("guards {guards:?}");
    assert!(guards.contains(&("Authorize(AuthenticationSchemes)", true)));
    assert!(!guards.iter().any(|g| g.0 == "global filter"));
    let mut reasons = graph.nodes.iter().filter_map(|n| n.facts.get("not_known"));
    assert!(reasons.any(|why| why.contains("global filter")));
    for kind in [
        NodeKind::Project,
        NodeKind::Entity,
        NodeKind::Table,
        NodeKind::Provider,
        NodeKind::Package,
        NodeKind::ConfigKey,
    ] {
        assert!(count(kind) > 0, "{kind:?}");
    }
    let order = graph.conversion_order();
    assert_eq!(
        order.iter().map(|g| g.members.len()).sum::<usize>(),
        count(NodeKind::Function)
    );
    println!("cycles {}", order.iter().filter(|g| g.cycle).count());
}

const SHOP: &str = r#"
namespace Shop;
public interface IPrice { int Of(int id); }
public class Flat : IPrice { public int Of(int id) => 1; }
public class Steep : IPrice { public int Of(int id) => 2; }
public class Basket(IPrice price)
{
    public int Total(dynamic anything)
    {
        Twice(1);
        anything.Of(2);
        return price.Of(1);
    }
    int Twice(int a) => a;
    int Twice(string a) => 1;
}
"#;

#[test]
fn what_cannot_be_told_apart_is_unknown_and_not_guessed() {
    let graph = analyze(&project(&[("a.cs", SHOP)])).value;
    assert_eq!(calls(&graph), BTreeSet::new());
    let reasons: BTreeSet<&str> = graph
        .edges
        .iter()
        .filter(|e| e.certainty == Certainty::Unknown)
        .map(|e| {
            let to = graph.node(&e.to).unwrap();
            assert_eq!(to.kind, NodeKind::Unknown);
            to.name.as_str()
        })
        .collect();
    assert_eq!(reasons, BTreeSet::from(["Of", "Twice"]));
}

#[test]
fn a_registration_picks_the_implementation_and_keys_have_no_values() {
    let start = r#"
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddScoped<IPrice, Flat>();
var secret = builder.Configuration["Jwt:Key"];
var other = builder.Configuration.GetSection("Mail").GetValue<string>("Host");
"#;
    let settings = r#"{ "Jwt": { "Key": "hunter2-do-not-copy" } }"#;
    let graph = analyze(&project(&[
        ("Program.cs", start),
        ("a.cs", SHOP),
        ("appsettings.json", settings),
    ]))
    .value;
    let to_flat = ("a.cs#Basket.Total".to_owned(), "a.cs#Flat.Of".to_owned());
    assert!(calls(&graph).contains(&to_flat));
    let keys: BTreeSet<&str> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::ConfigKey)
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(keys, BTreeSet::from(["Jwt:Key", "Mail", "Mail:Host"]));
    assert!(!graph.to_json().unwrap().contains("hunter2"));
}

#[test]
fn hostile_source_does_not_panic_and_stays_bounded() {
    let deep = format!(
        "class A {{ void F() {{ var x = a{}; {}{} }} }}",
        ".B()".repeat(20_000),
        "if (x) {".repeat(5_000),
        "}".repeat(5_000)
    );
    let long = format!(
        "[Route(\"{}\")] class {}Controller : ControllerBase {{ [HttpGet] void \u{202e}G() {{ }} }}",
        "p/".repeat(2_000),
        "N".repeat(5_000)
    );
    let broken = "class { ( [ \u{0} namespace ; new (";
    let graph = analyze(&project(&[
        ("deep.cs", &deep),
        ("long.cs", &long),
        ("broken.cs", broken),
        ("x.csproj", "<PackageReference Include="),
        ("appsettings.json", "not json"),
    ]))
    .value;
    let text = graph.to_json().unwrap();
    assert!(Graph::from_json(&text).is_ok());
    assert!(graph.nodes.iter().all(|n| n.id.chars().count() <= 400));
}

const STORES: &str = r#"
using MongoDB.Driver;
using StackExchange.Redis;
namespace Shop;
public class User { public string Name { get; set; } }
public class Users
{
    private readonly IMongoCollection<User> _users;
    private readonly IMongoCollection<User> _other;
    private readonly IDatabase _cache;
    public Users(IMongoDatabase db, IConnectionMultiplexer redis, string tenant)
    {
        _users = db.GetCollection<User>("users");
        _other = db.GetCollection<User>(tenant);
        _cache = redis.GetDatabase();
    }
    public async Task Save(User user, int id, string computed)
    {
        await _users.InsertOneAsync(user);
        await _other.Find(x => true).ToListAsync();
        await _cache.StringGetAsync($"user:{id}");
        await _cache.HashSetAsync("totals", "a", 1);
        await _cache.KeyDeleteAsync(computed);
    }
}
public class Ctx : DbContext { public DbSet<User> People { get; set; } }
public static class Setup
{
    public static void Add(IServiceCollection services) =>
        services.AddDbContext<Ctx>(o => o.UseNpgsql("Host=db;Password=hunter2-do-not-copy"));
}
"#;

#[test]
fn every_store_names_its_engine_and_computed_names_stay_unknown() {
    let graph = analyze(&project(&[("a.cs", STORES)])).value;
    let save = "f:a.cs#Users.Save~1";
    let touched: BTreeSet<(&str, EdgeKind, &str, &str)> = graph
        .edges
        .iter()
        .filter(|e| e.from == save && matches!(e.kind, EdgeKind::Reads | EdgeKind::Writes))
        .map(|e| {
            let to = graph.node(&e.to).unwrap();
            let store = to.facts.get("store").map_or("", String::as_str);
            let family = to.facts.get("family").map_or("", String::as_str);
            (to.name.as_str(), e.kind, store, family)
        })
        .collect();
    assert_eq!(
        touched,
        BTreeSet::from([
            ("users", EdgeKind::Writes, "mongodb", "document"),
            (
                "mongodb collection name",
                EdgeKind::Reads,
                "mongodb",
                "document"
            ),
            ("user:*", EdgeKind::Reads, "redis", "key-value"),
            ("totals", EdgeKind::Writes, "redis", "key-value"),
            ("redis key", EdgeKind::Writes, "redis", "key-value"),
        ])
    );
    let users = graph.node("table:mongodb:users").unwrap();
    assert_eq!(users.facts["collection"], "users");
    let people = graph.node("table:People").unwrap();
    assert_eq!(people.facts["store"], "postgresql");
    assert!(!graph.to_json().unwrap().contains("hunter2"));
}
