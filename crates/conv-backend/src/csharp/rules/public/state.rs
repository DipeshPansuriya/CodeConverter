//! Values that outlive one request: only one that cannot change, and whose
//! setting is seen, is `Clean` to read.

use std::collections::BTreeSet;

use tree_sitter::Node;

use super::walk::{Level, Unit, Walk};
use super::world::{Member, World, all, canonical, child, has_modifier, kids, text, written};
use super::{AROUND, REQUESTS, SAVING_TYPES, TYPES, USER};

/// `Name = value` of an object initialiser: it sets what is being built, and
/// writes nothing that was there before.
pub(super) fn sets_what_is_built(n: Node<'_>) -> bool {
    n.child_by_field_name("left")
        .is_some_and(|l| l.kind() != "member_access_expression")
        && n.parent()
            .filter(|p| p.kind() == "initializer_expression")
            .and_then(|p| p.parent())
            .is_some_and(|p| {
                matches!(
                    p.kind(),
                    "object_creation_expression"
                        | "implicit_object_creation_expression"
                        | "assignment_expression"
                )
            })
}

/// Types of the framework whose values never change.
#[rustfmt::skip]
const FIXED: &[&str] = &[
    "string", "int", "long", "short", "byte", "sbyte", "uint", "ulong", "ushort", "bool", "char",
    "double", "float", "decimal", "nint", "nuint", "String", "Int32", "Int64", "Boolean",
    "Double", "Decimal", "Byte", "Char", "Guid", "DateTime", "DateTimeKind", "DateTimeOffset",
    "DateOnly", "TimeOnly", "TimeSpan", "Uri", "Version", "StringComparison", "HttpStatusCode",
];
/// Services of libraries: naming one reads no value of its own.
#[rustfmt::skip]
const SERVICES: &[&str] = &[
    "IMediator", "ISender", "IPublisher", "ILogger", "IValidator", "DbContextOptions",
];
const MANY: &[&str] = &[
    "IEnumerable",
    "List",
    "IList",
    "IReadOnlyList",
    "IReadOnlyCollection",
];
/// Ends of the names of bases whose classes a library builds and keeps.
#[rustfmt::skip]
const KEPT: &[&str] = &[
    "Handler", "Behavior", "Behaviour", "Filter", "Attribute", "Converter", "Middleware",
    "Validator", "Controller", "ControllerBase", "Service", "Interceptor",
];

/// The written type of a member.
fn type_of<'t>(world: &World<'t>, m: Member<'t>) -> Option<&'t str> {
    let file = world.types[m.owner].file;
    let ty = m
        .node
        .child_by_field_name("type")
        .or_else(|| child(m.node, "variable_declaration")?.child_by_field_name("type"))?;
    Some(text(world, file, ty))
}

/// Whether the member can be written after it is made, however it is marked.
fn settable<'t>(world: &World<'t>, m: Member<'t>) -> bool {
    let file = world.types[m.owner].file;
    match m.node.kind() {
        "field_declaration" => {
            !has_modifier(world, file, m.node, "readonly")
                && !has_modifier(world, file, m.node, "const")
        }
        "property_declaration" => all(m.node)
            .into_iter()
            .filter(|n| n.kind() == "accessor_declaration")
            .any(|n| {
                (0..n.child_count())
                    .filter_map(|i| n.child(i))
                    .any(|c| matches!(c.kind(), "set" | "init"))
            }),
        // What a primary constructor captures is a field that has no name of
        // its own.
        "parameter" => !given(world, m).is_empty(),
        _ => true,
    }
}

/// A property whose value is code: that code is walked.
fn computed(m: Member<'_>) -> bool {
    m.node.kind() == "property_declaration"
        && (m
            .node
            .child_by_field_name("value")
            .is_some_and(|v| v.kind() == "arrow_expression_clause")
            || all(m.node).into_iter().any(|n| {
                n.kind() == "accessor_declaration" && n.child_by_field_name("body").is_some()
            }))
}

impl<'w, 't> Walk<'w, 't> {
    /// Whether objects of `of` can live on or be handed to many: a service,
    /// a class a library calls, or one of its family.
    pub(super) fn shared(&self, of: usize) -> bool {
        let world = self.world;
        // An unread object can be taken as `object` and cast to anything.
        if world.hidden && world.anything {
            return true;
        }
        world.family(of).into_iter().any(|t| {
            let name = &world.types[t].name;
            world.injected.contains(name)
                || world.singletons.contains(name)
                || world.scoped.contains(name)
                || world.types[t].bases.iter().any(|(b, _)| {
                    KEPT.iter().any(|s| b.ends_with(s)) || AROUND.contains(&b.as_str())
                })
        })
    }

