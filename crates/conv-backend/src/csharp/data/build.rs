//! EF Core's conventions over the declarations and the configuration.

use std::collections::{BTreeMap, BTreeSet};

use super::config::{Config, Prop, Relation, Settings};
use super::read::{Attribute, Class, Code, Property};
use super::{Column, Entity, Foreign, Generated, OnDelete};

const SCALARS: [&str; 16] = [
    "bool",
    "byte",
    "short",
    "int",
    "long",
    "float",
    "double",
    "decimal",
    "string",
    "byte[]",
    "DateTime",
    "DateTimeOffset",
    "DateOnly",
    "TimeOnly",
    "TimeSpan",
    "Guid",
];
const COLLECTIONS: [&str; 9] = [
    "List",
    "IList",
    "ICollection",
    "Collection",
    "HashSet",
    "ISet",
    "IEnumerable",
    "IReadOnlyCollection",
    "IReadOnlyList",
];
/// Attributes that change nothing in the database.
const HARMLESS: [&str; 20] = [
    "Required",
    "MaxLength",
    "StringLength",
    "Key",
    "Column",
    "Table",
    "NotMapped",
    "ForeignKey",
    "DatabaseGenerated",
    "Unicode",
    "Precision",
    "Index",
    "PrimaryKey",
    "Owned",
    "Comment",
    "Display",
    "EmailAddress",
    "Range",
    "RegularExpression",
    "MinLength",
];

enum Shape {
    Scalar(String),
    Reference(String),
    Many(String),
    Unknown,
}

fn shape(code: &Code<'_>, ty: &str) -> Shape {
    let bare = ty.trim_end_matches('?');
    if let Some(inner) = bare.strip_prefix("Nullable<") {
        return shape(code, inner.trim_end_matches('>'));
    }
    if SCALARS.contains(&bare) || code.enums.contains_key(bare) {
        return Shape::Scalar(bare.to_owned());
    }
    if let Some((head, inner)) = bare.split_once('<') {
        let inner = super::read::short_type(inner.trim_end_matches('>').trim_end_matches('?'));
        return if COLLECTIONS.contains(&head) && code.classes.contains_key(&inner) {
            Shape::Many(inner)
        } else {
            Shape::Unknown
        };
    }
    if code.classes.contains_key(bare) {
        Shape::Reference(bare.to_owned())
    } else {
        Shape::Unknown
    }
}

/// An attribute that names a table, a column or a key, with a name that is
/// not written out.
fn unread_name(a: &Attribute) -> bool {
    a.unread
        && matches!(
            a.name.as_str(),
            "Table" | "Column" | "ForeignKey" | "Index" | "PrimaryKey"
        )
}

fn attribute<'p>(list: &'p [Attribute], name: &str) -> Option<&'p Attribute> {
    list.iter().find(|a| a.name == name)
}

fn harmless(name: &str) -> bool {
    HARMLESS.contains(&name) || name.starts_with("Json") || name.starts_with("Xml")
}

/// The class and its base classes, the topmost first, and what cannot be followed.
fn lineage<'c>(code: &'c Code<'_>, class: &'c Class) -> (Vec<&'c Class>, Vec<String>) {
    let mut line = vec![class];
    let mut doubts = Vec::new();
    let mut at = class;
    while let Some(base) = at.bases.first() {
        match code.classes.get(base) {
            Some(next) if line.len() < 8 && !line.iter().any(|c| c.name == next.name) => {
                line.push(next);
                at = next;
            }
            _ => {
                // An interface adds no columns.
                let interface = base.starts_with('I')
                    && base.chars().nth(1).is_some_and(char::is_uppercase)
                    && !base.starts_with("Identity");
                if !interface {
                    doubts.push(format!("the base class {base} is not read"));
                }
                break;
            }
        }
    }
    line.reverse();
    (line, doubts)
}

fn members<'c>(code: &'c Code<'_>, class: &'c Class) -> Vec<(&'c Property, bool)> {
    let mut out: Vec<(&Property, bool)> = Vec::new();
    for part in lineage(code, class).0 {
        for p in &part.properties {
            out.retain(|(old, _)| old.name != p.name);
            out.push((p, part.nullable_context));
        }
    }
    out
}

