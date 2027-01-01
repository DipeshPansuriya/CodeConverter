//! `REPORT.md`, made from a [`Report`] for the person who asked for the
//! conversion.
//!
//! Every text that can come from the source (paths, names, messages) goes into
//! a code span, on one line, so it cannot add Markdown, links or HTML.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::account::{Account, WrittenBy};
use crate::model::{
    AroundState, BEFORE_SHARING, CheckOutcome, Diagnostic, FileResult, FunctionResult, Group,
    PackageFate, Reach, Report, RouteAccess, Setting, Severity, Sharing, Skipped, Status, SymbolId,
    WrittenSecret,
};
use crate::shares;

/// How many functions ended in each state.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub converted: usize,
    pub needs_review: usize,
    pub manual: usize,
    /// Reclassified, not converted: apart from every count above.
    pub not_needed: usize,
    /// Without a body (an interface member): apart from every count above.
    pub declarations: usize,
    /// Of the converted, review and manual ones: the build did not run on them, or did not pass.
    pub not_checked: usize,
    /// Of the converted and review ones: they can reach a part that is not
    /// converted, so they do not count as working.
    pub stops: usize,
    /// And those for which it cannot be told.
    pub untold: usize,
}

/// The symbol modifier of a method without a body, and the code its result
/// then carries.
pub const NO_BODY: &str = "no-body";
pub const DECLARATION: &str = "BE-D001";

pub fn is_declaration(function: &FunctionResult) -> bool {
    function.codes.iter().any(|c| c.0 == DECLARATION)
}

/// What a function counts as: `declaration`, else its status.
pub fn state(function: &FunctionResult) -> &'static str {
    if is_declaration(function) {
        return "declaration";
    }
    match function.status {
        Status::NotNeeded => "not_needed",
        Status::Converted => "converted",
        Status::NeedsReview => "needs_review",
        Status::Manual => "manual",
    }
}

impl Counts {
    /// The totals as every place that gives them writes them.
    pub fn sentence(&self) -> String {
        let mut said = format!(
            "Converted {}, Please check {}, Left for you {}. Declarations without a body: {}. \
             Not needed: {}.",
            self.converted, self.needs_review, self.manual, self.declarations, self.not_needed
        );
        if let Some(stopping) = self.stopping() {
            said.push(' ');
            said.push_str(&stopping);
        }
        said
    }

    /// What the totals by status do not say: a status is of a function's own
    /// body, not of what it calls. `None`: nothing stops.
    pub fn stopping(&self) -> Option<String> {
        if self.stops == 0 && self.untold == 0 {
            return None;
        }
        let mut said = format!(
            "{} converted or need-review function(s) stop at run time on a part that is not \
             converted: they do not count as working.",
            self.stops
        );
        if self.untold > 0 {
            let _ = write!(said, " For {} more it cannot be told.", self.untold);
        }
        Some(said)
    }

    /// The counts of a progress event; `None` before a run has them.
    pub fn of_event(counts: &BTreeMap<String, u64>) -> Option<Self> {
        let get = |name: &str| counts.get(name).map(|n| usize::try_from(*n).unwrap_or(0));
        Some(Self {
            converted: get("converted")?,
            needs_review: get("needs_review")?,
            manual: get("manual")?,
            not_needed: get("not_needed")?,
            declarations: get("declarations")?,
            not_checked: get("not_checked")?,
            // A run of an earlier version did not count these.
            stops: get("stops").unwrap_or(0),
            untold: get("untold").unwrap_or(0),
        })
    }
}

/// What a function with a body in the output can run into.
fn stopping(function: &FunctionResult) -> Option<&Reach> {
    let written = matches!(function.status, Status::Converted | Status::NeedsReview);
    function
        .reach
        .as_ref()
        .filter(|_| written && !is_declaration(function))
}

/// `reach` in plain words, one line for each thing.
fn reach_lines(reach: &Reach) -> Vec<String> {
    let mut lines = Vec::new();
    for path in &reach.stops {
        let Some((stub, before)) = path.split_last() else {
            continue;
        };
        if before.is_empty() {
            lines.push("stops at run time: a part of it is not converted yet".into());
            continue;
        }
        let mut line = format!(
            "stops at run time when it calls {}, which is not converted yet",
            quote(stub)
        );
        if before.len() > 1 {
            let way: Vec<String> = path.iter().map(|n| quote(n)).collect();
            let _ = write!(line, " ({})", way.join(" -> "));
        }
        lines.push(line);
    }
    if reach.more > 0 {
        lines.push(format!(
            "and {} more part(s) that are not converted",
            reach.more
        ));
    }
    for call in &reach.unknown {
        lines.push(format!(
            "cannot tell whether it stops at run time: the call {} could not be resolved",
            quote(call)
        ));
    }
    lines
}

pub fn counts(report: &Report) -> Counts {
    let mut counts = Counts::default();
    for function in report.files.iter().flat_map(|f| &f.functions) {
        if is_declaration(function) {
            counts.declarations += 1;
            continue;
        }
        match function.status {
            Status::Converted => counts.converted += 1,
            Status::NeedsReview => counts.needs_review += 1,
            Status::Manual => counts.manual += 1,
            Status::NotNeeded => counts.not_needed += 1,
        }
        let needed = function.status != Status::NotNeeded;
        counts.not_checked += usize::from(needed && !function.checked);
        if let Some(reach) = stopping(function) {
            if reach.stops.is_empty() {
                counts.untold += 1;
            } else {
                counts.stops += 1;
            }
        }
    }
    counts
}

/// The differences of behaviour that hold for the whole project (rule book
/// section 1): listed once, they colour nothing.
pub fn is_project_wide(code: &str) -> bool {
    matches!(code.split_once('-'), Some((_, "W002" | "W003" | "W004")))
}

