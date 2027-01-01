//! An address opens only when every use of an app or a router in the project is
//! one of these; anything else closes every address. The list:
//!
//! 1. An app or a router is made by `fastapi.FastAPI` or `fastapi.APIRouter`
//!    themselves (no project class of either), with keywords of the app list.
//! 2. Its only attributes are a call of a route verb, `add_api_route`,
//!    `include_router`, `add_middleware`, `add_exception_handler`,
//!    `exception_handler`, `add_event_handler`, `on_event` or `url_path_for`,
//!    and `.state`.
//! 3. Its only other uses: its own declaration, `return` from a function whose
//!    every call is read as that router, the argument of `include_router`, and
//!    an argument of a project function that only touches `.state` of it.
//! 4. `dependencies=` is a list written there, of `Depends`/`Security` calls.
//! 5. `**` only where the property's keys are all read and none is
//!    `dependencies`, `prefix`, `lifespan` or `middleware`; never on a route or
//!    an include.
//! 6. `add_middleware` only with the CORS middleware of fastapi or starlette.
//! 7. A route decorator of a handler is a call on a router.
//! 8. Files of the tests and under `migrations/` are not read; no other module
//!    imports one.
//! 9. `x.app` of an object is only `x.app.state`; a `lifespan` only touches
//!    `.state` of the app.
//! 10. No `eval`, `exec`, `globals`, `__import__` or `importlib`; no
//!     `setattr`, `getattr` or `vars` of a module or of the framework.
//! 11. Nothing of fastapi or starlette is assigned to.
//! 12. A name of an app or a router is bound once, where it is made; nothing
//!     is assigned into a module or to a `__name__` attribute.
//! 13. Every import is a module of the project by its whole name, at the top
//!     level, without `*`, or one of `KNOWN`; `sys` only for streams and exit.
//! 14. One app only, and a function that returns a router is called once.
//! 15. A module that holds an app is not used as a value.
//!
//! In `routes.rs`: two routes of one verb whose patterns one address can both
//! match are closed, and every decorator of a handler is a route verb on a
//! router. In `access.rs`, as before: overrides, route classes, `.middleware(`.

use conv_core::model::Project;
use tree_sitter::Node;

use crate::python::index::{Index, Value, arguments, bare, children};

use super::access::{APP_KEYWORDS, INCLUDE_KEYWORDS, is_test, property_keys};

pub(super) const VERBS: [&str; 8] = [
    "get",
    "post",
    "put",
    "delete",
    "patch",
    "head",
    "options",
    "api_route",
];
const METHODS: [&str; 7] = [
    "add_api_route",
    "include_router",
    "add_middleware",
    "add_exception_handler",
    "exception_handler",
    "add_event_handler",
    "on_event",
];
const CORS: [&str; 3] = [
    "fastapi.middleware.cors.CORSMiddleware",
    "starlette.middleware.cors.CORSMiddleware",
    "fastapi.middleware.CORSMiddleware",
];
const MAKERS: [&str; 2] = ["FastAPI", "APIRouter"];

/// Each node of a module with the scope its names are read in.
fn nodes<'a>(index: &Index<'a>, module: usize) -> Vec<(usize, Node<'a>)> {
    let m = &index.modules[module];
    let mut work = vec![(m.scope, m.root)];
    let mut all = Vec::new();
    while let Some((scope, node)) = work.pop() {
        conv_core::stop::point();
        all.push((scope, node));
        for child in children(node) {
            let inner = index
                .functions
                .iter()
                .find(|f| f.module == module && f.body == child)
                .map_or(scope, |f| f.scope);
            work.push((inner, child));
        }
    }
    all
}

fn router(index: &Index<'_>, scope: usize, node: Node<'_>) -> bool {
    matches!(node.kind(), "identifier" | "attribute")
        && matches!(index.eval(scope, node, 1), Value::Router(..))
}

fn external(index: &Index<'_>, scope: usize, node: Node<'_>) -> Option<String> {
    match index.eval(scope, node, 1) {
        Value::External(d) | Value::Made(d) => Some(d),
        _ => None,
    }
}

