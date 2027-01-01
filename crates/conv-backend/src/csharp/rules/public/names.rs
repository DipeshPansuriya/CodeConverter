//! What a name can mean: the project first, a harmless list only after.

use std::collections::BTreeSet;

use tree_sitter::Node;

use super::super::handlers;
use super::walk::{Level, Unit, Walk};
use super::world::{Member, all, child, has_modifier, kids, text, written};
use super::{CALLS, MEMBERS, OPAQUE, SAVING, SAVING_MEMBERS, SAVING_TYPES, TYPES, UNSTEADY, USER};
use crate::csharp::rules::accounts;

/// A result type of ASP.NET that a mapped handler names (rule 2.15a): the
/// file says where it is from. Only while mapped handlers are judged.
fn handler_result(source: &str, name: &str) -> bool {
    (handlers::opens() || super::super::fast::opens())
        && handlers::RESULTS.contains(&name)
        && source
            .lines()
            .any(|l| l.trim() == "using Microsoft.AspNetCore.Http.HttpResults;")
}

/// A helper whose answer is known, of the framework's `TypedResults` or
/// `Results`. Only while mapped handlers are judged.
fn result_helper(receiver: &str, name: &str) -> bool {
    let written = format!("{receiver}.{name}");
    (handlers::opens() || super::super::fast::opens())
        && (0..3).any(|count| handlers::helper(&written, count).is_some())
}

impl<'w, 't> Walk<'w, 't> {
    /// The written type of `name` as a parameter, field or property of the
    /// types around, if it is one project type.
    pub(super) fn typed(&self, owner: usize, name: &str) -> Option<usize> {
        let world = self.world;
        for &m in world.values.get(name)? {
            if !world.above(owner).contains(&m.owner) {
                continue;
            }
            let ty = m
                .node
                .child_by_field_name("type")
                .or_else(|| child(m.node, "variable_declaration")?.child_by_field_name("type"))?;
            let (simple, arity) = written(text(world, world.types[m.owner].file, ty));
            let found = world.resolve(&simple, arity, Some(m.owner));
            return found.first().copied().filter(|_| found.len() == 1);
        }
        None
    }

    /// Whether one of these types derives from a class of a library.
    pub(super) fn library(&self, family: &BTreeSet<usize>) -> bool {
        family.iter().any(|&t| {
            self.world.types[t].bases.iter().any(|(b, _)| {
                !self.world.by_name.contains_key(b)
                    && !(b.starts_with('I') && b.chars().nth(1).is_some_and(char::is_uppercase))
            })
        })
    }

    /// The names that read the caller or write, by the name alone.
    pub(super) fn marks(&mut self, u: usize, word: &str, call: bool) -> bool {
        let user = USER.contains(&word);
        if user {
            self.found(Level::User, Some(u), word);
        }
        let saving =
            SAVING_MEMBERS.contains(&word) || call && SAVING.iter().any(|s| word.starts_with(s));
        if saving {
            self.found(Level::Saves, Some(u), word);
        }
        user || saving
    }

