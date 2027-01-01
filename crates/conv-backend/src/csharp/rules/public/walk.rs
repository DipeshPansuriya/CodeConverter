//! What is walked: types, members, requests and behaviours.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use tree_sitter::Node;

use super::world::{
    Member, World, all, canonical, child, has_modifier, is_declaration, kids, registration, text,
    written,
};
use super::{AROUND, IMPLICIT, MOST_UNITS, REQUESTS, VERIFIED};

/// How bad; the worst wins. Writing ranks above reading the caller, so
/// `User` says that nothing on the way writes (row 2914, F1).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Level {
    Clean,
    User,
    Saves,
    Unknown,
}

#[derive(Clone, Copy)]
pub(super) struct Unit<'t> {
    pub(super) node: Node<'t>,
    /// The type it is written in.
    pub(super) owner: usize,
    pub(super) parent: Option<usize>,
    /// A registration of a service: its factory may name what it gives.
    pub(super) registration: bool,
}

pub(super) struct Walk<'w, 't> {
    pub(super) world: &'w World<'t>,
    pub(super) units: Vec<Unit<'t>>,
    pub(super) seen: BTreeSet<(usize, usize, usize)>,
    pub(super) queue: VecDeque<usize>,
    pub(super) touched: BTreeSet<usize>,
    /// Touched as a use, so with everything below them.
    pub(super) used: BTreeSet<usize>,
    pub(super) behaviours: BTreeMap<usize, Option<usize>>,
    pub(super) worst: (Level, String),
    /// A read of the request that is more than a read of who calls, whatever
    /// else was met.
    pub(super) beyond: Option<String>,
    /// Something on the way reads who calls.
    pub(super) reads_caller: bool,
    pub(super) nodes: usize,
    pub(super) sends: bool,
}

impl<'w, 't> Walk<'w, 't> {
    pub(super) fn label(&self, unit: Unit<'t>) -> String {
        let t = &self.world.types[unit.owner];
        // `Outer.Class`: many nested classes share a name.
        let name = t.full.strip_prefix(&format!("{}.", t.namespace));
        let name = name.unwrap_or(&t.name);
        match unit.node.child_by_field_name("name") {
            Some(n) if !is_declaration(unit.node.kind()) => {
                format!("{name}.{}", text(self.world, t.file, n))
            }
            _ => name.to_owned(),
        }
    }

    pub(super) fn found(&mut self, level: Level, at: Option<usize>, what: &str) {
        if level == Level::User && self.beyond.is_none() && !VERIFIED.contains(&what) {
            self.beyond = Some(what.to_owned());
        }
        self.reads_caller |= level == Level::User;
        if level <= self.worst.0 {
            return;
        }
        let mut way = Vec::new();
        let mut next = at;
        while let Some(u) = next {
            let label = self.label(self.units[u]);
            if way.last() != Some(&label) {
                way.push(label);
            }
            next = self.units[u].parent;
        }
        way.reverse();
        self.worst = (level, format!("{} calls {what}", way.join(" -> ")));
    }

    pub(super) fn push(
        &mut self,
        node: Node<'t>,
        owner: usize,
        parent: Option<usize>,
        registration: bool,
    ) {
        if self.world.writers.contains(&owner) {
            return;
        }
        if self.world.saving.as_ref().is_some_and(|hooked| {
            node.kind() == "method_declaration"
                && hooked.contains(&self.world.types[owner].name)
                && node.child_by_field_name("name").is_some_and(|n| {
                    text(self.world, self.world.types[owner].file, n).starts_with("SaveChanges")
                })
        }) {
            return;
        }
        let key = (
            self.world.types[owner].file,
            node.start_byte(),
            node.end_byte(),
        );
        if !self.seen.insert(key) {
            return;
        }
        if self.units.len() >= MOST_UNITS {
            self.found(Level::Unknown, parent, "more code than is read");
            return;
        }
        self.queue.push_back(self.units.len());
        self.units.push(Unit {
            node,
            owner,
            parent,
            registration,
        });
    }

