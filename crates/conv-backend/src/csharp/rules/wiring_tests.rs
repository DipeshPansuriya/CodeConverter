//! Row 2888: registrations, lifetimes and construction of injected classes.

use conv_core::model::SourceFile;

use super::tests::{Converted, convert};

/// A project with these registrations and this code.
fn run(registered: &str, app: &str) -> (Converted, String) {
    let program = format!(
        "using Shop;\nvar builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\n{registered}\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n"
    );
    let converted = convert(&[
        SourceFile::new("Program.cs", program.as_str()),
        SourceFile::new("A.cs", app),
    ]);
    let text = converted
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    (converted, text)
}

const APP: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
namespace Shop;
public interface IGreeter { string Greet(string name); }
public class Greeter : IGreeter
{
    public string Greet(string name) => "hi " + name;
}
[Route("greet")]
public class GreetController : ControllerBase
{
    private readonly IGreeter _greeter;
    public GreetController(IGreeter greeter) { _greeter = greeter; }
    [HttpGet("{name}")]
    public string Get(string name) => _greeter.Greet(name);
}
"#;

/// The body of `conv_make` of `Greeter`, or nothing.
fn made(text: &str) -> String {
    let Some((_, rest)) = text.split_once("impl Greeter {") else {
        return String::new();
    };
    let Some((_, rest)) = rest.split_once("fn conv_make(") else {
        return String::new();
    };
    rest.split("\n    }\n")
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn a_plain_registration_builds_the_controller_and_calls_the_service() {
    let (c, text) = run("builder.Services.AddScoped<IGreeter, Greeter>();", APP);
    assert!(made(&text).contains("scope.get("), "{text}");
    assert!(
        text.contains("pub fn conv_new(scope: &crate::conv_runtime::Scope)"),
        "{text}"
    );
    assert!(text.contains("Greeter::conv_make(scope)?"), "{text}");
    assert!(
        text.contains("IGreeter::Greet(&*self._greeter, name"),
        "{text}"
    );
    assert!(
        text.contains("pub fn new(greeter: std::sync::Arc<"),
        "{text}"
    );
    let routes = &c
        .drafts
        .iter()
        .flat_map(|(_, d)| &d.routes)
        .collect::<Vec<_>>();
    assert!(routes.iter().all(|r| r.open), "{routes:?}");
}

#[test]
fn each_lifetime_is_kept() {
    let (_, one) = run("builder.Services.AddSingleton<IGreeter, Greeter>();", APP);
    assert!(made(&one).contains("singletons().get("), "{one}");
    let (_, new) = run("builder.Services.AddTransient<IGreeter, Greeter>();", APP);
    assert!(made(&new).contains("Ok(std::sync::Arc::new("), "{new}");
}

#[test]
fn a_registration_in_an_extension_method_the_program_calls_is_read() {
    let app = format!(
        "{APP}\npublic static class Setup {{ public static void AddShop(this IServiceCollection services) {{ services.AddScoped<IGreeter, Greeter>(); }} }}\n"
    );
    let (_, text) = run("builder.Services.AddShop();", &app);
    assert!(made(&text).contains("scope.get("), "{text}");
}

#[test]
fn what_is_not_certain_is_not_wired() {
    for registered in [
        "if (args.Length > 0) { builder.Services.AddScoped<IGreeter, Greeter>(); }",
        "builder.Services.AddScoped<IGreeter>(sp => new Greeter());",
        "builder.Services.AddScoped(typeof(IGreeter), typeof(Greeter));",
        "builder.Services.AddScoped<IGreeter, Greeter>();\nbuilder.Services.AddScoped<IGreeter, Greeter>();",
        "builder.Services.AddScoped<IGreeter, Greeter>();\nif (args.Length > 0) { builder.Services.AddSingleton<IGreeter, Greeter>(); }",
        "builder.Services.AddScoped<IGreeter, Greeter>();\nbuilder.Services.AddSingleton(sp => Make(sp));",
        "builder.Services.AddScoped<IGreeter, Greeter>();\nbuilder.Services.Scan(x => x.FromCallingAssembly());",
    ] {
        let (c, text) = run(registered, APP);
        assert!(
            !text.contains("Greeter::conv_make(scope)?"),
            "{registered}\n{text}"
        );
        assert!(
            c.drafts
                .iter()
                .flat_map(|(_, d)| &d.routes)
                .all(|r| !r.open),
            "{registered}"
        );
    }
}

#[test]
fn a_shared_object_that_changes_is_not_made() {
    let app = APP.replace(
        "public string Greet(string name) => \"hi \" + name;",
        "private int _count;\n    public string Greet(string name) { _count++; return name; }",
    );
    let (c, text) = run("builder.Services.AddSingleton<IGreeter, Greeter>();", &app);
    assert!(made(&text).contains("not_converted(\"BE-X003\")"), "{text}");
    assert!(
        !text.contains("IGreeter::Greet(&*self._greeter, name"),
        "{text}"
    );
    assert!(
        c.drafts
            .iter()
            .flat_map(|(_, d)| &d.routes)
            .all(|r| !r.open),
        "a controller that cannot be built keeps its routes closed"
    );
    assert!(
        c.diagnostics.iter().any(|d| d.message.contains("changes")),
        "{:?}",
        c.diagnostics
    );
}

#[test]
fn a_singleton_that_takes_a_scoped_service_is_named_and_not_made() {
    let app = APP.replace(
        "public class Greeter : IGreeter\n{",
        "public interface IClock { }\npublic class Clock : IClock { }\npublic class Greeter : IGreeter\n{\n    private readonly IClock _clock;\n    public Greeter(IClock clock) { _clock = clock; }",
    );
    let (c, text) = run(
        "builder.Services.AddSingleton<IGreeter, Greeter>();\nbuilder.Services.AddScoped<IClock, Clock>();",
        &app,
    );
    assert!(made(&text).contains("not_converted"), "{text}");
    assert!(
        c.diagnostics.iter().any(|d| d.message.contains("scoped")),
        "{:?}",
        c.diagnostics
    );
}

#[test]
fn a_constructor_that_does_more_than_keep_is_not_run_by_hand() {
    let app = APP.replace(
        "{ _greeter = greeter; }",
        "{ if (greeter == null) { throw new Exception(); } _greeter = greeter; }",
    );
    let (_, text) = run("builder.Services.AddScoped<IGreeter, Greeter>();", &app);
    assert!(!text.contains("Greeter::conv_make(scope)?"), "{text}");
}

#[test]
fn a_guard_on_the_path_keeps_the_route_closed() {
    let app = APP.replace("[Route(\"greet\")]", "[Route(\"greet\")]\n[Authorize]");
    let (c, _) = run("builder.Services.AddScoped<IGreeter, Greeter>();", &app);
    assert!(
        c.drafts
            .iter()
            .flat_map(|(_, d)| &d.routes)
            .all(|r| !r.open)
    );
}

#[test]
fn a_handler_with_services_is_built_from_the_scope_of_the_sender() {
    let app = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
namespace Shop;
public interface IGreeter { string Greet(string name); }
public class Greeter : IGreeter { public string Greet(string name) => "hi " + name; }
public record Answer(string Name);
public record Ask(string Name) : IRequest<Answer>;
public class AskHandler(IGreeter greeter) : IRequestHandler<Ask, Answer>
{
    public async ValueTask<Answer> Handle(Ask message, CancellationToken token)
    {
        return new Answer(greeter.Greet(message.Name));
    }
}
[Route("asks")]
public class AsksController(IMediator mediator) : ControllerBase
{
    [HttpGet("{name}")]
    public ValueTask<Answer> Get(string name, CancellationToken token) =>
        mediator.Send(new Ask(name), token);
}
"#;
    let (_, text) = run("builder.Services.AddScoped<IGreeter, Greeter>();", app);
    assert!(
        text.contains("AskHandler::conv_make(&self.scope)?.Handle(message).await"),
        "{text}"
    );
    assert!(text.contains("IGreeter::Greet(&*self.greeter, "), "{text}");
    assert!(text.contains("Sender::new(scope.clone())"), "{text}");
}

#[test]
fn an_exception_keeps_the_value_its_error_handler_would_send() {
    let app = r#"#nullable enable
using System.Net;
namespace Shop;
public class Refused(HttpStatusCode code, object? errors = null) : Exception
{
    public Refused(HttpStatusCode code, string field, string message)
        : this(code, new Dictionary<string, string[]> { [field] = [message] }) { }
    public object? Errors { get; } = errors;
    public HttpStatusCode Code { get; } = code;
}
public class Other(HttpStatusCode code, string field) : Exception
{
    public Other() : this(HttpStatusCode.NotFound, "x") { this.ToString(); }
    public HttpStatusCode Code { get; } = code;
}
"#;
    let (_, text) = run("", app);
    assert!(
        text.contains(
            "pub fn new(code: axum::http::StatusCode, field: String, message: String) -> AppError"
        ),
        "{text}"
    );
    assert!(text.contains(".with_value("), "{text}");
    assert!(
        text.contains("std::collections::HashMap::from([(field.clone(), vec![message.clone()])])"),
        "{text}"
    );
    // A constructor that does more stays a stub.
    assert!(
        text.contains("Other::Other") || text.contains("unimplemented!"),
        "{text}"
    );
}

/// An extension is found by its modifier, not by how the text begins: two of
/// one name are two, so neither is followed.
#[test]
fn a_second_extension_is_seen_however_its_this_is_written() {
    for this in ["[NotNull] this ", "this\n"] {
        let app = format!(
            "{APP}\npublic static class Setup {{ public static void AddShop(this IServiceCollection services) {{ services.AddScoped<IGreeter, Greeter>(); }} }}\n\
public static class Other {{ public static void AddShop({this}IServiceCollection services, int n = 0) {{ }} }}\n"
        );
        let (_, text) = run("builder.Services.AddShop();", &app);
        assert!(!text.contains("pub fn conv_new("), "{this:?}: {text}");
    }
}

const FACE: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;
namespace Shop;
public class Item { public int Id { get; set; } public string Name { get; set; } = ""; }
public interface IDb { DbSet<Item> Items { get; } }
public class Db(DbContextOptions<Db> options) : DbContext(options), IDb
{
    public DbSet<Item> Items => Set<Item>();
}
[Route("items")]
public class ItemsController(IDb db) : ControllerBase
{
    [HttpGet("count")]
    public async Task<int> Count() => await db.Items.CountAsync();
}
"#;

const FORWARD: &str = "builder.Services.AddScoped<IDb>(p => p.GetRequiredService<Db>());";

/// Whether the read through the interface was written.
fn reads(line: &str, app: &str) -> bool {
    let context = "builder.Services.AddDbContext<Db>(o => o.UseSqlite(\"Data Source=shop.db\"));";
    let (_, text) = run(&format!("{context}\n{line}"), app);
    !text.contains("ItemsController.Count not converted") && text.contains("fn Count(")
}

#[test]
fn an_interface_of_the_context_is_the_context() {
    for line in [
        FORWARD,
        "builder.Services.AddScoped<IDb>(provider => provider.GetService<Db>()!);",
        "builder.Services.AddTransient<IDb>(p => p.GetRequiredService<Db>());",
        "builder.Services.AddScoped<IDb, Db>();",
    ] {
        assert!(reads(line, FACE), "{line}");
    }
}

#[test]
fn an_interface_that_may_not_be_the_context_is_not_wired() {
    for line in [
        "builder.Services.AddSingleton<IDb>(p => p.GetRequiredService<Db>());",
        "builder.Services.AddScoped<IDb>(p => Make(p));",
        "builder.Services.AddScoped<IDb>(p => other.GetRequiredService<Db>());",
        "builder.Services.AddScoped<IDb>(p => p.GetRequiredKeyedService<Db>(\"a\"));",
        "builder.Services.AddScoped<IDb>(p => p.GetRequiredService<Db>());\nbuilder.Services.AddScoped<IDb, Db>();",
    ] {
        assert!(!reads(line, FACE), "{line}");
    }
    let hidden = FACE.replace(
        "public DbSet<Item> Items => Set<Item>();",
        "public DbSet<Item> Items => Set<Item>();\n    DbSet<Item> IDb.Items => Set<Item>();",
    );
    assert!(!reads(FORWARD, &hidden));
    // A second context object of its own would not see what is not yet saved.
    let saves = format!(
        "{FACE}public class Saver(Db db) {{ public Task<int> Save() => db.SaveChangesAsync(); }}\n"
    );
    assert!(!reads("builder.Services.AddScoped<IDb, Db>();", &saves));
}

// ---- row 3030 (M4): a registration for one `T` against the open one ----

const REPOSITORIES: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;
namespace Shop;
public class AppDbContext : DbContext
{
    public AppDbContext(DbContextOptions<AppDbContext> options) : base(options) { }
    public DbSet<Order> Orders { get; set; }
}
public class Order { public int Id { get; set; } }
public interface IRepository<T> where T : class { string Which(); }
public class Repository<T> : IRepository<T> where T : class
{
    private readonly AppDbContext _context;
    public Repository(AppDbContext context) { _context = context; }
    public DbSet<T> Rows() => _context.Set<T>();
    public string Which() => "all";
}
public class ActiveOrders : IRepository<Order>
{
    public string Which() => "active";
}
[Route("orders")]
public class OrdersController : ControllerBase
{
    private readonly IRepository<Order> _orders;
    public OrdersController(IRepository<Order> orders) { _orders = orders; }
    [HttpGet]
    public string Get() => _orders.Which();
}
"#;

const OPEN: &str = "builder.Services.AddScoped(typeof(IRepository<>), typeof(Repository<>));";

/// The text with `registered` next to the open registration, and what the
/// report says of the registrations.
fn with_open(registered: &str) -> (String, String) {
    let (c, text) = run(
        &format!("{OPEN}\nbuilder.Services.{registered};"),
        REPOSITORIES,
    );
    (text, format!("{:?}", c.diagnostics))
}

#[test]
fn the_open_registration_alone_builds_the_generic_class() {
    let (_, text) = run(OPEN, REPOSITORIES);
    assert!(
        text.contains("Repository_Order::conv_make(scope)"),
        "{text}"
    );
}

#[test]
fn a_registration_for_one_type_wins_however_the_names_are_written() {
    for service in [
        "IRepository<Order>",
        "IRepository<Shop.Order>",
        "IRepository<global::Shop.Order>",
        "Shop.IRepository<Order>",
    ] {
        let (text, _) = with_open(&format!("AddScoped<{service}, ActiveOrders>()"));
        assert!(
            !text.contains("Repository_Order::conv_make"),
            "{service}: {text}"
        );
        assert!(
            text.contains("ActiveOrders::conv_make(scope)"),
            "{service}: {text}"
        );
    }
}

/// Row 3025, A5: `?` and a `using` alias do not hide the type argument.
#[test]
fn a_registration_for_one_type_wins_written_nullable_or_through_an_alias() {
    let (text, _) = with_open("AddScoped<IRepository<Order?>, ActiveOrders>()");
    // Nothing is wired here and the route stays refused, which is as safe.
    assert!(!text.contains("Repository_Order::conv_make"), "{text}");
    for (using, service) in [
        ("using Placed = Shop.Order;", "IRepository<Placed>"),
        (
            "using Placed = global::Shop.Order;",
            "Shop.IRepository<Placed?>",
        ),
        ("using Kept = Shop.IRepository<Shop.Order>;", "Kept"),
    ] {
        let program = format!(
            "using Shop;\n{using}\nvar builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\n{OPEN}\nbuilder.Services.AddScoped<{service}, ActiveOrders>();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n"
        );
        let converted = convert(&[
            SourceFile::new("Program.cs", program.as_str()),
            SourceFile::new("A.cs", REPOSITORIES),
        ]);
        let files = converted.files.values();
        let text: String = files.map(|f| f.render().text).collect();
        assert!(
            !text.contains("Repository_Order::conv_make"),
            "{service}: {text}"
        );
    }
}

#[test]
fn a_registration_for_one_type_in_a_form_that_is_not_read_closes_it() {
    for registered in [
        "AddScoped<IRepository<Order>>(p => new ActiveOrders())",
        "AddScoped<IRepository<Shop.Order>>(p => new ActiveOrders())",
        "AddScoped(typeof(IRepository<Order>), typeof(ActiveOrders))",
        "AddScoped(typeof(Shop.IRepository<Shop.Order>), typeof(ActiveOrders))",
        "AddTransient(typeof(IRepository<Order>), p => new ActiveOrders())",
        "TryAddScoped<IRepository<Shop.Order>, ActiveOrders>()",
        "AddScoped(p => (IRepository<Order>)new ActiveOrders())",
    ] {
        let (text, said) = with_open(registered);
        assert!(
            !text.contains("Repository_Order::conv_make"),
            "{registered}: {text}"
        );
        assert!(
            said.contains("it is registered in a form or a place that is not read")
                || said.contains("registrations cannot all be read"),
            "{registered}: {said}"
        );
    }
}

#[test]
fn two_registrations_for_one_type_written_differently_are_two() {
    let (text, said) = with_open(
        "AddScoped<IRepository<Order>, ActiveOrders>();\nbuilder.Services.AddScoped<IRepository<Shop.Order>, Repository<Order>>()",
    );
    assert!(!text.contains("ActiveOrders::conv_make"), "{text}");
    assert!(!text.contains("Repository_Order::conv_make"), "{text}");
    assert!(said.contains("it is registered more than once"), "{said}");
}