/// Rule 4.
fn listed(index: &Index<'_>, scope: usize, value: Node<'_>) -> bool {
    value.kind() == "list"
        && children(value).iter().all(|item| {
            item.kind() == "call"
                && item
                    .child_by_field_name("function")
                    .and_then(|f| external(index, scope, f))
                    .is_some_and(|d| {
                        d.starts_with("fastapi.")
                            && matches!(d.rsplit('.').next(), Some("Depends" | "Security"))
                    })
        })
}

/// The keywords and positionals of one call on a router or of its maker.
/// `keywords` none: a route, where `routes.rs` closes that one address for a
/// keyword it does not know.
fn call_known<'a>(
    index: &Index<'a>,
    scope: usize,
    call: Node<'a>,
    keywords: Option<&[&str]>,
    positional: usize,
    splat: bool,
) -> bool {
    let Some(list) = call.child_by_field_name("arguments") else {
        return false;
    };
    if list.kind() != "argument_list" {
        return false;
    }
    let mut plain = 0;
    children(list).into_iter().all(|part| match part.kind() {
        "keyword_argument" => {
            let (Some(name), Some(value)) = (
                part.child_by_field_name("name"),
                part.child_by_field_name("value"),
            ) else {
                return false;
            };
            let name = index.source(scope, name);
            // The framework hands the app to a lifespan.
            let lifespan = || match index.eval(scope, value, 1) {
                Value::Function(f) => index.functions[f].parameters.first().is_some_and(|p| {
                    index.functions[f].parameters.len() == 1
                        && state_only_decorated(index, f, p.name)
                }),
                _ => false,
            };
            keywords.is_none_or(|k| k.contains(&name))
                && (name != "dependencies" || listed(index, scope, value))
                && (name != "lifespan" || lifespan())
        }
        "dictionary_splat" => {
            let safe: Vec<&str> = APP_KEYWORDS
                .iter()
                .copied()
                .filter(|k| !["dependencies", "prefix", "lifespan"].contains(k))
                .collect();
            splat && property_keys(index, scope, part, &safe)
        }
        "list_splat" => false,
        _ => {
            plain += 1;
            plain <= positional
        }
    })
}

/// A lifespan may carry `@asynccontextmanager`; no other decorator.
fn state_only_decorated(index: &Index<'_>, f: usize, name: &str) -> bool {
    let function = &index.functions[f];
    function.decorators.iter().all(|d| {
        index
            .source(function.outer, *d)
            .trim_start_matches('@')
            .ends_with("asynccontextmanager")
    }) && reads_state(index, f, name, 0)
}

/// The parameter `name` of `f` is only read as `name.state`, or handed on to
/// another such function.
fn state_only(index: &Index<'_>, f: usize, name: &str, depth: usize) -> bool {
    let function = &index.functions[f];
    function.decorators.is_empty() && reads_state(index, f, name, depth)
}

fn reads_state(index: &Index<'_>, f: usize, name: &str, depth: usize) -> bool {
    let function = &index.functions[f];
    if depth > 3 {
        return false;
    }
    let mut work = vec![(function.scope, function.body)];
    while let Some((scope, node)) = work.pop() {
        if node.kind() == "identifier" && index.source(scope, node) == name {
            let Some(parent) = node.parent() else {
                return false;
            };
            let state = parent.kind() == "attribute"
                && parent.child_by_field_name("object") == Some(node)
                && parent
                    .child_by_field_name("attribute")
                    .is_some_and(|a| index.source(scope, a) == "state");
            let handed = parent.kind() == "argument_list" && handed_on(index, scope, node, depth);
            // `x.name` of another object is not the parameter.
            let member = parent.kind() == "attribute"
                && parent.child_by_field_name("attribute") == Some(node);
            if !(state || handed || member) {
                return false;
            }
            continue;
        }
        for child in children(node) {
            let inner = index
                .functions
                .iter()
                .find(|g| g.module == function.module && g.body == child)
                .map_or(scope, |g| g.scope);
            work.push((inner, child));
        }
    }
    true
}

