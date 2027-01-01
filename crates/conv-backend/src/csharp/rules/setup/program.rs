//! Statements written directly in `Program.cs` that the set-up readers know
//! from set-up methods (rule book 2.13h). Each is one exact shape; anything
//! else is not accepted and the routes stay closed.

use std::collections::BTreeSet;

use conv_core::model::Project as Sources;
use tree_sitter::Node;

use super::super::behaviours::{Read, child, named_children, walk};
use super::database::{CONNECT, TAKEN, arguments, derives, lambda, literal, type_of};
use super::{All, Setup, called, login, variables};

/// Karan reviews before this is turned on (row 3009).
pub(in super::super) const KARAN_REVIEWED_PROGRAM: bool = false;

#[cfg(test)]
std::thread_local! {
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(KARAN_REVIEWED_PROGRAM) };
}

/// Runs `test` as if the switch said `on`.
#[cfg(test)]
pub(in super::super) fn with_program<T>(on: bool, test: impl FnOnce() -> T) -> T {
    let before = OPEN.replace(on);
    let found = test();
    OPEN.set(before);
    found
}

pub(in super::super) fn opens() -> bool {
    #[cfg(test)]
    let on = OPEN.get();
    #[cfg(not(test))]
    let on = KARAN_REVIEWED_PROGRAM;
    on
}

/// `receiver.Name<..>(..)` of a statement, with the name as written.
fn invoked<'a, 't>(file: &Read<'a>, node: Node<'t>) -> Option<(String, &'a str, Vec<Node<'t>>)> {
    let (receiver, method) = called(file, node)?;
    Some((receiver, method, arguments(node)?))
}

/// The one expression of a lambda body: itself, or the only statement.
fn only<'t>(body: Node<'t>) -> Option<Node<'t>> {
    if body.kind() != "block" {
        return Some(body);
    }
    match named_children(body)[..] {
        [one] if one.kind() == "expression_statement" => one.named_child(0),
        _ => None,
    }
}

fn number(file: &Read<'_>, node: Node<'_>) -> bool {
    node.kind() == "integer_literal" && file.text(node).chars().all(|c| c.is_ascii_digit())
}

/// The options of the provider: what only says where migrations are, or what is
/// done after a failure.
fn provider_option(file: &Read<'_>, parameter: &str, node: Node<'_>) -> bool {
    let Some((receiver, method, given)) = invoked(file, node) else {
        return false;
    };
    receiver == parameter
        && match (method, given.as_slice()) {
            ("MigrationsAssembly", [name]) => literal(file, *name).is_some(),
            ("EnableRetryOnFailure", []) => true,
            ("EnableRetryOnFailure" | "CommandTimeout", [n]) => number(file, *n),
            _ => false,
        }
}

/// `AddDbContext<C>(o => o.UseX(configuration.GetConnectionString("..")))`,
/// with the one provider the new app has.
fn database(
    all: &All<'_>,
    file: &Read<'_>,
    configuration: &str,
    dialect: &str,
    node: Node<'_>,
) -> Option<()> {
    let (_, wanted) = CONNECT.iter().find(|(d, _)| *d == dialect)?;
    if TAKEN
        .iter()
        .chain(&[
            "MigrationsAssembly",
            "EnableRetryOnFailure",
            "CommandTimeout",
        ])
        .any(|n| all.methods.contains_key(n))
    {
        return None;
    }
    derives(all, type_of(file, node)?, "DbContext", 0).then_some(())?;
    let [given] = arguments(node)?[..] else {
        return None;
    };
    let (options, body) = lambda(file, given)?;
    let used = only(body)?;
    let (receiver, method, given) = invoked(file, used)?;
    (receiver == options && method == *wanted).then_some(())?;
    let (address, rest) = given.split_first()?;
    let (from, name, keys) = invoked(file, *address)?;
    let [key] = keys[..] else { return None };
    (from == configuration && name == "GetConnectionString").then_some(())?;
    literal(file, key)?;
    match rest {
        [] => Some(()),
        [more] => {
            let (parameter, body) = lambda(file, *more)?;
            let lines = match body.kind() {
                "block" => named_children(body)
                    .into_iter()
                    .filter(|n| n.kind() != "comment")
                    .map(|n| {
                        (n.kind() == "expression_statement")
                            .then(|| n.named_child(0))
                            .flatten()
                    })
                    .collect::<Option<Vec<_>>>()?,
                _ => vec![body],
            };
            lines
                .into_iter()
                .all(|line| provider_option(file, &parameter, line))
                .then_some(())
        }
        _ => None,
    }
}