/// A field `_items` or `items` behind a property `Items`.
fn backed(code: &Code<'_>, class: &Class, property: &str) -> bool {
    let mut field = property.to_owned();
    if let Some(first) = field.get_mut(..1) {
        first.make_ascii_lowercase();
    }
    lineage(code, class).0.iter().any(|c| {
        let source = code.source(c.file);
        [
            format!(" _{field};"),
            format!(" _{field} ="),
            format!(" {field};"),
        ]
        .iter()
        .any(|f| source.contains(f.as_str()))
    })
}

#[derive(Debug, Clone)]
struct Navigation {
    name: String,
    target: String,
    many: bool,
    nullable: bool,
    foreign: Option<String>,
}

struct Draft {
    entity: Entity,
    /// Key property names.
    key: Vec<String>,
    navigations: Vec<Navigation>,
}

struct Builder<'c, 'a> {
    code: &'c Code<'a>,
    config: Config,
    drafts: BTreeMap<String, Draft>,
}

impl Builder<'_, '_> {
    fn settings(&self, class: &str) -> Settings {
        self.config.entities.get(class).cloned().unwrap_or_default()
    }

    fn column(
        &self,
        p: &Property,
        cs: &str,
        nrt: bool,
        set: &Prop,
        doubts: &mut Vec<String>,
    ) -> Column {
        let attrs = &p.attributes;
        for a in attrs {
            if !harmless(&a.name) {
                doubts.push(format!("the attribute [{}] on {}", a.name, p.name));
            }
            if unread_name(a) {
                doubts.push(format!(
                    "a value of [{}] on {} is not a literal",
                    a.name, p.name
                ));
            }
        }
        let reference = matches!(cs, "string" | "byte[]");
        let marked = p.ty.ends_with('?') || p.ty.starts_with("Nullable<");
        let mut nullable = marked || (reference && !nrt);
        if attribute(attrs, "Required").is_some() {
            nullable = false;
        }
        if let Some(required) = set.required {
            nullable = !required;
        }
        let column = attribute(attrs, "Column");
        let number = |a: Option<&Attribute>, at: usize| {
            a.and_then(|a| a.args.get(at))
                .and_then(|v| v.parse::<u32>().ok())
        };
        let precision = attribute(attrs, "Precision").and_then(|a| {
            let p = a.args.first()?.parse().ok()?;
            let s = a.args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            Some((p, s))
        });
        let unicode = set.unicode.unwrap_or_else(|| {
            attribute(attrs, "Unicode").is_none_or(|a| a.args.first().is_none_or(|v| v != "false"))
        });
        let generated = attribute(attrs, "DatabaseGenerated")
            .and_then(|a| a.args.first())
            .map(|v| v.rsplit('.').next().unwrap_or_default().to_owned());
        if generated.as_deref() == Some("Computed") {
            doubts.push(format!("{} is computed by the database", p.name));
        }
        let mut stored_as = set.stored_as.clone();
        if stored_as.is_none() {
            stored_as = self.code.enums.get(cs).cloned();
        }
        Column {
            property: p.name.clone(),
            name: set
                .column
                .clone()
                .or_else(|| column.and_then(|c| c.args.first().cloned()))
                .unwrap_or_else(|| p.name.clone()),
            cs: cs.to_owned(),
            nullable,
            max_length: set
                .max_length
                .or_else(|| number(attribute(attrs, "MaxLength"), 0))
                .or_else(|| number(attribute(attrs, "StringLength"), 0)),
            precision: set.precision.or(precision),
            unicode,
            column_type: set
                .column_type
                .clone()
                .or_else(|| column.and_then(|c| c.named.get("TypeName").cloned())),
            stored_as,
            generated: match (&set.hilo, set.never_generated) {
                (Some(name), _) => Generated::HiLo(name.clone()),
                (None, true) => Generated::Never,
                _ if generated.as_deref() == Some("None") => Generated::Never,
                _ => Generated::Identity,
            },
            converter: set.converter,
        }
    }

