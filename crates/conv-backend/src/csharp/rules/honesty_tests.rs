//! What the report may claim: which routes are open, and which functions lose
//! a change because Rust copies what C# shares.

use conv_core::convert::Converter;
use conv_core::model::{Draft, Hole, SourceFile, Status};

use super::tests::{Converted, convert};
use crate::csharp::CSharp;

const PROGRAM: &str = "var app = WebApplication.CreateBuilder(args).Build();\napp.Run();\n";

const STORE: &str = r#"
using System.Collections.Generic;
namespace App;

public class Order { public int Id { get; set; } public string Status { get; set; } = ""; public List<int> Lines { get; set; } = new(); }
public class Shown { public int Id { get; set; } public static Shown From(Order o) => new() { Id = o.Id }; }

public class Orders
{
    private readonly Dictionary<int, Order> _store = new();
    private readonly List<Order> _all = new();

    public Order Find(int id)
    {
        if (!_store.TryGetValue(id, out var order)) { throw new KeyNotFoundException(); }
        return order;
    }

    public Order Newest() => _all.Last();

    public Order Fresh() => new Order();

    public void Cancel(int id) { var order = Find(id); order.Status = "cancelled"; }
    public void Direct(int id) { Find(id).Status = "direct"; }
    public void Later(int id) { Order order; order = Find(id); order.Lines.Add(1); }
    public void Looped(int id) { foreach (var line in Find(id).Lines.ToList()) { } Find(id).Lines.Clear(); }
    public Shown Show(int id) { switch (id) { default: return Shown.From(Find(id)); } }
    public bool Open(int id) { return Find(id).Status == "open"; }
}
"#;

fn store() -> Converted {
    convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("Orders.cs", STORE),
    ])
}

fn drafts(converted: &Converted) -> impl Iterator<Item = &Draft> {
    converted.drafts.iter().map(|(_, d)| d)
}

fn hole<'a>(converted: &'a Converted, name: &str) -> Option<&'a Hole> {
    let wanted = format!("#{name}~1");
    drafts(converted)
        .flat_map(|d| &d.holes)
        .find(|h| h.symbol.0.ends_with(&wanted))
}

fn status(converted: &Converted, name: &str) -> Status {
    let wanted = format!("#{name}~1");
    drafts(converted)
        .flat_map(|d| &d.functions)
        .find(|f| f.symbol.0.ends_with(&wanted))
        .unwrap_or_else(|| panic!("no {name}"))
        .status
}

/// What the report says about the function, as one text.
fn said(converted: &Converted, name: &str) -> String {
    let wanted = format!("#{name}~1");
    let all: Vec<&str> = converted
        .diagnostics
        .iter()
        .filter(|d| d.symbol.as_ref().is_some_and(|s| s.0.ends_with(&wanted)))
        .map(|d| d.message.as_str())
        .collect();
    all.join("\n")
}

#[test]
fn a_function_that_returns_a_stored_object_names_who_changes_it() {
    let converted = store();
    let find = said(&converted, "Orders.Find");
    let (changes, unclear) = find.split_once("Not told").expect(&find);
    for caller in ["Cancel", "Direct", "Later", "Looped"] {
        assert!(changes.contains(&format!("Orders.{caller}")), "{find}");
    }
    assert!(
        !changes.contains("Orders.Open") && !unclear.contains("Orders.Open"),
        "{find}"
    );
    assert!(unclear.contains("Orders.Show"), "{find}");
    assert!(said(&converted, "Orders.Newest").contains("returns a copy"));
    assert!(!said(&converted, "Orders.Fresh").contains("returns a copy"));
}

#[test]
fn a_caller_that_changes_the_copy_is_not_converted_by_rule_or_model() {
    let converted = store();
    for caller in ["Cancel", "Direct", "Later", "Looped"] {
        let name = format!("Orders.{caller}");
        assert!(
            hole(&converted, &name).is_none(),
            "{name} is given to the model"
        );
        assert_eq!(status(&converted, &name), Status::Manual, "{name}");
        let why = said(&converted, &name);
        assert!(
            why.contains("Orders.Find") && why.contains("lost"),
            "{name}: {why}"
        );
    }
    // A caller that may be asked for is told.
    let show = hole(&converted, "Orders.Show").expect("a hole for Show");
    let told = show.context.join("\n");
    assert!(
        told.contains("Orders.Find") && told.contains("copy"),
        "{told}"
    );
}

#[test]
fn nothing_to_flag_leaves_the_context_and_the_report_alone() {
    let converted = convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new(
            "Sums.cs",
            "namespace App;\npublic class Sums { public int One(int a) { return a; } }\n",
        ),
    ]);
    assert!(!said(&converted, "Sums.One").contains("copy"));
}

const WEB: &str = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";

const CONTROLLER: &str = r#"
using Microsoft.AspNetCore.Mvc;
namespace App;

[ApiController]
[Route("things")]
public class ThingsController : ControllerBase
{
    [HttpGet("one")]
    public ActionResult<int> One() { return Ok(1); }

    [HttpGet("two")]
    public ActionResult<int> Two() { switch (2) { default: return Ok(2); } }
}
"#;

#[test]
fn a_route_is_open_only_where_converted_code_answers() {
    let converted = convert(&[
        SourceFile::new("Program.cs", WEB),
        SourceFile::new("ThingsController.cs", CONTROLLER),
    ]);
    let written: Vec<_> = converted.files.values().cloned().collect();
    let mut routes: Vec<_> = drafts(&converted).flat_map(|d| d.routes.clone()).collect();
    assert!(routes.iter().all(|r| r.open), "{routes:?}");
    CSharp.settle_routes(&converted.plan, &written, &[], &mut routes);
    let found = |path: &str| routes.iter().find(|r| r.path == path).unwrap();
    assert!(found("/things/one").open);
    // An action that reads the clock is walked and never opens.
    let timed = CONTROLLER.replace("switch (2)", "switch (System.DateTime.Now.Day)");
    let other = convert(&[
        SourceFile::new("Program.cs", WEB),
        SourceFile::new("ThingsController.cs", &timed),
    ]);
    let closed = drafts(&other).flat_map(|d| &d.routes);
    let closed: Vec<_> = closed.filter(|r| !r.open).map(|r| &r.path).collect();
    assert_eq!(closed, ["/things/two"]);
    let two = found("/things/two");
    assert!(!two.open);
    assert_eq!(two.why, conv_core::report::UNCONVERTED);

    // A handler that a stand-in replaced runs nothing of the source.
    let mut replaced = written.clone();
    for part in replaced.iter_mut().flat_map(|f| &mut f.parts) {
        let handler = |i: &conv_core::model::Item| i.name.starts_with("route handler");
        if part.item.as_deref().is_some_and(handler) {
            part.text = part.stub.clone().unwrap();
        }
    }
    let mut routes: Vec<_> = drafts(&converted).flat_map(|d| d.routes.clone()).collect();
    CSharp.settle_routes(&converted.plan, &replaced, &[], &mut routes);
    assert!(routes.iter().all(|r| !r.open), "{routes:?}");
}