    /// A type that is named: what runs when it is built or passed on.
    pub(super) fn touch(&mut self, t: usize, from: Option<usize>, used: bool) {
        let world = self.world;
        if used && self.used.insert(t) {
            for d in world.below(t) {
                self.touch(d, from, true);
            }
        }
        if !self.touched.insert(t) {
            return;
        }
        for part in world.parts(t) {
            self.touch(part, from, false);
        }
        let ty = &world.types[t];
        let name = ty.name.clone();
        if world.based_on(t, AROUND) {
            for x in world.family(t) {
                self.behaviours.entry(x).or_insert(from);
            }
            return;
        }
        // A controller's other actions are not run; what a library's
        // interface asks for is.
        let interface = ty.node.kind() == "interface_declaration";
        let callbacks = ty.bases.iter().any(|(b, _)| {
            !world.by_name.contains_key(b)
                && b.starts_with('I')
                && b.chars().nth(1).is_some_and(char::is_uppercase)
        });
        for c in kids(ty.node) {
            match c.kind() {
                "attribute_list" | "parameter_list" => self.push(c, t, from, false),
                "base_list" => self.push(c, t, from, false),
                _ => {}
            }
        }
        let body = ty.node.child_by_field_name("body");
        for m in body.map(kids).unwrap_or_default() {
            let method = m.kind() == "method_declaration";
            let always = !method && !is_declaration(m.kind());
            let implicit = method && {
                let n = m.child_by_field_name("name");
                let n = n.map_or("", |n| text(world, ty.file, n));
                IMPLICIT.contains(&n)
                    || has_modifier(world, ty.file, m, "override")
                        // A context's save runs only where a save is called.
                        && !(n.starts_with("SaveChanges") && world.based_on(t, &["DbContext"]))
                    || child(m, "explicit_interface_specifier").is_some()
                    || (callbacks && !interface)
            };
            if always || implicit {
                self.push(m, t, from, false);
            }
        }
        // Handlers, validators and the like take it as their first argument.
        let mut handled = false;
        for other in 0..world.types.len() {
            // The argument as it reads where it stands: many classes are
            // called `Query`.
            let takes: Vec<&str> = world.types[other]
                .bases
                .iter()
                // The build tools alone run a design-time factory.
                .filter(|(b, args)| {
                    // `IRequest<T>` names what comes back, not what it takes.
                    !REQUESTS.contains(&b.as_str())
                        && b != "IDesignTimeDbContextFactory"
                        && args.first().is_some_and(|a| {
                            let dotted = a.split('<').next().unwrap_or(a);
                            written(a).0 == name
                                && world
                                    .resolve(dotted, written(a).1, Some(other))
                                    .contains(&t)
                        })
                })
                .map(|(b, _)| b.as_str())
                .collect();
            if !takes.is_empty() {
                handled |= takes.iter().any(|b| b.ends_with("Handler"));
                self.whole(other, from);
            }
        }
        let request = world.based_on(t, REQUESTS);
        if request && !interface {
            self.sends = true;
            if let Some(other) = world.aliased_handler() {
                let what = format!("{other}, a handler spelled through an alias");
                self.found(Level::Unknown, from, &what);
            }
            if !handled && !world.based_on(t, &["INotification"]) {
                self.found(
                    Level::Unknown,
                    from,
                    &format!("{name}, which has no handler"),
                );
            }
        }
        // Registrations and interceptors are taken up in `run`.
        if interface && world.below(t).is_empty() && !REQUESTS.iter().any(|r| *r == name) {
            let marker = ty.node.child_by_field_name("body").map(kids);
            if marker.is_some_and(|m| !m.is_empty()) {
                self.found(
                    Level::Unknown,
                    from,
                    &format!("{name}, which nothing implements"),
                );
            }
        }
    }

    /// A class that a library calls: all it, its bases and its subclasses can
    /// run.
    pub(super) fn whole(&mut self, t: usize, from: Option<usize>) {
        for x in self.world.family(t) {
            self.touch(x, from, false);
            let ty = &self.world.types[x];
            let body = ty.node.child_by_field_name("body");
            for m in body.map(kids).unwrap_or_default() {
                if !is_declaration(m.kind()) {
                    self.push(m, x, from, false);
                }
            }
        }
    }

