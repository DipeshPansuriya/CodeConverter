//! What may be written (row 2920): per table, the column the database fills,
//! the tables it points to, and why no write of it is converted. A write that
//! is not exactly EF's is worse than none, so a doubt refuses it.

use std::collections::BTreeMap;

use conv_core::model::SourceFile;
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::read::{Code, all, text};
use super::save_hook::{self, Conflict};
use super::transaction;
use super::{DataModel, Generated};
use crate::csharp::syntax;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Writes {
    pub context: String,
    pub class: String,
    /// The key column the database numbers.
    pub identity: Option<String>,
    /// Classes of the tables this one has a foreign key to.
    pub parents: Vec<String>,
    /// Column properties that hold a date and time.
    pub dates: Vec<String>,
    pub refused: Option<String>,
    /// The override of `SaveChangesAsync` that every save goes through.
    pub conflict: Option<Conflict>,
    /// Why the change tracker is not used: something that may change what a
    /// save does is not on the list of what is known. `refused` holds too.
    #[serde(default)]
    pub unknown: Option<String>,
    /// Every request but a marked one is handled inside a transaction of this
    /// context, and nothing watches the order of its writes.
    #[serde(default)]
    pub wrapped: bool,
    /// The members the class's own declaration asks of other objects.
    #[serde(default)]
    pub asks: Vec<String>,
}

/// The members of a context that may override what `DbContext` does.
/// `SaveChangesAsync` is read by `save_hook`, which refuses any other shape.
const OVERRIDES: &[&str] = &["OnModelCreating", "SaveChangesAsync"];

/// What a registration of a context may call.
const REGISTERS: &[&str] = &[
    "UseSqlite",
    "UseNpgsql",
    "UseSqlServer",
    "GetConnectionString",
];

/// The names called in the arguments of each `AddDbContext` of a text.
fn called_in_registrations(text: &str) -> Option<String> {
    for (at, word) in text.match_indices("AddDbContext") {
        let after = &text[at + word.len()..];
        let after = match after.strip_prefix('<') {
            Some(rest) => rest.split_once('>')?.1,
            None => after,
        };
        // A pool or a factory is another life of the context.
        let Some(arguments) = after.strip_prefix('(') else {
            return Some("a registration that is not `AddDbContext(..)`".to_owned());
        };
        let mut depth = 1i32;
        let mut name = String::new();
        for c in arguments.chars() {
            if c.is_alphanumeric() || c == '_' {
                name.push(c);
                continue;
            }
            if c == '(' {
                depth += 1;
                if !name.is_empty() && !REGISTERS.contains(&name.as_str()) {
                    return Some(format!("`AddDbContext` calls `{name}`"));
                }
            }
            depth -= i32::from(c == ')');
            if depth == 0 {
                break;
            }
            // `a . B (` keeps its name up to the bracket.
            if !c.is_whitespace() {
                name.clear();
            }
        }
    }
    None
}

/// The name a call is made by: `UseSqlite` of `o.UseSqlite<T>(..)`.
fn called(node: Node<'_>, source: &str) -> String {
    let mut name = node
        .child_by_field_name("function")
        .or_else(|| node.child_by_field_name("type"));
    while let Some(part) = name.and_then(|n| n.child_by_field_name("name")) {
        name = Some(part);
    }
    let written = name.map_or("", |n| text(n, source));
    syntax::bare(written.split('<').next().unwrap_or_default())
}

/// The context of `AddDbContext<C>(..)`, if the node is such a call.
fn registration<'s>(node: Node<'_>, source: &'s str) -> Option<&'s str> {
    let mut name = node.child_by_field_name("function")?;
    while let Some(part) = name.child_by_field_name("name") {
        name = part;
    }
    let (head, rest) = text(name, source).split_once('<')?;
    (syntax::bare(head.trim()) == "AddDbContext").then_some(())?;
    Some(rest.trim_end_matches('>').rsplit(['.', ',']).next()?.trim())
}

