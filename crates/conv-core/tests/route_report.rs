//! What the report says of routes that are not there, and of declarations.

use conv_core::model::{
    CheckOutcome, Code, FileResult, FunctionResult, Report, RouteAccess, Status, SymbolId,
};
use conv_core::report::{self, NOT_CONVERTED, NOT_READ};

fn empty() -> Report {
    serde_json::from_value(serde_json::json!({
        "tool_version": "t", "converter": "backend-csharp", "failed": false,
        "files": [], "skipped": [], "diagnostics": []
    }))
    .unwrap()
}

fn route(verb: &str, path: &str, why: String) -> RouteAccess {
    RouteAccess {
        verb: verb.into(),
        path: path.into(),
        file: "Program.cs".into(),
        line: 3,
        open: false,
        why,
        reach: None,
        around: Vec::new(),
    }
}

#[test]
fn no_registered_route_is_said_before_everything_else() {
    let mut report = empty();
    report.routes = vec![
        route(
            "GET",
            "/{?}",
            format!("{NOT_READ}: not known: the pattern `x`"),
        ),
        route(
            "",
            "12 Razor Pages",
            format!("{NOT_CONVERTED}: a user interface is outside an API conversion"),
        ),
    ];
    let text = report::markdown(&report);
    let first = text.find("No route is registered").expect(&text);
    assert!(first < text.find("| Functions |").unwrap(), "{text}");
    assert!(text.contains("1 route could not be read"), "{text}");
    assert!(
        text.contains("- `GET /{?}` (`Program.cs` line 3)"),
        "{text}"
    );
    assert!(text.contains("12 Razor Pages"), "{text}");
    assert!(
        text.contains("a user interface is outside an API conversion"),
        "{text}"
    );
    assert_eq!(report::closed_routes(&report).0, 0);
    assert_eq!(report::routes_found(&report), 1);
    // And with no route read at all.
    let none = report::markdown(&empty());
    assert!(none.contains("No route is registered"), "{none}");
}

#[test]
fn a_declaration_is_counted_apart() {
    let function = |name: &str, declaration: bool| {
        let mut result =
            FunctionResult::stubbed(SymbolId(format!("A.cs#{name}~1")), "A.cs", "src/a.rs");
        result.status = Status::Converted;
        if declaration {
            result.codes = vec![Code::new(report::DECLARATION)];
        }
        result
    };
    let mut report = empty();
    report.files = vec![
        serde_json::from_value::<FileResult>(serde_json::json!({
            "path": "A.cs", "outputs": [], "status": "converted", "checked": false,
            "functions": [], "diagnostics": []
        }))
        .unwrap(),
    ];
    report.files[0].functions = vec![function("I.Load", true), function("C.Load", false)];
    let counts = report::counts(&report);
    assert_eq!(
        (counts.converted, counts.declarations, counts.not_checked),
        (1, 1, 1)
    );
    let text = report::markdown(&report);
    assert!(text.contains("Declarations without a body"), "{text}");
}

#[test]
fn a_route_that_answers_501_is_not_listed_as_open() {
    let mut report = empty();
    let mut open = route("GET", "/runs", "no guard found".into());
    open.open = true;
    report.routes = vec![
        open,
        route("POST", "/stub", report::UNCONVERTED.into()),
        route("GET", "/closed", "guarded (BE-X010)".into()),
    ];
    let text = report::markdown(&report);
    let (before, apart) = text.split_once("## No guard found").expect(&text);
    assert!(
        before.contains("/runs") && !before.contains("/stub"),
        "{text}"
    );
    assert!(apart.contains("- `POST /stub`"), "{text}");
    assert!(apart.contains("501"), "{text}");
    assert_eq!(report::closed_routes(&report).0, 1);
    assert_eq!(report::unconverted(&report).len(), 1);
    // Nothing runs: the open list says so without claiming there is no guard.
    report.routes.remove(0);
    let text = report::markdown(&report);
    assert!(
        text.contains("None: no route that runs converted code"),
        "{text}"
    );
}

#[test]
fn how_many_routes_answer_is_said_plainly_on_the_first_page() {
    let mut report = empty();
    report.check = Some(CheckOutcome::Passed);
    report.routes = vec![
        route(
            "GET",
            "/a",
            "every route is closed: a.props is not read".into(),
        ),
        route("GET", "/b", report::UNCONVERTED.into()),
    ];
    let none = "The new app answers no request yet";
    assert!(report::answering(&report).starts_with(none));
    let text = report::markdown(&report);
    let short = text.find("## In short").expect(&text);
    let said = text.find(none).expect(&text);
    assert!(
        short < said && said < text.find("## Open routes").unwrap(),
        "{text}"
    );
    for part in ["Main causes", "What to do first"] {
        assert!(
            text.find(part).unwrap() < text.find("| Functions |").unwrap(),
            "{text}"
        );
    }

    report.routes[1].open = true;
    report.routes[1].why = "no guard was found".into();
    assert_eq!(
        report::answering(&report),
        "Routes: 1 answers with real code, 0 waiting (501), 1 closed (501), 0 not there (404), \
         2 in total."
    );
    report.check = Some(CheckOutcome::Failed);
    assert!(report::answering(&report).starts_with(none));
}

