//! The hang-up rule: whether a request ends with its caller, both ways.

use conv_core::model::{Project, SourceFile};

use super::ends;

const HEAD: &str = "using System.Threading; using System.Threading.Tasks;\n\
using Microsoft.AspNetCore.Mvc; using MediatR;\nnamespace App;\n";

fn controller(action: &str) -> String {
    format!(
        "[Route(\"x\")] public class C(IMediator m, IS s) : ControllerBase {{ [HttpGet] {action} }}\n"
    )
}

/// A request `Q`, its handler and a service `IS`.
fn around(handle: &str, service: &str) -> String {
    format!(
        "public record Q : IRequest<int>;\n\
         public class H(IDb db, IS s) : IRequestHandler<Q, int> {{ public async Task<int> Handle(Q q, CancellationToken ct) {{ {handle} }} }}\n\
         public interface IS {{ Task<int> Read(CancellationToken t); }}\n\
         public class S(IDb db) : IS {{ public async Task<int> Read(CancellationToken t) {{ {service} }} }}\n"
    )
}

fn found(source: &str) -> bool {
    let project = Project {
        root: "/x".into(),
        files: vec![SourceFile::new("src/A.cs", format!("{HEAD}{source}"))],
        skipped: Vec::new(),
    };
    ends(&project, "src/A.cs", "C", "Get", None)
}

const SENDS: &str = "public Task<int> Get(CancellationToken ct) => m.Send(new Q(), ct);";
const SAVES: &str = "await db.SaveAsync(ct); return await s.Read(ct);";
const READS: &str = "return await db.CountAsync(t);";

#[test]
fn a_token_passed_all_the_way_ends_the_request() {
    let whole = around(SAVES, READS);
    assert!(found(&(controller(SENDS) + &whole)));
    let bound = "public async Task<int> Get(Q q, CancellationToken ct) => await m.Send(q, ct);";
    assert!(found(&(controller(bound) + &whole)));
    let own = "public async Task<int> Get(CancellationToken ct) { return await s.Read(ct).ConfigureAwait(false); }";
    assert!(found(&(controller(own) + &whole)));
}

#[test]
fn any_step_without_the_token_runs_to_the_end() {
    let whole = around(SAVES, READS);
    for action in [
        "public Task<int> Get() => m.Send(new Q());",
        "public Task<int> Get(CancellationToken ct) => m.Send(new Q());",
        "public Task<int> Get(CancellationToken ct) => m.Send(new Q(), default);",
        "public Task<int> Get(CancellationToken ct) => m.Send(new Q(), CancellationToken.None);",
        "public async Task<int> Get(CancellationToken ct) { ct = default; return await m.Send(new Q(), ct); }",
        "public Task<int> Get(object q, CancellationToken ct) => m.Send(q, ct);",
        "public int Get(CancellationToken ct) => 1;",
    ] {
        assert!(!found(&(controller(action) + &whole)), "{action}");
    }
    for (handle, service) in [
        ("await db.SaveAsync(); return await s.Read(ct);", READS),
        (
            "await db.SaveAsync(ct); await db.SaveAsync(); return 1;",
            READS,
        ),
        ("var t = db.SaveAsync(ct); await t; return 1;", READS),
        (SAVES, "return await db.CountAsync();"),
        (SAVES, "await Task.Delay(1); return await db.CountAsync(t);"),
    ] {
        let source = controller(SENDS) + &around(handle, service);
        assert!(!found(&source), "{handle} | {service}");
    }
}

#[test]
fn a_behaviour_is_on_the_way_and_its_clean_up_is_not() {
    let behaviour = |next: &str| {
        format!(
            "public class B<T, R>(IDb db) : IPipelineBehavior<T, R> {{ public async Task<R> Handle(T r, \
             RequestHandlerDelegate<R> next, CancellationToken ct) {{ try {{ return await next({next}); }} \
             catch {{ await db.UndoAsync(); throw; }} finally {{ await db.CloseAsync(); }} }} }}\n"
        )
    };
    let source = controller(SENDS) + &around(SAVES, READS);
    assert!(found(&(source.clone() + &behaviour("r, ct"))));
    assert!(!found(&(source + &behaviour(""))));
}

const PROGRAM: &str = "using App;\nvar builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nbuilder.Services.AddScoped<IStore, Store>();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";

const ACTIONS: &str = r#"
using Microsoft.AspNetCore.Mvc;
using System.Threading;
using System.Threading.Tasks;
namespace App;

public interface IStore { Task<int> Count(CancellationToken token); }

public class Store : IStore
{
    public async Task<int> Count(CancellationToken token) => await Count(token);
}

[ApiController]
[Route("api")]
public class AController(IStore store) : ControllerBase
{
    [HttpGet("kept")]
    public async Task<int> Kept(CancellationToken token) => await store.Count(token);

    [HttpGet("free")]
    public int Free() => 1;
}
"#;

#[test]
fn only_a_route_whose_token_goes_all_the_way_is_marked() {
    let converted = crate::csharp::rules::tests::convert(&[
        SourceFile::new("AController.cs", ACTIONS),
        SourceFile::new("Program.cs", PROGRAM),
    ]);
    let routes = converted.files["src/conv_routes.rs"].render().text;
    let marked: Vec<&str> = routes
        .lines()
        .filter(|l| l.contains(".route(") && l.contains("ends_with_caller"))
        .collect();
    assert_eq!(marked.len(), 1, "{routes}");
    assert!(marked[0].contains("/api/kept"), "{routes}");
}