    /// The columns of an owned type go into its owner's table.
    fn owned(&self, draft: &mut Draft, p: &Property, target: &str, nrt: bool, set: &Settings) {
        let Some(class) = self.code.classes.get(target) else {
            draft
                .entity
                .doubt(format!("the owned type {target} is not read"));
            return;
        };
        let owner = self.settings(&draft.entity.class);
        let required = owner
            .required_navigations
            .get(&p.name)
            .copied()
            .unwrap_or(nrt && !p.ty.ends_with('?'));
        let mut doubts = set.doubts.clone();
        for (inner, inner_nrt) in members(self.code, class) {
            if !inner.settable
                || set.ignored.contains(&inner.name)
                || attribute(&inner.attributes, "NotMapped").is_some()
            {
                continue;
            }
            let Shape::Scalar(cs) = shape(self.code, &inner.ty) else {
                doubts.push(format!("{}.{} is not a plain value", p.name, inner.name));
                continue;
            };
            let prop = set.props.get(&inner.name).cloned().unwrap_or_default();
            let mut column = self.column(inner, &cs, inner_nrt, &prop, &mut doubts);
            if prop.column.is_none() && attribute(&inner.attributes, "Column").is_none() {
                column.name = format!("{}_{}", p.name, inner.name);
            }
            column.property = format!("{}.{}", p.name, inner.name);
            column.nullable |= !required;
            column.generated = Generated::Never;
            draft.entity.columns.push(column);
        }
        for why in doubts {
            draft.entity.doubt(why);
        }
    }

    /// One class: its columns, key and navigations.
    fn draft(&mut self, name: &str, context: &str, set_name: Option<&str>) -> Draft {
        let settings = self.settings(name);
        let mut draft = Draft {
            entity: Entity {
                class: name.to_owned(),
                context: context.to_owned(),
                table: set_name.unwrap_or(name).to_owned(),
                schema: self.config.schema.clone(),
                filters: settings.filters.clone(),
                unique: settings.unique.clone(),
                alternate: settings.alternate.clone(),
                ..Entity::default()
            },
            key: Vec::new(),
            navigations: Vec::new(),
        };
        for why in &settings.doubts {
            draft.entity.doubt(why.clone());
        }
        let Some(class) = self.code.classes.get(name) else {
            draft.entity.doubt("the class is not in the source");
            return draft;
        };
        if class.ambiguous {
            draft.entity.doubt("the class is declared more than once");
        }
        if class.generic || class.is_abstract {
            draft.entity.doubt("a generic or abstract entity class");
        }
        let (line, doubts) = lineage(self.code, class);
        for why in doubts {
            draft.entity.doubt(why);
        }
        for a in line.iter().flat_map(|c| &c.attributes) {
            if unread_name(a) {
                draft
                    .entity
                    .doubt(format!("a value of [{}] is not a literal", a.name));
            }
            match a.name.as_str() {
                "Table" => {
                    if let Some(table) = a.args.first() {
                        draft.entity.table.clone_from(table);
                    }
                    if let Some(schema) = a.named.get("Schema") {
                        draft.entity.schema = Some(schema.clone());
                    }
                }
                "Index" => {
                    if a.named.get("IsUnique").is_some_and(|v| v == "true") {
                        draft.entity.unique.push(a.args.clone());
                    }
                }
                "PrimaryKey" => draft.key.clone_from(&a.args),
                "Comment" | "DebuggerDisplay" | "Serializable" => {}
                other => draft
                    .entity
                    .doubt(format!("the attribute [{other}] on the class")),
            }
        }
        if let Some(table) = &settings.table {
            draft.entity.table.clone_from(table);
        }
        if settings.schema.is_some() {
            draft.entity.schema.clone_from(&settings.schema);
        }
        for (p, nrt) in members(self.code, class) {
            if settings.ignored.contains(&p.name) || attribute(&p.attributes, "NotMapped").is_some()
            {
                continue;
            }
            let shape = shape(self.code, &p.ty);
            let target_owned = match &shape {
                Shape::Reference(t) => self
                    .code
                    .classes
                    .get(t)
                    .is_some_and(|c| attribute(&c.attributes, "Owned").is_some()),
                _ => false,
            };
            match shape {
                Shape::Reference(target)
                    if target_owned || settings.owned.contains_key(&p.name) =>
                {
                    if p.settable {
                        let set = settings.owned.get(&p.name).cloned().unwrap_or_default();
                        self.owned(&mut draft, p, &target, nrt, &set);
                    }
                }
                Shape::Reference(target) => {
                    if p.settable {
                        draft.navigations.push(Navigation {
                            name: p.name.clone(),
                            target,
                            many: false,
                            nullable: p.ty.ends_with('?') || !nrt,
                            foreign: attribute(&p.attributes, "ForeignKey")
                                .and_then(|a| a.args.first().cloned()),
                        });
                    }
                }
                Shape::Many(target) => {
                    if p.settable || p.get_only || backed(self.code, class, &p.name) {
                        draft.navigations.push(Navigation {
                            name: p.name.clone(),
                            target,
                            many: true,
                            nullable: false,
                            foreign: None,
                        });
                    }
                }
                Shape::Scalar(cs) => {
                    if p.settable {
                        let prop = settings.props.get(&p.name).cloned().unwrap_or_default();
                        let mut doubts = Vec::new();
                        let column = self.column(p, &cs, nrt, &prop, &mut doubts);
                        draft.entity.columns.push(column);
                        for why in doubts {
                            draft.entity.doubt(why);
                        }
                    }
                }
                Shape::Unknown => {
                    if p.settable {
                        draft
                            .entity
                            .doubt(format!("the type {} of {} is not known", p.ty, p.name));
                    }
                }
            }
        }
        for named in settings.props.keys().chain(&settings.key) {
            if !draft.entity.columns.iter().any(|c| &c.property == named) {
                draft.entity.doubt(format!(
                    "{named} is configured but was not read as a column"
                ));
            }
        }
        self.key(&mut draft, &settings);
        draft
    }