    pub(super) fn member(&mut self, m: Member<'t>, from: usize) {
        let world = self.world;
        let ty = &world.types[m.owner];
        // An object that is asked for a member was built where its type was
        // named. Static parts need no object, so their class is taken here.
        let held = has_modifier(world, ty.file, m.node, "static")
            || has_modifier(world, ty.file, m.node, "const");
        if held {
            self.touch(m.owner, Some(from), false);
        }
        if m.node.kind() == "method_declaration" && world.mapped(m) {
            // The mapping runs no code of the project but that of the two
            // types it names: their initialisers come with the types.
            let types = m.node.child_by_field_name("returns");
            let types = types.or_else(|| m.node.child_by_field_name("type"));
            for part in child(m.node, "parameter_list").into_iter().chain(types) {
                self.push(part, m.owner, Some(from), false);
            }
            return;
        }
        // A `[GeneratedRegex]` method the translator writes out in place.
        if world.generated.contains(&(ty.file, m.node.start_byte())) {
            return;
        }
        if m.node.kind() == "method_declaration" {
            let bare = m.node.child_by_field_name("body").is_none()
                && child(m.node, "arrow_expression_clause").is_none();
            let declared = ty.node.kind() == "interface_declaration"
                || has_modifier(world, ty.file, m.node, "abstract");
            if (bare && !declared) || has_modifier(world, ty.file, m.node, "extern") {
                let n = m.node.child_by_field_name("name");
                let n = n.map_or("", |n| text(world, ty.file, n));
                let what = format!("{}.{n}, a method with no code here", ty.name);
                self.found(Level::Unknown, Some(from), &what);
            }
        }
        if m.node.kind() != "parameter" {
            self.push(m.node, m.owner, Some(from), false);
        }
    }

    /// `if (request is Marker) { return await next(..); }` first in `Handle`,
    /// with every request of this walk a `Marker`.
    pub(super) fn passes(&self, t: usize) -> bool {
        let world = self.world;
        let ty = &world.types[t];
        if world.converted.contains(&ty.name) {
            return true;
        }
        let body = ty.node.child_by_field_name("body");
        let handle = body.map(kids).unwrap_or_default().into_iter().find(|m| {
            m.child_by_field_name("name")
                .is_some_and(|n| text(world, ty.file, n) == "Handle")
        });
        let Some(handle) = handle else { return false };
        let shape = || {
            let block = handle.child_by_field_name("body")?;
            let first = kids(block).into_iter().find(|c| c.kind() != "comment")?;
            let line = canonical(world, ty.file, first);
            let (subject, rest) = line.strip_prefix("if(")?.split_once(" is ")?;
            let (marker, rest) = rest.split_once("){return await ")?;
            let (next, args) = rest.split_once('(')?;
            let params: Vec<&str> = kids(child(handle, "parameter_list")?)
                .iter()
                .filter_map(|p| p.child_by_field_name("name"))
                .map(|n| text(world, ty.file, n))
                .collect();
            let plain = args
                .strip_suffix(");}")?
                .split(',')
                .all(|a| a.is_empty() || params.contains(&a));
            (plain && params.first() == Some(&subject) && params.contains(&next))
                .then(|| marker.to_owned())
        };
        let Some(marker) = shape() else { return false };
        let markers = world.resolve(&marker, 0, Some(t));
        let [marker] = markers[..] else { return false };
        self.touched
            .iter()
            .filter(|&&r| {
                let ty = &world.types[r];
                ty.node.kind() != "interface_declaration" && world.based_on(r, REQUESTS)
            })
            .all(|&r| world.above(r).contains(&marker))
    }