/// What a code means, in plain words.
pub(crate) fn meaning(code: &str) -> Option<&'static str> {
    Some(match code {
        "BE-W001" => "the name changed",
        "BE-W002" => {
            "Incoming JSON is read more strictly: property names are case-sensitive and a number \
             in quotes is refused"
        }
        "BE-W003" => "Error responses hold only a title and a status",
        "BE-W004" => {
            "Web addresses match as written or all in lower case only, and a trailing / gives \
             \"not found\""
        }
        "BE-W005" => "an object is copied where C# shares one",
        "BE-W006" => "an error status is used where C# may answer 500",
        "BE-W007" => "dates and times can behave differently",
        "BE-W008" => "the order of dictionary and set entries is not kept",
        "BE-W009" => "text comparing, casing, sorting or formatting can differ",
        "BE-W010" => "rounding of numbers can differ",
        "BE-W011" => "cancelling or waiting works differently",
        "BE-W012" => "an unknown enum value is refused",
        "BE-W013" => "an empty value is used where C# has null",
        "BE-W014" => "a read-only property became writable",
        "BE-W015" => "nothing calls Dispose by itself",
        "BE-W016" => "the Location header is a relative address",
        "BE-W017" => "a missing value stops the request at another line",
        "BE-W018" => "members of the base class were copied",
        "BE-W019" => "shared data is behind a lock",
        "BE-W022" => "validation messages are the English ones of the library",
        "BE-W023" => {
            "rows saved together may come back in another order than before when PostgreSQL is \
             asked for them without an order; the old and new app running at the same time can deadlock on \
             PostgreSQL when both delete such rows, and one save then fails with nothing half saved"
        }
        "BE-W024" => {
            "a page of rows is asked without an order, as the old code did: which rows stand on it \
             is the database's choice"
        }
        "BE-W020" => "a method hands out the stored object itself",
        "BE-X001" => "the body was not converted",
        "BE-X002" => "database code is not converted yet",
        "BE-X003" => "it needs the service container, which is not converted yet",
        "BE-X004" => "middleware is not converted yet",
        "BE-X005" => "configuration is not converted yet",
        "BE-X006" => "virtual and override members are not converted yet",
        "BE-X007" => "there is no conversion rule for this yet",
        "BE-X008" => "it uses a type with no Rust match",
        "BE-X009" => "the web route cannot be expressed, so it does not answer as before",
        "BE-X010" => "access control is not converted, so the route stays closed",
        "BE-X011" => "input validation is not converted: input is not validated",
        "BE-X012" => "custom JSON settings are not converted",
        "BE-X013" => "the route is registered but answers \"not implemented\"",
        "BE-X014" => "a start-up statement was not converted",
        "BE-X015" => "it is in a conditional block that was not converted",
        "BE-X016" => "the code made for it failed the safety check",
        _ => return None,
    })
}

/// Longest text taken into one code span.
const SPAN: usize = 300;

/// `text` as a code span: one line, no backtick, no invisible characters.
fn quote(text: &str) -> String {
    let mut clean: String = text
        .chars()
        .map(|c| match c {
            '`' => '\'',
            // Controls, and the marks that reorder or hide text on screen.
            c if c.is_control() => ' ',
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
            c => c,
        })
        .take(SPAN + 1)
        .collect();
    if clean.chars().count() > SPAN {
        clean = clean.chars().take(SPAN).chain("...".chars()).collect();
    }
    if clean.trim().is_empty() {
        clean = "?".into();
    }
    format!("`{clean}`")
}

/// `Type.Name` of a symbol, with the overload number from the second on.
fn name(symbol: &SymbolId) -> String {
    let full = symbol.0.rsplit_once('#').map_or(&*symbol.0, |(_, n)| n);
    let full = full.rsplit_once('~').map_or(full, |(n, _)| n);
    match symbol.ordinal() {
        1 => quote(full),
        n => format!("{} (overload {n})", quote(full)),
    }
}

fn headline(report: &Report, counts: &Counts) -> String {
    let attention = counts.needs_review + counts.manual;
    match report.check {
        Some(CheckOutcome::Cancelled) => {
            "The run was cancelled. The output is not finished.".into()
        }
        Some(CheckOutcome::Failed) => "The converted project does not build.".into(),
        Some(CheckOutcome::NotRun) | None => {
            "Converted, but not checked: the build did not run.".into()
        }
        Some(CheckOutcome::Passed) if report.exit_code() == 0 && counts.not_needed > 0 => {
            format!(
                "Everything that is needed was converted and the project compiles. {} function(s) \
                 are not needed and were not converted.",
                counts.not_needed
            )
        }
        Some(CheckOutcome::Passed) if report.exit_code() == 0 => {
            "Everything was converted and the project compiles.".into()
        }
        Some(CheckOutcome::Passed) if attention == 0 => {
            "The project compiles, but something needs your attention.".into()
        }
        Some(CheckOutcome::Passed) => {
            format!("The project compiles. {attention} function(s) need your attention.")
        }
    }
}

fn why(function: &FunctionResult, file: &FileResult) -> Vec<String> {
    let mut reasons = stopping(function).map(reach_lines).unwrap_or_default();
    if function.account.as_ref().is_some_and(|a| a.corrected) {
        reasons.push("the drift check flagged the first reply; this body is from a retry".into());
    }
    if let Some(model) = &function.llm_model {
        reasons.push(format!(
            "written by the local model {}: read it before you trust it",
            quote(model)
        ));
    }
    let mut seen = BTreeSet::new();
    let mut coded = BTreeSet::new();
    for d in file
        .diagnostics
        .iter()
        .filter(|d| d.symbol.as_ref() == Some(&function.symbol) && d.severity > Severity::Info)
    {
        if seen.insert(&d.message) {
            reasons.push(quote(&d.message));
        }
        coded.extend(d.code.as_ref());
    }
    for code in &function.codes {
        if let Some(text) = meaning(&code.0)
            && code.severity() > Severity::Info
            && !coded.contains(code)
        {
            reasons.push(format!("{text} ({})", quote(&code.0)));
        }
    }
    if reasons.is_empty() && function.status == Status::Manual {
        reasons.push("no rule converts this body and no model reply was used".into());
    }
    reasons
}

/// How `why` of a route starts when it is not in the new app.
pub const NOT_READ: &str = "this route could not be read";
pub const NOT_CONVERTED: &str = "found, not converted";

/// `why` of a route with no guard whose code is not converted: it is not open
/// in any useful sense, and it is not closed by a rule.
pub const UNCONVERTED: &str = "no guard found, answers 501 until converted";

/// Said first when the new app has no route at all.
pub const NO_ROUTE: &str = "No route is registered: the new app answers \"not found\" to every web \
                            request.";

/// Whether this entry of `routes` is in the new app.
pub fn is_registered(route: &RouteAccess) -> bool {
    !route.why.starts_with(NOT_READ) && !route.why.starts_with(NOT_CONVERTED)
}