/// `AddScoped<I>(p => p.GetRequiredService<C>())`, `C` a class of the project
/// that is an `I`; or `AddScoped(typeof(I<>), typeof(C<>))` of the project.
pub(super) fn registration(all: &All<'_>, file: &Read<'_>, node: Node<'_>) -> bool {
    let Some((_, method, given)) = invoked(file, node) else {
        return false;
    };
    if !matches!(method, "AddScoped" | "AddSingleton" | "AddTransient")
        || all.methods.contains_key(method)
        || all.methods.contains_key("GetRequiredService")
    {
        return false;
    }
    match given.as_slice() {
        [factory] => (|| {
            let service = type_of(file, node)?;
            let (provider, body) = lambda(file, *factory)?;
            let (receiver, asked, none) = invoked(file, body)?;
            let made = type_of(file, body)?;
            (receiver == provider
                && asked == "GetRequiredService"
                && none.is_empty()
                && derives(all, made, service, 0))
            .then_some(())
        })()
        .is_some(),
        [service, class] => {
            let open = |n: Node<'_>| {
                let written = file.tight(n);
                let name = written.strip_prefix("typeof(")?.strip_suffix("<>)")?;
                all.harmless(name, 0).then(|| name.to_owned())
            };
            let name = file.field(node.child_by_field_name("function").unwrap_or(node), "name");
            !name.contains('<')
                && open(*service)
                    .zip(open(*class))
                    .is_some_and(|(of, made)| derives(all, &made, &of, 0))
        }
        _ => false,
    }
}

/// The login set-up written in `Program.cs`, converted or nothing.
fn bearer(
    all: &All<'_>,
    project: &Sources,
    file: &Read<'_>,
    statement: Node<'_>,
) -> Option<String> {
    // Names only the key check of a set-up method rests on.
    const CHECKS: [&str; 4] = ["Distinct", "Count", "GetString", "Contains"];
    (super::super::auth::opens() && login::clear(all, project, &CHECKS)).then_some(())?;
    let block = format!("{{\n{}\n}}", file.text(statement));
    let files = all.files.iter().map(|f| f.text).collect::<Vec<_>>();
    super::super::auth::options_code(&block, &files, &|| crate::csharp::data::facts(project))
}

/// Accepts the statements of the program that are known, into `out`.
pub(super) fn read(all: &All<'_>, project: &Sources, dialect: Option<&str>, out: &mut Setup) {
    if !opens() {
        return;
    }
    let programs: Vec<_> = all
        .files
        .iter()
        .filter_map(|file| {
            let (builders, apps) = variables(file);
            let one = |set: BTreeSet<String>| (set.len() == 1).then(|| set.into_iter().next())?;
            Some((file, one(builders)?, one(apps)?))
        })
        .collect();
    let [(file, builder, app)] = programs.as_slice() else {
        return;
    };
    let services = format!("{builder}.Services");
    let configuration = format!("{builder}.Configuration");
    let authenticated =
        format!("{services}.AddAuthentication(JwtBearerDefaults.AuthenticationScheme)");
    let times = |word: &str| {
        all.files
            .iter()
            .flat_map(|f| {
                walk(f.tree.root_node())
                    .into_iter()
                    .filter(|n| n.kind() == "identifier" && f.text(*n) == word)
            })
            .count()
    };
    for global in named_children(file.tree.root_node()) {
        if global.kind() != "global_statement" {
            continue;
        }
        let Some(statement) = child(global, "expression_statement") else {
            continue;
        };
        let Some(call) = statement.named_child(0) else {
            continue;
        };
        let Some((receiver, method, given)) = invoked(file, call) else {
            continue;
        };
        let framework = !all.methods.contains_key(method);
        let accepted = if !framework {
            false
        } else if receiver == services {
            match method {
                "AddDbContext" => {
                    times(method) == 1
                        && dialect
                            .is_some_and(|d| database(all, file, &configuration, d, call).is_some())
                }
                "AddScoped" | "AddSingleton" | "AddTransient" => registration(all, file, call),
                "AddMemoryCache" | "AddHealthChecks" => given.is_empty(),
                _ => false,
            }
        } else if receiver == authenticated && method == "AddJwtBearer" {
            out.jwt = bearer(all, project, file, statement);
            out.jwt_database = out.jwt.is_some() && dialect.is_some();
            out.jwt.is_some()
        } else if receiver == *app && method == "MapHealthChecks" {
            let fine = matches!(given[..], [path] if literal(file, path).is_some());
            if fine {
                out.unserved.insert(
                    method.to_owned(),
                    "the health check is not served by the new app".to_owned(),
                );
            }
            fine
        } else {
            false
        };
        if accepted {
            out.program.insert(file.text(statement).to_owned());
        }
    }
}