    /// Whether a value of the written type can never change.
    fn immutable(&self, ty: &str, from: usize, seen: &mut BTreeSet<usize>) -> bool {
        let world = self.world;
        let ty = ty.trim().trim_end_matches('?');
        if ty.ends_with(']') || ty.starts_with('(') {
            return false;
        }
        let (simple, arity) = written(ty);
        let found = world.resolve(&simple, arity, Some(from));
        if found.is_empty() {
            return arity == 0 && FIXED.contains(&simple.as_str());
        }
        found.into_iter().flat_map(|t| world.family(t)).all(|t| {
            if !seen.insert(t) {
                return true;
            }
            let ty = &world.types[t];
            if ty.node.kind() == "enum_declaration" {
                return true;
            }
            if ty.node.kind() == "delegate_declaration" {
                return false;
            }
            let library_base = ty.bases.iter().any(|(b, _)| {
                !world.by_name.contains_key(b)
                    && !REQUESTS.contains(&b.as_str())
                    && !(b.starts_with('I') && b.chars().nth(1).is_some_and(char::is_uppercase))
            });
            let body = ty.node.child_by_field_name("body");
            let mut members = body.map(kids).unwrap_or_default();
            members.extend(
                child(ty.node, "parameter_list")
                    .map(kids)
                    .unwrap_or_default(),
            );
            !library_base
                && ty.node.kind() != "interface_declaration"
                && members.into_iter().all(|node| {
                    let m = Member { owner: t, node };
                    match node.kind() {
                        "field_declaration" | "property_declaration" | "parameter" => {
                            !settable(world, m)
                                && type_of(world, m).is_some_and(|x| self.immutable(x, t, seen))
                        }
                        "event_declaration" | "event_field_declaration" | "indexer_declaration" => {
                            false
                        }
                        _ => true,
                    }
                })
        })
    }

    /// A class that holds nothing of its own that can change.
    fn stateless(&self, of: usize, seen: &mut BTreeSet<usize>) -> bool {
        let world = self.world;
        world.family(of).into_iter().all(|t| {
            if !seen.insert(t) {
                return true;
            }
            let ty = &world.types[t];
            if ty.node.kind() == "delegate_declaration" {
                return false;
            }
            let body = ty.node.child_by_field_name("body");
            let mut members = body.map(kids).unwrap_or_default();
            members.extend(
                child(ty.node, "parameter_list")
                    .map(kids)
                    .unwrap_or_default(),
            );
            members.into_iter().all(|node| {
                let m = Member { owner: t, node };
                match node.kind() {
                    "field_declaration" | "property_declaration" | "parameter" => {
                        computed(m)
                            || !settable(world, m)
                                && type_of(world, m).is_some_and(|x| {
                                    let (name, arity) = written(x.trim_end_matches('?'));
                                    let found = world.resolve(&name, arity, Some(t));
                                    let name = name.as_str();
                                    if found.is_empty() {
                                        !x.ends_with(']')
                                            && (FIXED.contains(&name)
                                                || SERVICES.contains(&name)
                                                || USER.contains(&name)
                                                || SAVING_TYPES.contains(&name))
                                    } else {
                                        found.into_iter().all(|f| {
                                            world.types[f].node.kind() == "interface_declaration"
                                                || self.stateless(f, seen)
                                        })
                                    }
                                })
                    }
                    "event_field_declaration" | "event_declaration" => false,
                    _ => true,
                }
            })
        })
    }

