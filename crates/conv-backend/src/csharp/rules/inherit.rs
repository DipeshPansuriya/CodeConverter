//! Base classes of the project (rule 2.7). A class takes over the fields of
//! its bases, and their methods are called through a value of the base that
//! is made of those fields. Only where no value of a base can stand for a
//! derived class, and no call inside a base can reach an override.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Symbol, SymbolId, SymbolKind};
use tree_sitter::Node;

use super::body::{self, children};
use super::items::File;
use super::translate::{Tx, chains_this};
use super::types::{Kind, Project, Ty, generic, has, is_type};

const DEEPEST: usize = 16;

/// The mark of the index on a field or property with a start value.
pub(crate) const STARTS: char = '=';

/// What the bases of the project give, worked out once.
#[derive(Default)]
pub(super) struct Inherited {
    /// The members a class takes from its bases.
    members: BTreeMap<SymbolId, BTreeSet<SymbolId>>,
    /// Classes whose base is not converted, and why.
    refused: BTreeMap<SymbolId, &'static str>,
    /// Bases that declarations name as the type of a value. A class derived
    /// from one is converted; the base itself is not.
    held: BTreeSet<SymbolId>,
}

const HELD: &str = "it is abstract and used as a type, which needs a call by the object's type";

impl Inherited {
    pub(super) fn has(&self, class: &SymbolId, member: &SymbolId) -> bool {
        self.members.get(class).is_some_and(|m| m.contains(member))
    }

    /// Why the class is not converted; `itself` also asks whether it is a
    /// base that stands for others.
    pub(super) fn refused(&self, class: &SymbolId, itself: bool) -> Option<&'static str> {
        let held = (itself && self.held.contains(class)).then_some(HELD);
        self.refused.get(class).copied().or(held)
    }
}

/// The classes of the project `class` derives from, the nearest first.
fn chain<'a>(project: &Project<'a>, class: &'a Symbol) -> Vec<&'a Symbol> {
    let mut found: Vec<&'a Symbol> = Vec::new();
    let mut at = class;
    while found.len() < DEEPEST {
        let next = at.bases.iter().find_map(|base| {
            project
                .find(generic(project.closed_base(base)).0, Some(at))
                .filter(|s| matches!(s.kind, SymbolKind::Class | SymbolKind::Record))
        });
        match next {
            Some(base) if base.id != class.id && found.iter().all(|f| f.id != base.id) => {
                found.push(base);
                at = base;
            }
            _ => break,
        }
    }
    found
}

/// Words of a written type that could name a type.
fn words(written: &str) -> impl Iterator<Item = &str> {
    written
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
        .filter(|w| w.starts_with(char::is_alphabetic))
}

/// Types of the project that a declaration names as the type of a value.
fn held(project: &Project<'_>) -> BTreeSet<SymbolId> {
    let mut found = BTreeSet::new();
    for symbol in project.files.iter().flat_map(|f| &f.symbols) {
        let written = symbol
            .type_name
            .iter()
            .map(String::as_str)
            .filter(|_| symbol.kind != SymbolKind::Constructor)
            .chain(symbol.params.iter().map(|p| p.type_name.as_str()))
            // `IRepository<Base>` in a base list, not the base itself.
            .chain(
                symbol
                    .bases
                    .iter()
                    .filter_map(|b| Some(b.split_once('<')?.1)),
            );
        for word in written.flat_map(words) {
            if let Some(named) = project.find(word, Some(symbol)) {
                found.insert(named.id.clone());
            }
        }
    }
    found
}

fn is_member(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Field | SymbolKind::Property | SymbolKind::Method | SymbolKind::Accessor
    )
}

/// The members of `base` that a derived class has as its own.
fn passed_on<'a>(project: &Project<'a>, base: &'a Symbol) -> Vec<&'a Symbol> {
    project
        .members(&base.id)
        .iter()
        .copied()
        .filter(|m| is_member(m.kind) && !has(m, "static") && !has(m, "const"))
        // A private method is not there to call from a derived class.
        .filter(|m| m.kind != SymbolKind::Method || !private(m))
        .collect()
}

fn private(member: &Symbol) -> bool {
    !["public", "internal", "protected"]
        .iter()
        .any(|m| has(member, m))
}