/// How many routes of the original were read: registered or not. What is
/// named without a verb (framework routes, pages) is not counted.
pub fn routes_found(report: &Report) -> usize {
    report.routes.iter().filter(|r| !r.verb.is_empty()).count()
}

/// Whether the report is of a web backend that has none.
pub fn no_route(report: &Report) -> bool {
    report.converter.starts_with("backend-") && !report.routes.iter().any(is_registered)
}

/// The routes that could not be read, and the heading for them.
pub fn not_read(report: &Report) -> (String, Vec<&RouteAccess>) {
    let found: Vec<_> = report
        .routes
        .iter()
        .filter(|r| r.why.starts_with(NOT_READ))
        .collect();
    let s = if found.len() == 1 { "" } else { "s" };
    let title = format!(
        "{} route{s} could not be read and are not registered",
        found.len()
    );
    (title, found)
}

/// What was found and is not converted.
pub fn not_converted(report: &Report) -> Vec<&RouteAccess> {
    report
        .routes
        .iter()
        .filter(|r| r.why.starts_with(NOT_CONVERTED))
        .collect()
}

/// The routes with no guard that run no converted code.
pub fn unconverted(report: &Report) -> Vec<&RouteAccess> {
    let all = report.routes.iter();
    all.filter(|r| r.why == UNCONVERTED).collect()
}

/// `why` of an open route that checks a token before the action.
pub const TOKEN_CHECKED: &str = "the token is checked before the action, as `[Authorize]` asks";

/// The heading of the list a reader checks first.
pub const OPEN_ROUTES: &str = "Open routes: check these against the original";

/// Whether a request to an open route runs into a part that is not converted,
/// and so can answer 501.
pub fn stops_part_way(route: &RouteAccess) -> bool {
    route.open && route.reach.as_ref().is_some_and(|r| !r.stops.is_empty())
}

/// Whether an address is called open: it answers with real code.
pub fn opens(route: &RouteAccess) -> bool {
    route.open && !stops_part_way(route)
}

/// The routes that are not called open because they stop part way.
pub fn stopping_routes(report: &Report) -> Vec<&RouteAccess> {
    let all = report.routes.iter();
    all.filter(|r| stops_part_way(r)).collect()
}

/// Heading of that list, in `REPORT.md` and the terminal.
pub const STOPPING: &str = "Answer 501 on a part not converted";

/// Said with it: code before the part still runs.
pub const STOPPING_SAID: &str = "These are not counted as open. Code that stands before the part \
                                 not converted can still run, so check them too.";

/// Said of each route of that list.
pub fn login_of(route: &RouteAccess) -> &'static str {
    if route.why == TOKEN_CHECKED {
        "after a token check"
    } else {
        "without a login check"
    }
}

/// How many routes are closed, and the most frequent reason with its count.
pub fn closed_routes(report: &Report) -> (usize, Option<(&str, usize)>) {
    let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
    let closed = |r: &&RouteAccess| !r.open && is_registered(r) && r.why != UNCONVERTED;
    for route in report.routes.iter().filter(closed) {
        *reasons.entry(&route.why).or_default() += 1;
    }
    let main = reasons.iter().max_by_key(|(_, n)| **n);
    (reasons.values().sum(), main.map(|(why, n)| (*why, *n)))
}

/// What a request to each route of the original gets, in one line that adds
/// up. Real code runs only behind an open route.
pub fn answering(report: &Report) -> String {
    const NONE: &str = "The new app answers no request yet";
    let found = routes_found(report);
    if found == 0 {
        return format!("{NONE}: no route was read.");
    }
    let routes = || report.routes.iter().filter(|r| !r.verb.is_empty());
    let open = routes().filter(|r| r.open).count();
    let reaching = || routes().filter(|r| r.open).filter_map(|r| r.reach.as_ref());
    let stops = reaching().filter(|r| !r.stops.is_empty()).count();
    let untold = reaching().count() - stops;
    let working = open - stops - untold;
    let waiting = routes().filter(|r| r.why == UNCONVERTED).count();
    // Only what has a verb, as `found` does, so that the line adds up.
    let closed = routes()
        .filter(|r| !r.open && is_registered(r) && r.why != UNCONVERTED)
        .count();
    let mut gone: BTreeMap<&str, usize> = BTreeMap::new();
    for route in routes().filter(|r| !is_registered(r)) {
        let why = if route.why.starts_with(NOT_READ) {
            "could not be read"
        } else {
            let why = route.why.trim_start_matches(NOT_CONVERTED);
            why.trim_start_matches(": ")
                .split(';')
                .next()
                .unwrap_or(why)
        };
        *gone.entry(why).or_default() += 1;
    }
    let missing: usize = gone.values().sum();
    let mut reasons: Vec<(&str, usize)> = gone.into_iter().collect();
    reasons.sort_by_key(|(why, n)| (usize::MAX - n, *why));
    let reasons: Vec<String> = reasons
        .iter()
        .map(|(why, n)| format!("{n} {why}"))
        .collect();
    let why = if reasons.is_empty() {
        String::new()
    } else {
        format!(": {}", reasons.join(", "))
    };
    // What no passed build stands behind is not said to answer.
    let (before, verb) = match report.check {
        Some(CheckOutcome::Passed) if open == 0 => (format!("{NONE}. "), "answer"),
        Some(CheckOutcome::Passed) if working == 1 => (String::new(), "answers"),
        Some(CheckOutcome::Passed) => (String::new(), "answer"),
        Some(CheckOutcome::Failed) => (format!("{NONE}: it does not build. "), "would answer"),
        Some(CheckOutcome::Cancelled) => {
            (format!("{NONE}: the run was cancelled. "), "would answer")
        }
        Some(CheckOutcome::NotRun) | None => ("Not checked by a build. ".into(), "would answer"),
    };
    let mut part_way = String::new();
    if stops > 0 {
        let s = if stops == 1 { "stops" } else { "stop" };
        let _ = write!(part_way, "{stops} {s} part way on a part not converted, ");
    }
    if untold > 0 {
        let _ = write!(part_way, "{untold} may stop (cannot be told), ");
    }
    format!(
        "{before}Routes: {working} {verb} with real code, {part_way}{waiting} waiting (501), \
         {closed} closed (501), {missing} not there (404{why}), {found} in total."
    )
}

