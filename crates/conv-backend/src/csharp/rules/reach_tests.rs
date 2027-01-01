//! The C# cases behind "can it run?": a right body that calls a constructor
//! the rules leave a stub, and an open route that runs into one.

use conv_core::convert::Converter;
use conv_core::model::{OutputFile, Part, SourceFile};
use conv_core::report::{TOKEN_CHECKED, UNCONVERTED};

use super::tests::{convert, folder};
use crate::csharp::CSharp;
use crate::rustgen::reach::Calls;

#[test]
fn a_right_body_that_calls_a_stub_constructor_is_said_to_stop() {
    // The sample with a constructor that no rule writes.
    let mut sources = folder("fixtures/csharp/mini");
    let api = sources
        .iter_mut()
        .find(|s| s.path == "Errors/ApiException.cs")
        .unwrap();
    api.text = api
        .text
        .replace("StatusCode = statusCode;", "StatusCode = statusCode + 0;");
    let converted = convert(&sources);
    let files: Vec<_> = converted.files.values().cloned().collect();
    let reach = CSharp.reach(&files, &[]);
    let (_, found) = reach
        .iter()
        .find(|(id, _)| id.0.ends_with("Validator.Check~1"))
        .unwrap();
    assert_eq!(
        found.stops,
        [[
            "Create.Handler.Validator.Check",
            "ApiException.ApiException"
        ]]
    );
}

const WEB: &str = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";

const CONTROLLER: &str = r#"
using Microsoft.AspNetCore.Mvc;
namespace App;

public static class Deep
{
    public static int Value() { switch (2) { default: return 2; } }
}

[ApiController]
[Route("things")]
public class ThingsController : ControllerBase
{
    [HttpGet("one")]
    public ActionResult<int> One() { return Ok(1); }

    [HttpGet("two")]
    public ActionResult<int> Two() { return Ok(Deep.Value()); }
}
"#;

#[test]
fn an_open_route_whose_handler_reaches_a_stub_says_so() {
    let converted = convert(&[
        SourceFile::new("Program.cs", WEB),
        SourceFile::new("ThingsController.cs", CONTROLLER),
    ]);
    let written: Vec<_> = converted.files.values().cloned().collect();
    let mut routes: Vec<_> = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .collect();
    CSharp.settle_routes(&converted.plan, &written, &[], &mut routes);
    let found = |path: &str| routes.iter().find(|r| r.path == path).unwrap();
    assert!(found("/things/one").open);
    assert_eq!(found("/things/one").reach, None);
    // The action is converted and runs up to the stub: it stays on the list to
    // check, and it does not count as working.
    let two = found("/things/two");
    assert!(two.open, "{two:?}");
    let stops = &two.reach.as_ref().unwrap().stops;
    assert_eq!(stops[0].last().unwrap(), "Deep.Value", "{stops:?}");
    // The function says the same: one truth.
    let reach = CSharp.reach(&written, &[]);
    let action = reach
        .iter()
        .find(|(id, _)| id.0.ends_with("Controller.Two~1"));
    assert_eq!(action.unwrap().1.stops[0].last().unwrap(), "Deep.Value");
}

/// Every handler of a filtered route refuses a form body. That one answer must
/// not make the whole handler a stub.
#[test]
fn a_refused_form_does_not_make_a_handler_a_stub() {
    let guard = "if crate::conv_runtime::is_form(&headers) { return Err(crate::conv_runtime::AppError::not_converted(\"BE-X007\")); }";
    let text = format!(
        "async fn read(headers: H) -> R {{ {guard} Ok(1) }}\n\
         async fn gone(headers: H) -> R {{ {guard} Err(crate::conv_runtime::AppError::not_converted(\"BE-X001\")) }}\n"
    );
    let routes = OutputFile {
        path: "src/conv_routes.rs".into(),
        parts: vec![Part::fixed(text)],
    };
    let calls = Calls::of(&[routes], &[]);
    let stub = |name: &str| calls.is_stub(calls.free("conv_routes", name).unwrap());
    assert!(!stub("read"));
    assert!(stub("gone"));
}

/// A route that checks a token and runs nothing converted is not "no guard
/// found".
#[test]
fn a_stubbed_route_that_checks_a_token_is_not_said_to_have_no_guard() {
    let converted = convert(&[
        SourceFile::new("Program.cs", WEB),
        SourceFile::new(
            "ThingsController.cs",
            CONTROLLER.replace("return Ok(1);", "switch (1) { default: return Ok(1); }"),
        ),
    ]);
    let written: Vec<_> = converted.files.values().cloned().collect();
    let mut routes: Vec<_> = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .filter(|r| r.path == "/things/one")
        .collect();
    routes[0].why = TOKEN_CHECKED.into();
    CSharp.settle_routes(&converted.plan, &written, &[], &mut routes);
    assert!(!routes[0].open, "{routes:?}");
    assert_ne!(routes[0].why, UNCONVERTED);
    assert!(routes[0].why.contains("BE-X013"), "{routes:?}");
}

/// The report tells a checked route by the words the routes are written with.
#[test]
fn the_reason_of_a_checked_route_is_the_one_the_report_looks_for() {
    assert!(include_str!("routes.rs").contains(TOKEN_CHECKED));
}