    /// A member that only holds what the constructor was given, when that is a
    /// service: its own members are judged where they are read.
    fn reference(&self, m: Member<'t>) -> bool {
        let world = self.world;
        let Some(ty) = type_of(world, m) else {
            return false;
        };
        let owner = &world.types[m.owner];
        let service = |name: &str| {
            let (simple, arity) = written(name.trim().trim_end_matches('?'));
            let found = world.resolve(&simple, arity, Some(m.owner));
            if found.is_empty() {
                let name = simple.as_str();
                // Using one of the marked types is found by its own name.
                SERVICES.contains(&name) || USER.contains(&name) || SAVING_TYPES.contains(&name)
            } else {
                found.iter().all(|&t| {
                    world.types[t].node.kind() == "interface_declaration"
                        || self.shared(t)
                        || self.stateless(t, &mut BTreeSet::new())
                        || world.based_on(t, &["DbContext"])
                })
            }
        };
        let (head, _) = written(ty.trim().trim_end_matches('?'));
        let many = MANY.contains(&head.as_str())
            && ty
                .split_once('<')
                .and_then(|(_, a)| a.trim_end_matches('?').strip_suffix('>'))
                .is_some_and(service);
        if !(many || service(ty)) || settable(world, m) {
            return false;
        }
        if m.node.kind() == "parameter" {
            return true;
        }
        // Filled from a constructor parameter, by assignment or initialiser.
        let parameters: BTreeSet<&str> = all(owner.node)
            .into_iter()
            .filter(|n| n.kind() == "parameter_list")
            .filter(|n| {
                n.parent()
                    .is_some_and(|p| p == owner.node || p.kind() == "constructor_declaration")
            })
            .flat_map(kids)
            .filter_map(|p| p.child_by_field_name("name"))
            .map(|n| text(world, owner.file, n))
            .collect();
        // Or built here, of a class that holds nothing that can change.
        let built = |file: usize, v: Node<'t>| {
            let (simple, arity) = written(ty.trim_end_matches('?'));
            all(v)
                .iter()
                .any(|n| n.kind().ends_with("object_creation_expression"))
                && text(world, file, v)
                    .trim_start_matches(['=', ' '])
                    .starts_with("new")
                && world
                    .resolve(&simple, arity, Some(m.owner))
                    .into_iter()
                    .any(|t| self.stateless(t, &mut BTreeSet::new()))
        };
        given(world, m).into_iter().all(|(file, v)| {
            if built(file, v) {
                return true;
            }
            let v = canonical(world, file, v);
            let v = v.trim_start_matches('=');
            let v = v.split("??throw").next().unwrap_or(v);
            let v = match v.strip_prefix("[..") {
                Some(rest) => rest.trim_end_matches(']'),
                None => v,
            };
            parameters.contains(v)
        })
    }

    /// Constants only: in the declaration and in every assignment.
    fn constant_setting(&self, m: Member<'t>) -> bool {
        let world = self.world;
        if m.node.kind() == "parameter" {
            return false;
        }
        given(world, m).into_iter().all(|(file, v)| {
            let plain = all(v).into_iter().filter(|n| n.is_named()).all(|n| {
                matches!(
                    n.kind(),
                    "comment"
                        | "prefix_unary_expression"
                        | "binary_expression"
                        | "parenthesized_expression"
                        | "escape_sequence"
                ) || n.kind().contains("literal")
                    || n.kind().starts_with("string_")
            });
            plain || text(world, file, v).trim_start_matches(['=', ' ']) == "string.Empty"
        })
    }

    /// Reading a member: what it holds must be certain.
    pub(super) fn state(&mut self, m: Member<'t>, from: usize, name: &str) {
        let world = self.world;
        let ty = &world.types[m.owner];
        let file = ty.file;
        let value = matches!(
            m.node.kind(),
            "field_declaration"
                | "property_declaration"
                | "event_declaration"
                | "event_field_declaration"
                | "parameter"
        );
        if !value || has_modifier(world, file, m.node, "const") {
            return;
        }
        let is_static = has_modifier(world, file, m.node, "static");
        if !is_static && !self.shared(m.owner) {
            return;
        }
        let written_type = type_of(world, m).unwrap_or("");
        let set = world.based_on(m.owner, &["DbContext"]) && written_type.starts_with("DbSet<");
        // A delegate keeps the state of what it was made from. Only a lambda
        // that is the whole value, with no local or parameter around it that
        // it could have captured, keeps none. Its code is walked.
        let code = !settable(world, m) && written_type.starts_with("Func<") && {
            let given = given(world, m);
            !given.is_empty()
                && given
                    .iter()
                    .all(|&(file, v)| captures_nothing(world, m, file, v))
        };
        if set || code || computed(m) || !is_static && self.reference(m) {
            return;
        }
        let fine = !settable(world, m)
            && self.immutable(written_type, m.owner, &mut BTreeSet::new())
            && self.constant_setting(m);
        if !fine {
            self.found(
                Level::Unknown,
                Some(from),
                &format!("{name}, a value set elsewhere"),
            );
        }
    }

    /// Writing to a value that outlives the request is not decided.
    pub(super) fn written_to(&mut self, u: usize, n: Node<'t>) {
        let world = self.world;
        let unit = self.units[u];
        let file = world.types[unit.owner].file;
        let target = match n.kind() {
            "assignment_expression" => n.child_by_field_name("left"),
            _ => {
                let line = text(world, file, n);
                let steps = ["++", "--"]
                    .iter()
                    .any(|s| line.starts_with(s) || line.ends_with(s));
                if !steps {
                    return;
                }
                n.named_child(0)
            }
        };
        let Some(target) = target else { return };
        if sets_what_is_built(n) {
            return;
        }
        let mut targets = vec![target];
        while let Some(mut target) = targets.pop() {
            while target.kind() == "element_access_expression" {
                let Some(inner) = target.child_by_field_name("expression") else {
                    break;
                };
                target = inner;
            }
            let (name, receiver) = match target.kind() {
                "identifier" => (target, None),
                "member_access_expression" => {
                    let name = target.child_by_field_name("name");
                    let receiver = target.child_by_field_name("expression");
                    let (Some(name), Some(receiver)) = (name, receiver) else {
                        continue;
                    };
                    (name, Some(receiver))
                }
                "tuple_expression" => {
                    targets.extend(kids(target));
                    continue;
                }
                "argument" | "parenthesized_expression" => {
                    targets.extend(kids(target).pop());
                    continue;
                }
                // `var (a, b) = ..` declares what it writes.
                "declaration_expression" | "tuple_pattern" => continue,
                _ => {
                    let written = text(world, file, target);
                    self.found(Level::Unknown, Some(u), &format!("{written} is written"));
                    continue;
                }
            };
            let word = text(world, file, name);
            if receiver.is_none() && self.visible(unit, n).contains(word) {
                continue;
            }
            // A member of a framework type may be state of the process or
            // of the thread, such as the culture.
            let ours = world.values.contains_key(word)
                && receiver.is_none_or(|r| self.of_the_project(unit, r, 0));
            if !ours {
                let written = text(world, file, target);
                self.found(
                    Level::Unknown,
                    Some(u),
                    &format!("{written}, a member of the framework that is written"),
                );
                continue;
            }
            let building = unit.node.kind() == "constructor_declaration";
            let outlives = world.values.get(word).into_iter().flatten().any(|m| {
                has_modifier(world, world.types[m.owner].file, m.node, "static")
                    || !building && self.shared(m.owner)
            });
            if outlives {
                self.found(
                    Level::Unknown,
                    Some(u),
                    &format!("{word}, a shared value that is written"),
                );
            }
        }
    }

    /// Whether what `value` leads to starts at something of the project: this
    /// object, a value of this class or a local that is not taken from a
    /// framework type.
    fn of_the_project(&self, unit: Unit<'t>, mut value: Node<'t>, depth: usize) -> bool {
        let world = self.world;
        let file = world.types[unit.owner].file;
        loop {
            let next = match value.kind() {
                "member_access_expression" | "element_access_expression" => {
                    value.child_by_field_name("expression")
                }
                "invocation_expression" => value.child_by_field_name("function"),
                "cast_expression" | "as_expression" => value
                    .child_by_field_name("value")
                    .or_else(|| value.child_by_field_name("left")),
                "parenthesized_expression" | "await_expression" | "postfix_unary_expression" => {
                    value.named_child(0)
                }
                _ => break,
            };
            let Some(next) = next else { return false };
            value = next;
        }
        match value.kind() {
            "identifier" => {}
            "this" | "this_expression" | "base" | "base_expression" => return true,
            "object_creation_expression" | "implicit_object_creation_expression" => return true,
            _ => return false,
        }
        let word = text(world, file, value);
        if TYPES.contains(&word) {
            return false;
        }
        if self.visible(unit, value).contains(word) {
            let taken_from = all(unit.node).into_iter().find(|n| {
                n.kind() == "variable_declarator"
                    && n.child_by_field_name("name")
                        .is_some_and(|x| text(world, file, x) == word)
            });
            let initial = taken_from.and_then(|d| {
                let count = d.named_child_count();
                (count > 1)
                    .then(|| d.named_child(count as u32 - 1))
                    .flatten()
            });
            return initial.is_none_or(|i| depth < 8 && self.of_the_project(unit, i, depth + 1));
        }
        world
            .values
            .get(word)
            .into_iter()
            .flatten()
            .any(|m| world.above(unit.owner).contains(&m.owner))
    }

    /// The written type of the value `name` stands for, where it is declared.
    pub(super) fn declared(&self, unit: Unit<'t>, name: Node<'t>) -> Option<String> {
        let world = self.world;
        let file = world.types[unit.owner].file;
        let word = text(world, file, name);
        let named = |n: Node<'t>| {
            n.child_by_field_name("name")
                .is_some_and(|x| text(world, file, x) == word)
        };
        if self.visible(unit, name).contains(word) {
            let local = all(unit.node).into_iter().find_map(|n| match n.kind() {
                "parameter" if named(n) => n.child_by_field_name("type"),
                "variable_declaration"
                    if kids(n)
                        .into_iter()
                        .any(|d| d.kind() == "variable_declarator" && named(d)) =>
                {
                    n.child_by_field_name("type")
                }
                _ => None,
            });
            return local.map(|ty| text(world, file, ty).to_owned());
        }
        world
            .values
            .get(word)?
            .iter()
            .find(|m| world.above(unit.owner).contains(&m.owner))
            .and_then(|&m| type_of(world, m))
            .map(str::to_owned)
    }
}