/// The last `BE-X` code a text names.
fn code_in(text: &str) -> Option<&str> {
    let at = text.rfind("BE-X")?;
    text.get(at..at + 7)
}

/// What to do about a code.
fn next_step(code: &str) -> &'static str {
    match code {
        "BE-X002" => "write the database calls by hand in the new project",
        "BE-X003" => "pass what the class needs by hand, in place of the service container",
        "BE-X006" => "write the class by hand, without virtual or override members",
        "BE-X008" => "choose a Rust type for it and write the code by hand",
        "BE-X009" => "give each action one address of its own, or write the route by hand",
        "BE-X010" => "write the access check and then the handler by hand",
        "BE-X013" => "write the handler by hand in src/conv_routes.rs",
        _ => "write that part by hand, from the C# beside it",
    }
}

/// Why a route is closed, for a person: in plain words, what to do, the code.
/// A text with no code of its own is kept as it is.
pub fn plain_reason(why: &str) -> String {
    let (text, code) = if let Some(detail) = why.strip_prefix("every route is closed: ") {
        let text = format!(
            "no route is opened, because it cannot be told that nothing restricts who calls: \
             {detail}"
        );
        (text, "BE-X010")
    } else if why.contains("may restrict who calls") {
        let text = "something on the action or its class may restrict who calls, and access \
                    control is not converted";
        (text.to_owned(), "BE-X010")
    } else {
        let Some(code) = code_in(why) else {
            return why.to_owned();
        };
        let text = match code {
            "BE-X009" => why.split(" (").next().unwrap_or(why),
            "BE-X013" => "the address is there, but its code is not converted",
            _ => meaning(code).unwrap_or(why),
        };
        (text.to_owned(), code)
    };
    format!("{text}. Next: {} ({code})", next_step(code))
}

/// The first page: the result, the main causes and what to do first.
fn in_short(out: &mut String, report: &Report, counts: &Counts) {
    let said = shares::plain(report);
    let _ = write!(
        out,
        "\n## In short\n\n**{}**\n\n{}\n\n{}\n\n{}\n\n{}\n",
        said.addresses,
        said.lines()[1..].join("\n\n"),
        answering(report),
        headline(report, counts),
        counts.sentence()
    );
    out.push_str("\n### Main causes\n\nHow much waits for each reason.\n\n");
    let causes = shares::causes(report);
    let (closed, why) = closed_routes(report);
    if let Some((why, count)) = why {
        let _ = writeln!(
            out,
            "- {count} of {closed} closed route(s): {}",
            quote(&plain_reason(why))
        );
    }
    for cause in causes.iter().take(MAIN_CAUSES) {
        let _ = writeln!(out, "- {}", cause_line(cause));
    }
    if why.is_none() && causes.is_empty() {
        out.push_str("None found.\n");
    }
    out.push_str("\n### What to do first\n\n");
    let mut steps = Vec::new();
    match report.check {
        Some(CheckOutcome::Passed) => {}
        _ => steps.push("Get the new project to build: see why it was not checked, below.".into()),
    }
    let open = report.routes.iter().filter(|r| opens(r)).count();
    if open > 0 {
        steps.push(format!(
            "Compare the {open} open route(s), listed below, with the original."
        ));
    }
    if let Some(code) = main_code(report) {
        let step = next_step(&code);
        steps.push(format!("For the largest cause ({}): {step}.", quote(&code)));
    }
    steps.push("Test the new app against the old one: no behaviour was compared.".into());
    for (at, step) in steps.iter().enumerate() {
        let _ = writeln!(out, "{}. {step}", at + 1);
    }
}

/// How many causes the first page names.
const MAIN_CAUSES: usize = 8;

/// One cause, with what waits for it.
pub fn cause_line(cause: &shares::Cause) -> String {
    let mut waiting = Vec::new();
    match cause.routes {
        0 => {}
        1 => waiting.push("1 address".to_owned()),
        n => waiting.push(format!("{n} addresses")),
    }
    match cause.functions {
        0 => {}
        1 => waiting.push("1 function".to_owned()),
        n => waiting.push(format!("{n} functions")),
    }
    format!("{}: {}", quote(&cause.title), waiting.join(", "))
}

/// The code most functions of the API code are left with.
fn main_code(report: &Report) -> Option<String> {
    let api = shares::is_api(report);
    let mut codes: BTreeMap<&str, usize> = BTreeMap::new();
    let left = report
        .files
        .iter()
        .flat_map(|f| &f.functions)
        .filter(|f| matches!(f.status, Status::Manual | Status::NeedsReview))
        .filter(|f| !is_declaration(f) && api(f));
    for function in left {
        for code in function.codes.iter().filter(|c| c.0.starts_with("BE-X")) {
            *codes.entry(&code.0).or_default() += 1;
        }
    }
    let most = codes
        .iter()
        .max_by_key(|(code, n)| (**n, std::cmp::Reverse(**code)));
    most.map(|(code, _)| (*code).to_owned())
}

/// Every address that does not answer, with everything known to block it.
/// Addresses with the same list share it.
fn waiting(out: &mut String, report: &Report) {
    let mut lists: Vec<(String, Vec<String>)> = Vec::new();
    for route in report.routes.iter().filter(|r| !r.verb.is_empty()) {
        let waits = shares::waits(route);
        if waits.blockers.is_empty() {
            continue;
        }
        let mut list = String::new();
        for blocker in &waits.blockers {
            let _ = writeln!(list, "- {}", quote(&blocker.what));
        }
        if waits.more {
            list.push_str(
                "- More may follow: the converter does not look further into a part it did not \
                 convert.\n",
            );
        }
        let name = quote(&format!("{} {}", route.verb, route.path));
        match lists.iter_mut().find(|(l, _)| *l == list) {
            Some((_, names)) => names.push(name),
            None => lists.push((list, vec![name])),
        }
    }
    if lists.is_empty() {
        return;
    }
    out.push_str("\n## What each address waits for\n");
    for (list, names) in lists {
        let _ = write!(out, "\n{}:\n\n{list}", names.join(", "));
    }
}