/// A positional argument of a project function that only touches its state.
fn handed_on(index: &Index<'_>, scope: usize, node: Node<'_>, depth: usize) -> bool {
    let Some(list) = node.parent() else {
        return false;
    };
    let Some(call) = list.parent().filter(|c| c.kind() == "call") else {
        return false;
    };
    let Some(Value::Function(f)) = call
        .child_by_field_name("function")
        .map(|n| index.eval(scope, n, 1))
    else {
        return false;
    };
    let at = children(list).iter().position(|c| *c == node);
    let positional = children(list).iter().take(at.unwrap_or(0)).all(|c| {
        !matches!(
            c.kind(),
            "keyword_argument" | "list_splat" | "dictionary_splat"
        )
    });
    at.and_then(|at| index.functions[f].parameters.get(at))
        .is_some_and(|p| positional && state_only(index, f, p.name, depth + 1))
}

/// Rules 2 and 3 for one expression that is a router.
fn used<'a>(index: &Index<'a>, scope: usize, node: Node<'a>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        "attribute" if parent.child_by_field_name("object") == Some(node) => {
            let Some(name) = parent.child_by_field_name("attribute") else {
                return false;
            };
            let name = index.source(scope, name);
            if name == "state" {
                return true;
            }
            let Some(call) = parent.parent().filter(|c| {
                c.kind() == "call" && c.child_by_field_name("function") == Some(parent)
            }) else {
                return false;
            };
            let (plain, _) = arguments(call, index.text(index.scopes[scope].module));
            match name {
                "add_api_route" => call_known(index, scope, call, None, 2, false),
                "include_router" => {
                    call_known(index, scope, call, Some(&INCLUDE_KEYWORDS), 1, false)
                }
                "add_middleware" => {
                    let cors = plain
                        .first()
                        .and_then(|n| external(index, scope, *n))
                        .is_some_and(|d| CORS.contains(&d.as_str()));
                    let list = call.child_by_field_name("arguments");
                    let named = list.is_some_and(|l| {
                        children(l)
                            .iter()
                            .skip(1)
                            .all(|c| c.kind() == "keyword_argument")
                    });
                    cors && plain.len() == 1 && named
                }
                "url_path_for" => true,
                verb if VERBS.contains(&verb) => call_known(index, scope, call, None, 1, false),
                other => METHODS.contains(&other),
            }
        }
        // The declaration itself.
        "assignment" => {
            parent.child_by_field_name("left") == Some(node)
                && node.kind() == "identifier"
                && parent.child_by_field_name("right").is_some_and(|r| {
                    r.kind() == "call" && matches!(index.eval(scope, r, 1), Value::Router(..))
                })
        }
        "return_statement" => {
            let Some(f) = index.functions.iter().position(|f| f.scope == scope) else {
                return false;
            };
            // Every call of the function is read as a router, so it is followed.
            let mut times = 0;
            let followed = (0..index.modules.len())
                .filter(|m| !is_test(&index.modules[*m].file.path))
                .all(|m| {
                    nodes(index, m).into_iter().all(|(s, n)| {
                        let calls = n.kind() == "call"
                            && n.child_by_field_name("function")
                                .is_some_and(|c| index.eval(s, c, 1) == Value::Function(f));
                        times += usize::from(calls);
                        !calls
                            || matches!(index.eval(s, n, 1), Value::Router(..))
                                && n.parent().is_some_and(|p| p.kind() == "assignment")
                    })
                });
            // Two calls would be two apps or routers read as one.
            followed && times <= 1
        }
        "argument_list" => {
            let Some(call) = parent.parent() else {
                return false;
            };
            let included = call.child_by_field_name("function").is_some_and(|f| {
                f.kind() == "attribute"
                    && f.child_by_field_name("object")
                        .is_some_and(|o| router(index, scope, o))
                    && f.child_by_field_name("attribute")
                        .is_some_and(|a| index.source(scope, a) == "include_router")
            });
            included || handed_on(index, scope, node, 0)
        }
        _ => false,
    }
}

