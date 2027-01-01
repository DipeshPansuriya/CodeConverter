//! What can keep a route closed for the whole project, and the exception
//! handlers whose answers are reproduced.

use tree_sitter::Node;

use crate::python::index::{Index, Value, arguments, bare, children};
use crate::python::rules::status_code;

use super::models::string_literal;

/// The shape of the two error answers; none: that handler is not reproduced.
pub(super) struct Handlers {
    /// Key, whether the detail stands in a list.
    pub http: Option<(String, bool)>,
    /// The same for what no route answers: Starlette raises its own class
    /// there. None where the body cannot be told.
    pub unmatched: Option<(String, bool)>,
    /// Key and status of a 422.
    pub invalid: Option<(String, u16)>,
}

pub(super) const APP_KEYWORDS: [&str; 17] = [
    "prefix",
    "tags",
    "title",
    "version",
    "description",
    "docs_url",
    "redoc_url",
    "openapi_url",
    "openapi_prefix",
    "debug",
    "responses",
    "lifespan",
    "on_startup",
    "on_shutdown",
    "deprecated",
    "include_in_schema",
    "dependencies",
];
pub(super) const INCLUDE_KEYWORDS: [&str; 7] = [
    "router",
    "prefix",
    "tags",
    "responses",
    "deprecated",
    "include_in_schema",
    "dependencies",
];
pub(super) const ROUTE_KEYWORDS: [&str; 15] = [
    "path",
    "response_model",
    "status_code",
    "name",
    "tags",
    "summary",
    "description",
    "response_description",
    "responses",
    "deprecated",
    "operation_id",
    "include_in_schema",
    "methods",
    "dependencies",
    "endpoint",
];

/// Addresses open only through the list of known constructs in `surface.rs`.
/// False closes every address of every Python project; the unit tests of the
/// rules read the rules either way.
pub(super) const PYTHON_ROUTES_REVIEWED: bool = true;

pub(super) const UNDER_REVIEW: &str = "no address of a Python project is opened while the security \
     review of its dependency reading is not passed";

pub(super) fn routes_reviewed() -> bool {
    PYTHON_ROUTES_REVIEWED || cfg!(test)
}

pub(super) fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.split('/')
        .rev()
        .skip(1)
        .any(|d| d == "tests" || d == "test")
        || name.starts_with("test_")
        || name == "conftest.py"
}

/// Every call of the program, with its module.
fn calls<'a>(index: &Index<'a>) -> Vec<(usize, Node<'a>)> {
    let mut found = Vec::new();
    for (module, m) in index.modules.iter().enumerate() {
        if is_test(&m.file.path) {
            continue;
        }
        let mut work = vec![m.root];
        while let Some(node) = work.pop() {
            conv_core::stop::point();
            work.extend(children(node).into_iter().rev());
            if node.kind() == "call" {
                found.push((module, node));
            }
        }
    }
    found
}

/// `**settings.kwargs`, where the property and every override of it return a
/// dictionary whose keys are all literal and allowed.
pub(super) fn property_keys<'a>(
    index: &Index<'a>,
    scope: usize,
    part: Node<'a>,
    allowed: &[&str],
) -> bool {
    let read = || {
        let of = bare(*children(part).first()?);
        (of.kind() == "attribute").then_some(())?;
        let object = of.child_by_field_name("object")?;
        let name = index.source(scope, of.child_by_field_name("attribute")?);
        let Value::Instance(class, _) = index.eval(scope, object, 1) else {
            return None;
        };
        let mut found = 0;
        for c in 0..index.classes.len() {
            if !index.lineage(c).contains(&class) && !index.lineage(class).contains(&c) {
                continue;
            }
            let c = &index.classes[c];
            if c.assigned.contains_key(name) || c.fields.iter().any(|f| f.0 == name) {
                return None;
            }
            let Some(f) = c.methods.get(name) else {
                continue;
            };
            let f = &index.functions[*f];
            let property = f.decorators.len() == 1
                && index
                    .source(f.outer, f.decorators[0])
                    .trim_start_matches('@')
                    == "property";
            let [only] = children(f.body)[..] else {
                return None;
            };
            let made = bare(*children(only).first()?);
            if !property || only.kind() != "return_statement" || made.kind() != "dictionary" {
                return None;
            }
            for pair in children(made) {
                let key = pair.child_by_field_name("key")?;
                let key = string_literal(index.source(f.scope, key))?;
                allowed.contains(&key.as_str()).then_some(())?;
            }
            found += 1;
        }
        (found > 0).then_some(())
    };
    read().is_some()
}

