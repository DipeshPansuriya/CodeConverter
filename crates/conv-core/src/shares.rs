//! The numbers a person reads: how many addresses answer, how much of the API
//! code is done, and what is still waited for. One place, so that the terminal,
//! `REPORT.md` and the window say the same.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::model::{
    AroundState, CheckOutcome, Code, FunctionResult, Group, Report, RouteAccess, Status, SymbolId,
};
use crate::report::{self, is_declaration, is_registered};

/// Functions by how far they are.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Three {
    pub converted: usize,
    pub needs_review: usize,
    pub manual: usize,
}

impl Three {
    pub fn total(&self) -> usize {
        self.converted + self.needs_review + self.manual
    }
}

/// The three groups. Together they are the old total: converted, written and
/// left. Declarations and "not needed" stay apart from all of it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Shares {
    pub api: Three,
    pub not_api: Three,
    pub taken_over: usize,
}

impl Shares {
    pub fn total(&self) -> usize {
        self.api.total() + self.not_api.total() + self.taken_over
    }
}

/// Which group each function that is not API code is in.
fn apart(report: &Report) -> BTreeMap<&SymbolId, Group> {
    report.apart.iter().map(|a| (&a.symbol, a.group)).collect()
}

/// The group of one function; `None`: it is API code.
fn group(apart: &BTreeMap<&SymbolId, Group>, function: &FunctionResult) -> Option<Group> {
    let group = apart.get(&function.symbol).copied()?;
    // Written code is counted where it was written.
    (group == Group::NotApi || function.status == Status::Manual).then_some(group)
}

/// The functions that count: with a body, and needed.
fn counted(report: &Report) -> impl Iterator<Item = &FunctionResult> {
    report
        .files
        .iter()
        .flat_map(|f| &f.functions)
        .filter(|f| f.status != Status::NotNeeded && !is_declaration(f))
}

/// Whether this function is API code, and so is what a person has left to do.
pub fn is_api(report: &Report) -> impl Fn(&FunctionResult) -> bool {
    let apart = apart(report);
    move |function| group(&apart, function).is_none()
}

pub fn shares(report: &Report) -> Shares {
    let apart = apart(report);
    let mut shares = Shares::default();
    for function in counted(report) {
        let three = match group(&apart, function) {
            Some(Group::TakenOver) => {
                shares.taken_over += 1;
                continue;
            }
            Some(Group::NotApi) => &mut shares.not_api,
            None => &mut shares.api,
        };
        match function.status {
            Status::Converted => three.converted += 1,
            Status::NeedsReview => three.needs_review += 1,
            _ => three.manual += 1,
        }
    }
    shares
}

/// The addresses of the old app and how many the new one answers.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Addresses {
    pub found: usize,
    /// With real code all the way, in a project that builds.
    pub answering: usize,
    /// Added by a call of the framework, not written one by one, and not
    /// converted: in neither number above.
    pub added_by_framework: usize,
}

pub fn addresses(report: &Report) -> Addresses {
    let passed = report.check == Some(CheckOutcome::Passed);
    let routes = || report.routes.iter().filter(|r| !r.verb.is_empty());
    let framework = |r: &&RouteAccess| {
        // `POST /api/..` kept under an empty verb; a middleware is not one.
        r.verb.is_empty() && !r.open && is_registered(r) && r.path.contains(" /")
    };
    Addresses {
        found: routes().count(),
        answering: routes()
            .filter(|r| passed && r.open && r.reach.is_none())
            .count(),
        added_by_framework: report.routes.iter().filter(framework).count(),
    }
}

/// One thing an address waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    /// What several routes and functions can share.
    pub title: String,
    /// The same with its name and why, for one address.
    pub what: String,
}

/// Everything that is known to block one address.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Waits {
    pub blockers: Vec<Blocker>,
    /// The converter does not look further into a part it did not convert.
    pub more: bool,
}

const HANDLER: &str = "the code that answers is not converted";

/// The title of a code, the same for a function and for an address.
fn code_title(code: &str) -> String {
    match code {
        "BE-X013" => HANDLER.to_owned(),
        _ => report::meaning(code).unwrap_or("see REPORT.md").to_owned(),
    }
}

/// The title of a part that stands around a request.
fn part_title(kind: &str) -> String {
    match kind {
        "walk of the code" => HANDLER.to_owned(),
        "middleware" => code_title("BE-X004"),
        kind => format!("the {kind} is not converted"),
    }
}