    fn key(&self, draft: &mut Draft, settings: &Settings) {
        let has = |name: &str| draft.entity.columns.iter().any(|c| c.property == name);
        if !settings.key.is_empty() {
            draft.key.clone_from(&settings.key);
        }
        if draft.key.is_empty()
            && let Some(class) = self.code.classes.get(&draft.entity.class)
        {
            draft.key = members(self.code, class)
                .iter()
                .filter(|(p, _)| attribute(&p.attributes, "Key").is_some())
                .map(|(p, _)| p.name.clone())
                .collect();
        }
        if draft.key.is_empty() {
            let typed = format!("{}Id", draft.entity.class);
            // EF matches `Id` and `<Type>Id` without regard to case.
            let found = ["Id", typed.as_str()].iter().find_map(|wanted| {
                draft
                    .entity
                    .columns
                    .iter()
                    .find(|c| c.property.eq_ignore_ascii_case(wanted))
            });
            draft.key = found.map(|c| c.property.clone()).into_iter().collect();
        }
        if draft.key.is_empty() || !draft.key.iter().all(|k| has(k)) {
            draft.entity.doubt("no key can be told");
        }
    }

    /// The column names of the properties.
    fn columns_of(entity: &Entity, properties: &[String]) -> Vec<String> {
        properties
            .iter()
            .filter_map(|p| entity.columns.iter().find(|c| &c.property == p))
            .map(|c| c.name.clone())
            .collect()
    }

    fn doubt(&mut self, class: &str, why: &str) {
        if let Some(draft) = self.drafts.get_mut(class) {
            draft.entity.doubt(why);
        }
    }

    /// The navigations of `from` that lead to `to`.
    fn towards(&self, from: &str, to: &str) -> Vec<Navigation> {
        self.drafts.get(from).map_or_else(Vec::new, |d| {
            d.navigations
                .iter()
                .filter(|n| n.target == to)
                .cloned()
                .collect()
        })
    }

    fn relationships(&mut self) {
        let mut done: BTreeSet<(String, String)> = BTreeSet::new();
        for r in std::mem::take(&mut self.config.relations) {
            self.configured(&r, &mut done);
        }
        let classes: Vec<String> = self.drafts.keys().cloned().collect();
        // References first: the collection on the other side pairs with them.
        for many in [false, true] {
            for class in &classes {
                for nav in self.drafts[class].navigations.clone() {
                    if nav.many == many && !done.contains(&(class.clone(), nav.name.clone())) {
                        self.convention(class, &nav, &mut done);
                    }
                }
            }
        }
    }