/// `v` is a lambda, and it names no local and no parameter of where it is
/// made: what it keeps are members, and those are judged where they are read.
fn captures_nothing<'t>(world: &World<'t>, m: Member<'t>, file: usize, v: Node<'t>) -> bool {
    if v.kind() != "lambda_expression" {
        return false;
    }
    if has_modifier(world, file, v, "static") {
        return true;
    }
    let mut around = v;
    while let Some(parent) = around.parent() {
        if around.kind() == "constructor_declaration" || around == m.node {
            break;
        }
        around = parent;
    }
    let owner = &world.types[m.owner];
    let primary = child(owner.node, "parameter_list").filter(|_| around == m.node);
    let inside = |n: Node<'t>| v.start_byte() <= n.start_byte() && n.end_byte() <= v.end_byte();
    let declared: BTreeSet<&str> = all(around)
        .into_iter()
        .chain(primary.into_iter().flat_map(all))
        .filter(|&n| !inside(n) && n.parent() != child(m.node, "variable_declaration"))
        .flat_map(|n| match n.kind() {
            "parameter"
            | "variable_declarator"
            | "declaration_pattern"
            | "declaration_expression"
            | "var_pattern"
            | "recursive_pattern"
            | "catch_declaration"
            | "from_clause"
            | "local_function_statement" => n.child_by_field_name("name").into_iter().collect(),
            "let_clause" => child(n, "identifier").into_iter().collect(),
            "foreach_statement" => n.child_by_field_name("left").into_iter().collect(),
            "parenthesized_variable_designation" | "tuple_pattern" => kids(n),
            _ => Vec::new(),
        })
        .map(|n| text(world, file, n))
        .collect();
    !all(v)
        .into_iter()
        .any(|n| n.kind() == "identifier" && declared.contains(text(world, file, n)))
}

