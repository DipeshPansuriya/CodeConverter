use std::path::Path;

use conv_core::model::Report;
use conv_core::progress::Event;
use serde_json::{Value, json};

use super::*;

fn function(id: &str, status: &str, codes: &[&str]) -> Value {
    json!({"symbol": id, "source_path": "A.cs", "output_path": "src/a.rs", "status": status,
           "checked": true, "codes": codes, "llm_model": null})
}

fn route(open: bool, stops: bool) -> Value {
    let mut r =
        json!({"verb": "GET", "path": "/a", "file": "A.cs", "line": 1, "open": open, "why": ""});
    if stops {
        r["reach"] = json!({"stops": [["x"]], "unknown": []});
    }
    r
}

fn report(check: &str, routes: Vec<Value>, functions: Vec<Value>) -> Report {
    serde_json::from_value(json!({
        "tool_version": "0", "converter": "backend-csharp", "failed": false,
        "files": [{"path": "A.cs", "outputs": [], "status": "manual", "checked": true,
                   "functions": functions, "diagnostics": []}],
        "skipped": [], "diagnostics": [], "check": check, "routes": routes
    }))
    .unwrap()
}

#[test]
fn the_new_folder_is_beside_the_source_and_skips_taken_names() {
    let out = proposed_output(Path::new("/p/shop"), |o| o == Path::new("/p/shop-rs"));
    assert_eq!(out.unwrap(), Path::new("/p/shop-rs-2"));
    assert_eq!(proposed_output(Path::new("/"), |_| false), None);
}

#[test]
fn an_output_inside_or_around_the_source_is_refused() {
    let source = Path::new("/p/shop");
    assert!(refuse_output(source, Path::new("/p/shop/new")).is_some());
    assert!(refuse_output(source, source).is_some());
    assert!(refuse_output(source, Path::new("/p")).is_some());
    assert_eq!(refuse_output(source, Path::new("/p/shop-rs")), None);
}

#[test]
fn a_path_may_break_after_each_slash_and_loses_nothing() {
    assert_eq!(wrappable("a/b").replace('\u{200b}', ""), "a/b");
    assert_eq!(wrappable("a/b"), "a/\u{200b}b");
    assert_eq!(
        short_path(Path::new("/h/me/x"), Some(Path::new("/h/me"))),
        "~/x"
    );
}

#[test]
fn run_stays_off_until_an_address_really_works() {
    let none = report(
        "passed",
        vec![route(false, false), route(true, true)],
        vec![],
    );
    assert_eq!(
        addresses(&none),
        Addresses {
            found: 2,
            working: 0
        }
    );
    assert!(run_blocked(&none).unwrap().contains("no web address"));
    assert!(headline(&none).0.contains("does not answer yet"));

    let one = report(
        "passed",
        vec![route(true, false), route(false, false)],
        vec![],
    );
    assert_eq!(run_blocked(&one), None);
    assert!(headline(&one).0.starts_with("1 of 2 web addresses has"));
    assert!(headline(&one).1.contains("not been compared"));

    let broken = report("failed", vec![route(true, false)], vec![]);
    assert_eq!(addresses(&broken).working, 0);
    assert!(run_blocked(&broken).is_some());
    assert!(
        headline(&report("cancelled", vec![], vec![]))
            .0
            .contains("stopped")
    );
}

#[test]
fn what_is_left_is_grouped_once_each_missing_first_and_without_codes() {
    let found = causes(&report(
        "passed",
        vec![],
        vec![
            function("T.a", "needs_review", &["BE-W001"]),
            function("T.b", "needs_review", &[]),
            function("T.c", "manual", &["BE-X002", "BE-X008"]),
            function("T.d", "converted", &[]),
            function("T.e", "manual", &[]),
        ],
    ));
    let sizes: Vec<(bool, usize)> = found
        .iter()
        .map(|c| (c.written, c.functions.len()))
        .collect();
    assert_eq!(sizes, [(false, 1), (false, 1), (true, 2)]);
    assert!(found.iter().any(|c| c.title == "Database code"));
    for cause in &found {
        assert!(!format!("{}{}{}", cause.title, cause.what, cause.next).contains("BE-"));
    }
}

#[test]
fn only_api_code_is_listed_as_left() {
    let mut run = report(
        "passed",
        vec![],
        vec![
            function("T.a", "manual", &["BE-X002"]),
            function("Page.b", "manual", &["BE-X008"]),
        ],
    );
    run.apart.push(conv_core::model::Apart {
        symbol: run.files[0].functions[1].symbol.clone(),
        group: conv_core::model::Group::NotApi,
        why: "a page".into(),
    });
    let found = causes(&run);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Database code");
    let said = plain(&run);
    assert_eq!(
        said.api,
        "Your API code: Converted 0, Please check 0, Left for you 1."
    );
    assert!(
        said.apart[0].starts_with("Not part of an API: 1."),
        "{said:?}"
    );
}