/// What the new program does by itself, so it is left for nobody.
fn taken_over(out: &mut String, report: &Report) {
    let left = report
        .files
        .iter()
        .flat_map(|f| &f.functions)
        .filter(|f| f.status == Status::Manual && !is_declaration(f));
    let found: Vec<(&SymbolId, &str)> = left
        .filter_map(|f| {
            let apart = report.apart.iter().find(|a| a.symbol == f.symbol)?;
            (apart.group == Group::TakenOver).then_some((&apart.symbol, apart.why.as_str()))
        })
        .collect();
    if found.is_empty() {
        return;
    }
    out.push_str("\n## Taken over by the new app\n\nNothing to write for these.\n\n");
    for (symbol, why) in found {
        let _ = writeln!(out, "- {}: {why}.", name(symbol));
    }
}

/// How many places a list of the section names; the rest is in `report.json`.
const LISTED: usize = 40;

/// What [`before_sharing`] has to say: secrets in `src/`, functions that
/// decide access, open routes, files not read. `None`: nothing of that.
fn to_share(report: &Report) -> Option<(&Sharing, usize)> {
    let sharing = report.sharing.as_ref()?;
    let open = report.routes.iter().filter(|r| opens(r)).count();
    let any = open > 0
        || !stopping_routes(report).is_empty()
        || !sharing.left_in_src.is_empty()
        || !sharing.handled.is_empty()
        || !sharing.access.is_empty()
        || !sharing.unread.is_empty()
        || !sharing.settings.is_empty()
        || !cautions(report).is_empty();
    any.then_some((sharing, open))
}

/// What the converter asks to be checked before the app is shared.
fn cautions(report: &Report) -> Vec<&str> {
    let warned = report.diagnostics.iter();
    warned
        .filter_map(|d| d.message.strip_prefix(BEFORE_SHARING))
        .collect()
}

/// The open addresses that change data.
fn open_writes(report: &Report) -> Vec<&RouteAccess> {
    report
        .routes
        .iter()
        .filter(|r| opens(r) && !matches!(r.verb.as_str(), "GET" | "HEAD" | "OPTIONS"))
        .collect()
}

/// The one line at the end of a run.
pub fn sharing_line(report: &Report) -> Option<String> {
    let (sharing, open) = to_share(report)?;
    let unread = match sharing.unread.len() {
        0 => String::new(),
        n => format!(", {n} source file(s) not fully checked"),
    };
    let stops = match stopping_routes(report).len() {
        0 => String::new(),
        n => format!(", {n} stopping on a part not converted"),
    };
    let writes = match open_writes(report).len() {
        0 => String::new(),
        n => format!(", {n} open write(s), who may do them not proven"),
    };
    Some(format!(
        "Before you share this app: {} secret(s) written into src, {} place(s) that handle \
         secrets, {} converted function(s) that decide access, {open} open route(s){writes}{stops}{unread}. \
         See {}.",
        sharing.left_in_src.len(),
        sharing.handled.len(),
        sharing.access.len(),
        crate::pipeline::REPORT_MD
    ))
}

fn listed<T>(out: &mut String, list: &[T], line: impl Fn(&T) -> String) {
    if list.is_empty() {
        out.push_str("None found by what is described below.\n");
    }
    for entry in list.iter().take(LISTED) {
        let _ = writeln!(out, "- {}", line(entry));
    }
    if list.len() > LISTED {
        let _ = writeln!(
            out,
            "- and {} more: see `.converter/report.json`, key `sharing`",
            list.len() - LISTED
        );
    }
}

/// How to run an app whose login is converted: each setting by name.
fn settings(out: &mut String, needed: &[Setting]) {
    if needed.is_empty() {
        return;
    }
    out.push_str(
        "\n### Settings the login needs\n\nThe new app checks login tokens. Give it each of these \
         as an environment variable (`:` in a name is written `__`) or in an `appsettings.json` \
         in the folder you start it from. No value of yours is written here.\n\n",
    );
    for s in needed {
        let _ = writeln!(
            out,
            "- {} (environment variable {}): {}. Without it: {}.",
            quote(&s.name),
            quote(&s.name.replace(':', "__")),
            s.what,
            s.missing
        );
    }
    out.push_str(
        "\nAn issuer or audience that the source writes as a fixed text is written into the \
         program: there is nothing to set for it.\n\nTo run it:\n\n\
         1. Set the settings above.\n\
         2. Create or update the database: the program does not do it.\n\
         3. In the folder of the new project: `cargo run --release`. It listens on \
         `127.0.0.1:5000`, or where `ADDR` says.\n\n\
         Send a token as the old app takes it. If the address that signs a user in is not in \
         the open list, the new app gives out no token: use one the old app made with the same \
         signing key.\n\
         \n\
         When others can reach the app, put a proxy in front of it with timeouts, a connection \
         limit and a rate limit on login and registration: the program has none of these.\n",
    );
}

