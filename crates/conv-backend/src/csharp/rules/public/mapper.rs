//! A Mapperly method has no code here. It is read in one shape only, the one
//! `translate/mapper.rs` converts: a `[Mapper]` class of nothing but partial
//! methods, each copying properties of one name and one plain type from a plain
//! class into a new one. No code of the project runs inside such a method.
//! Anything else Mapperly can be told to do stays unread.

use tree_sitter::Node;

use super::world::{Member, World, canonical, child, has_modifier, kids, text, written};

/// Types whose value Mapperly copies as it is.
const COPIED: &[&str] = &[
    "string",
    "bool",
    "int",
    "long",
    "double",
    "decimal",
    "Guid",
    "DateTime",
    "DateTimeOffset",
];
/// Settings that change mapping from somewhere else in the project.
const ELSEWHERE: &[&str] = &[
    "MapperDefaults",
    "UseMapper",
    "UseStaticMapper",
    "MapperRequired",
];
const IGNORES: [&str; 2] = ["MapperIgnoreSource", "MapperIgnoreTarget"];

impl<'t> World<'t> {
    /// Whether this bodyless method is a mapping whose whole effect is known.
    pub(super) fn mapped(&self, m: Member<'t>) -> bool {
        self.mapping(m).is_some()
    }

    /// `[Mapper]` with no option on a plain class of nothing but partial
    /// methods, in a project that changes no mapping from elsewhere.
    pub(super) fn mapper_class(&self, t: usize) -> bool {
        self.declared_mapper(t).is_some()
    }

    fn declared_mapper(&self, t: usize) -> Option<()> {
        let owner = &self.types[t];
        let file = owner.file;
        let code = &self.sources[file].text;
        code.contains("using Riok.Mapperly.Abstractions;")
            .then_some(())?;
        self.sources
            .iter()
            .all(|s| !ELSEWHERE.iter().any(|w| s.text.contains(w)))
            .then_some(())?;
        // A project name of Mapperly's would be another thing.
        ["Mapper", IGNORES[0], IGNORES[1]]
            .iter()
            .flat_map(|n| [(*n).to_owned(), format!("{n}Attribute")])
            .all(|n| !self.by_name.contains_key(&n) && !self.aliases.contains(&n))
            .then_some(())?;
        self.plain_class(t)?;
        (self.attributes(file, owner.node) == ["Mapper"]).then_some(())?;
        let own = child(owner.node, "declaration_list")?;
        kids(own)
            .into_iter()
            .filter(|c| c.kind() != "comment")
            .all(|c| {
                c.kind() == "method_declaration"
                    && has_modifier(self, file, c, "partial")
                    && !has_modifier(self, file, c, "static")
                    && c.child_by_field_name("body").is_none()
                    && child(c, "arrow_expression_clause").is_none()
            })
            .then_some(())
    }

    fn mapping(&self, m: Member<'t>) -> Option<()> {
        self.declared_mapper(m.owner)?;
        let file = self.types[m.owner].file;
        m.node
            .child_by_field_name("type_parameters")
            .is_none()
            .then_some(())?;
        let parameters = kids(child(m.node, "parameter_list")?);
        let [parameter] = parameters.as_slice() else {
            return None;
        };
        (self.attributes(file, *parameter).is_empty()
            && !kids(*parameter).iter().any(|c| c.kind() == "modifier"))
        .then_some(())?;
        let source = self.one(m.owner, parameter.child_by_field_name("type")?)?;
        let returns = m
            .node
            .child_by_field_name("returns")
            .or_else(|| m.node.child_by_field_name("type"))?;
        let target = self.one(m.owner, returns)?;
        (source != target).then_some(())?;
        let ignored = self.ignored(file, m.node, [source, target])?;
        let given = self.properties(source)?;
        let filled = self.properties(target)?;
        for (name, property) in filled {
            let of_target = self.types[target].file;
            self.public(of_target, property).then_some(())?;
            if ignored[1].contains(&name) {
                continue;
            }
            (!ignored[0].contains(&name)).then_some(())?;
            let same = given.iter().find(|(n, _)| *n == name)?.1;
            let of_source = self.types[source].file;
            let ty = text(self, of_target, property.child_by_field_name("type")?);
            (self.public(of_source, same)
                && self.stored(property)
                && self.stored(same)
                && ty == text(self, of_source, same.child_by_field_name("type")?))
            .then_some(())?;
            let bare = ty.strip_suffix('?').unwrap_or(ty);
            (COPIED.contains(&bare) && !self.by_name.contains_key(bare)).then_some(())?;
        }
        Some(())
    }

    /// One part, no base, no parameters and no constructor of its own.
    fn plain_class(&self, t: usize) -> Option<()> {
        let ty = &self.types[t];
        (ty.node.kind() == "class_declaration"
            && ty.arity == 0
            && ty.bases.is_empty()
            && self.parts(t).iter().all(|&p| p == t)
            && child(ty.node, "parameter_list").is_none())
        .then_some(())
    }

    fn one(&self, scope: usize, written_type: Node<'t>) -> Option<usize> {
        let name = text(self, self.types[scope].file, written_type);
        let (simple, arity) = written(name);
        (simple == name && arity == 0).then_some(())?;
        match self.resolve(&simple, arity, Some(scope))[..] {
            [found] => Some(found),
            _ => None,
        }
    }

    /// The attributes of a declaration, as written without blanks.
    fn attributes(&self, file: usize, node: Node<'t>) -> Vec<String> {
        kids(node)
            .into_iter()
            .filter(|c| c.kind() == "attribute_list")
            .flat_map(kids)
            .map(|a| canonical(self, file, a))
            .collect()
    }

    /// The members named for the source and for the target, or `None` for any
    /// attribute that is not one of the two.
    fn ignored(
        &self,
        file: usize,
        method: Node<'t>,
        classes: [usize; 2],
    ) -> Option<[Vec<String>; 2]> {
        let mut found = [Vec::new(), Vec::new()];
        for attribute in self.attributes(file, method) {
            let (at, member) = (0..2).find_map(|at| {
                let class = &self.types[classes[at]].name;
                let rest = attribute.strip_prefix(&format!("{}(nameof({class}.", IGNORES[at]))?;
                Some((at, rest.strip_suffix("))")?.to_owned()))
            })?;
            member
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_')
                .then_some(())?;
            found[at].push(member);
        }
        Some(found)
    }

    /// The members of a class that holds properties and nothing else.
    fn properties(&self, t: usize) -> Option<Vec<(String, Node<'t>)>> {
        self.plain_class(t)?;
        let file = self.types[t].file;
        let body = child(self.types[t].node, "declaration_list")?;
        kids(body)
            .into_iter()
            .filter(|c| c.kind() != "comment")
            .map(|c| {
                let plain =
                    c.kind() == "property_declaration" && !has_modifier(self, file, c, "static");
                let name = plain.then(|| c.child_by_field_name("name")).flatten()?;
                Some((text(self, file, name).to_owned(), c))
            })
            .collect()
    }

    fn public(&self, file: usize, property: Node<'t>) -> bool {
        has_modifier(self, file, property, "public")
    }

    /// `{ get; set; }`: no code runs when it is read or written.
    fn stored(&self, property: Node<'t>) -> bool {
        child(property, "arrow_expression_clause").is_none()
            && child(property, "accessor_list").is_some_and(|list| {
                kids(list).iter().all(|a| {
                    a.child_by_field_name("body").is_none()
                        && child(*a, "block").is_none()
                        && child(*a, "arrow_expression_clause").is_none()
                })
            })
    }
}