/// Rule 13: what of the standard library and of installed packages may be
/// imported. A name not here closes every address: a list of what can look a
/// thing up by its name would never end.
const KNOWN: [&str; 45] = [
    "__future__",
    "abc",
    "asyncio",
    "base64",
    "collections",
    "contextlib",
    "copy",
    "dataclasses",
    "datetime",
    "decimal",
    "enum",
    "functools",
    "hashlib",
    "hmac",
    "itertools",
    "json",
    "logging",
    "math",
    "os",
    "pathlib",
    "random",
    "re",
    "secrets",
    "string",
    "sys",
    "time",
    "types",
    "typing",
    "typing_extensions",
    "uuid",
    "aiosql",
    "alembic",
    "asyncpg",
    "bcrypt",
    "fastapi",
    "jwt",
    "loguru",
    "passlib",
    "pydantic",
    "pypika",
    "slugify",
    "sqlalchemy",
    "starlette",
    "urllib",
    "uvicorn",
];

const SYS: [&str; 5] = ["stderr", "stdout", "argv", "exit", "version_info"];

fn known(path: &str) -> bool {
    let top = path.split('.').next().unwrap_or("");
    let looks_up = ["logging.config", "pydantic.utils", "uvicorn.importer"];
    KNOWN.contains(&top)
        && !looks_up.iter().any(|d| path.starts_with(d))
        && (top != "urllib" || path == "urllib.parse")
}

/// Tests and migrations: the server runs neither, unless it imports one, and
/// that closes.
fn aside(path: &str) -> bool {
    is_test(path) || path.split('/').rev().skip(1).any(|d| d == "migrations")
}

/// The dotted names of the project's modules and folders.
struct Own {
    modules: Vec<String>,
    /// The modules of the tests; they are not indexed.
    tests: Vec<String>,
    /// Modules where some name is an app or a router.
    holding: Vec<usize>,
}

fn dotted(path: &str) -> String {
    let stem = path.trim_end_matches(".py").replace('/', ".");
    stem.trim_end_matches(".__init__").to_owned()
}

/// `a` names `b` by its last parts, or the other way.
fn tail(a: &str, b: &str) -> bool {
    a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}"))
}

impl Own {
    fn new(project: &Project, index: &Index<'_>, outside: &[usize]) -> Self {
        let mut modules = Vec::new();
        for m in &index.modules {
            let parts: Vec<&str> = m.name.split('.').collect();
            modules.extend((1..=parts.len()).map(|n| parts[..n].join(".")));
        }
        let tests = project
            .files
            .iter()
            .filter(|f| f.path.ends_with(".py") && aside(&f.path))
            .map(|f| dotted(&f.path))
            .collect();
        let holding = outside
            .iter()
            .copied()
            .filter(|m| {
                nodes(index, *m)
                    .into_iter()
                    .any(|(s, n)| router(index, s, n))
            })
            .collect();
        Own {
            modules,
            tests,
            holding,
        }
    }

    /// Whether the module of this name, or one below it, holds an app.
    fn holds(&self, index: &Index<'_>, name: &str) -> bool {
        self.holding.iter().any(|m| {
            let held = &index.modules[*m].name;
            held == name || held.starts_with(&format!("{name}."))
        })
    }
}

/// An import not at the top of a module or of a function: in `try`, `if`, ...
fn in_a_branch(node: Node<'_>) -> bool {
    let mut at = node.parent();
    while let Some(n) = at {
        match n.kind() {
            "module" | "function_definition" => return false,
            "block" => {}
            _ => return true,
        }
        at = n.parent();
    }
    false
}