    /// Registrations of a service that was touched: what else it can be.
    pub(super) fn registrations(&mut self) {
        let world = self.world;
        let names: BTreeSet<&str> = self
            .used
            .iter()
            .map(|&t| world.types[t].name.as_str())
            .collect();
        let used = |n: &String| names.contains(n.as_str());
        let any = !names.is_empty();
        let mut found = Vec::new();
        for (t, ty) in world.types.iter().enumerate() {
            for call in all(ty.node) {
                let Some(r) = registration(world, ty.file, call).filter(|r| !r.context) else {
                    continue;
                };
                let first = r.parts.first().is_some_and(|p| p.kind() != "argument_list");
                let wanted = if first {
                    let first = written(text(world, ty.file, r.parts[0])).0;
                    used(&first) || r.names.iter().any(used)
                } else {
                    // What an unread factory gives is not known: it may be
                    // what this walk uses.
                    r.names.iter().any(used) || r.hidden && !r.single && any
                };
                if wanted {
                    found.push((t, r.parts));
                }
            }
        }
        for (t, args) in found {
            for a in args {
                if a.kind() == "argument_list" {
                    self.push(a, t, None, true);
                } else {
                    let key = (world.types[t].file, a.start_byte(), a.end_byte());
                    if self.seen.insert(key) {
                        let u = self.units.len();
                        self.units.push(Unit {
                            node: a,
                            owner: t,
                            parent: None,
                            registration: true,
                        });
                        self.type_at(u, a, true);
                    }
                }
            }
        }
    }

    /// Operators and conversions run without being named: all of them count.
    fn operators(&mut self) {
        let world = self.world;
        for (t, ty) in world.types.iter().enumerate() {
            let body = ty.node.child_by_field_name("body");
            for m in body.map(kids).unwrap_or_default() {
                if matches!(
                    m.kind(),
                    "operator_declaration" | "conversion_operator_declaration"
                ) {
                    self.touch(t, None, false);
                    self.push(m, t, None, false);
                }
            }
        }
    }

    /// A request whose own type is not written where it is sent: every handler
    /// can be the one.
    pub(super) fn every_handler(&mut self, from: usize) {
        let world = self.world;
        for (t, ty) in world.types.iter().enumerate() {
            if ty.bases.iter().any(|(b, _)| b.ends_with("Handler")) {
                self.whole(t, Some(from));
            }
        }
    }

    pub(super) fn run(&mut self) {
        let world = self.world;
        self.operators();
        let mut done = BTreeSet::new();
        let mut intercepted = false;
        loop {
            while let Some(u) = self.queue.pop_front() {
                if self.worst.0 == Level::Unknown {
                    return;
                }
                self.visit(u);
            }
            self.registrations();
            // Query interceptors run under any read of a context.
            let context = self
                .touched
                .iter()
                .any(|&t| world.based_on(t, &["DbContext"]));
            if context && !intercepted {
                intercepted = true;
                for (t, ty) in world.types.iter().enumerate() {
                    let hooks = ty.bases.iter().any(|(b, _)| {
                        b.ends_with("Interceptor") && !b.ends_with("SaveChangesInterceptor")
                    });
                    if hooks {
                        self.whole(t, None);
                    }
                }
            }
            if !self.queue.is_empty() {
                continue;
            }
            if self.sends {
                for (t, ty) in world.types.iter().enumerate() {
                    let open = ty.bases.iter().any(|(b, args)| {
                        AROUND.contains(&b.as_str())
                            || b.ends_with("Handler")
                                && args.first().is_some_and(|a| ty.type_params.contains(a))
                    });
                    if open {
                        // With what derives from it and overrides it.
                        for x in world.family(t) {
                            self.behaviours.entry(x).or_insert(None);
                        }
                    }
                }
            }
            let around: Vec<(usize, Option<usize>)> =
                self.behaviours.iter().map(|(a, b)| (*a, *b)).collect();
            for (t, from) in around {
                if done.contains(&t) {
                    continue;
                }
                let through = self.passes(t);
                let ty = &world.types[t];
                let body = ty.node.child_by_field_name("body");
                let mut members = body.map(kids).unwrap_or_default();
                if through {
                    // Built for each request; its `Handle` only passes on.
                    members.retain(|m| {
                        matches!(m.kind(), "constructor_declaration" | "field_declaration")
                    });
                } else {
                    done.insert(t);
                }
                members.extend(child(ty.node, "parameter_list"));
                for m in members {
                    self.push(m, t, from, false);
                }
            }
            if self.queue.is_empty() {
                return;
            }
        }
    }
}
