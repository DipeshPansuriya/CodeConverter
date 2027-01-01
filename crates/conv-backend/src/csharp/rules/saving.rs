//! Saving (row 2983): the transaction a write runs in, read from the source's
//! own behaviour and context, and the switch for routes that write.

use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::behaviours::{Read, canon, child, head, named_children, walk};
use crate::csharp::data::Dialect;
use crate::csharp::syntax;
use std::collections::{BTreeMap, BTreeSet};

/// karan-security reviewed saving (row 3005): yes, for the dialects of
/// [`OPEN_DIALECTS`] only.
pub(super) const KARAN_REVIEWED_SAVING: bool = true;

/// The databases a write was judged on and karan-security said yes to
/// (rows 3005 and 3019), and SQL Server (rows 3023 and 3024).
const OPEN_DIALECTS: &[Dialect] = &[Dialect::Sqlite, Dialect::Postgres, Dialect::SqlServer];

#[cfg(test)]
std::thread_local! {
    /// What [`opens`] says in this test: what is shipped, unless the test
    /// asks for the other side with [`with_saving`].
    static SAVING: std::cell::Cell<bool> = const { std::cell::Cell::new(KARAN_REVIEWED_SAVING) };
}

/// Runs `test` as if the switch said `on`.
#[cfg(test)]
pub(super) fn with_saving<T>(on: bool, test: impl FnOnce() -> T) -> T {
    let before = SAVING.replace(on);
    let found = test();
    SAVING.set(before);
    found
}

/// Whether a write may be sent and a route that writes may open.
pub(super) fn opens() -> bool {
    #[cfg(test)]
    let on = SAVING.get();
    #[cfg(not(test))]
    let on = KARAN_REVIEWED_SAVING;
    on
}

/// [`opens`], for a project on `dialect`; `None`: no certain database.
pub(super) fn opens_on(dialect: Option<Dialect>) -> bool {
    opens() && dialect.is_some_and(|d| OPEN_DIALECTS.contains(&d))
}

/// Why a write of a project on `dialect` stays closed, with saving reviewed.
pub(super) fn closed_for(dialect: Option<Dialect>) -> Option<String> {
    if !opens() || opens_on(dialect) {
        return None;
    }
    let uses = match dialect {
        Some(d) => format!("this project uses {}", d.name()),
        None => "which database this project uses is not certain".to_owned(),
    };
    Some(format!(
        "writing is opened for SQLite, PostgreSQL and SQL Server only, and {uses}"
    ))
}

/// What a behaviour opens around a request it does not pass on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Transaction {
    /// The `DbContext` class it begins the transaction on.
    pub(super) context: String,
    /// The source asks for `Serializable` on a database that is not SQLite
    /// (SQLite's own transactions are serializable either way).
    pub(super) serializable: bool,
}

const BEGIN: &str = "BeginTransactionAsync";
const COMMIT: &str = "CommitTransactionAsync";
const ROLLBACK: &str = "RollbackTransactionAsync";

/// `Handle` after `if (request is Marker)`, the one shape taken.
const HANDLE: &str = "{ if (request is Marker) { return await NEXT; } R? result; \
    try { await context.BeginTransactionAsync(token); result = await NEXT; \
    await context.CommitTransactionAsync(token); } \
    CATCH { await context.RollbackTransactionAsync(); throw; } return result; }";

const COMMITS: &str = "{ try { if (current != null) { await current.CommitAsync(token); } } \
    catch { await RollbackTransactionAsync(); throw; } \
    finally { if (current != null) { await current.DisposeAsync(); } current = null; } }";

const ROLLS_BACK: &str = "{ try { if (current != null) { await current.RollbackAsync(); } } \
    finally { if (current != null) { await current.DisposeAsync(); } current = null; } }";

fn begins(level: &str) -> String {
    format!(
        "{{ if (current != null) {{ return; }} if (Database.IsRelational()) {{ current = \
         await Database.BeginTransactionAsync({level}token); }} }}"
    )
}

/// Whether `block` is `template`, the names in `given` read as its own.
fn is(text: &str, block: Node<'_>, template: &str, given: &BTreeMap<&str, &str>) -> bool {
    let shape = format!("class C {{ async void H() {template} }}");
    let Some(tree) = syntax::parse(&shape) else {
        return false;
    };
    let Some(expected) = walk(tree.root_node())
        .into_iter()
        .find(|n| n.kind() == "block")
    else {
        return false;
    };
    // The names of the template, numbered as `given` numbers the source's.
    let own: BTreeMap<&str, &str> = given
        .values()
        .map(|number| (number.trim_start_matches('$'), *number))
        .collect();
    canon(text, block, given) == canon(&shape, expected, &own)
}