    fn configured(&mut self, r: &Relation, done: &mut BTreeSet<(String, String)>) {
        let found = r.navigation.as_ref().and_then(|name| {
            self.drafts
                .get(&r.owner)?
                .navigations
                .iter()
                .find(|n| &n.name == name)
                .map(|n| n.target.clone())
        });
        let Some(other) = found.or_else(|| r.other.clone()) else {
            self.doubt(&r.owner, "a relation whose other side is not named");
            return;
        };
        if let Some(name) = &r.navigation {
            done.insert((r.owner.clone(), name.clone()));
        }
        if let Some(name) = &r.inverse {
            done.insert((other.clone(), name.clone()));
        }
        let (dependent, principal, on_dependent) = match (r.many, r.inverse_many) {
            (true, true) => {
                for class in [&r.owner, &other] {
                    self.doubt(class, "many-to-many without a join class");
                }
                return;
            }
            // HasOne..WithMany: the writer depends on the other.
            (false, true) => (r.owner.clone(), other, r.navigation.clone()),
            // HasMany..WithOne.
            (true, false) => (other, r.owner.clone(), r.inverse.clone()),
            (false, false) => match r.dependent.as_deref() {
                Some(d) if d == r.owner => (r.owner.clone(), other, r.navigation.clone()),
                Some(d) if d == other => (other, r.owner.clone(), r.inverse.clone()),
                _ => {
                    for class in [&r.owner, &other] {
                        self.doubt(class, "a one-to-one relation with no clear dependent side");
                    }
                    return;
                }
            },
        };
        let one_to_one = !r.many && !r.inverse_many;
        let back = if on_dependent == r.navigation {
            r.inverse.clone()
        } else {
            r.navigation.clone()
        };
        self.foreign(
            &dependent,
            &principal,
            (on_dependent.as_deref(), back.as_deref()),
            r,
            one_to_one,
        );
    }

    fn convention(&mut self, class: &str, nav: &Navigation, done: &mut BTreeSet<(String, String)>) {
        let target = nav.target.clone();
        if !self.drafts.contains_key(&target) {
            return;
        }
        done.insert((class.to_owned(), nav.name.clone()));
        let same: Vec<Navigation> = self
            .towards(class, &target)
            .into_iter()
            .filter(|n| n.many == nav.many)
            .filter(|n| !done.contains(&(class.to_owned(), n.name.clone())) || n.name == nav.name)
            .collect();
        let inverse: Vec<Navigation> = self
            .towards(&target, class)
            .into_iter()
            .filter(|n| {
                !done.contains(&(target.clone(), n.name.clone()))
                    && !(target == class && n.name == nav.name)
            })
            .collect();
        if same.len() > 1 && !inverse.is_empty() || inverse.len() > 1 {
            for c in [class, target.as_str()] {
                self.doubt(c, "more than one possible relation between two classes");
            }
            return;
        }
        let inverse = inverse.into_iter().next();
        if let Some(i) = &inverse {
            done.insert((target.clone(), i.name.clone()));
        }
        let plain = Relation::default();
        match (nav.many, inverse) {
            (false, Some(i)) if i.many => {
                let names = (Some(nav.name.as_str()), Some(i.name.as_str()));
                self.foreign(class, &target, names, &plain, false);
            }
            (false, None) => {
                self.foreign(class, &target, (Some(&nav.name), None), &plain, false);
            }
            (false, Some(i)) => {
                // One-to-one: the side with the foreign key property depends.
                let here = self
                    .foreign_property(class, &target, Some(&nav.name))
                    .is_some();
                let there = self
                    .foreign_property(&target, class, Some(&i.name))
                    .is_some();
                match (here, there) {
                    (true, false) => {
                        self.foreign(
                            class,
                            &target,
                            (Some(&nav.name), Some(&i.name)),
                            &plain,
                            true,
                        );
                    }
                    (false, true) => {
                        self.foreign(
                            &target,
                            class,
                            (Some(&i.name), Some(&nav.name)),
                            &plain,
                            true,
                        );
                    }
                    _ => {
                        for c in [class, target.as_str()] {
                            self.doubt(c, "a one-to-one relation with no clear dependent side");
                        }
                    }
                }
            }
            (true, None) => self.foreign(&target, class, (None, Some(&nav.name)), &plain, false),
            (true, Some(i)) if !i.many => {
                let names = (Some(i.name.as_str()), Some(nav.name.as_str()));
                self.foreign(&target, class, names, &plain, false);
            }
            (true, Some(_)) => {
                for c in [class, target.as_str()] {
                    self.doubt(c, "many-to-many without a join class");
                }
            }
        }
    }