pub fn waits(route: &RouteAccess) -> Waits {
    let mut blockers = Vec::new();
    let stops = route.reach.as_ref().map_or(&[][..], |r| &r.stops);
    if route.open && stops.is_empty() {
        return Waits::default();
    }
    for part in route
        .around
        .iter()
        .filter(|a| a.state != AroundState::Converted)
    {
        blockers.push(Blocker {
            title: part_title(&part.kind),
            what: format!("{} `{}`: {}", part.kind, part.name, part.why),
        });
    }
    let why = route.why.as_str();
    let handler = why == report::UNCONVERTED || why.starts_with("a route mapping");
    if !is_registered(route) {
        blockers.push(Blocker {
            title: "the address is not in the new app".to_owned(),
            what: why.to_owned(),
        });
    } else if handler {
        blockers.push(Blocker {
            title: HANDLER.to_owned(),
            what: HANDLER.to_owned(),
        });
    } else if !route.open && !why.starts_with("on its way: ") {
        // What is on the way is in the list above, part by part.
        let title = if why.contains("restrict") || why.contains("BE-X010") {
            code_title("BE-X010")
        } else {
            report::plain_reason(why)
        };
        blockers.push(Blocker {
            title,
            what: report::plain_reason(why),
        });
    } else if !route.open && blockers.is_empty() {
        blockers.push(Blocker {
            title: HANDLER.to_owned(),
            what: why.to_owned(),
        });
    }
    for path in stops {
        if let Some(part) = path.last() {
            blockers.push(Blocker {
                title: "it calls a part that is not converted".to_owned(),
                what: format!("it calls `{part}`, which is not converted"),
            });
        }
    }
    Waits {
        blockers,
        more: true,
    }
}

/// One reason, and how much waits for it.
#[derive(Debug, PartialEq, Eq)]
pub struct Cause {
    pub title: String,
    /// Functions of the API code, left or written with a reason.
    pub functions: usize,
    /// Addresses.
    pub routes: usize,
}

/// Every reason, the one most wait for first.
pub fn causes(report: &Report) -> Vec<Cause> {
    let mut found: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let api = is_api(report);
    for function in counted(report).filter(|f| f.status != Status::Converted && api(f)) {
        let titles: BTreeSet<String> = function
            .codes
            .iter()
            .filter(|c| c.0.starts_with("BE-X"))
            .map(|c: &Code| code_title(&c.0))
            .collect();
        for title in titles {
            found.entry(title).or_default().0 += 1;
        }
    }
    for route in report.routes.iter().filter(|r| !r.verb.is_empty()) {
        let titles: BTreeSet<String> = waits(route).blockers.into_iter().map(|b| b.title).collect();
        for title in titles {
            found.entry(title).or_default().1 += 1;
        }
    }
    let mut causes: Vec<Cause> = found
        .into_iter()
        .map(|(title, (functions, routes))| Cause {
            title,
            functions,
            routes,
        })
        .collect();
    causes
        .sort_by(|a, b| (b.routes, b.functions, &a.title).cmp(&(a.routes, a.functions, &b.title)));
    causes
}

/// The numbers in plain words, the same in every place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plain {
    pub addresses: String,
    pub api: String,
    /// The groups that are not API code, one line each with why; none: empty.
    pub apart: Vec<String>,
    /// At most three, in order.
    pub next: Vec<String>,
}

pub const NEXT: &str = "What to do next";

impl Plain {
    /// As the terminal and `REPORT.md` write it, one line each.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![self.addresses.clone(), self.api.clone()];
        lines.extend(self.apart.iter().cloned());
        lines.push(format!("{NEXT}:"));
        let steps = self.next.iter().enumerate();
        lines.extend(steps.map(|(i, step)| format!("{}. {step}", i + 1)));
        lines
    }
}

/// The numbers in plain words: addresses, then API code, then the rest, then
/// what to do next.
pub fn plain(report: &Report) -> Plain {
    let at = addresses(report);
    let s = shares(report);
    let mut first = if at.found == 0 {
        "No address of your API was read.".to_owned()
    } else {
        format!(
            "{} of {} addresses of your API {}.",
            at.answering,
            at.found,
            if at.answering == 1 {
                "answers"
            } else {
                "answer"
            }
        )
    };
    if at.added_by_framework > 0 {
        let verb = if at.added_by_framework == 1 {
            "does"
        } else {
            "do"
        };
        first.push_str(&format!(
            " {} more, added by the framework, {verb} not answer either.",
            at.added_by_framework
        ));
    }
    let api = format!(
        "Your API code: Converted {}, Please check {}, Left for you {}.",
        s.api.converted, s.api.needs_review, s.api.manual
    );
    let mut apart = Vec::new();
    if s.not_api.total() > 0 {
        apart.push(format!(
            "Not part of an API: {}. These are web pages, browser screens, tests and developer \
             helpers, so they are not counted above.",
            s.not_api.total()
        ));
    }
    if s.taken_over > 0 {
        apart.push(format!(
            "Taken over by the new app: {}. This is set-up the new app does by itself, so there \
             is nothing to write.",
            s.taken_over
        ));
    }
    Plain {
        addresses: first,
        api,
        apart,
        next: next_steps(report),
    }
}