fn unknown_keyword<'a>(
    node: Node<'a>,
    text: &str,
    allowed: &[&str],
    splat: impl Fn(Node<'a>) -> bool,
) -> Option<String> {
    let list = node.child_by_field_name("arguments")?;
    children(list).into_iter().find_map(|part| {
        if part.kind() == "dictionary_splat" && splat(part) {
            return None;
        }
        if part.kind() == "dictionary_splat" || part.kind() == "list_splat" {
            return Some(text[part.byte_range()].to_owned());
        }
        let name = part.child_by_field_name("name")?;
        let name = &text[name.byte_range()];
        (!allowed.contains(&name)).then(|| format!("{name}="))
    })
}

/// `router.dependencies`: the attribute of an object, not of a package of the
/// same name. The file that reads it.
fn changed_dependencies<'a>(index: &Index<'a>) -> Option<&'a str> {
    for (module, m) in index.modules.iter().enumerate() {
        if is_test(&m.file.path) {
            continue;
        }
        let mut work = vec![m.root];
        while let Some(node) = work.pop() {
            conv_core::stop::point();
            work.extend(children(node));
            if node.kind() != "attribute" {
                continue;
            }
            let (Some(object), Some(name)) = (
                node.child_by_field_name("object"),
                node.child_by_field_name("attribute"),
            ) else {
                continue;
            };
            let package = matches!(
                index.eval(index.modules[module].scope, object, 1),
                Value::Module(_) | Value::Folder(_)
            );
            if &index.text(module)[name.byte_range()] == "dependencies" && !package {
                return Some(&m.file.path);
            }
        }
    }
    None
}

/// Why no route of this project may open without its dependencies being known.
pub(super) fn project_closed(index: &Index<'_>) -> Option<String> {
    for m in &index.modules {
        if is_test(&m.file.path) {
            continue;
        }
        let text = &m.file.text;
        for (mark, why) in [
            ("dependency_overrides", "a dependency is overridden"),
            (
                ".middleware(",
                "a middleware that is not converted stands before it",
            ),
            (
                ".route_class",
                "a route class that is not converted stands before it",
            ),
        ] {
            if text.contains(mark) {
                return Some(format!("{why} ({})", m.file.path));
            }
        }
    }
    if let Some(path) = changed_dependencies(index) {
        return Some(format!(
            "dependencies are changed after they are declared ({path})"
        ));
    }
    for (key, (_, call, scope)) in &index.routers {
        let read = |part| property_keys(index, *scope, part, &APP_KEYWORDS);
        if let Some(what) = unknown_keyword(*call, index.text(key.0), &APP_KEYWORDS, read) {
            return Some(format!(
                "an app or a router is made with {what}, which is not read"
            ));
        }
    }
    for (module, call) in calls(index) {
        let text = index.text(module);
        let Some(function) = call.child_by_field_name("function") else {
            continue;
        };
        let name = function
            .child_by_field_name("attribute")
            .map_or("", |n| &text[n.byte_range()]);
        if name == "add_middleware" {
            let (plain, _) = arguments(call, text);
            let written = plain.first().map_or("", |n| &text[n.byte_range()]);
            if written.rsplit('.').next() != Some("CORSMiddleware") {
                return Some(format!("the middleware {written} is not converted"));
            }
        }
        if name == "include_router"
            && let Some(what) = unknown_keyword(call, text, &INCLUDE_KEYWORDS, |_| false)
        {
            return Some(format!(
                "a router is included with {what}, which is not read"
            ));
        }
    }
    None
}

/// The one statement of a handler, after its docstring.
fn only_return<'a>(index: &Index<'a>, f: usize) -> Option<(Node<'a>, &'a str)> {
    let function = &index.functions[f];
    let mut statements = children(function.body);
    if statements.len() == 2 && statements[0].kind() == "expression_statement" {
        statements.remove(0);
    }
    let [only] = statements[..] else {
        return None;
    };
    (only.kind() == "return_statement").then_some(())?;
    let value = children(only).first().copied()?;
    let exc = function.parameters.get(1)?.name;
    Some((bare(value), exc))
}