    /// EF's search: `<nav><key>`, `<nav>Id`, `<type><key>`, `<type>Id`.
    fn foreign_property(
        &self,
        dependent: &str,
        principal: &str,
        nav: Option<&str>,
    ) -> Option<String> {
        let key = self.drafts.get(principal)?.key.first()?.clone();
        let draft = self.drafts.get(dependent)?;
        let mut wanted = Vec::new();
        if let Some(nav) = nav {
            wanted.push(format!("{nav}{key}"));
            wanted.push(format!("{nav}Id"));
        }
        wanted.push(format!("{principal}{key}"));
        wanted.push(format!("{principal}Id"));
        wanted.into_iter().find_map(|w| {
            draft
                .entity
                .columns
                .iter()
                .find(|c| {
                    c.property.eq_ignore_ascii_case(&w)
                        // An entity's own key is not taken by convention.
                        && draft.key != [c.property.clone()]
                })
                .map(|c| c.property.clone())
        })
    }

    fn foreign(
        &mut self,
        dependent: &str,
        principal: &str,
        names: (Option<&str>, Option<&str>),
        r: &Relation,
        one_to_one: bool,
    ) {
        let (nav, inverse) = names;
        let Some(p) = self.drafts.get(principal) else {
            self.doubt(dependent, "a relation to a class that is not an entity");
            return;
        };
        let (table, keys) = (p.entity.table.clone(), p.key.clone());
        let key_columns: Vec<Column> = keys
            .iter()
            .filter_map(|k| p.entity.columns.iter().find(|c| &c.property == k))
            .cloned()
            .collect();
        let attributed = self.drafts.get(dependent).and_then(|d| {
            let on_nav = d
                .navigations
                .iter()
                .find(|n| Some(n.name.as_str()) == nav)
                .and_then(|n| n.foreign.clone());
            let class = self.code.classes.get(dependent)?;
            on_nav.or_else(|| {
                members(self.code, class)
                    .iter()
                    .find(|(p, _)| {
                        attribute(&p.attributes, "ForeignKey")
                            .is_some_and(|a| a.args.first().map(String::as_str) == nav)
                            && nav.is_some()
                    })
                    .map(|(p, _)| p.name.clone())
            })
        });
        let mut properties: Vec<String> = if !r.foreign.is_empty() {
            r.foreign.clone()
        } else if let Some(one) = attributed {
            vec![one]
        } else {
            self.foreign_property(dependent, principal, nav)
                .into_iter()
                .collect()
        };
        let nav_nullable = self
            .drafts
            .get(dependent)
            .and_then(|d| d.navigations.iter().find(|n| Some(n.name.as_str()) == nav))
            .map(|n| n.nullable);
        let Some(draft) = self.drafts.get_mut(dependent) else {
            return;
        };
        if keys.is_empty() || key_columns.len() != keys.len() {
            draft
                .entity
                .doubt(format!("the key of {principal} cannot be told"));
            return;
        }
        let shadow = properties.is_empty();
        if shadow {
            let prefix = nav.unwrap_or(principal);
            for key in &key_columns {
                let name = if key.property.starts_with(prefix) {
                    key.property.clone()
                } else {
                    format!("{prefix}{}", key.property)
                };
                if draft.entity.columns.iter().any(|c| c.property == name) {
                    draft
                        .entity
                        .doubt(format!("the hidden foreign key {name} has a name in use"));
                    return;
                }
                let mut column = key.clone();
                column.property.clone_from(&name);
                column.name = name.clone();
                column.generated = Generated::Never;
                column.converter = None;
                column.nullable = !r.required.unwrap_or(nav_nullable == Some(false));
                draft.entity.columns.push(column);
                properties.push(name);
            }
        }
        if properties.len() != keys.len() {
            draft
                .entity
                .doubt("a foreign key that does not match the key it points to");
            return;
        }
        let mut required = true;
        for name in &properties {
            let part_of_key = draft.key.contains(name);
            let Some(column) = draft
                .entity
                .columns
                .iter_mut()
                .find(|c| &c.property == name)
            else {
                draft
                    .entity
                    .doubt(format!("the foreign key {name} was not read"));
                return;
            };
            if r.required == Some(true) || part_of_key {
                column.nullable = false;
            }
            // A non-nullable navigation makes a nullable-unmarked string key required.
            required &= !column.nullable;
        }
        let columns = Self::columns_of(&draft.entity, &properties);
        if one_to_one && draft.key != properties {
            draft.entity.unique.push(properties.clone());
        }
        draft.entity.foreign.push(Foreign {
            reference: nav.map(str::to_owned),
            inverse: inverse.map(str::to_owned),
            one_to_one,
            columns,
            principal: principal.to_owned(),
            table,
            on_delete: r.on_delete.unwrap_or(if required {
                OnDelete::Cascade
            } else {
                OnDelete::None
            }),
        });
    }