/// Rules 8 and 13: why this import closes the project.
fn import_refused(index: &Index<'_>, own: &Own, scope: usize, node: Node<'_>) -> Option<String> {
    let from = match node.kind() {
        "import_statement" => None,
        "import_from_statement" => Some(node.child_by_field_name("module_name")?),
        "future_import_statement" => return None,
        _ => return None,
    };
    let text = |n: Node<'_>| index.source(scope, n).replace([' ', '\n'], "");
    let mut cursor = node.walk();
    // Each name as written and the node that binds it.
    let names: Vec<(String, Node<'_>)> = node
        .children_by_field_name("name", &mut cursor)
        .map(|n| {
            let written = n.child_by_field_name("name").unwrap_or(n);
            // The identifier the statement binds, so that it can be read.
            let bound = n
                .child_by_field_name("alias")
                .or_else(|| children(written).last().copied());
            (text(written), bound.unwrap_or(written))
        })
        .collect();
    let star = children(node).iter().any(|c| c.kind() == "wildcard_import");
    let written = from.map(text);
    let relative = written.as_deref().is_some_and(|w| w.starts_with('.'));
    // `sys` under another name, or one of its names, is not followed.
    let renamed = names
        .iter()
        .any(|(n, bound)| n == "sys" && index.source(scope, *bound) != "sys");
    let of_sys =
        written.as_deref() == Some("sys") && !names.iter().all(|(n, _)| SYS.contains(&n.as_str()));
    if renamed || of_sys {
        return Some("`sys` is imported in a way that is not on the list".into());
    }
    let base = written.as_deref().unwrap_or("").trim_start_matches('.');
    let joined = |n: &str| match base.is_empty() {
        true => n.to_owned(),
        false => format!("{base}.{n}"),
    };
    // The module of the statement and each thing below it.
    let mut wanted: Vec<String> = names.iter().map(|(n, _)| joined(n)).collect();
    wanted.extend((!base.is_empty()).then(|| base.to_owned()));
    if wanted.iter().any(|w| {
        own.tests
            .iter()
            .any(|t| t == w || t.ends_with(&format!(".{w}")))
    }) {
        return Some("a file of the tests or of the migrations is imported".into());
    }
    let modules: Vec<&str> = match from {
        Some(_) => vec![base],
        None => names.iter().map(|(n, _)| n.as_str()).collect(),
    };
    for module in modules {
        let exact = own.modules.iter().any(|m| m == module);
        if !relative && !exact && known(module) {
            // `from logging import config` is `logging.config`.
            if from.is_some() && (star || !names.iter().all(|(n, _)| known(&joined(n)))) {
                return Some(format!("`{module}` gives a name that is not on the list"));
            }
            continue;
        }
        if !relative && !exact {
            return Some(if own.modules.iter().any(|m| tail(m, module)) {
                format!("`{module}` does not name one module of the project for certain")
            } else {
                format!("`{module}` is not on the list of known imports")
            });
        }
        if in_a_branch(node) {
            return Some(format!("`{module}` is imported only in some cases"));
        }
        if star {
            return Some(format!("`{module}` is star-imported"));
        }
        // A name that holds an app, or comes from a module that does, is
        // followed, or nothing is known of what is done with it.
        let unread = from.is_some()
            && names.iter().any(|(name, bound)| {
                let value = index.eval(scope, *bound, 1);
                if own.modules.contains(&joined(name)) {
                    own.holds(index, &joined(name))
                        && !matches!(value, Value::Module(_) | Value::Folder(_))
                } else {
                    (own.holds(index, module) || relative && !own.holding.is_empty())
                        && matches!(value, Value::Unknown | Value::External(_) | Value::Made(_))
                }
            });
        if unread {
            return Some(format!("what `{module}` gives is not followed"));
        }
    }
    None
}

/// Rules 10 and 11: names are not looked up by text, and nothing of the
/// framework is replaced.
fn reaches_by_name(index: &Index<'_>, scope: usize, node: Node<'_>) -> bool {
    let library = |d: &str| d.starts_with("fastapi") || d.starts_with("starlette");
    match node.kind() {
        "assignment" | "augmented_assignment" => {
            let Some(left) = node
                .child_by_field_name("left")
                .filter(|l| l.kind() == "attribute")
            else {
                return false;
            };
            let Some(o) = left.child_by_field_name("object") else {
                return false;
            };
            // `handler.__defaults__ = ..` changes what a route asks for.
            let dunder = left
                .child_by_field_name("attribute")
                .is_some_and(|a| index.source(scope, a).starts_with("__"));
            // `app.state.name` is the project's own place.
            let state = index
                .source(scope, o)
                .split('.')
                .any(|part| part == "state");
            // A name of a module is not set from outside it.
            let module = matches!(index.eval(scope, o, 1), Value::Module(_) | Value::Folder(_));
            dunder || module || !state && external(index, scope, o).is_some_and(|d| library(&d))
        }
        // `sys` reaches every module: only its streams and arguments, and only
        // by that name.
        "identifier" if index.source(scope, node) == "sys" => !node.parent().is_some_and(|p| {
            p.kind() == "dotted_name"
                || p.kind() == "attribute"
                    && p.child_by_field_name("object") == Some(node)
                    && p.child_by_field_name("attribute")
                        .is_some_and(|a| SYS.contains(&index.source(scope, a)))
        }),
        "call" => {
            let Some(function) = node.child_by_field_name("function") else {
                return false;
            };
            let Some(called) = external(index, scope, function) else {
                return false;
            };
            let of_module = || {
                node.child_by_field_name("arguments")
                    .and_then(|l| children(l).first().copied())
                    .is_some_and(|a| {
                        matches!(index.eval(scope, a, 1), Value::Module(_) | Value::Folder(_))
                            || external(index, scope, a).is_some_and(|d| library(&d))
                    })
            };
            match called.strip_prefix("builtins.").unwrap_or(&called) {
                "eval" | "exec" | "globals" | "locals" | "__import__" => true,
                "setattr" | "getattr" | "vars" => of_module(),
                other => other.starts_with("importlib."),
            }
        }
        _ => false,
    }
}

/// Why no address of the project may open.
pub(super) fn unknown(project: &Project, index: &Index<'_>) -> Option<String> {
    let outside: Vec<usize> = (0..index.modules.len())
        .filter(|m| !aside(&index.modules[*m].file.path))
        .collect();
    let at = |module: usize, node: Node<'_>| {
        format!(
            "({}:{})",
            index.modules[module].file.path,
            node.start_position().row + 1
        )
    };
    let own = Own::new(project, index, &outside);
    let apps = index
        .routers
        .iter()
        .filter(|(key, (app, ..))| *app && outside.contains(&key.0))
        .count();
    if apps > 1 {
        return Some(
            "the project makes more than one app, and which one is served is not read: \
             convert the project of the served app alone"
                .into(),
        );
    }
    for &module in &outside {
        for (scope, node) in nodes(index, module) {
            if let Some(why) = import_refused(index, &own, scope, node) {
                return Some(format!("{why} {}", at(module, node)));
            }
            if reaches_by_name(index, scope, node) {
                return Some(format!(
                    "a name is reached or replaced at run time {}",
                    at(module, node)
                ));
            }
            if node.kind() == "class_definition" {
                let based = node
                    .child_by_field_name("superclasses")
                    .is_some_and(|bases| {
                        children(bases).iter().any(|b| {
                            let written = index.source(scope, *b);
                            MAKERS.contains(&written.rsplit('.').next().unwrap_or(written))
                                || external(index, scope, *b)
                                    .is_some_and(|d| MAKERS.iter().any(|m| d.ends_with(m)))
                        })
                    });
                if based {
                    return Some(format!(
                        "a project class of an app or a router is not read {}",
                        at(module, node)
                    ));
                }
                continue;
            }
            // Rule 9: `request.app` is only read for its state.
            if node.kind() == "attribute"
                && node
                    .child_by_field_name("attribute")
                    .is_some_and(|a| index.source(scope, a) == "app")
                && !node.child_by_field_name("object").is_some_and(|o| {
                    matches!(index.eval(scope, o, 1), Value::Module(_) | Value::Folder(_))
                })
                && !node.parent().is_some_and(|p| {
                    p.kind() == "dotted_name"
                        || p.child_by_field_name("attribute")
                            .is_some_and(|a| index.source(scope, a) == "state")
                })
            {
                return Some(format!(
                    "the app is reached through an object {}",
                    at(module, node)
                ));
            }
            // A module that holds an app is not handed on as a value.
            if matches!(node.kind(), "identifier" | "attribute")
                && matches!(index.eval(scope, node, 1), Value::Module(m) if own.holding.contains(&m))
                && !node.parent().is_some_and(|p| {
                    p.kind() == "keyword_argument" && p.child_by_field_name("name") == Some(node)
                        || matches!(
                            p.kind(),
                            "attribute"
                                | "dotted_name"
                                | "aliased_import"
                                | "import_from_statement"
                                | "import_statement"
                                | "relative_import"
                        )
                })
            {
                return Some(format!(
                    "a module with an app is used as a value {}",
                    at(module, node)
                ));
            }
            // A parameter of that name is not the router.
            let parameter = node.parent().is_some_and(|p| {
                matches!(p.kind(), "parameters" | "typed_parameter")
                    || matches!(p.kind(), "default_parameter" | "typed_default_parameter")
                        && p.child_by_field_name("name") == Some(node)
            });
            if parameter {
                continue;
            }
            if !router(index, scope, node) {
                continue;
            }
            // Names inside imports and inside a longer router expression.
            let inside = node.parent().is_some_and(|p| {
                matches!(
                    p.kind(),
                    "dotted_name" | "aliased_import" | "import_from_statement"
                ) || p.kind() == "attribute" && p.child_by_field_name("attribute") == Some(node)
                    || p.kind() == "keyword_argument" && p.child_by_field_name("name") == Some(node)
            });
            if !inside && !used(index, scope, node) {
                return Some(format!(
                    "an app or a router is used in a way that is not read {}",
                    at(module, node)
                ));
            }
        }
    }
    for (key, (_, call, scope)) in &index.routers {
        if !outside.contains(&key.0) {
            continue;
        }
        let own = call
            .child_by_field_name("function")
            .and_then(|f| external(index, *scope, f))
            .is_some_and(|d| {
                d.starts_with("fastapi.") && MAKERS.iter().any(|m| d.rsplit('.').next() == Some(*m))
            });
        // Rule 12: the name it is bound to means only it.
        let twice = call
            .parent()
            .filter(|p| p.kind() == "assignment")
            .and_then(|p| p.child_by_field_name("left"))
            .is_some_and(|l| index.eval(*scope, l, 1) != Value::Router(key.0, key.1));
        if twice || !own || !call_known(index, *scope, *call, Some(&APP_KEYWORDS), 0, true) {
            return Some(format!(
                "how an app or a router is made is not read {}",
                at(key.0, *call)
            ));
        }
    }
    None
}