/// The section of the first page about sharing the app.
fn before_sharing(out: &mut String, report: &Report) {
    let Some((sharing, open)) = to_share(report) else {
        return;
    };
    let _ = write!(
        out,
        "\n## Before you share this app\n\n### Secrets written into `src/`: {}\n\n",
        sharing.left_in_src.len()
    );
    let place = |w: &WrittenSecret| {
        let name = w
            .name
            .as_deref()
            .map_or_else(|| "looks like a secret".into(), quote);
        format!("{} line {}: {name}", quote(&w.file), w.line)
    };
    listed(out, &sharing.left_in_src, place);
    if !sharing.handled.is_empty() {
        let _ = write!(
            out,
            "\n### Places that handle secrets: {}\n\nThese lines name a setting, a claim or a \
             message. No secret is written in them.\n\n",
            sharing.handled.len()
        );
        listed(out, &sharing.handled, place);
    }
    let _ = write!(
        out,
        "\n### Converted functions that decide who gets in: {}\n\nRead each against its \
         source.\n\n",
        sharing.access.len()
    );
    listed(out, &sharing.access, |a| {
        format!(
            "{} ({} line {}): {}",
            name(&a.symbol),
            quote(&a.file),
            a.line,
            a.why
        )
    });
    settings(out, &sharing.settings);
    let cautions = cautions(report);
    if !cautions.is_empty() {
        out.push_str("\n### Check these before you share: what stands in front of the app\n\n");
        listed(out, &cautions, |c| {
            c.chars().filter(|c| !c.is_control()).collect::<String>()
        });
    }
    let writes = open_writes(report);
    if !writes.is_empty() {
        let _ = write!(
            out,
            "\n### Check these before you share: {} address(es) that change data\n\nWho may do each \
             one was carried over from the source, not proven. Read each against the original \
             before others can reach the app.\n\n",
            writes.len()
        );
        listed(out, &writes, |r| {
            format!(
                "{} ({} line {})",
                quote(&format!("{} {}", r.verb, r.path)),
                quote(&r.file),
                r.line
            )
        });
    }
    let _ = write!(out, "\n### Open routes that run converted code: {open}\n\n");
    let checked = report
        .routes
        .iter()
        .filter(|r| opens(r) && r.why == TOKEN_CHECKED)
        .count();
    let said = match (open - checked, checked) {
        (0, 0) => None,
        (_, 0) => Some("They answer without a login check".to_owned()),
        (0, _) => Some("They check the token first".to_owned()),
        (without, _) => Some(format!(
            "{without} without a login check, {checked} after a token check"
        )),
    };
    match said {
        Some(said) => {
            let _ = writeln!(
                out,
                "{said}: [see the list](#open-routes-check-these-against-the-original)."
            );
        }
        None => out.push_str("None.\n"),
    }
    let stops = stopping_routes(report).len();
    if stops > 0 {
        let _ = writeln!(
            out,
            "\n{stops} more can run converted code and then stop on a part not converted: see \
             [that list](#answer-501-on-a-part-not-converted)."
        );
    }
    out.push_str(
        "\nChecked: the texts and numbers written in the source files that were converted, looked \
         for in `src/`; and each converted function, by the words it uses, for a 401 or 403 \
         answer, a read of the user, token or role, a hash, and a comparison with a fixed text or \
         a secret.\n\nNot checked: values joined from parts or computed; values in settings and \
         other files that are not source code; a secret with an ordinary name that does not look \
         random; a number of fewer than four digits; a decision made in another way, by a library \
         or in configuration; and whether any check is right. An empty list does not mean the app \
         is safe.\n",
    );
    if !sharing.unread.is_empty() {
        out.push_str("\nThese files could not be fully checked:\n\n");
        listed(out, &sharing.unread, |path| quote(path));
    }
}

/// Routes and pages that the new app does not have.
fn missing_routes(out: &mut String, report: &Report) {
    let (title, unread) = not_read(report);
    if !unread.is_empty() {
        let _ = write!(out, "\n## {title}\n\n");
        for route in unread {
            let _ = writeln!(
                out,
                "- {} ({} line {}): {}",
                quote(&format!("{} {}", route.verb, route.path)),
                quote(&route.file),
                route.line,
                quote(&route.why)
            );
        }
    }
    let found = not_converted(report);
    if !found.is_empty() {
        out.push_str("\n## Found, not converted\n\n");
        for route in found {
            let what = format!("{} {}", route.verb, route.path);
            let _ = writeln!(
                out,
                "- {} ({}): {}",
                quote(what.trim_start()),
                quote(&route.file),
                quote(&route.why)
            );
        }
    }
}

/// Step B0: what every package of the original becomes.
fn packages(out: &mut String, report: &Report) {
    if report.packages.is_empty() {
        return;
    }
    let count = |fate| report.packages.iter().filter(|p| p.fate == fate).count();
    let _ = write!(
        out,
        "\n## Packages\n\n{} package(s): {} to a crate, {} to own code, {} not needed, {} with no equivalent.\n\n| Package | Becomes | Effect |\n|---|---|---|\n",
        report.packages.len(),
        count(PackageFate::Crate),
        count(PackageFate::OwnCode),
        count(PackageFate::NotNeeded),
        count(PackageFate::NoEquivalent),
    );
    let cell = |text: &str| quote(&text.replace('|', "/"));
    for p in &report.packages {
        let becomes = match p.fate {
            PackageFate::Crate => format!("crate {} ({})", p.target, p.licence),
            PackageFate::OwnCode => format!("own code: {}", p.target),
            PackageFate::NotNeeded => "not needed".to_owned(),
            PackageFate::NoEquivalent => "no equivalent".to_owned(),
        };
        let name = format!("{} {}", p.name, p.version);
        let _ = writeln!(
            out,
            "| {} | {becomes} | {} |",
            cell(name.trim_end()),
            p.effect
        );
    }
}

/// What a converted web app does not take over and no check here sees.
const BY_HAND: &str = "\n## Check by hand before others can reach it\n\n\
- Access rules of `web.config` or IIS (IP rules, Windows login, request limits), of a reverse \
proxy, gateway or firewall: none is carried over.\n\
- No redirect from http to https and no HSTS header are carried over.\n\
- A route prefix or `AllowedHosts` given by environment variable or command line is not read.\n\
- `applicationUrl` of a launch profile gives the port only: its host name and an https address \
are not served.\n";

/// What an open address does not tell by itself (row 2931, P7).
const NOT_CHECKED_AT_START: &str = "\
- Where login is not converted, a signing key is not checked when the program starts.\n\
- Database migrations are not run. Create or update the database before you start the program.\n\
- Settings are read from environment variables and appsettings*.json only. User secrets and \
command-line settings are not read.\n\n";

fn open_routes(out: &mut String, routes: &[&RouteAccess]) {
    for route in routes {
        let _ = writeln!(
            out,
            "- {} ({} line {}): {}",
            quote(&format!("{} {}", route.verb, route.path)),
            quote(&route.file),
            route.line,
            quote(&route.why)
        );
        for line in route.reach.as_ref().map(reach_lines).unwrap_or_default() {
            let _ = writeln!(out, "  - {line}");
        }
    }
}