/// What a member is given: its initialiser and every write to it in any part
/// of its type, each with the file it stands in.
fn given<'t>(world: &World<'t>, m: Member<'t>) -> Vec<(usize, Node<'t>)> {
    let file = world.types[m.owner].file;
    let declarators = all(m.node)
        .into_iter()
        .filter(|d| d.kind() == "variable_declarator");
    let mut names = Vec::new();
    let mut given = Vec::new();
    if let Some(name) = m.node.child_by_field_name("name") {
        names.push(text(world, file, name));
    }
    for d in declarators {
        let name = d.child_by_field_name("name").or(d.named_child(0));
        names.extend(name.map(|n| text(world, file, n)));
        given.extend(kids(d).into_iter().skip(1).map(|v| (file, v)));
    }
    given.extend(m.node.child_by_field_name("value").map(|v| (file, v)));
    for part in world.parts(m.owner) {
        let ty = &world.types[part];
        let file = ty.file;
        let is_it = |n: Node<'t>| {
            let l = text(world, file, n);
            names.contains(&l.strip_prefix("this.").unwrap_or(l))
        };
        let holds = |n: Node<'t>| all(n).into_iter().any(is_it);
        for n in all(ty.node) {
            let token = |words: &[&str]| {
                (0..n.child_count())
                    .filter_map(|i| n.child(i))
                    .any(|c| words.contains(&c.kind()) || words.contains(&text(world, file, c)))
            };
            let written = match n.kind() {
                // Set alone, or as a part of `(A, B) = ..`.
                "assignment_expression" => n
                    .child_by_field_name("left")
                    .is_some_and(holds)
                    .then(|| n.child_by_field_name("right").unwrap_or(n)),
                // Handed to a method to fill.
                "argument" => {
                    (token(&["out", "ref"]) && kids(n).into_iter().any(is_it)).then_some(n)
                }
                // `ref x`, `&x`, `x++`: written through what is made here.
                "ref_expression" => holds(n).then_some(n),
                "prefix_unary_expression" | "postfix_unary_expression" => {
                    (token(&["++", "--", "&"]) && holds(n)).then_some(n)
                }
                _ => None,
            };
            given.extend(written.map(|v| (file, v)));
        }
    }
    given
}