/// The statements of a method that is `public async Task` with these
/// parameters and nothing else, and the parameters' names.
fn method<'a, 't>(
    file: &Read<'a>,
    node: Node<'t>,
    parameters: &[&str],
) -> Option<(Node<'t>, Vec<&'a str>)> {
    let plain = named_children(node)
        .into_iter()
        .all(|part| match part.kind() {
            "modifier" => matches!(file.text(part), "public" | "internal" | "async"),
            "identifier" | "parameter_list" | "block" => true,
            _ => file.text(part) == "Task",
        });
    plain.then_some(())?;
    let written: Vec<Node<'t>> = named_children(node.child_by_field_name("parameters")?);
    (written.len() == parameters.len()
        && written
            .iter()
            .zip(parameters)
            .all(|(p, ty)| file.field(*p, "type") == *ty))
    .then_some(())?;
    let names = written.iter().map(|p| file.field(*p, "name")).collect();
    let body = node
        .child_by_field_name("body")
        .filter(|b| b.kind() == "block")?;
    Some((body, names))
}

/// Every declaration or name of the project that `wanted` holds for.
fn nodes<'f, 'a>(
    files: &'f [Read<'a>],
    wanted: impl Fn(&Read<'a>, Node<'_>) -> bool + 'f,
) -> impl Iterator<Item = (&'f Read<'a>, Node<'f>)> {
    files.iter().flat_map(move |file| {
        walk(file.tree.root_node())
            .into_iter()
            .filter(|n| wanted(file, *n))
            .map(move |n| (file, n))
            .collect::<Vec<_>>()
    })
}

/// The class around `node`.
fn class_of<'t>(node: Node<'t>) -> Option<Node<'t>> {
    let mut at = node.parent();
    while let Some(up) = at.filter(|a| !a.kind().ends_with("class_declaration")) {
        at = up.parent();
    }
    at
}

fn bases<'a>(file: &Read<'a>, class: Node<'_>) -> Vec<&'a str> {
    child(class, "base_list").map_or_else(Vec::new, |list| {
        named_children(list)
            .into_iter()
            .map(|b| head(file.text(b)))
            .collect()
    })
}

/// Whether something in the project could give the calls of the transaction
/// another meaning, or another context than the handler's.
fn disturbed(files: &[Read<'_>], context: &str) -> bool {
    // A type or a method of its own under a name the shapes use.
    let shadowed = nodes(files, |f, n| {
        let name = f.field(n, "name");
        match n.kind() {
            "method_declaration" => matches!(
                name,
                "IsSqlite" | "IsRelational" | "CommitAsync" | "RollbackAsync" | "DisposeAsync"
            ),
            "property_declaration" => name == "Database",
            "using_directive" => matches!(name, "IsolationLevel" | "Exception" | "Task"),
            kind if kind.ends_with("_declaration") => matches!(
                name,
                "IsolationLevel" | "Exception" | "IDbContextTransaction" | "Task"
            ),
            _ => false,
        }
    })
    .next()
    .is_some();
    // Whoever sends from inside a handler would send inside the transaction.
    let nested = nodes(files, |f, n| {
        n.kind() == "identifier" && matches!(f.text(n), "IMediator" | "ISender" | "IPublisher")
    })
    .any(|(f, n)| !class_of(n).is_some_and(|c| f.field(c, "name").ends_with("Controller")));
    // A parameter of another class of the same context: EF may give the same
    // object, the new app would give another session.
    let classes: Vec<(&str, Vec<&str>)> = nodes(files, |_, n| n.kind() == "class_declaration")
        .map(|(f, n)| (f.field(n, "name"), bases(f, n)))
        .collect();
    let mut related = BTreeSet::from([context]);
    // ponytail: whole passes until nothing changes; few classes are contexts.
    loop {
        let before = related.len();
        for (name, of) in &classes {
            if of.iter().any(|b| related.contains(b)) {
                related.insert(name);
            }
            if related.contains(name) {
                related.extend(of.iter().filter(|b| classes.iter().any(|c| c.0 == **b)));
            }
        }
        if related.len() == before {
            break;
        }
    }
    related.remove(context);
    let other = nodes(files, |f, n| {
        n.kind() == "parameter" && related.contains(head(f.field(n, "type")))
    })
    .next()
    .is_some();
    shadowed || nested || other
}

/// The one method of this name in the project.
fn only<'f>(files: &'f [Read<'_>], wanted: &'static str) -> Option<Node<'f>> {
    let mut found = nodes(files, move |f, n| {
        n.kind() == "method_declaration" && f.field(n, "name") == wanted
    });
    let (_, node) = found.next()?;
    found.next().is_none().then_some(node)
}