/// [`called_in_registrations`] by the tree, where a bracket in a comment or a
/// literal ends nothing.
fn called_in_tree(code: &Code) -> Option<String> {
    for (file, tree) in &code.files {
        for node in all(tree.root_node()) {
            if node.kind() != "invocation_expression" || called(node, &file.text) != "AddDbContext"
            {
                continue;
            }
            let Some(arguments) = node.child_by_field_name("arguments") else {
                continue;
            };
            let other = all(arguments)
                .into_iter()
                .filter(|n| {
                    matches!(
                        n.kind(),
                        "invocation_expression" | "object_creation_expression"
                    )
                })
                .map(|n| called(n, &file.text))
                .find(|name| !REGISTERS.contains(&name.as_str()));
            if let Some(name) = other {
                return Some(format!("`AddDbContext` calls `{name}`"));
            }
        }
    }
    None
}

/// An override that may change what a save does, read from the tree.
fn overridden(code: &Code, context: &str) -> Option<String> {
    for (file, tree) in &code.files {
        for node in all(tree.root_node()) {
            let mut cursor = node.walk();
            let overrides = node
                .children(&mut cursor)
                .any(|c| c.kind() == "modifier" && text(c, &file.text) == "override");
            if !overrides {
                continue;
            }
            let name = node
                .child_by_field_name("name")
                .map_or_else(String::new, |n| syntax::bare(text(n, &file.text)));
            if name == "Equals" || name == "GetHashCode" {
                return Some("a type overrides equality".to_owned());
            }
            let mut owner = node.parent();
            while owner.is_some_and(|n| n.kind() != "class_declaration") {
                owner = owner.and_then(|n| n.parent());
            }
            let of_context = owner
                .and_then(|o| o.child_by_field_name("name"))
                .map(|n| syntax::bare(text(n, &file.text)))
                .is_some_and(|owner| {
                    owner == context
                        || code
                            .classes
                            .get(&owner)
                            .is_some_and(|c| c.bases.iter().any(|b| b == context))
                });
            if of_context && !OVERRIDES.contains(&name.as_str()) {
                return Some(format!("`{context}` overrides `{name}`"));
            }
        }
    }
    None
}

/// Whether an interceptor is added outside the call that registers one context.
fn untied_interceptor(code: &Code, contexts: &BTreeMap<&str, Option<String>>) -> bool {
    code.files.iter().any(|(file, tree)| {
        all(tree.root_node()).into_iter().any(|node| {
            if node.kind() != "identifier"
                || syntax::bare(text(node, &file.text)) != "AddInterceptors"
            {
                return false;
            }
            let mut at = node.parent();
            while let Some(up) = at {
                if let Some(context) = registration(up, &file.text) {
                    return !contexts.contains_key(context);
                }
                at = up.parent();
            }
            true
        })
    })
}