/// Rule 7: every decorator of the handler registers it on a router.
pub(super) fn route_decorators(index: &Index<'_>, f: usize) -> bool {
    let function = &index.functions[f];
    function.decorators.iter().all(|d| {
        let written = match d.kind() {
            "decorator" => children(*d).first().copied(),
            _ => Some(*d),
        };
        written
            .map(bare)
            .filter(|c| c.kind() == "call")
            .and_then(|c| c.child_by_field_name("function"))
            .filter(|n| n.kind() == "attribute")
            .is_some_and(|n| {
                let verb = n
                    .child_by_field_name("attribute")
                    .map(|a| index.source(function.outer, a));
                verb.is_some_and(|v| VERBS.contains(&v))
                    && n.child_by_field_name("object")
                        .is_some_and(|o| router(index, function.outer, o))
            })
    })
}

/// Whether one address can match both path patterns.
pub(super) fn overlap(a: &str, b: &str) -> bool {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split('/').collect(), b.split('/').collect());
    let rest = |s: &&str| s.starts_with("{*") || s.contains(":path}");
    let param = |s: &str| s.starts_with('{');
    for (x, y) in a.iter().zip(&b) {
        if rest(x) || rest(y) {
            return true;
        }
        if x != y && !(param(x) && !y.is_empty()) && !(param(y) && !x.is_empty()) {
            return false;
        }
    }
    a.len() == b.len()
}