#[test]
fn a_closed_route_has_its_reason_in_plain_words_with_a_next_step() {
    for (why, code) in [
        ("every route is closed: a.props is not read", "BE-X010"),
        (
            "the action carries an attribute that may restrict who calls",
            "BE-X010",
        ),
        ("its action or class is not converted (BE-X006)", "BE-X006"),
        (
            "a route mapping: registered, answers 501 (BE-X013)",
            "BE-X013",
        ),
        ("two actions share this route (BE-X009)", "BE-X009"),
    ] {
        let said = report::plain_reason(why);
        assert!(said.contains("Next: "), "{said}");
        assert!(said.ends_with(&format!("({code})")), "{said}");
    }
    assert!(
        report::plain_reason("every route is closed: a.props is not read").contains("a.props"),
        "the file is still named"
    );
}

#[test]
fn the_route_line_adds_up_and_says_why_a_route_is_not_there() {
    let mut report = empty();
    report.check = Some(CheckOutcome::Passed);
    let gone = "its controller is not converted (BE-X007); the new app has no route for it";
    let mut open = route("GET", "/a", "no guard".into());
    open.open = true;
    report.routes = vec![
        open,
        route("GET", "/b", report::UNCONVERTED.into()),
        route("GET", "/c", "access".into()),
        route("GET", "/d", format!("{NOT_CONVERTED}: {gone}")),
        route("GET", "/e", format!("{NOT_CONVERTED}: {gone}")),
        route(
            "GET",
            "/{?}",
            format!("{NOT_READ}: not known: the pattern `x`"),
        ),
        route(
            "",
            "Razor Pages",
            format!("{NOT_CONVERTED}: a user interface"),
        ),
    ];
    assert_eq!(
        report::answering(&report),
        "Routes: 1 answers with real code, 1 waiting (501), 1 closed (501), 3 not there (404: \
         2 its controller is not converted (BE-X007), 1 could not be read), 6 in total."
    );
}

#[test]
fn what_to_check_by_hand_is_listed_for_a_web_app_with_routes() {
    let mut report = empty();
    report.routes = vec![route("GET", "/a", "closed".into())];
    let text = report::markdown(&report);
    let at = text
        .find("## Check by hand before others can reach it")
        .expect(&text);
    for named in [
        "web.config",
        "Windows login",
        "request limits",
        "HSTS",
        "https",
        "command line",
        "`applicationUrl`",
    ] {
        assert!(text[at..].contains(named), "{named}: {text}");
    }
    assert!(!report::markdown(&empty()).contains("Check by hand"));
}

/// Row 2931, P7: said beside the open addresses, and only there.
#[test]
fn what_is_not_checked_is_said_beside_the_open_routes() {
    let mut report = empty();
    let mut open = route("GET", "/a", "no attribute restricts it".into());
    open.open = true;
    report.routes = vec![open];
    let text = report::markdown(&report);
    let listed = text.find("- `GET /a`").expect(&text);
    for said in [
        "a signing key is not checked when the program starts",
        "Database migrations are not run",
        "User secrets and command-line settings are not read",
    ] {
        let at = text.find(said).expect(&text);
        assert!(at < listed, "{text}");
    }
    report.routes[0].open = false;
    assert!(!report::markdown(&report).contains("Database migrations are not run"));
}

/// Each address is labelled by its own reason: one that checks a token is not
/// said to answer without a login check.
#[test]
fn an_open_route_that_checks_a_token_is_not_said_to_be_without_a_login_check() {
    let open = |path: &str, why: &str| {
        let mut route = route("GET", path, why.into());
        route.open = true;
        route
    };
    let mut report = empty();
    report.sharing = Some(Default::default());
    report.routes = vec![open("/feed", report::TOKEN_CHECKED)];
    let text = report::markdown(&report);
    assert!(!text.contains("without a login check:"), "{text}");
    assert!(
        !text.contains("These answer without a login check"),
        "{text}"
    );
    assert!(text.contains("They check the token first"), "{text}");
    assert!(
        text.contains("None: no route answers without a login check"),
        "{text}"
    );

    report.routes.push(open("/tags", "no guard found"));
    let text = report::markdown(&report);
    let (checked, open_to_all) = (text.find("`GET /feed`"), text.find("`GET /tags`"));
    let first = text.find("### These check the token first").expect(&text);
    let second = text
        .find("### These answer without a login check")
        .expect(&text);
    assert!(
        second < open_to_all.unwrap() && open_to_all.unwrap() < first,
        "{text}"
    );
    assert!(first < checked.unwrap(), "{text}");
    assert!(
        text.contains("1 without a login check, 1 after a token check"),
        "{text}"
    );
}