/// The words of a file as C# reads them, one space apart.
fn words(code: &Code) -> Vec<String> {
    code.files
        .iter()
        .map(|(file, tree)| {
            syntax::tokens(tree.root_node(), &file.text)
                .into_iter()
                .map(
                    |(token, _)| match token.starts_with('@') && !token.starts_with("@\"") {
                        true => &token[1..],
                        false => token,
                    },
                )
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// The text after the declaration of exactly the class `name`: `class Db` is
/// not found in `class DbModelSnapshot`.
fn after_class<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let word = format!("class {name}");
    text.match_indices(&word)
        .map(|(at, _)| &text[at + word.len()..])
        .find(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

fn declares(text: &str, name: &str) -> bool {
    after_class(text, name).is_some()
}

/// What of a context, its registration and its entities is not known.
fn unknown(code: &Code, sources: &[&SourceFile], context: &str) -> Option<String> {
    if let Some(why) = sources
        .iter()
        .find_map(|f| called_in_registrations(&f.text))
        .or_else(|| called_in_tree(code))
        .or_else(|| overridden(code, context))
        .or_else(|| {
            sources
                .iter()
                .any(|f| syntax::disguised(&f.text))
                .then(|| "a name is written in a way that hides it".to_owned())
        })
    {
        return Some(why);
    }
    for source in sources {
        let flat: Vec<&str> = source.text.split_whitespace().collect();
        let flat = flat.join(" ");
        if flat.contains("override bool Equals") || flat.contains("override int GetHashCode") {
            return Some("a type overrides equality".to_owned());
        }
        let of_context = code.classes.iter().any(|(name, class)| {
            (name == context || class.bases.iter().any(|b| b == context)) && declares(&flat, name)
        });
        if !of_context {
            continue;
        }
        for (at, word) in flat.match_indices("override ") {
            let member = flat[at + word.len()..]
                .split('(')
                .next()
                .and_then(|head| head.split_whitespace().last())
                .unwrap_or_default();
            if !OVERRIDES.contains(&member) {
                return Some(format!("`{context}` overrides `{member}`"));
            }
        }
    }
    None
}

/// Words that change what a save does, in any file.
const ANYWHERE: &[&str] = &[
    "SavingChanges +=",
    "SavedChanges +=",
    "SaveChangesFailed +=",
    "QueryTrackingBehavior",
    "AutoDetectChanges",
    "AutoTransaction",
    "AutoSavepoints",
    "EnableRetryOnFailure",
    "UseLazyLoadingProxies",
    "ReplaceService",
    // EF writes another statement for such a table.
    "HasTrigger",
];

/// Attributes that make the database or EF fill or check a column.
const ATTRIBUTES: &[&str] = &["ConcurrencyCheck", "Timestamp", "DatabaseGenerated"];

pub(super) fn of(model: &DataModel, code: &Code, sources: &[&SourceFile]) -> Vec<Writes> {
    // The tracker is set up outside an interceptor only: an interceptor reads
    // it, and its context is refused by its registration.
    let tracker = sources
        .iter()
        .any(|f| !reads_a_state_only(&f.text) && !f.text.contains("SaveChangesInterceptor"));
    let words = words(code);
    let anywhere = ANYWHERE
        .iter()
        .find(|w| {
            sources.iter().any(|f| f.text.contains(*w)) || words.iter().any(|f| f.contains(*w))
        })
        .copied()
        .or_else(|| tracker.then_some("ChangeTracker"))
        .or_else(|| {
            sources
                .iter()
                .any(|f| syntax::disguised(&f.text))
                .then_some("a name written in a way that hides it")
        });
    let mut contexts: BTreeMap<&str, Option<String>> = BTreeMap::new();
    let mut hooks: BTreeMap<&str, Conflict> = BTreeMap::new();
    let saves = |name: &str| matches!(name, "SaveChanges" | "SaveChangesAsync");
    for entity in &model.entities {
        contexts.entry(&entity.context).or_insert_with(|| {
            let count = code.classes.get(&entity.context).map_or(0, |c| {
                c.methods.iter().filter(|(name, _, _)| saves(name)).count()
            });
            // A context that derives from this one may be the one that runs.
            let derived = code.classes.values().any(|c| {
                c.bases
                    .iter()
                    .any(|b| b.rsplit('.').next() == Some(&entity.context))
                    && c.methods.iter().any(|(name, _, _)| saves(name))
            });
            let hook = (count == 1)
                .then(|| save_hook::of(&entity.context, sources))
                .flatten();
            if let Some(word) = anywhere {
                Some(format!("the source uses {word}"))
            } else if derived || (count > 0 && hook.is_none()) {
                Some(format!("`{}` overrides SaveChanges", entity.context))
            } else {
                if let Some(hook) = hook {
                    hooks.insert(&entity.context, hook);
                }
                None
            }
        });
    }
    for source in sources {
        for (at, _) in source.text.match_indices("AddInterceptors") {
            match registered(&source.text[..at]) {
                Some(context) if contexts.contains_key(context) => {
                    contexts.insert(context, Some(format!("`{context}` has an interceptor")));
                }
                // An interceptor that is not tied to one context may be on any.
                _ => {
                    for refused in contexts.values_mut() {
                        refused.get_or_insert_with(|| "an interceptor is added".to_owned());
                    }
                }
            }
        }
    }
    if untied_interceptor(code, &contexts) {
        for refused in contexts.values_mut() {
            refused.get_or_insert_with(|| "an interceptor is added".to_owned());
        }
    }
    model
        .entities
        .iter()
        .map(|entity| {
            let identity = entity
                .columns
                .iter()
                .find(|c| c.generated == Generated::Identity)
                .map(|c| c.name.clone());
            let marked = code.classes.get(&entity.class).and_then(|class| {
                class.properties.iter().find_map(|p| {
                    p.attributes
                        .iter()
                        .find(|a| {
                            ATTRIBUTES.contains(&a.name.as_str())
                                && !a.args.iter().any(|v| v.ends_with("None"))
                        })
                        .map(|a| format!("`{}` has [{}]", p.name, a.name))
                })
            });
            let filled = entity
                .columns
                .iter()
                .any(|c| matches!(c.generated, Generated::Client | Generated::HiLo(_)));
            let refused = contexts
                .get(entity.context.as_str())
                .cloned()
                .flatten()
                .or(marked)
                .or_else(|| filled.then(|| "a key that EF makes before the insert".to_owned()))
                .or_else(|| {
                    (!entity.certain() || entity.key.is_empty())
                        .then(|| format!("`{}` is not certain", entity.class))
                });
            Writes {
                context: entity.context.clone(),
                class: entity.class.clone(),
                identity,
                parents: entity.foreign.iter().map(|f| f.principal.clone()).collect(),
                dates: entity
                    .columns
                    .iter()
                    .filter(|c| c.cs.starts_with("DateTime"))
                    .map(|c| c.property.clone())
                    .collect(),
                refused,
                conflict: hooks.get(entity.context.as_str()).cloned(),
                unknown: unknown(code, sources, &entity.context),
                wrapped: transaction::wraps(&entity.context, sources),
                asks: transaction::asked(&entity.class, sources),
            }
        })
        .collect()
}

/// Whether every use of the tracker asks one object's state and compares it:
/// that changes nothing any save writes. A body that does it is refused by
/// its own translation.
fn reads_a_state_only(text: &str) -> bool {
    let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    flat.match_indices("ChangeTracker").all(|(at, word)| {
        let asked = || {
            let rest = flat[at + word.len()..].strip_prefix(".Entries().First(")?;
            let (name, rest) = rest.split_once("=>")?;
            let rest = rest.strip_prefix(name)?.strip_prefix(".Entity==")?;
            let (object, rest) = rest.split_once(").State")?;
            let plain = |w: &str| w.chars().all(|c| c.is_alphanumeric() || c == '_');
            (plain(name) && plain(object) && rest.starts_with("==EntityState.")).then_some(())
        };
        asked().is_some()
    })
}

/// The `C` of the `AddDbContext<C>(..)` call still open where the text ends.
fn registered(before: &str) -> Option<&str> {
    let (_, call) = before.rsplit_once("AddDbContext")?;
    let (name, rest) = call.strip_prefix('<')?.split_once('>')?;
    let mut depth = 0i32;
    for (at, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth <= 0 && at > 0 {
            return None;
        }
    }
    (depth > 0).then(|| name.rsplit(['.', ',']).next().unwrap_or(name).trim())
}

#[cfg(test)]
mod tests {
    use super::{reads_a_state_only, registered};

    #[test]
    fn only_a_compared_state_leaves_saving_alone() {
        assert!(reads_a_state_only(
            "if (context.ChangeTracker\n .Entries().First(x => x.Entity == article).State\n == EntityState.Modified) { }"
        ));
        for other in [
            "context.ChangeTracker.Entries().First(x => x.Entity == a).State = EntityState.Modified;",
            "foreach (var e in ChangeTracker.Entries()) { }",
            "context.ChangeTracker.Clear();",
            "context.ChangeTracker.DetectChanges();",
        ] {
            assert!(!reads_a_state_only(other), "{other}");
        }
    }

    #[test]
    fn an_interceptor_is_tied_to_the_call_that_is_still_open() {
        let open = "s.AddDbContext<Todo>((sp, o) => { o.UseSqlite(x); o.";
        assert_eq!(registered(open), Some("Todo"));
        assert_eq!(
            registered("s.AddDbContext<Todo>(o => o.UseSqlite(x)); o."),
            None
        );
        assert_eq!(registered("o."), None);
    }
}