/// Why `class` cannot take over what its bases have; else the members.
fn taken<'a>(
    project: &Project<'a>,
    class: &'a Symbol,
    bases: &[&'a Symbol],
) -> Result<Vec<&'a Symbol>, &'static str> {
    for one in std::iter::once(&class).chain(bases) {
        if one.kind != SymbolKind::Class {
            return Err("a record takes part, and records compare with their bases");
        }
        if !one.type_params.is_empty() {
            return Err("a generic class takes part");
        }
        if has(one, "partial") {
            return Err("a partial class takes part, its parts are not read together");
        }
        if one.bases.iter().any(|b| {
            let b = project.closed_base(b);
            !generic(b).1.is_empty() && bases.iter().any(|x| x.name == generic(b).0)
        }) {
            return Err("the base is generic");
        }
    }
    for base in bases {
        if !base.attributes.is_empty() {
            return Err("a base has an attribute");
        }
        for member in project.members(&base.id) {
            if has(member, "abstract") {
                return Err(
                    "a base has an abstract member, which needs a call by the object's type",
                );
            }
            if matches!(member.name.as_str(), "Equals" | "GetHashCode")
                || member.name.starts_with("operator ")
            {
                return Err("a base changes equality");
            }
        }
        let interface_with_members = base.bases.iter().any(|b| {
            project
                .find(generic(project.closed(b)).0, Some(base))
                .is_some_and(|i| {
                    i.kind == SymbolKind::Interface && !project.members(&i.id).is_empty()
                })
        });
        if interface_with_members {
            return Err("a base implements an interface of the project");
        }
    }
    // Name by name, as C# would look it up.
    let mut seen: BTreeMap<&str, Vec<&Symbol>> = BTreeMap::new();
    for member in project.members(&class.id) {
        if member.kind != SymbolKind::Constructor && member.kind != SymbolKind::Accessor {
            seen.entry(member.name.as_str()).or_default().push(member);
        }
    }
    let mut found = Vec::new();
    let mut overridden = false;
    for base in bases {
        let mut hidden = BTreeSet::new();
        let mut here: BTreeMap<&str, Vec<&Symbol>> = BTreeMap::new();
        for member in passed_on(project, base) {
            if member.kind == SymbolKind::Accessor {
                continue;
            }
            if let Some(below) = seen.get(member.name.as_str()) {
                let overrides = (has(member, "virtual") || has(member, "override"))
                    && below
                        .iter()
                        .all(|b| has(b, "override") && b.kind == member.kind);
                if !overrides {
                    return Err("a class hides or overloads a member of its base");
                }
                overridden = true;
                hidden.insert(member.id.clone());
                continue;
            }
            here.entry(member.name.as_str()).or_default().push(member);
        }
        // An accessor goes where its property goes.
        let gone: Vec<String> = hidden
            .iter()
            .map(|id| format!("{}.", super::types::qualified(id)))
            .collect();
        found.extend(passed_on(project, base).into_iter().filter(|m| {
            !hidden.contains(&m.id)
                && !gone
                    .iter()
                    .any(|g| super::types::qualified(&m.id).starts_with(g))
        }));
        for (name, members) in here {
            seen.entry(name).or_default().extend(members);
        }
    }
    // Code of a base that calls an overridden member must reach the override,
    // and the copy made for that call is of the base.
    if overridden
        && found
            .iter()
            .any(|m| matches!(m.kind, SymbolKind::Method | SymbolKind::Accessor))
    {
        return Err("a base has code of its own beside a member that is overridden");
    }
    Ok(found)
}

pub(super) fn read<'a>(
    project: &Project<'a>,
) -> (Inherited, BTreeMap<&'a SymbolId, Vec<&'a Symbol>>) {
    let held = held(project);
    let mut read = Inherited::default();
    let mut added = BTreeMap::new();
    for class in project.files.iter().flat_map(|f| &f.symbols) {
        if !is_type(class.kind) {
            continue;
        }
        let bases = chain(project, class);
        // Exceptions have their own rule.
        if bases.is_empty() || bases.iter().any(|b| b.name.ends_with("Exception")) {
            continue;
        }
        if class.name.ends_with("Controller") {
            continue;
        }
        for base in &bases {
            // A value of a concrete base may well be one of its own.
            if has(base, "abstract") && held.contains(&base.id) {
                read.held.insert(base.id.clone());
            }
        }
        match taken(project, class, &bases) {
            Ok(members) => {
                read.members.insert(
                    class.id.clone(),
                    members.iter().map(|m| m.id.clone()).collect(),
                );
                added.insert(&project.symbol(&class.id).unwrap_or(class).id, members);
            }
            Err(why) => {
                read.refused.insert(class.id.clone(), why);
            }
        }
    }
    (read, added)
}