#[test]
fn a_function_is_named_by_its_class_and_name() {
    assert_eq!(
        function_name("a/b.cs::Shop.Basket.AddItem(int)"),
        "Basket.AddItem"
    );
    assert_eq!(function_name("Basket.AddItem~2"), "Basket.AddItem");
}

#[test]
fn a_model_that_did_not_answer_is_said_and_ai_is_never_claimed() {
    let mut run = report("passed", vec![], vec![function("T.a", "manual", &[])]);
    assert!(ai_said(&run).starts_with("No AI wrote code"));
    run.diagnostics.push(conv_core::model::Diagnostic::new(
        conv_core::model::Severity::Warning,
        "No local model answered, so some functions are stubs.",
    ));
    let said = ai_said(&run);
    assert!(said.contains("No AI model answered") && said.contains("AI wrote nothing"));
    assert!(said.contains("Splash or Ollama"), "{said}");
}

#[test]
fn two_functions_that_read_the_same_are_told_apart() {
    let found = causes(&report(
        "passed",
        vec![],
        vec![
            function("a::Shop.Order.Add(int)", "manual", &["BE-X002"]),
            function("a::Shop.Order.Add(string)", "manual", &["BE-X002"]),
        ],
    ));
    let names: Vec<&str> = found[0].functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        ["Order.Add (in A.cs)", "Order.Add (in A.cs), number 2"]
    );
}

#[test]
fn why_the_app_ended_is_said_without_its_settings() {
    let said = |lines: &[&str]| why_it_ended(&lines.map_owned());
    assert!(said(&["Error: Address already in use (os error 48)"]).contains("port"));
    let shown = said(&["Error: bad \"hunter2\" at postgres://u:hunter2@h/db key=hunter2"]);
    assert!(!shown.contains("hunter2"), "{shown}");
}

trait Owned {
    fn map_owned(&self) -> Vec<String>;
}

impl Owned for [&str] {
    fn map_owned(&self) -> Vec<String> {
        self.iter().map(|l| (*l).to_owned()).collect()
    }
}

#[test]
fn the_steps_only_move_forward_and_count_what_was_measured() {
    let mut working = Working::default();
    let mut event = Event {
        schema: 1,
        stage: "convert".into(),
        ..Event::default()
    };
    event.counts = [("functions", 10), ("declarations", 2), ("has_code", 3)]
        .map(|(k, v)| (k.to_owned(), v))
        .into();
    working.take(&event);
    assert_eq!(
        (working.step, working.functions, working.written),
        (2, Some(8), Some(3))
    );
    working.take(&Event {
        schema: 1,
        stage: "parse".into(),
        ..Event::default()
    });
    assert_eq!(working.step, 2);
    assert_eq!(working.written, Some(3));
}

#[test]
fn a_dragged_or_copied_file_address_is_a_path() {
    for (typed, path) in [
        (
            "file:///Users/me/My%20Apps/shop/",
            "/Users/me/My Apps/shop/",
        ),
        ("'file://localhost/Users/me/shop'", "/Users/me/shop"),
        ("file:///Users/me/100%", "/Users/me/100%"),
        ("file:///Users/me/caf%C3%A9", "/Users/me/café"),
    ] {
        assert_eq!(typed_path(typed, None), Some(path.into()), "{typed}");
    }
}

#[test]
fn an_address_that_checks_a_token_is_not_said_to_have_no_login_check() {
    let mut checked = route(true, false);
    checked["why"] = conv_core::report::TOKEN_CHECKED.into();
    let only = report("passed", vec![checked.clone()], vec![]);
    assert_eq!(open_addresses(&only), 0);
    assert!(warning(&only).is_none());
    assert!(share_places(&only).is_empty());
    let both = report("passed", vec![checked, route(true, false)], vec![]);
    assert_eq!(open_addresses(&both), 1);
    assert_eq!(share_places(&both)[0].1.len(), 1);
}

/// An address that stops on a part not converted answers 501: it is not called
/// open, and it is still shown.
#[test]
fn an_address_that_stops_part_way_is_not_called_open() {
    let run = report("passed", vec![route(true, true)], vec![]);
    assert_eq!(open_addresses(&run), 0);
    assert!(warning(&run).is_none());
    assert_eq!(
        share_places(&run),
        [(STOPPING_UNCHECKED, vec!["GET /a".to_owned()])]
    );
}