/// What to do next: at most three short steps.
fn next_steps(report: &Report) -> Vec<String> {
    let at = addresses(report);
    let api = shares(report).api;
    let parts = |n: usize| if n == 1 { "part" } else { "parts" };
    let mut next = Vec::new();
    if report.check != Some(CheckOutcome::Passed) {
        next.push("Get the new project to build: the report says why it did not.".to_owned());
    }
    let waiting = at.found.saturating_sub(at.answering);
    if at.answering > 0 {
        let s = if at.answering == 1 { "" } else { "es" };
        let mut step = format!(
            "Compare the {} working address{s} with your old app.",
            at.answering
        );
        if waiting > 0 {
            let _ = write!(step, " Keep the old app for the other {waiting}.");
        }
        next.push(step);
    } else if waiting > 0 {
        next.push(format!(
            "Keep using your old app: {waiting} of its addresses do not work yet."
        ));
    }
    let (left, check) = (api.manual, api.needs_review);
    let finish = match (left, check) {
        (0, 0) => None,
        (0, _) => Some(format!(
            "Check the {check} {} marked Please check.",
            parts(check)
        )),
        (_, 0) => Some(format!("Finish the {left} {} left for you.", parts(left))),
        _ => Some(format!(
            "Finish the {left} {} left for you, and check the {check} marked Please check.",
            parts(left)
        )),
    };
    next.extend(finish);
    if next.is_empty() {
        next.push("Test the new app against the old one.".to_owned());
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Apart, Around, FileResult};

    fn function(name: &str, status: Status, code: &str) -> FunctionResult {
        let symbol = SymbolId::new("A.cs", name, 1);
        let mut f = FunctionResult::stubbed(symbol, "A.cs", "a.rs");
        f.status = status;
        f.codes = vec![Code::new(code)];
        f
    }

    fn route(verb: &str, open: bool, why: &str, around: &[(&str, &str)]) -> RouteAccess {
        RouteAccess {
            verb: verb.into(),
            path: "/a".into(),
            file: "A.cs".into(),
            line: 1,
            open,
            why: why.into(),
            reach: None,
            around: around
                .iter()
                .map(|(kind, name)| Around {
                    kind: (*kind).into(),
                    name: (*name).into(),
                    state: AroundState::NotConverted,
                    why: "not followed".into(),
                })
                .collect(),
        }
    }

    fn apart(name: &str, group: Group) -> Apart {
        Apart {
            symbol: SymbolId::new("A.cs", name, 1),
            group,
            why: "proof".into(),
        }
    }

    fn report() -> Report {
        let functions = vec![
            function("A.Done", Status::Converted, "BE-R001"),
            function("A.Left", Status::Manual, "BE-X007"),
            function("Page.OnGet", Status::Converted, "BE-R001"),
            function("Page.OnPost", Status::Manual, "BE-X008"),
            function("Setup.Add", Status::Manual, "BE-X003"),
            function("Setup.Written", Status::Converted, "BE-R001"),
            function("Kept.Gone", Status::NotNeeded, "BE-R001"),
        ];
        Report {
            tool_version: "1".into(),
            converter: "backend-csharp".into(),
            failed: false,
            files: vec![FileResult {
                path: "A.cs".into(),
                outputs: vec!["a.rs".into()],
                status: Status::Manual,
                checked: true,
                functions,
                diagnostics: Vec::new(),
            }],
            skipped: Vec::new(),
            diagnostics: Vec::new(),
            excluded: Vec::new(),
            check: Some(CheckOutcome::Passed),
            check_reason: None,
            check_rounds: None,
            routes: vec![
                route("GET", true, "no attribute restricts", &[]),
                route(
                    "POST",
                    false,
                    "a route mapping: registered, answers 501 (BE-X013)",
                    &[("middleware", "UseHsts"), ("save hook", "Audit")],
                ),
                RouteAccess {
                    path: "POST /b".into(),
                    ..route(
                        "",
                        false,
                        "a route mapping: registered, answers 501 (BE-X013)",
                        &[],
                    )
                },
            ],
            read_outside: Vec::new(),
            kept: Vec::new(),
            llm_calls: None,
            llm_cached: None,
            sharing: None,
            packages: Vec::new(),
            apart: vec![
                apart("Page.OnGet", Group::NotApi),
                apart("Page.OnPost", Group::NotApi),
                apart("Setup.Add", Group::TakenOver),
                // Written code is counted where it was written.
                apart("Setup.Written", Group::TakenOver),
            ],
        }
    }

    #[test]
    fn the_groups_add_up_to_the_old_total() {
        let report = report();
        let shares = shares(&report);
        let three = |converted, needs_review, manual| Three {
            converted,
            needs_review,
            manual,
        };
        assert_eq!(shares.api, three(2, 0, 1));
        assert_eq!(shares.not_api, three(1, 0, 1));
        assert_eq!(shares.taken_over, 1);
        let old = crate::report::counts(&report);
        assert_eq!(
            shares.total(),
            old.converted + old.needs_review + old.manual
        );
    }

    #[test]
    fn a_route_lists_everything_that_blocks_it() {
        let report = report();
        let waits = waits(&report.routes[1]);
        let said: Vec<&str> = waits.blockers.iter().map(|b| b.what.as_str()).collect();
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(said[0].contains("UseHsts"), "{said:?}");
        assert!(said[1].contains("Audit"), "{said:?}");
        assert!(said[2].contains("code that answers"), "{said:?}");
        assert!(waits.more);
        assert!(super::waits(&report.routes[0]).blockers.is_empty());
    }

    #[test]
    fn causes_count_functions_and_routes_that_wait() {
        let found = causes(&report());
        let of = |title: &str| {
            let cause = found.iter().find(|c| c.title.contains(title));
            cause.map(|c| (c.functions, c.routes))
        };
        assert_eq!(of("no conversion rule"), Some((1, 0)));
        assert_eq!(of("save hook"), Some((0, 1)));
        assert_eq!(of("code that answers"), Some((0, 1)));
        // Not part of the API, or taken over: no API code waits for it.
        assert_eq!(of("no Rust match"), None);
        assert_eq!(of("service container"), None);
    }

    #[test]
    fn plain_words_give_addresses_first_then_code_then_what_to_do() {
        let said = plain(&report());
        assert!(
            said.addresses
                .starts_with("1 of 2 addresses of your API answers"),
            "{said:?}"
        );
        assert!(said.addresses.contains("1 more"), "{said:?}");
        assert_eq!(
            said.api,
            "Your API code: Converted 2, Please check 0, Left for you 1."
        );
        assert!(
            said.apart[0].starts_with("Not part of an API: 2."),
            "{said:?}"
        );
        assert!(
            said.apart[1].starts_with("Taken over by the new app: 1."),
            "{said:?}"
        );
        assert_eq!(
            said.next,
            [
                "Compare the 1 working address with your old app. Keep the old app for the other 1.",
                "Finish the 1 part left for you.",
            ]
        );
    }

    #[test]
    fn there_are_at_most_three_next_steps_and_an_empty_group_is_not_said() {
        let mut report = report();
        report.check = Some(CheckOutcome::Failed);
        report.apart.clear();
        let said = plain(&report);
        assert_eq!(said.next.len(), 3, "{said:?}");
        assert!(said.next[0].contains("build"), "{said:?}");
        assert!(said.apart.is_empty(), "{said:?}");
    }

    #[test]
    fn report_md_says_the_same_numbers_and_what_each_address_waits_for() {
        let report = report();
        let text = crate::report::markdown(&report);
        for line in plain(&report).lines() {
            assert!(text.contains(&line), "{line}\n{text}");
        }
        let waits = text.find("## What each address waits for").expect(&text);
        let waits = &text[waits..];
        for part in ["UseHsts", "Audit", "code that answers", "More may follow"] {
            assert!(waits.contains(part), "{part}\n{waits}");
        }
        assert!(
            text.contains("`the save hook is not converted`: 1 address"),
            "{text}"
        );
        assert!(text.contains("(not part of an API)"), "{text}");
        let taken = text.find("## Taken over by the new app").expect(&text);
        assert!(text[taken..].contains("`Setup.Add`"), "{text}");
    }
}