pub(super) fn starts(field: &Symbol) -> bool {
    field.modifiers.iter().any(|m| m.starts_with(STARTS))
}

/// The start value of a field of a base, from its text: the file that
/// declares it may not be this one. `None`: it is not read.
pub(super) fn start(field: &Symbol, ty: &Ty) -> Option<String> {
    let Some(written) = field.modifiers.iter().find_map(|m| m.strip_prefix(STARTS)) else {
        return body::plain_default(ty);
    };
    let written = written.trim();
    let empty = matches!(written, "[]" | "new()")
        || (written.starts_with("new ") && written.ends_with("()"));
    match ty {
        Ty::Guid if written == "Guid.NewGuid()" => Some("uuid::Uuid::new_v4()".into()),
        Ty::Str if written == "string.Empty" => Some("String::new()".into()),
        Ty::Vec(_) | Ty::Map(..) | Ty::Set(_) if empty => body::plain_default(ty),
        _ if matches!(written, "null!" | "default!" | "default" | "null") => {
            body::plain_default(ty)
        }
        _ => body::literal(written, ty),
    }
}

fn constructors<'a>(project: &Project<'a>, class: &Symbol) -> Vec<&'a Symbol> {
    project
        .members(&class.id)
        .iter()
        .copied()
        .filter(|m| m.kind == SymbolKind::Constructor && !has(m, "static"))
        .collect()
}

/// Whether a field of a base gets its value from a constructor of a base,
/// which only that constructor can say.
pub(super) fn made(project: &Project<'_>, class: &Symbol) -> bool {
    project.symbol(&class.id).is_some_and(|class| {
        chain(project, class)
            .iter()
            .any(|b| !constructors(project, b).is_empty())
    })
}

/// The body of a constructor of a class with a base of the project: the
/// base's constructor first, then what this one assigns. `None`: no base.
pub(super) fn constructor<'t>(
    tx: &mut Tx<'_, '_, 't>,
    owner: &Symbol,
    chained: Option<Node<'t>>,
    assigned: Option<&[(String, String)]>,
) -> Option<Option<String>> {
    let class = tx.file.project.symbol(&owner.id)?;
    if chained.is_some_and(chains_this) {
        return None;
    }
    let bases = chain(&tx.file.project, class);
    if bases.is_empty() {
        return None;
    }
    Some(assigned.and_then(|assigned| literal(tx, class, &bases, chained, assigned)))
}

fn literal<'t>(
    tx: &mut Tx<'_, '_, 't>,
    class: &Symbol,
    bases: &[&Symbol],
    chained: Option<Node<'t>>,
    assigned: &[(String, String)],
) -> Option<String> {
    // The nearest base with a constructor makes all that is above it.
    let based = bases
        .iter()
        .find(|b| !constructors(&tx.file.project, b).is_empty())
        .copied();
    // Positional arguments only: a name or a left-out default is not read.
    let given: Vec<Node<'t>> = match chained {
        Some(chain) => {
            let list = children(chain)
                .into_iter()
                .find(|c| c.kind() == "argument_list")?;
            children(list)
                .into_iter()
                .map(|a| (a.child_count() == 1).then(|| a.named_child(0))?)
                .collect::<Option<_>>()?
        }
        None => Vec::new(),
    };
    let mut call = None;
    let mut taken = BTreeSet::new();
    match based {
        Some(base) => {
            // Arguments go to the direct base; one between would pass them on.
            (given.is_empty() || base.id == bases[0].id).then_some(())?;
            let mut found = constructors(&tx.file.project, base)
                .into_iter()
                .filter(|c| c.params.len() == given.len());
            let target = found.next()?;
            found.next().is_none().then_some(())?;
            let mut values = Vec::new();
            for (argument, param) in given.iter().zip(&target.params) {
                let ty = tx.file.project.ty(&param.type_name, Some(base))?;
                values.push(tx.typed(*argument, &ty)?);
            }
            let name = tx.file.project.layout.placed(&target.id)?.name.clone();
            let path = tx.file.project.layout.type_path(&base.id)?;
            call = Some(format!(
                "        let conv_base = {path}::{name}({});\n",
                values.join(", ")
            ));
            taken.extend(tx.file.project.fields(base).iter().map(|f| f.name.clone()));
        }
        None => given.is_empty().then_some(())?,
    }
    let mut parts = String::new();
    for field in tx.file.project.fields(class) {
        let Some(ty) = &field.ty else { continue };
        let value = match assigned.iter().find(|(n, _)| *n == field.name) {
            Some((_, value)) => value.clone(),
            None if taken.contains(&field.name) => format!("conv_base.{}", field.name),
            None => body::field_default(tx.file, class, field.symbol, ty)?,
        };
        parts.push_str(&format!("            {}: {value},\n", field.name));
    }
    Some(format!(
        "{}        Self {{\n{parts}        }}\n",
        call.unwrap_or_default()
    ))
}