fn routes(out: &mut String, report: &Report) {
    if no_route(report) {
        let _ = write!(out, "\n**{NO_ROUTE}**\n");
    }
    if report.routes.is_empty() && report.read_outside.is_empty() {
        return;
    }
    let _ = write!(out, "\n## {OPEN_ROUTES}\n\n");
    // Each address by its own reason: what checks a token is listed apart.
    let (checked, without): (Vec<_>, Vec<_>) = report
        .routes
        .iter()
        .filter(|r| opens(r))
        .partition(|r| r.why == TOKEN_CHECKED);
    let stops = stopping_routes(report);
    if without.is_empty() {
        out.push_str(if !stops.is_empty() {
            "None: no route answers with real code without a login check.\n"
        } else if unconverted(report).is_empty() {
            "None: no route answers without a login check.\n"
        } else {
            "None: no route that runs converted code answers without a login check.\n"
        });
    } else {
        out.push_str(if checked.is_empty() {
            "These answer without a login check. No check of this kind can be proven complete.\n\n"
        } else {
            "### These answer without a login check\n\nNo check of this kind can be proven \
             complete.\n\n"
        });
    }
    if !without.is_empty() || !checked.is_empty() || !stops.is_empty() {
        out.push_str(NOT_CHECKED_AT_START);
    }
    open_routes(out, &without);
    if !checked.is_empty() {
        out.push_str(
            "\n### These check the token first\n\nThey check the token first, as `[Authorize]` \
             asks. Whether every signed-in user may use each one is not checked here.\n\n",
        );
        open_routes(out, &checked);
    }
    if !stops.is_empty() {
        let _ = write!(out, "\n## {STOPPING}\n\n{STOPPING_SAID}\n\n");
        for route in stops {
            let _ = writeln!(
                out,
                "- {} ({} line {}), {}: {}",
                quote(&format!("{} {}", route.verb, route.path)),
                quote(&route.file),
                route.line,
                login_of(route),
                quote(&route.why)
            );
            for line in route.reach.as_ref().map(reach_lines).unwrap_or_default() {
                let _ = writeln!(out, "  - {line}");
            }
        }
    }
    let later = unconverted(report);
    if !later.is_empty() {
        out.push_str(
            "\n## No guard found, answers 501 until converted\n\nThe code behind these is not \
             converted. Once it is, they answer without a login check.\n\n",
        );
        for route in later {
            let _ = writeln!(
                out,
                "- {} ({} line {})",
                quote(&format!("{} {}", route.verb, route.path)),
                quote(&route.file),
                route.line
            );
        }
    }
    if let (closed, Some((why, count))) = closed_routes(report) {
        let _ = writeln!(
            out,
            "\nClosed routes: {closed}. Main reason: {} ({count}).",
            quote(&plain_reason(why))
        );
    }
    around(out, report);
    out.push_str(
        "\nThe new server listens on 127.0.0.1 (this computer only) unless the environment \
         variable `ADDR` names another address.\n",
    );
    if report.converter.starts_with("backend-csharp") && report.routes.iter().any(is_registered) {
        out.push_str(BY_HAND);
    }
    if !report.read_outside.is_empty() {
        out.push_str("\nRead above the source folder, as the build of the original does:\n\n");
        for path in &report.read_outside {
            let _ = writeln!(out, "- {}", quote(path));
        }
    }
}

/// What stands on the way of each route. Routes with the same list share it.
fn around(out: &mut String, report: &Report) {
    let mut lists: Vec<(String, Vec<String>)> = Vec::new();
    for route in report.routes.iter().filter(|r| !r.around.is_empty()) {
        let mut list = String::new();
        for (at, step) in route.around.iter().enumerate() {
            let state = match step.state {
                AroundState::Converted => "converted",
                AroundState::NotConverted => "not converted",
                AroundState::Unknown => "not understood",
            };
            let _ = writeln!(
                list,
                "{}. {} {}: {state} ({})",
                at + 1,
                quote(&step.kind),
                quote(&step.name),
                quote(&step.why)
            );
        }
        let name = quote(&format!("{} {}", route.verb, route.path));
        match lists.iter_mut().find(|(l, _)| *l == list) {
            Some((_, names)) => names.push(name),
            None => lists.push((list, vec![name])),
        }
    }
    if lists.is_empty() {
        return;
    }
    out.push_str(
        "\n### On the way of each route\n\nIn the order it runs. A route opens only when every \
         step on its way is converted.\n",
    );
    for (list, names) in lists {
        let _ = write!(out, "\n{}:\n\n{list}", names.join(", "));
    }
}

/// What belongs to the file and to none of its functions.
fn notes(file: &FileResult) -> Vec<&Diagnostic> {
    let listed: BTreeSet<&SymbolId> = file.functions.iter().map(|f| &f.symbol).collect();
    file.diagnostics
        .iter()
        .filter(|d| d.severity > Severity::Info)
        .filter(|d| d.symbol.as_ref().is_none_or(|s| !listed.contains(s)))
        .collect()
}

fn files(out: &mut String, report: &Report) {
    let mut any = false;
    let apart: BTreeMap<&SymbolId, Group> =
        report.apart.iter().map(|a| (&a.symbol, a.group)).collect();
    let group = |f: &FunctionResult| apart.get(&f.symbol).copied();
    for file in &report.files {
        let open: Vec<&FunctionResult> = file
            .functions
            .iter()
            .filter(|f| f.status > Status::Converted || stopping(f).is_some())
            .filter(|f| f.status != Status::Manual || group(f) != Some(Group::TakenOver))
            .collect();
        let notes = notes(file);
        if open.is_empty() && notes.is_empty() && file.status <= Status::Converted {
            continue;
        }
        if !any {
            out.push_str(
                "\n## What needs your attention\n\nA function gives the reasons the converter \
                 found. More may follow: it stops at the first thing it cannot do in a body.\n",
            );
            any = true;
        }
        let _ = write!(out, "\n### {}", quote(&file.path));
        if !file.outputs.is_empty() {
            let outputs: Vec<String> = file.outputs.iter().map(|o| quote(o)).collect();
            let _ = write!(out, " (now {})", outputs.join(", "));
        }
        out.push_str("\n\n");
        for function in open {
            let state = match function.status {
                Status::Manual => "Left for you, a stub is left",
                Status::Converted => "Converted, but not working yet",
                _ => "Written, please check",
            };
            let mark = match group(function) {
                Some(Group::NotApi) => " (not part of an API)",
                _ => "",
            };
            let _ = writeln!(out, "- {}: {state}{mark}.", name(&function.symbol));
            for reason in why(function, file) {
                let _ = writeln!(out, "  - {reason}");
            }
        }
        for d in notes {
            let _ = match &d.location {
                Some(at) => writeln!(out, "- Line {}: {}", at.line, quote(&d.message)),
                None => writeln!(out, "- {}", quote(&d.message)),
            };
        }
    }
}

fn left_out(out: &mut String, title: &str, list: &[Skipped]) {
    if list.is_empty() {
        return;
    }
    let _ = write!(out, "\n## {title}\n\n");
    for entry in list {
        let _ = writeln!(out, "- {}: {}", quote(&entry.path), quote(&entry.reason));
    }
}