/// `JSONResponse({key: value}, status_code=code)`.
fn json_answer<'a>(index: &Index<'a>, f: usize) -> Option<(String, String, String, &'a str)> {
    let (call, exc) = only_return(index, f)?;
    let function = &index.functions[f];
    let text = index.text(function.module);
    let called = call.child_by_field_name("function")?;
    let installed = matches!(index.eval(function.scope, called, 1),
        Value::External(d) | Value::Made(d) if d.ends_with("JSONResponse"));
    if !installed {
        return None;
    }
    let (plain, named) = arguments(call, text);
    let content = plain.first().or_else(|| named.get("content"))?;
    let [pair] = children(*content)[..] else {
        return None;
    };
    let key = string_literal(&text[pair.child_by_field_name("key")?.byte_range()])?;
    let value: String = text[pair.child_by_field_name("value")?.byte_range()]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let status = &text[named.get("status_code")?.byte_range()];
    Some((key, value, status.to_owned(), exc))
}

pub(super) fn handlers(index: &Index<'_>) -> Handlers {
    // What is registered for each of the two, by any app of the program.
    let (mut http, mut invalid) = (Vec::new(), Vec::new());
    // Whether a handler is for Starlette's own class, and whether one is by
    // status number or for every exception.
    let (mut own, mut other) = (false, false);
    let mut note = |scope: usize, what: Node<'_>, handler: Option<usize>| {
        let written = index.source(scope, what);
        let last = written.rsplit('.').next().unwrap_or(written);
        other |= what.kind() == "integer" || last == "Exception" || written.contains("HTTP_4");
        if last.ends_with("HTTPException") {
            own |= matches!(index.eval(scope, what, 1), Value::External(d)
                if d == "starlette.exceptions.HTTPException");
            http.push(handler);
        } else if last == "RequestValidationError" {
            invalid.push(handler);
        }
    };
    let function_of = |scope: usize, node: Node<'_>| match index.eval(scope, node, 1) {
        Value::Function(f) => Some(f),
        _ => None,
    };
    for (module, call) in calls(index) {
        let text = index.text(module);
        let name = call
            .child_by_field_name("function")
            .and_then(|f| f.child_by_field_name("attribute"))
            .map_or("", |n| &text[n.byte_range()]);
        // The scope of the call: of the function around it, else of the module.
        let scope = index
            .functions
            .iter()
            .filter(|f| {
                f.module == module
                    && f.body.start_byte() <= call.start_byte()
                    && call.end_byte() <= f.body.end_byte()
            })
            .min_by_key(|f| f.body.end_byte() - f.body.start_byte())
            .map_or(index.modules[module].scope, |f| f.scope);
        let (plain, _) = arguments(call, text);
        if name == "add_exception_handler"
            && let [what, handler] = plain[..]
        {
            note(scope, what, function_of(scope, handler));
        }
    }
    for (at, f) in index.functions.iter().enumerate() {
        for decorator in &f.decorators {
            let called = decorator.child_by_field_name("function");
            let name = called.and_then(|c| c.child_by_field_name("attribute"));
            if name.is_some_and(|n| &index.text(f.module)[n.byte_range()] == "exception_handler") {
                let (plain, _) = arguments(*decorator, index.text(f.module));
                if let Some(what) = plain.first() {
                    note(f.outer, *what, Some(at));
                }
            }
        }
    }
    let http = match http[..] {
        [] => Some(("detail".to_owned(), false)),
        [Some(f)] => json_answer(index, f).and_then(|(key, value, status, exc)| {
            (status == format!("{exc}.status_code")).then_some(())?;
            if value == format!("[{exc}.detail]") {
                Some((key, true))
            } else {
                (value == format!("{exc}.detail")).then_some((key, false))
            }
        }),
        _ => None,
    };
    let invalid = match invalid[..] {
        [] => Some(("detail".to_owned(), 422)),
        [Some(f)] => json_answer(index, f).and_then(|(key, value, status, exc)| {
            (value == format!("{exc}.errors()")).then_some(())?;
            Some((key, status_code(&status)?))
        }),
        _ => None,
    };
    let unmatched = match () {
        () if other => None,
        () if own => http.clone(),
        () => Some(("detail".to_owned(), false)),
    };
    Handlers {
        http,
        unmatched,
        invalid,
    }
}