/// The names of the parameters in the signature of a written method.
fn params(signature: &str) -> Option<Vec<&str>> {
    let open = signature.find('(')?;
    let mut depth = 0_i32;
    let mut at = open + 1;
    let mut parts = Vec::new();
    let rest = &signature[open + 1..];
    for (i, c) in rest.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ']' => depth -= 1,
            ')' if depth == 0 => {
                parts.push(&signature[at..open + 1 + i]);
                break;
            }
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&signature[at..open + 1 + i]);
                at = open + 2 + i;
            }
            _ => {}
        }
    }
    Some(
        parts
            .into_iter()
            .filter_map(|p| Some(p.split_once(':')?.0.trim()))
            .collect(),
    )
}

/// The methods of `base` on every class that takes them over: each calls the
/// base's own on a value made of the class's fields, and keeps what it
/// changed. `written` is the text of each method of the base.
pub(super) fn forwards(
    file: &File<'_, '_>,
    base: &Symbol,
    written: &[(&SymbolId, &str)],
) -> String {
    let project = &file.project;
    let Some(base) = project.symbol(&base.id) else {
        return String::new();
    };
    let fields: Vec<String> = project
        .fields(base)
        .iter()
        .filter(|f| f.ty.is_some())
        .map(|f| f.name.clone())
        .collect();
    let path = project.layout.type_path(&base.id).unwrap_or_default();
    let mut text = String::new();
    for class in project.files.iter().flat_map(|f| &f.symbols) {
        if class.id == base.id || project.kind(class) != Kind::Data {
            continue;
        }
        let mut methods = String::new();
        for (member, part) in written {
            if !project.inherited.has(&class.id, member) {
                continue;
            }
            let Some((signature, _)) = part.split_once(" {\n") else {
                continue;
            };
            let head = signature.rsplit('\n').next().unwrap_or(signature);
            // A borrowed result would be of the value made here.
            if head.contains("-> &") || head.contains("<&") || !head.contains("self") {
                continue;
            }
            let Some((name, names)) = head
                .split_once("fn ")
                .and_then(|(_, rest)| Some((rest.split(['(', '<']).next()?, params(head)?)))
            else {
                continue;
            };
            let waits = if head.contains("async fn ") {
                ".await"
            } else {
                ""
            };
            let copies: String = fields
                .iter()
                .map(|f| format!("            {f}: self.{f}.clone(),\n"))
                .collect();
            let (keeps, binding) = if head.contains("&mut self") {
                let back: String = fields
                    .iter()
                    .map(|f| format!("        self.{f} = conv_base.{f};\n"))
                    .collect();
                (back, "let mut")
            } else {
                (String::new(), "let")
            };
            methods.push_str(&format!(
                "{signature} {{\n        {binding} conv_base = {path} {{\n{copies}        }};\n        let conv_out = conv_base.{name}({}){waits};\n{keeps}        conv_out\n    }}\n",
                names.join(", ")
            ));
        }
        if !methods.is_empty() {
            let target = project.layout.type_path(&class.id).unwrap_or_default();
            text.push_str(&format!("impl {target} {{\n{methods}}}\n"));
        }
    }
    text
}