/// The level of the context's `BeginTransactionAsync`, when it and the commit
/// and rollback are the shapes taken.
fn context_of(files: &[Read<'_>], name: &str) -> Option<bool> {
    let mut classes = nodes(files, |f, n| {
        n.kind() == "class_declaration" && f.field(n, "name") == name
    });
    let (file, class) = classes.next()?;
    classes.next().is_none().then_some(())?;
    let members = named_children(class.child_by_field_name("body")?);
    let fields: Vec<Node<'_>> = members
        .iter()
        .copied()
        .filter(|m| {
            m.kind() == "field_declaration" && file.tight(*m).contains("IDbContextTransaction")
        })
        .collect();
    let [field] = fields.as_slice() else {
        return None;
    };
    let current = walk(*field)
        .into_iter()
        .find(|n| n.kind() == "variable_declarator")
        .map(|d| file.field(d, "name"))?;
    (file.tight(*field) == format!("private IDbContextTransaction?{current};")
        || file.tight(*field) == format!("private IDbContextTransaction? {current};"))
    .then_some(())?;
    // The one method of this name in the project, and it is the context's.
    let one = |wanted| only(files, wanted).filter(|node| members.contains(node));
    let (begin, commit, rollback) = (one(BEGIN)?, one(COMMIT)?, one(ROLLBACK)?);
    let mut level = None;
    let (body, names) = method(file, begin, &["CancellationToken"])?;
    let given = BTreeMap::from([(current, "$current"), (names[0], "$token")]);
    let levels = ["Serializable", "ReadCommitted"];
    let mut asked = vec![(String::new(), false)];
    for other in levels {
        asked.push((format!("IsolationLevel.{other}, "), other == "Serializable"));
        for sqlite in levels {
            asked.push((
                format!("Database.IsSqlite() ? IsolationLevel.{sqlite} : IsolationLevel.{other}, "),
                other == "Serializable",
            ));
        }
    }
    for (written, serializable) in asked {
        if is(file.text, body, &begins(&written), &given) {
            level = Some(serializable);
        }
    }
    let level = level?;
    let (body, names) = method(file, commit, &["CancellationToken"])?;
    let given = BTreeMap::from([(current, "$current"), (names[0], "$token")]);
    is(file.text, body, COMMITS, &given).then_some(())?;
    let (body, _) = method(file, rollback, &[])?;
    let given = BTreeMap::from([(current, "$current")]);
    is(file.text, body, ROLLS_BACK, &given).then_some(())?;
    // Nothing else holds the field.
    let inside = |f: &Read<'_>, n: Node<'_>, held: &[Node<'_>]| {
        f.path == file.path
            && held
                .iter()
                .any(|h| h.start_byte() <= n.start_byte() && n.end_byte() <= h.end_byte())
    };
    nodes(files, |f, n| {
        n.kind() == "identifier" && f.text(n) == current
    })
    .all(|(f, n)| inside(f, n, &[*field, begin, commit, rollback]))
    .then_some(level)
}

/// The transaction of a behaviour that passes requests with `marker` on: the
/// one shape, on a context whose own methods are the shapes taken.
pub(super) fn transaction(
    files: &[Read<'_>],
    file: &Read<'_>,
    class: Node<'_>,
    marker: &str,
) -> Option<Transaction> {
    let parts = named_children(class);
    let part = |kind: &str| parts.iter().copied().find(|p| p.kind() == kind);
    let types: Vec<&str> = named_children(part("type_parameter_list")?)
        .into_iter()
        .map(|p| file.text(p))
        .collect();
    let primary = named_children(part("parameter_list")?);
    let [held] = primary.as_slice() else {
        return None;
    };
    let context = file.field(*held, "type");
    let handle = child(part("declaration_list")?, "method_declaration")?;
    let parameters = named_children(handle.child_by_field_name("parameters")?);
    let [asked, next, token] = parameters.as_slice() else {
        return None;
    };
    let (held, asked, next, token) = (
        file.field(*held, "name"),
        file.field(*asked, "name"),
        file.field(*next, "name"),
        file.field(*token, "name"),
    );
    let [request, response] = types.as_slice() else {
        return None;
    };
    let block = handle
        .child_by_field_name("body")
        .filter(|b| b.kind() == "block")?;
    let given = BTreeMap::from([
        (*request, "$T"),
        (*response, "$R"),
        (held, "$context"),
        (asked, "$request"),
        (next, "$next"),
        (token, "$token"),
        (marker, "$Marker"),
    ]);
    let written = file.text(handle.child_by_field_name("parameters")?);
    let call = match written.contains("MessageHandlerDelegate<") {
        true => "next(request, token)",
        false => "next()",
    };
    let shape = HANDLE.replace("NEXT", call);
    ["catch (Exception)", "catch"]
        .iter()
        .any(|c| is(file.text, block, &shape.replace("CATCH", c), &given))
        .then_some(())?;
    let serializable = context_of(files, context)?;
    // Only the behaviour and the context itself begin, commit or roll back.
    let elsewhere = nodes(files, |f, n| {
        n.kind() == "identifier" && matches!(f.text(n), BEGIN | COMMIT | ROLLBACK)
    })
    .any(|(f, n)| {
        !class_of(n).is_some_and(|c| {
            (f.path == file.path && c.id() == class.id()) || f.field(c, "name") == context
        })
    });
    if elsewhere {
        return None;
    }
    (!disturbed(files, context)).then(|| Transaction {
        context: context.to_owned(),
        serializable,
    })
}