/// An address is called open only when it answers with real code: one that
/// stops on a part not converted answers 501, and is listed apart.
#[test]
fn a_route_that_stops_on_a_part_not_converted_is_not_called_open() {
    let opened = |path: &str, stops: bool| {
        let mut route = route("GET", path, "no attribute restricts it".into());
        route.open = true;
        route.reach = stops.then(|| conv_core::model::Reach {
            stops: vec![vec!["list".into(), "Repo.All".into()]],
            more: 0,
            unknown: Vec::new(),
        });
        route
    };
    let mut report = empty();
    report.sharing = Some(Default::default());
    report.routes = vec![opened("/real", false), opened("/half", true)];
    let text = report::markdown(&report);
    let (before, after) = text.split_once("## Answer 501 on a part").expect(&text);
    let listed = before.split_once("## Open routes").expect(&text).1;
    assert!(listed.contains("- `GET /real`"), "{text}");
    assert!(!listed.contains("- `GET /half`"), "{text}");
    // Still shown, with the part and that no login check stands before it.
    assert!(after.contains("- `GET /half`"), "{text}");
    assert!(after.contains("`Repo.All`"), "{text}");
    assert!(after.contains("without a login check"), "{text}");
    assert!(
        text.contains("Open routes that run converted code: 1"),
        "{text}"
    );
    assert!(text.contains("Compare the 1 open route(s)"), "{text}");
    let line = report::sharing_line(&report).unwrap();
    assert!(
        line.contains("1 open route(s), 1 stopping on a part"),
        "{line}"
    );

    // Nothing answers: it is not said that no code of such a route runs.
    report.routes.remove(0);
    let text = report::markdown(&report);
    assert!(
        text.contains("None: no route answers with real code without a login check"),
        "{text}"
    );
    assert!(text.contains("Database migrations are not run"), "{text}");
    assert!(report::sharing_line(&report).is_some());
}

/// Row 2914: with login converted the report says how to run the app and names
/// each setting it needs, with what happens without it. Never a value.
#[test]
fn the_settings_the_login_needs_are_named_in_before_you_share() {
    let mut report = empty();
    report.sharing = Some(conv_core::model::Sharing {
        settings: vec![conv_core::model::Setting {
            name: "Jwt:SigningKey".into(),
            what: "the key that signs tokens".into(),
            missing: "the program stops at start".into(),
        }],
        ..Default::default()
    });
    let text = report::markdown(&report);
    let at = text.find("## Before you share this app").expect(&text);
    for said in [
        "### Settings the login needs",
        "`Jwt:SigningKey` (environment variable `Jwt__SigningKey`)",
        "the key that signs tokens",
        "Without it: the program stops at start",
        "cargo run --release",
        "gives out no token",
    ] {
        assert!(text[at..].contains(said), "{said}: {text}");
    }
    report.sharing = Some(Default::default());
    assert!(!report::markdown(&report).contains("Settings the login needs"));
}

/// Row 3018: who may change data was carried over, not proven. Each address
/// that writes is listed to be checked before the app is shared.
#[test]
fn every_open_write_is_listed_to_be_checked_before_you_share() {
    let mut report = empty();
    let open = |verb: &str, path: &str| RouteAccess {
        open: true,
        ..route(verb, path, report::TOKEN_CHECKED.to_owned())
    };
    report.routes = vec![
        open("GET", "/a"),
        open("DELETE", "/a/{id}"),
        open("POST", "/b"),
        route("PUT", "/c", "closed".to_owned()),
    ];
    report.sharing = Some(Default::default());
    let text = report::markdown(&report);
    let at = text.find("### Check these before you share").expect(&text);
    let end = at + text[at..].find("### Open routes").expect(&text);
    let list = &text[at..end];
    for said in [
        "carried over from the source, not proven",
        "`DELETE /a/{id}`",
        "`POST /b`",
    ] {
        assert!(list.contains(said), "{said}: {list}");
    }
    assert!(
        !list.contains("`GET /a`") && !list.contains("`PUT /c`"),
        "{list}"
    );
    assert!(!text.contains("ownership is proven"), "{text}");
    let line = report::sharing_line(&report).unwrap();
    assert!(
        line.contains("2 open write(s), who may do them not proven"),
        "{line}"
    );
    report.routes.retain(|r| r.verb == "GET");
    assert!(!report::markdown(&report).contains("Check these before you share"));
}
