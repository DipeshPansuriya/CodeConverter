//! What the report says of functions that can reach something not converted,
//! and of a model body that was corrected on a retry.

use conv_core::account::{Account, WrittenBy};
use conv_core::model::{
    CheckOutcome, FileResult, FunctionResult, Reach, Report, RouteAccess, Status, SymbolId,
};
use conv_core::report;

fn function(name: &str, status: Status, reach: Option<Reach>) -> FunctionResult {
    let mut result =
        FunctionResult::stubbed(SymbolId(format!("A.cs#{name}~1")), "A.cs", "src/a.rs");
    result.status = status;
    result.checked = true;
    result.reach = reach;
    result
}

fn stops(path: &[&str]) -> Option<Reach> {
    Some(Reach {
        stops: vec![path.iter().map(|n| (*n).to_owned()).collect()],
        ..Reach::default()
    })
}

fn with(functions: Vec<FunctionResult>) -> Report {
    let mut report: Report = serde_json::from_value(serde_json::json!({
        "tool_version": "t", "converter": "backend-csharp", "failed": false,
        "files": [], "skipped": [], "diagnostics": [], "check": "passed"
    }))
    .unwrap();
    let mut file: FileResult = serde_json::from_value(serde_json::json!({
        "path": "A.cs", "outputs": ["src/a.rs"], "status": "converted", "checked": true,
        "functions": [], "diagnostics": []
    }))
    .unwrap();
    file.functions = functions;
    report.files = vec![file];
    report
}

#[test]
fn a_function_that_reaches_a_stub_is_named_counted_and_not_working() {
    let report = with(vec![
        function("V.Check", Status::NeedsReview, stops(&["V.Check", "E.New"])),
        function(
            "V.Rule",
            Status::Converted,
            stops(&["V.Rule", "V.Check", "E.New"]),
        ),
        function(
            "V.Lost",
            Status::Converted,
            Some(Reach {
                unknown: vec!["Price".into()],
                ..Reach::default()
            }),
        ),
        function("V.Fine", Status::Converted, None),
        function("E.New", Status::Manual, None),
    ]);
    let counts = report::counts(&report);
    assert_eq!(
        (counts.converted, counts.needs_review, counts.manual),
        (3, 1, 1)
    );
    assert_eq!((counts.stops, counts.untold), (2, 1));
    let said = counts.sentence();
    assert!(
        said.contains("2 converted or need-review function(s) stop at run time"),
        "{said}"
    );
    assert!(said.contains("do not count as working"), "{said}");
    assert!(said.contains("1 more it cannot be told"), "{said}");

    let text = report::markdown(&report);
    for line in [
        "- `V.Check`: Written, please check.\n  - stops at run time when it calls `E.New`, which is not \
         converted yet\n",
        "- `V.Rule`: Converted, but not working yet.\n  - stops at run time when it calls `E.New`, \
         which is not converted yet (`V.Rule` -> `V.Check` -> `E.New`)\n",
        "  - cannot tell whether it stops at run time: the call `Price` could not be resolved\n",
        "| Stop at run time on a part not converted | 2 of 4 |",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
    assert!(!text.contains("`V.Fine`"), "{text}");
    // Converted by itself, but it does not work: the run is not all green.
    let alone = with(vec![function(
        "V.Rule",
        Status::Converted,
        stops(&["V.Rule", "E.New"]),
    )]);
    assert_eq!(alone.exit_code(), 2);
    let text = report::markdown(&alone);
    assert!(
        !text.contains("Everything was converted and the project compiles"),
        "{text}"
    );
}

#[test]
fn nothing_is_said_where_nothing_stops() {
    let report = with(vec![function("V.Fine", Status::Converted, None)]);
    assert_eq!(report.exit_code(), 0);
    let text = report::markdown(&report);
    assert!(!text.contains("at run time"), "{text}");
}

#[test]
fn an_open_route_that_reaches_a_stub_is_listed_and_not_counted_as_answering() {
    let mut report = with(vec![function("V.Fine", Status::Converted, None)]);
    let route = |path: &str, reach| RouteAccess {
        verb: "GET".into(),
        path: path.into(),
        file: "A.cs".into(),
        line: 3,
        open: true,
        why: "no guard".into(),
        reach,
        around: Vec::new(),
    };
    report.routes = vec![route("/a", None), route("/b", stops(&["route_b", "E.New"]))];
    assert_eq!(report.check, Some(CheckOutcome::Passed));
    let said = report::answering(&report);
    assert!(
        said.contains("1 answers with real code, 1 stops part way on a part not converted"),
        "{said}"
    );
    let text = report::markdown(&report);
    assert!(
        text.contains("`no guard`\n  - stops at run time when it calls `E.New`"),
        "{text}"
    );
}

#[test]
fn a_body_corrected_on_a_retry_says_so() {
    let mut one = function("V.Check", Status::NeedsReview, None);
    one.llm_model = Some("m".into());
    one.account = Some(Account {
        by: WrittenBy::Model,
        statements: 1,
        matched: 1,
        missing: Vec::new(),
        cannot_tell: Vec::new(),
        drift: Vec::new(),
        corrected: true,
    });
    let text = report::markdown(&with(vec![one]));
    assert!(
        text.contains("the drift check flagged the first reply; this body is from a retry"),
        "{text}"
    );
}