    /// Whether `name` is declared here with a type that is marked itself.
    pub(super) fn marked_value(&self, unit: Unit<'t>, name: &str) -> bool {
        let world = self.world;
        let marked = |file: usize, n: Node<'t>| {
            n.child_by_field_name("type").is_some_and(|ty| {
                let (ty, _) = written(text(world, file, ty));
                (USER.contains(&ty.as_str()) || SAVING_TYPES.contains(&ty.as_str()))
                    && !world.by_name.contains_key(&ty)
            })
        };
        let named = |file: usize, n: Node<'t>| {
            n.child_by_field_name("name")
                .is_some_and(|x| text(world, file, x) == name)
        };
        let file = world.types[unit.owner].file;
        let here = all(unit.node)
            .into_iter()
            .any(|n| n.kind() == "parameter" && named(file, n) && marked(file, n));
        here || world.values.get(name).into_iter().flatten().any(|m| {
            world.above(unit.owner).contains(&m.owner) && marked(world.types[m.owner].file, m.node)
        })
    }

    /// The second reading: the words of the code outside comments and
    /// literals, whatever the tree made of them.
    pub(super) fn words(&mut self, u: usize) {
        let world = self.world;
        let unit = self.units[u];
        let file = world.types[unit.owner].file;
        let source = world.sources[file];
        let Some(reading) = world.readings.get(file) else {
            return;
        };
        let whole = text(world, file, unit.node);
        let from = unit.node.start_byte();
        let mut at = 0;
        for word in whole.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            let start = from + at;
            at += word.len();
            at += source.text[start + word.len()..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
            if word.is_empty() || reading.opaque.get(start).copied().unwrap_or(false) {
                continue;
            }
            if OPAQUE.contains(&word) {
                self.found(Level::Unknown, Some(u), word);
            } else if ["HttpContext", "ClaimsPrincipal", "IHttpContextAccessor"].contains(&word) {
                self.found(Level::User, Some(u), word);
            } else if ["SaveChanges", "SaveChangesAsync"].contains(&word) {
                self.found(Level::Saves, Some(u), word);
            }
        }
    }

    /// EF's `EntityState.Modified` is a constant of an enum: reading it runs
    /// nothing. Only where nothing of the project is called either.
    fn state_of_ef(&self, u: usize, name: Node<'t>, locals: &BTreeSet<&'t str>) -> bool {
        const STATES: &[&str] = &["Detached", "Unchanged", "Deleted", "Modified", "Added"];
        let world = self.world;
        let owner = self.units[u].owner;
        let file = world.types[owner].file;
        let word = text(world, file, name);
        STATES.contains(&word)
            && !locals.contains("EntityState")
            && !world.values.contains_key("EntityState")
            && !world.values.contains_key(word)
            && world.resolve("EntityState", 0, Some(owner)).is_empty()
            && world.sources[file]
                .text
                .contains("using Microsoft.EntityFrameworkCore;")
    }

    /// `e.Entity` of an entry that `ChangeTracker.Entries().First(e => ..)`
    /// of EF asks about: the object it tracks, nothing runs.
    fn entry_of_ef(&self, u: usize, name: Node<'t>) -> bool {
        let world = self.world;
        let owner = self.units[u].owner;
        let file = world.types[owner].file;
        let written = |n: Node<'t>| text(world, file, n).split_whitespace().collect::<String>();
        let asked = |lambda: Node<'t>| {
            lambda
                .parent()
                .and_then(|argument| argument.parent())
                .and_then(|list| list.parent())
                .and_then(|call| call.child_by_field_name("function"))
                .is_some_and(|f| written(f).ends_with(".ChangeTracker.Entries().First"))
        };
        let Some(member) = name.parent() else {
            return false;
        };
        let mut up = member.parent();
        while let Some(n) = up {
            if n.kind() == "lambda_expression" {
                let of = n.child_by_field_name("parameters").map(written);
                return of.is_some_and(|of| written(member) == format!("{of}.Entity"))
                    && asked(n)
                    && !world.values.contains_key("Entity")
                    && !world.values.contains_key("ChangeTracker")
                    && world.sources[file]
                        .text
                        .contains("using Microsoft.EntityFrameworkCore;");
            }
            up = n.parent();
        }
        false
    }

    /// A name written where a type stands.
    pub(super) fn type_name(&mut self, u: usize, dotted: &str, arity: usize, used: bool) {
        let world = self.world;
        let owner = self.units[u].owner;
        let last = dotted.rsplit('.').next().unwrap_or(dotted);
        let mut around = Some(owner);
        while let Some(t) = around {
            if world.types[t].type_params.iter().any(|p| p == dotted) {
                return;
            }
            around = world.types[t].outer;
        }
        if world.aliases.contains(last) {
            self.found(Level::Unknown, Some(u), &format!("{last}, an alias"));
        }
        let found = world.resolve(dotted, arity, Some(owner));
        if !found.is_empty() {
            for t in found {
                self.touch(t, Some(u), used);
            }
        } else if USER.contains(&last) {
            self.found(Level::User, Some(u), last);
        } else if SAVING_TYPES.contains(&last) {
            self.found(Level::Saves, Some(u), last);
        } else if !TYPES.contains(&last)
            && !handler_result(world.sources[world.types[owner].file].text.as_str(), last)
        {
            // A type parameter of the method is no type of its own.
            let generic = all(self.units[u].node).iter().any(|n| {
                n.kind() == "type_parameter"
                    && n.child_by_field_name("name")
                        .is_some_and(|x| text(world, world.types[owner].file, x) == dotted)
            });
            if !generic {
                self.found(Level::Unknown, Some(u), last);
            }
        }
    }

    /// Every name in a written type.
    pub(super) fn type_at(&mut self, u: usize, node: Node<'t>, used: bool) {
        let file = self.world.types[self.units[u].owner].file;
        let mut work = vec![node];
        while let Some(n) = work.pop() {
            match n.kind() {
                "identifier" => {
                    let name = text(self.world, file, n);
                    self.type_name(u, name, 0, used);
                }
                "predefined_type" | "implicit_type" => {
                    if text(self.world, file, n) == "dynamic" {
                        self.found(Level::Unknown, Some(u), "dynamic");
                    }
                }
                "generic_name" | "qualified_name" | "alias_qualified_name" => {
                    let whole = text(self.world, file, n);
                    let whole = whole.trim_start_matches("global::");
                    let head = whole.split('<').next().unwrap_or(whole);
                    let head: String = head.chars().filter(|c| !c.is_whitespace()).collect();
                    let list = all(n)
                        .into_iter()
                        .find(|c| c.kind() == "type_argument_list");
                    let arity = list.map_or(0, |l| kids(l).len());
                    self.type_name(u, &head, arity, used);
                    work.extend(list.map(kids).unwrap_or_default());
                }
                _ => work.extend(kids(n)),
            }
        }
    }

    /// `Type.Name` of a constant: the value is written into the caller, and
    /// nothing of the type runs.
    pub(super) fn constant(&self, unit: Unit<'t>, receiver: Node<'t>, name: Node<'t>) -> bool {
        let world = self.world;
        let file = world.types[unit.owner].file;
        let spelled = text(world, file, receiver);
        let types = world.resolve(spelled, 0, Some(unit.owner));
        let [t] = types[..] else { return false };
        let word = text(world, file, name);
        receiver.kind() == "identifier"
            && !world.values.contains_key(spelled)
            && !self.locals(unit).contains(spelled)
            && world
                .values
                .get(word)
                .into_iter()
                .flatten()
                .any(|m| m.owner == t && has_modifier(world, world.types[t].file, m.node, "const"))
    }
    /// Whether `receiver.User` reads a property of a request: the receiver is
    /// a parameter whose written type is one class of the project that
    /// declares `User`, or the lambda parameter of a validator of such a type
    /// (row 3025).
    fn request_user(
        &self,
        unit: Unit<'t>,
        receiver: Node<'t>,
        word: &str,
        targets: &[Member<'t>],
        locals: &BTreeSet<&'t str>,
    ) -> bool {
        let world = self.world;
        let file = world.types[unit.owner].file;
        if !accounts::opens()
            || word != "User"
            || receiver.kind() != "identifier"
            || !locals.contains(text(world, file, receiver))
        {
            return false;
        }
        let written_type = self.declared(unit, receiver).or_else(|| {
            let (_, args) = world.types[unit.owner]
                .bases
                .iter()
                .find(|(base, _)| base == "AbstractValidator")?;
            args.first().cloned()
        });
        let Some(written_type) = written_type else {
            return false;
        };
        let (simple, arity) = written(&written_type);
        let found = world.resolve(&simple, arity, Some(unit.owner));
        let [t] = found[..] else { return false };
        !self.library(&world.above(t)) && targets.iter().any(|m| m.owner == t)
    }

    /// `receiver.name` or a bare `name`, called or read.
    pub(super) fn name(
        &mut self,
        u: usize,
        receiver: Option<Node<'t>>,
        name: Node<'t>,
        call: bool,
        locals: &BTreeSet<&'t str>,
    ) {
        let world = self.world;
        let unit = self.units[u];
        let file = world.types[unit.owner].file;
        let (simple, arity) = written(text(world, file, name));
        let word = simple.as_str().trim_start_matches('@');
        // `using X = ...` can make any name anything.
        let spelled = receiver.map_or("", |r| text(world, file, r));
        for alias in [word, spelled] {
            if world.aliases.contains(alias) {
                self.found(Level::Unknown, Some(u), &format!("{alias}, an alias"));
            }
        }
        if let Some(list) = all(name)
            .into_iter()
            .find(|c| c.kind() == "type_argument_list")
        {
            for t in kids(list) {
                self.type_at(u, t, true);
            }
        }
        let members = if call { &world.methods } else { &world.values };
        let mut targets: Vec<Member<'t>> = members.get(word).cloned().unwrap_or_default();
        // A called delegate or a method passed on.
        let other = if call { &world.values } else { &world.methods };
        targets.extend(other.get(word).into_iter().flatten().copied());

        let Some(receiver) = receiver else {
            if locals.contains(word) {
                return;
            }
            // The `EntityState` of `EntityState.Modified`.
            if word == "EntityState"
                && name.parent().is_some_and(|p| {
                    p.kind() == "member_access_expression"
                        && p.child_by_field_name("name")
                            .is_some_and(|n| self.state_of_ef(u, n, locals))
                })
            {
                return;
            }
            let mut around = BTreeSet::new();
            let mut scope = Some(unit.owner);
            while let Some(s) = scope {
                around.extend(world.above(s));
                scope = world.types[s].outer;
            }
            let mine: Vec<Member<'t>> = targets
                .iter()
                .copied()
                .filter(|m| around.contains(&m.owner))
                .collect();
            if !mine.is_empty() {
                if self.library(&around) {
                    self.marks(u, word, call);
                }
                for m in mine {
                    self.state(m, u, word);
                    self.member(m, u);
                }
                return;
            }
            // A member brought in by `using static` of a project type.
            let imported: Vec<Member<'t>> = targets
                .iter()
                .copied()
                .filter(|m| world.statics().contains(&m.owner))
                .collect();
            if !imported.is_empty() {
                for m in imported {
                    self.state(m, u, word);
                    self.member(m, u);
                }
                return;
            }
            if UNSTEADY.contains(&word) {
                self.found(Level::Unknown, Some(u), word);
            }
            let types = world.resolve(word, arity, Some(unit.owner));
            if !types.is_empty() {
                for t in types {
                    self.touch(t, Some(u), true);
                }
            } else if USER.contains(&word) {
                self.found(Level::User, Some(u), word);
            } else if call && SAVING.iter().any(|s| word.starts_with(s))
                || SAVING_TYPES.contains(&word)
                || SAVING_MEMBERS.contains(&word)
            {
                self.found(Level::Saves, Some(u), word);
            } else if !(call && CALLS.contains(&word)
                || !call
                    && (TYPES.contains(&word)
                        || word == "System"
                        || world.namespaces.contains(word)))
            {
                self.found(Level::Unknown, Some(u), word);
            }
            return;
        };

        // `request.User` is a property of the request, not who calls.
        if !call && self.request_user(unit, receiver, word, &targets, locals) {
            for m in targets {
                self.state(m, u, word);
                self.member(m, u);
            }
            return;
        }

        // The one project type the receiver is certainly of, if any.
        let spelled = text(world, file, receiver);
        let fixed = match receiver.kind() {
            "this" | "this_expression" | "base" | "base_expression" => Some(unit.owner),
            "identifier" if !locals.contains(spelled) => {
                self.typed(unit.owner, spelled).or_else(|| {
                    let found = world.resolve(spelled, 0, Some(unit.owner));
                    let value = world.values.contains_key(spelled);
                    found
                        .first()
                        .copied()
                        .filter(|_| found.len() == 1 && !value)
                })
            }
            _ => None,
        };
        let family = fixed.map(|t| {
            let mut family = world.above(t);
            let mut work = vec![t];
            while let Some(x) = work.pop() {
                for d in world.below(x) {
                    if family.insert(d) {
                        family.extend(world.above(d));
                        work.push(d);
                    }
                }
            }
            family
        });
        // `base.X` is what stands above, never the class itself.
        let base = matches!(receiver.kind(), "base" | "base_expression") || spelled == "base";
        let declared: Vec<Member<'t>> = match &family {
            Some(f) => targets
                .iter()
                .copied()
                .filter(|m| f.contains(&m.owner) && !(base && m.owner == unit.owner))
                .collect(),
            None => Vec::new(),
        };
        let extensions = world.methods.get(word).into_iter().flatten().copied();
        let extensions: Vec<Member<'t>> = extensions
            .filter(|m| {
                let file = world.types[m.owner].file;
                child(m.node, "parameter_list")
                    .and_then(|l| kids(l).first().copied())
                    .is_some_and(|p| has_modifier(world, file, p, "this"))
            })
            .collect();
        if !declared.is_empty() {
            // A library class below it has members of the same names.
            if family.as_ref().is_some_and(|f| self.library(f)) {
                self.marks(u, word, call);
            }
            for m in declared.into_iter().chain(extensions) {
                self.state(m, u, word);
                self.member(m, u);
            }
            return;
        }
        if !call
            && (spelled == "EntityState" && self.state_of_ef(u, name, locals)
                || word == "Entity" && self.entry_of_ef(u, name))
        {
            return;
        }
        // A value written with a type that is not the project's is a library's.
        let declared_outside = receiver.kind() == "identifier"
            && self.declared(unit, receiver).is_some_and(|ty| {
                let (simple, arity) = written(&ty);
                simple != "var" && world.resolve(&simple, arity, Some(unit.owner)).is_empty()
            });
        let listed = if call { CALLS } else { MEMBERS };
        let known_type = declared_outside && self.marked_value(unit, spelled);
        if declared_outside && !known_type && !listed.contains(&word) && !self.marks(u, word, call)
        {
            self.found(Level::Unknown, Some(u), &format!("{spelled}.{word}"));
        }
        let framework = receiver.kind() == "predefined_type"
            || (receiver.kind() == "identifier"
                && !locals.contains(spelled)
                && TYPES.contains(&spelled)
                && world.resolve(spelled, 0, Some(unit.owner)).is_empty());
        // A write stores the clock; reading it changes nothing. Only System's
        // own type: none of the project and no member of that name.
        if world.saving.is_some()
            && !call
            && framework
            && matches!(spelled, "DateTime" | "DateTimeOffset")
            && word == "UtcNow"
            && !world.values.contains_key(spelled)
        {
            return;
        }
        if framework && !UNSTEADY.contains(&word) && !SAVING.iter().any(|s| word.starts_with(s)) {
            if call && !CALLS.contains(&word) && !result_helper(spelled, word) {
                self.found(Level::Unknown, Some(u), &format!("{spelled}.{word}"));
            }
            for m in extensions {
                self.member(m, u);
            }
            // `Type.Name` of a property of the framework.
            if !call && !MEMBERS.contains(&word) && !targets.is_empty() {
                self.found(Level::Unknown, Some(u), &format!("{spelled}.{word}"));
            }
            return;
        }
        let mut marked = self.marks(u, word, call);
        // What is reached through a marked thing is marked with it.
        marked |= spelled
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|w| USER.contains(&w) || SAVING_TYPES.contains(&w) || SAVING_MEMBERS.contains(&w));
        // So is what a value of such a type is asked for.
        marked |= receiver.kind() == "identifier" && self.marked_value(unit, spelled);
        // `base.X` of a library class, not declared by the project.
        if base && !marked && !CALLS.contains(&word) && !MEMBERS.contains(&word) {
            self.found(Level::Unknown, Some(u), word);
        }
        let nested = world.by_name.get(word).cloned().unwrap_or_default();
        if !marked && targets.is_empty() && (call || nested.is_empty()) {
            let known = if call {
                CALLS.contains(&word)
            } else {
                MEMBERS.contains(&word)
                    // `System.StringComparison`: the type written in full.
                    || spelled.starts_with("System") && TYPES.contains(&word)
            };
            if !known {
                self.found(Level::Unknown, Some(u), word);
            }
        }
        if !call {
            for t in nested {
                if world.types[t].outer.is_some() {
                    self.touch(t, Some(u), true);
                }
            }
        }
        for m in targets {
            self.state(m, u, word);
            self.member(m, u);
        }
    }
}