    /// Key generation, names for keys and indexes, and what one entity's
    /// doubt does to nothing else.
    fn finish(mut self) -> Vec<Entity> {
        for draft in self.drafts.values_mut() {
            let key = draft.key.clone();
            let fk: Vec<String> = draft
                .entity
                .foreign
                .iter()
                .flat_map(|f| f.columns.clone())
                .collect();
            for column in &mut draft.entity.columns {
                let single = key.len() == 1 && key[0] == column.property;
                let numeric = matches!(column.cs.as_str(), "int" | "long" | "short");
                if matches!(column.generated, Generated::HiLo(_)) {
                    column.nullable = false;
                    continue;
                }
                column.generated = match () {
                    () if !single || fk.contains(&column.name) => Generated::Never,
                    () if column.generated == Generated::Never => Generated::Never,
                    () if numeric => Generated::Identity,
                    () if column.cs == "Guid" => Generated::Client,
                    () => Generated::Never,
                };
                if key.contains(&column.property) {
                    column.nullable = false;
                }
            }
            draft.entity.key = Self::columns_of(&draft.entity, &key);
            let alternate = std::mem::take(&mut draft.entity.alternate);
            draft.entity.alternate = alternate
                .iter()
                .map(|properties| Self::columns_of(&draft.entity, properties))
                .collect();
            let unique = std::mem::take(&mut draft.entity.unique);
            for properties in unique {
                let columns = Self::columns_of(&draft.entity, &properties);
                if columns.len() == properties.len() {
                    draft.entity.unique.push(columns);
                } else {
                    draft
                        .entity
                        .doubt("a unique index over a property that was not read");
                }
            }
        }
        self.drafts.into_values().map(|d| d.entity).collect()
    }
}

fn is_context(code: &Code<'_>, class: &Class) -> bool {
    class.bases.iter().any(|b| {
        let head = b.split('<').next().unwrap_or(b);
        head == "DbContext" || (head.starts_with("Identity") && head.ends_with("DbContext"))
    }) && code.classes.contains_key(&class.name)
}

fn set_of(p: &Property) -> Option<String> {
    p.ty.strip_prefix("DbSet<")
        .map(|t| super::read::short_type(t.trim_end_matches(['>', '?'])))
}

pub(super) fn entities(code: &Code<'_>) -> Vec<Entity> {
    let mut out = Vec::new();
    for context in code.classes.values().filter(|c| is_context(code, c)) {
        // Contexts for one provider derive from the real one and add to it.
        let mut family = vec![context];
        let mut at = 0;
        while at < family.len() {
            let parent = &family[at].name;
            let children: Vec<&Class> = code
                .classes
                .values()
                .filter(|c| c.bases.first() == Some(parent))
                .filter(|c| !family.iter().any(|f| f.name == c.name))
                .collect();
            family.extend(children);
            at += 1;
        }
        let mut config = Config::default();
        for class in &family {
            config.model_creating(code, class);
        }
        let sets: BTreeMap<String, String> = family
            .iter()
            .flat_map(|c| &c.properties)
            .filter_map(|p| set_of(p).map(|class| (class, p.name.clone())))
            .collect();
        let mut waiting: Vec<String> = sets.keys().chain(config.entities.keys()).cloned().collect();
        let doubts = config.doubts.clone();
        let ignored = config.ignored_classes.clone();
        let mut builder = Builder {
            code,
            config,
            drafts: BTreeMap::new(),
        };
        while let Some(class) = waiting.pop() {
            if builder.drafts.contains_key(&class) || ignored.contains(&class) {
                continue;
            }
            let draft = builder.draft(&class, &context.name, sets.get(&class).map(String::as_str));
            waiting.extend(draft.navigations.iter().map(|n| n.target.clone()));
            builder.drafts.insert(class, draft);
        }
        builder.relationships();
        let mut found = builder.finish();
        if context.bases.iter().any(|b| b.starts_with("Identity")) {
            let mut identity = Entity {
                class: "IdentityUser".into(),
                context: context.name.clone(),
                table: "AspNet*".into(),
                ..Entity::default()
            };
            identity.doubt("the tables of ASP.NET Identity are not read");
            found.push(identity);
        }
        for entity in &mut found {
            for why in &doubts {
                entity.doubt(why.clone());
            }
        }
        out.extend(found);
    }
    out
}