/// Listed apart, with what the reclassification means.
fn not_needed(out: &mut String, report: &Report) {
    let mut listed = report
        .files
        .iter()
        .flat_map(|f| f.functions.iter().map(move |g| (f, g)))
        .filter(|(_, g)| g.status == Status::NotNeeded)
        .peekable();
    if listed.peek().is_none() {
        return;
    }
    out.push_str(
        "\n## Not needed: a reclassification, not a conversion\n\nThese are schema code: the new \
         project uses the same database and never creates or changes its tables. Nothing here was \
         converted and none of them counts as converted. Each is a stub that fails if it is \
         called.\n\n",
    );
    for (file, function) in listed {
        let _ = writeln!(out, "- {} in {}", name(&function.symbol), quote(&file.path));
    }
}

/// Three different claims about the bodies that were written, kept apart.
fn proof(out: &mut String, report: &Report) {
    let bodies: Vec<&FunctionResult> = report
        .files
        .iter()
        .flat_map(|f| &f.functions)
        .filter(|f| matches!(f.status, Status::Converted | Status::NeedsReview))
        .filter(|f| !is_declaration(f))
        .collect();
    let all = bodies.len();
    let compiles = bodies.iter().filter(|f| f.checked).count();
    let accounted = |by| {
        bodies
            .iter()
            .filter_map(|f| f.account.as_ref())
            .filter(|a| a.by == by && a.accounted())
            .count()
    };
    let (rules, model) = (accounted(WrittenBy::Rules), accounted(WrittenBy::Model));
    let none = bodies.iter().filter(|f| f.account.is_none()).count();
    let flagged = bodies
        .iter()
        .filter(|f| f.account.as_ref().is_some_and(|a| !a.drift.is_empty()))
        .count();
    let accounts = || bodies.iter().filter_map(|f| f.account.as_ref());
    let sum = |of: &dyn Fn(&Account) -> u32| accounts().map(of).map(u64::from).sum::<u64>();
    let matched = sum(&|a| a.matched);
    let missing = sum(&Account::missing_count);
    let untold = sum(&|a| u32::try_from(a.cannot_tell.len()).unwrap_or(u32::MAX));
    let _ = writeln!(
        out,
        "\n## Compiles, accounted, proven\n\n| Of the {all} functions written | Count |\n|---|---|\n\
         | Compiles | {compiles} of {all} |\n\
         | Every statement matched | {} of {all} (rules {rules}, model {model}) |\n\
         | Proven to behave the same | not measured |\n\n\
         Source statements of these functions: {matched} matched, {missing} missing, {untold} \
         cannot tell. A statement that cannot be told is not counted as accounted.\n\n\
         Functions without every statement matched: {}. No account taken (no body in the source, \
         such as an interface member): {none}. Flagged for behaviour the source does not have: \
         {flagged}.\n\n\
         Accounted does not mean same behaviour. For a body the model wrote, the tool looks for the \
         calls, literals, returns, throws, writes, loops and branches of each statement; it does \
         not compare what they do.",
        rules + model,
        all - none - rules - model,
    );
    let stops = bodies
        .iter()
        .filter(|f| stopping(f).is_some_and(|r| !r.stops.is_empty()))
        .count();
    let untold = bodies.iter().filter_map(|f| stopping(f)).count() - stops;
    if stops > 0 || untold > 0 {
        let _ = writeln!(
            out,
            "\n| Run time | Count |\n|---|---|\n\
             | Stop at run time on a part not converted | {stops} of {all} |\n\
             | Cannot be told | {untold} of {all} |"
        );
    }
}

/// The report as Markdown: the result, then what to do, then the details.
pub fn markdown(report: &Report) -> String {
    let counts = counts(report);
    let mut out = "# Conversion report\n".to_owned();
    in_short(&mut out, report, &counts);
    before_sharing(&mut out, report);
    routes(&mut out, report);
    missing_routes(&mut out, report);
    waiting(&mut out, report);
    out.push('\n');
    if report.check == Some(CheckOutcome::Passed) {
        out.push_str(
            "\"Compiles\" does not mean \"behaves the same\". No behaviour was compared with the \
             original: test the new project before you use it.\n\n",
        );
    }
    if let Some(reason) = &report.check_reason {
        let _ = writeln!(out, "Why it was not checked: {}\n", quote(reason));
        if reason.contains("did not start") {
            out.push_str("Is Rust installed, with `cargo` on the PATH? Install it, run again.\n\n");
        }
    }
    let _ = writeln!(
        out,
        "| Functions | Count |\n|---|---|\n| Converted | {} |\n| Written, please check | {} |\n\
         | Left for you | {} |\n| Of these, not checked by a build | {} |\n\
         | Not needed (reclassified) | {} |",
        counts.converted, counts.needs_review, counts.manual, counts.not_checked, counts.not_needed
    );
    if counts.declarations > 0 {
        let _ = writeln!(
            out,
            "\nDeclarations without a body (nothing to convert, in no count above): {}.",
            counts.declarations
        );
    }
    proof(&mut out, report);
    packages(&mut out, report);

    let wide: Vec<&str> = report
        .diagnostics
        .iter()
        .filter_map(|d| d.code.as_ref())
        .filter(|c| is_project_wide(&c.0))
        .filter_map(|c| meaning(&c.0))
        .collect();
    if !wide.is_empty() {
        out.push_str("\n## Differences from the original that apply everywhere\n\n");
        for text in wide {
            let _ = writeln!(out, "- {text}.");
        }
    }

    files(&mut out, report);
    taken_over(&mut out, report);
    not_needed(&mut out, report);

    let other: Vec<&Diagnostic> = report
        .diagnostics
        .iter()
        .filter(|d| d.severity > Severity::Info)
        .filter(|d| !d.code.as_ref().is_some_and(|c| is_project_wide(&c.0)))
        .collect();
    if !other.is_empty() {
        out.push_str("\n## Other notes\n\n");
        for d in other {
            let _ = writeln!(out, "- {}", quote(&d.message));
        }
    }
    if !report.kept.is_empty() {
        out.push_str("\n## Files you edited, left as they are\n\n");
        for path in &report.kept {
            let _ = writeln!(out, "- {}", quote(path));
        }
    }
    left_out(&mut out, "Source that was not converted", &report.skipped);
    left_out(&mut out, "Left out on purpose", &report.excluded);
    out
}
