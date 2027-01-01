//! The project as the rules see it: from the index only, so every file gets
//! the same answer about a type of another file (rule book 3.1).

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use conv_core::model::{FileIndex, Plan, Symbol, SymbolId, SymbolKind};

use super::wiring::{Lifetime, Table};
use crate::csharp::data::generics::{Closed, GENERICS};
use crate::csharp::data::names::{Decl, NAMES, Seen};
use crate::csharp::data::query::{self, Facts};
use crate::csharp::syntax::{self, Argument};
use crate::rustgen::{Layout, ident};

/// No source symbol has this id.
const CALLER: &str = "conv_db#Caller";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Data,
    Static,
    Controller,
    Exception,
    Enum,
    Interface,
    /// No rule writes it; the code says why.
    Unsupported(&'static str),
}

/// A controller whose base is a class of the project.
pub(super) const BASED_CONTROLLER: &str = "BE-X007";

/// Members of the framework's controller bases that a type name can collide
/// with.
const OF_CONTROLLER: &[&str] = &[
    "ControllerContext",
    "HttpContext",
    "MetadataProvider",
    "ModelBinderFactory",
    "ModelState",
    "ObjectValidator",
    "ProblemDetailsFactory",
    "Request",
    "Response",
    "RouteData",
    "TempData",
    "Url",
    "User",
    "ViewBag",
    "ViewData",
];

/// A mapped type.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Ty {
    Unit,
    Bool,
    /// Rust integer name.
    Int(&'static str),
    Float(&'static str),
    Decimal,
    Str,
    Char,
    Guid,
    DateTime,
    DateTimeOffset,
    Date,
    Time,
    Span,
    Json,
    Vec(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Set(Box<Ty>),
    Option(Box<Ty>),
    Class(SymbolId),
    Enum(SymbolId),
    /// `IActionResult`, `ActionResult<T>`: the `T` if the source gives one.
    Response(Option<Box<Ty>>),
    /// The sender of requests to their handlers, `IMediator` or `ISender`.
    Sender,
    /// An injected object of this class: one reference, shared as in C#.
    Shared(SymbolId),
    /// No rule maps the written type: only in the signature of a stub.
    Unmapped,
}

impl Ty {
    pub(super) fn is_copy(&self) -> bool {
        match self {
            Ty::Unit | Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::Decimal | Ty::Char => true,
            Ty::Guid | Ty::DateTime | Ty::DateTimeOffset | Ty::Date | Ty::Time | Ty::Span => true,
            Ty::Enum(_) => true,
            Ty::Option(inner) => inner.is_copy(),
            _ => false,
        }
    }

    /// A reference type the source does not mark `?`: with nullable off it can
    /// hold `null` all the same (W013).
    pub(super) fn is_reference(&self) -> bool {
        use Ty::{Class, Json, Map, Set, Str, Vec};
        matches!(self, Str | Vec(_) | Map(..) | Set(_) | Class(_) | Json)
    }

    /// A C# value type, or one that C# never changes in place.
    pub(super) fn is_value(&self) -> bool {
        match self {
            Ty::Str => true,
            Ty::Option(inner) => inner.is_value(),
            other => other.is_copy(),
        }
    }
}

pub(in crate::csharp) fn is_type(kind: SymbolKind) -> bool {
    use SymbolKind::{Class, Enum, Interface, Record, Struct};
    matches!(kind, Class | Record | Struct | Interface | Enum)
}

pub(in crate::csharp) fn has(symbol: &Symbol, modifier: &str) -> bool {
    symbol.modifiers.iter().any(|m| m == modifier)
}

/// The names in the attribute lists of a symbol, without namespace,
/// `Attribute` suffix or arguments.
pub(in crate::csharp) fn attribute_names(attributes: &[String]) -> Vec<String> {
    attribute_list(attributes)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// Every attribute with its arguments, read from the syntax tree.
pub(in crate::csharp) fn attribute_list(attributes: &[String]) -> Vec<(String, Vec<Argument>)> {
    attributes
        .iter()
        .flat_map(|list| syntax::attributes(list))
        .collect()
}

/// `A<B, C>` to (`A`, [`B`, `C`]).
pub(super) fn generic(written: &str) -> (&str, Vec<&str>) {
    let Some((head, rest)) = written.split_once('<') else {
        return (written, Vec::new());
    };
    let rest = rest.strip_suffix('>').unwrap_or(rest);
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut from = 0;
    for (i, c) in rest.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                args.push(rest[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    args.push(rest[from..].trim());
    (head.trim(), args)
}

/// `Type.Name` of a symbol id.
pub(in crate::csharp) fn qualified(id: &SymbolId) -> &str {
    let name = id.0.split_once('#').map_or("", |(_, n)| n);
    name.rsplit_once('~').map_or(name, |(n, _)| n)
}

/// What a written type name means where it stands.
pub(in crate::csharp) enum Lookup<'a> {
    One(&'a Symbol),
    /// More than one type: reported, never guessed.
    Many(Vec<&'a Symbol>),
    Unknown,
}

/// `Namespace.Outer.Name`.
fn full_name(symbol: &Symbol) -> String {
    let own = qualified(&symbol.id);
    match symbol.namespace.as_str() {
        "" => own.to_owned(),
        namespace => format!("{namespace}.{own}"),
    }
}

/// The single type of these; the parts of a partial type are one. `None` if
/// there is no candidate at all.
fn settle<'a>(found: Vec<&'a Symbol>) -> Option<Lookup<'a>> {
    let first = *found.first()?;
    let one = found[1..]
        .iter()
        .all(|s| has(s, "partial") && has(first, "partial") && full_name(s) == full_name(first));
    Some(if one {
        Lookup::One(first)
    } else {
        Lookup::Many(found)
    })
}

/// The single candidate that a test accepts, if any candidate does.
type Pick<'p, 'a> = dyn Fn(&dyn Fn(&Symbol) -> bool) -> Option<Lookup<'a>> + 'p;

/// The setting that names the getters left as stubs, one per line.
pub(in crate::csharp) const UNREADY: &str = "unready_getters";
/// The classes every method of which is converted (`mod.rs::ready_classes`).
pub(in crate::csharp) const READY: &str = "ready_classes";

pub(in crate::csharp) struct Project<'a> {
    pub(super) layout: Layout,
    pub(super) files: &'a [FileIndex],
    symbols: BTreeMap<&'a SymbolId, (&'a str, &'a Symbol)>,
    members: BTreeMap<&'a SymbolId, Vec<&'a Symbol>>,
    types: Vec<&'a Symbol>,
    /// Types by their short name.
    named: BTreeMap<&'a str, Vec<&'a Symbol>>,
    /// The `using` lines of each source file.
    imports: BTreeMap<&'a str, &'a [String]>,
    /// Those that hold for every file, without `global `: used where the
    /// projects are not known.
    global: Vec<&'a str>,
    /// The projects, their references and their global usings.
    seen: Seen,
    /// The fields of each type, worked out once: a type is met again from
    /// every type that holds it.
    fields: RefCell<BTreeMap<&'a SymbolId, Rc<[Field<'a>]>>>,
    /// The database as the source describes it, where it is certain.
    facts: Option<Facts>,
    /// `Class.Property` of the getters left as stubs.
    unready: BTreeSet<String>,
    /// Of the classes a saving body may lean on, those converted whole.
    pub(super) ready: BTreeSet<String>,
    /// The token writer and the password hasher, where their shape is known.
    token: Option<super::token::Found>,
    /// Where a base name is the marker of a Mediator package, `path|name`.
    markers: BTreeSet<String>,
    /// The registrations of the program.
    table: Table,
    /// The same by the service's type.
    wired: OnceCell<BTreeMap<SymbolId, (SymbolId, Lifetime)>>,
    /// What classes take from their bases (`inherit.rs`).
    pub(super) inherited: super::inherit::Inherited,
    /// The classes made of generic repositories.
    generics: Closed,
}

impl<'a> Project<'a> {
    pub(in crate::csharp) fn new(plan: &'a Plan) -> Self {
        let mut symbols = BTreeMap::new();
        let mut members: BTreeMap<&SymbolId, Vec<&Symbol>> = BTreeMap::new();
        let mut types = Vec::new();
        let mut named: BTreeMap<&str, Vec<&Symbol>> = BTreeMap::new();
        let mut imports = BTreeMap::new();
        let mut global = Vec::new();
        let generics: Closed = plan
            .files
            .iter()
            .find_map(|f| f.settings.get(GENERICS))
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default();
        let mut table = Table::read(plan);
        table.close(&generics.made);
        for file in &plan.files {
            imports.insert(file.path.as_str(), file.imports.as_slice());
            global.extend(
                file.imports
                    .iter()
                    .filter_map(|i| i.strip_prefix("global ")),
            );
            for symbol in &file.symbols {
                symbols.insert(&symbol.id, (file.path.as_str(), symbol));
                if let Some(parent) = &symbol.parent {
                    members.entry(parent).or_default().push(symbol);
                }
                if is_type(symbol.kind) {
                    types.push(symbol);
                    named.entry(&symbol.name).or_default().push(symbol);
                }
            }
        }
        Self {
            layout: Layout::new(plan),
            files: &plan.files,
            symbols,
            members,
            types,
            named,
            imports,
            global,
            seen: plan
                .files
                .iter()
                .find_map(|f| f.settings.get(NAMES))
                .and_then(|text| serde_json::from_str(text).ok())
                .unwrap_or_default(),
            fields: RefCell::default(),
            table,
            generics,
            facts: plan
                .files
                .iter()
                .find_map(|f| f.settings.get(query::MODEL))
                .and_then(|text| serde_json::from_str(text).ok()),
            unready: plan
                .files
                .iter()
                .find_map(|f| f.settings.get(UNREADY))
                .map(|text| text.lines().map(str::to_owned).collect())
                .unwrap_or_default(),
            ready: plan
                .files
                .iter()
                .find_map(|f| f.settings.get(READY))
                .map(|text| text.lines().map(str::to_owned).collect())
                .unwrap_or_default(),
            token: plan
                .files
                .iter()
                .find_map(|f| f.settings.get(super::token::TOKEN))
                .and_then(|text| serde_json::from_str(text).ok()),
            markers: plan
                .files
                .iter()
                .find_map(|f| f.settings.get(super::path::AROUND))
                .map(|text| super::path::read(Some(text)).markers)
                .unwrap_or_default(),
            wired: OnceCell::new(),
            inherited: Default::default(),
        }
        .with_bases()
    }

    fn with_bases(mut self) -> Self {
        let (inherited, added) = super::inherit::read(&self);
        self.inherited = inherited;
        for (class, members) in added {
            self.members.entry(class).or_default().extend(members);
        }
        // Worked out while the members were not yet all there.
        self.fields.borrow_mut().clear();
        self
    }

    /// Each registered service and the class that serves it, where both are
    /// certain and a struct is written for the class.
    pub(super) fn wired(&self) -> &BTreeMap<SymbolId, (SymbolId, Lifetime)> {
        self.wired.get_or_init(|| {
            self.table
                .registered
                .iter()
                .filter_map(|one| {
                    let service = self.registered(&one.service)?;
                    let made = self.registered(&one.implementation)?;
                    matches!(self.kind(made), Kind::Data | Kind::Controller)
                        .then(|| (service.id.clone(), (made.id.clone(), one.lifetime)))
                })
                .collect()
        })
    }

    /// The type a registration names, also by the end of its namespace
    /// (`Features.Mapper`) where only one type ends so.
    pub(super) fn registered(&self, name: &str) -> Option<&'a Symbol> {
        self.find_strict(name, None).or_else(|| {
            let end = format!(".{name}");
            name.contains('.')
                .then(|| self.only(|s| format!("{}.{}", s.namespace, s.name).ends_with(&end)))
                .flatten()
        })
    }

    /// The name of the class made for a written `Name<T>`.
    pub(super) fn closed<'s>(&'s self, written: &'s str) -> &'s str {
        self.generics.name(written).unwrap_or(written)
    }

    /// The same in a base list, where the class takes no interface along.
    pub(super) fn closed_base<'s>(&'s self, written: &'s str) -> &'s str {
        self.generics
            .base(written)
            .unwrap_or_else(|| self.closed(written))
    }

    pub(super) fn table(&self) -> &Table {
        &self.table
    }

    /// Why a service of this name is not wired, where the program says.
    pub(super) fn refused(&self, written: &str) -> Option<&str> {
        let name = super::wiring::keyed(written);
        self.table.refused.get(&name).map(String::as_str)
    }

    pub(super) fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()
    }

    /// `IHttpContextAccessor`: what the generated project knows of the caller.
    pub(super) fn token(&self) -> Option<&super::token::Found> {
        self.token.as_ref()
    }

    pub(super) fn is_caller(&self, id: &SymbolId) -> bool {
        id.0 == CALLER
    }

    /// The `DbContext` of the data model, whose statements can be written: its
    /// database, address and at least one table are certain.
    pub(super) fn is_context(&self, id: &SymbolId) -> bool {
        self.symbol(id).is_some_and(|class| {
            self.facts
                .as_ref()
                .is_some_and(|f| f.address.is_some() && f.is_context(&class.name))
                && self
                    .named
                    .get(class.name.as_str())
                    .is_some_and(|n| n.len() == 1)
        })
    }

    /// The type of a constructor parameter the container fills.
    pub(super) fn injected(&self, written: &str, scope: &Symbol) -> Option<Ty> {
        if written == "IHttpContextAccessor" && self.facts.is_some() && !self.declares(written) {
            return Some(Ty::Shared(SymbolId(CALLER.to_owned())));
        }
        let service = self.find_strict(written, Some(scope))?;
        if self.is_context(&service.id) {
            return Some(Ty::Shared(service.id.clone()));
        }
        if let Some(context) = self.face(&service.id) {
            return Some(Ty::Shared(context));
        }
        let (made, _) = self.wired().get(&service.id)?;
        Some(Ty::Shared(made.clone()))
    }

    /// The context a registered interface stands for. A registration that
    /// makes a second context object is taken only where nothing saves: the
    /// two would not see each other's unsaved changes.
    fn face(&self, service: &SymbolId) -> Option<SymbolId> {
        let facts = self.facts.as_ref()?;
        self.table.registered.iter().find_map(|one| {
            let face = self.registered(&one.service)?;
            (face.id == *service && one.lifetime != Lifetime::Singleton).then_some(())?;
            let made = self.registered(&one.implementation)?;
            let stands = self.is_context(&made.id)
                && (one.forwards || !facts.saves)
                && facts
                    .faces
                    .iter()
                    .any(|(i, c)| *i == face.name && *c == made.name)
                && self
                    .named
                    .get(face.name.as_str())
                    .is_some_and(|n| n.len() == 1);
            stands.then(|| made.id.clone())
        })
    }

    /// The type of a parameter of a constructor or of a class line.
    pub(super) fn given(&self, written: &str, owner: &Symbol) -> Option<Ty> {
        if owner.kind == SymbolKind::Record {
            return self.ty(written, Some(owner));
        }
        self.injected(written, owner)
            .or_else(|| self.ty(written, Some(owner)))
    }

    pub(super) fn symbol(&self, id: &SymbolId) -> Option<&'a Symbol> {
        self.symbols.get(id).map(|(_, s)| *s)
    }

    /// The source file that declares the symbol.
    pub(super) fn path(&self, id: &SymbolId) -> Option<&'a str> {
        self.symbols.get(id).map(|(path, _)| *path)
    }

    /// Whether the project has a type of this short name.
    pub(super) fn declares(&self, name: &str) -> bool {
        self.named.contains_key(name)
    }

    pub(super) fn members(&self, id: &SymbolId) -> &[&'a Symbol] {
        conv_core::stop::point();
        self.members.get(id).map_or(&[], Vec::as_slice)
    }

    /// The type a written name means inside `scope`; `None` if unsure.
    pub(super) fn find(&self, name: &str, scope: Option<&Symbol>) -> Option<&'a Symbol> {
        match self.lookup(name, scope) {
            Lookup::One(found) => Some(found),
            _ => None,
        }
    }

    /// C# name lookup, as far as the index tells it: types nested around the
    /// place, then its namespace and those above, then aliases and `using`.
    /// A name none of these brings in is the one type of that name, if there
    /// is just one (a `<Using>` of a project file is not in the index).
    pub(in crate::csharp) fn lookup(&self, name: &str, scope: Option<&Symbol>) -> Lookup<'a> {
        let name = self.generics.name(name).unwrap_or(name);
        let name = name.strip_prefix("global::").unwrap_or(name);
        let short = name.rsplit('.').next().unwrap_or(name);
        let candidates = self.seen_from(short, scope);
        let pick = |wanted: &dyn Fn(&Symbol) -> bool| {
            settle(candidates.iter().copied().filter(|s| wanted(s)).collect())
        };
        if let Some(scope) = scope
            && let Some(found) = self.in_scope(name, scope, &pick)
        {
            return found;
        }
        pick(&|s| qualified(&s.id) == name || full_name(s) == name).unwrap_or(Lookup::Unknown)
    }

    fn in_scope(&self, name: &str, scope: &Symbol, pick: &Pick<'_, 'a>) -> Option<Lookup<'a>> {
        let mut around = Some(qualified(&scope.id));
        while let Some(at) = around {
            let wanted = format!("{at}.{name}");
            let nested = |s: &Symbol| s.namespace == scope.namespace && qualified(&s.id) == wanted;
            if let Some(found) = pick(&nested) {
                return Some(found);
            }
            around = at.rsplit_once('.').map(|(above, _)| above);
        }
        let file = self.path(&scope.id).unwrap_or_default();
        let imports = self.imported(file);
        let found = self
            .seen
            .meant(name, file, &scope.namespace, &imports, &|short| {
                let named = self.named.get(short).into_iter().flatten().copied();
                named
                    .map(|s| {
                        let decl = Decl {
                            namespace: &s.namespace,
                            name: qualified(&s.id),
                            file: self.path(&s.id).unwrap_or_default(),
                        };
                        (decl, s)
                    })
                    .collect()
            })?;
        Some(settle(found).unwrap_or(Lookup::Unknown))
    }

    /// The types of this short name that the file of `scope` can name at all.
    fn seen_from(&self, short: &str, scope: Option<&Symbol>) -> Vec<&'a Symbol> {
        let file = scope.and_then(|s| self.path(&s.id));
        let named = self.named.get(short).into_iter().flatten().copied();
        named
            .filter(|s| {
                let declared = self.path(&s.id).unwrap_or_default();
                file.is_none_or(|file| self.seen.sees(file, declared))
            })
            .collect()
    }

    /// The `using` lines that hold in `file`, without `global `.
    fn imported<'s>(&'s self, file: &str) -> Vec<&'s str> {
        let own = self.imports.get(file).map_or(&[][..], |i| *i);
        let own = own.iter().map(String::as_str);
        let mut all: Vec<&str> = own.filter(|i| !i.starts_with("global ")).collect();
        if self.seen == Seen::default() {
            all.extend(&self.global);
        } else {
            all.extend(self.seen.globals(file).iter().map(String::as_str));
        }
        all
    }

    /// Why a name in a body of `owner` may not mean what [`Self::find`] says:
    /// two types or a member and a type answer to it. `None` if it is certain,
    /// or if no type of the project is named. A `value` is looked up among
    /// members first; where only a type can stand, they do not count.
    pub(super) fn unsure(&self, written: &str, owner: &Symbol, value: bool) -> Option<String> {
        let written = written.strip_prefix("global::").unwrap_or(written);
        let short = written.rsplit('.').next().unwrap_or(written);
        let candidates = &self.seen_from(short, Some(owner));
        if candidates.is_empty() {
            return None;
        }
        let around = self.around(owner);
        let first = written.split('.').next().unwrap_or(written);
        let visible = self.visible(written, owner, &around, candidates);
        if let Some((member_type, class)) = self.member_named(first, &around).filter(|_| value) {
            // `Status Status`: both meanings are the same.
            let same = member_type.trim_end_matches('?') == first && written == first;
            if !same && (!visible.is_empty() || self.find(written, Some(owner)).is_some()) {
                let others: Vec<String> = candidates.iter().map(|s| full_name(s)).collect();
                return Some(format!(
                    "`{first}` is a member of {class} and {} is a type",
                    others.join(", ")
                ));
            }
        }
        let mut names: Vec<String> = visible.iter().map(|s| full_name(s)).collect();
        names.sort();
        names.dedup();
        let other = match (names.as_slice(), self.find(written, Some(owner))) {
            ([one], Some(found)) => *one != full_name(found),
            (names, _) => names.len() > 1,
        };
        if other {
            if names.len() == 1 {
                names.extend(self.find(written, Some(owner)).map(full_name));
            }
            return Some(format!("`{written}` could be {}", names.join(" or ")));
        }
        None
    }

    /// The type and the types around it, each followed by what may be its
    /// bases.
    fn around(&self, owner: &Symbol) -> Vec<&'a Symbol> {
        let mut found: Vec<&'a Symbol> = Vec::new();
        let mut at = self.symbol(&owner.id);
        while let Some(outer) = at {
            let mut open = vec![outer];
            while let Some(symbol) = open.pop() {
                if found.iter().any(|f| f.id == symbol.id) || found.len() >= 64 {
                    continue;
                }
                found.push(symbol);
                for base in &symbol.bases {
                    let (head, _) = generic(base);
                    let short = head.rsplit('.').next().unwrap_or(head);
                    open.extend(self.named.get(short).into_iter().flatten().copied());
                }
            }
            at = outer.parent.as_ref().and_then(|p| self.symbol(p));
        }
        found
    }

    /// The declared type of a member of this name that is not a type, and the
    /// class that has it.
    fn member_named(&self, name: &str, around: &[&'a Symbol]) -> Option<(String, String)> {
        for class in around {
            let found = |type_name: &str| Some((type_name.to_owned(), class.name.clone()));
            for member in self.members(&class.id) {
                if member.name == name
                    && !is_type(member.kind)
                    && member.kind != SymbolKind::Constructor
                {
                    return found(member.type_name.as_deref().unwrap_or(""));
                }
            }
            if let Some(param) = class.params.iter().find(|p| p.name == name) {
                return found(&param.type_name);
            }
            // The bases of the framework and of libraries have members that
            // are not read.
            for base in &class.bases {
                let (head, _) = generic(base);
                let short = head.rsplit('.').next().unwrap_or(head);
                if matches!(short, "Controller" | "ControllerBase") && OF_CONTROLLER.contains(&name)
                {
                    return found("");
                }
            }
        }
        None
    }

    /// Every type the written name can reach from `owner`: by nesting and
    /// inheritance alone if that gives one, else by any namespace or `using`.
    fn visible(
        &self,
        written: &str,
        owner: &Symbol,
        around: &[&'a Symbol],
        candidates: &[&'a Symbol],
    ) -> Vec<&'a Symbol> {
        let pick = |wanted: &dyn Fn(&str) -> bool| -> Vec<&'a Symbol> {
            let all = candidates.iter().copied();
            all.filter(|s| wanted(&full_name(s))).collect()
        };
        let nested: BTreeSet<String> = around
            .iter()
            .map(|a| format!("{}.{written}", full_name(a)))
            .collect();
        let found = pick(&|name| nested.contains(name));
        if !found.is_empty() {
            return found;
        }
        let mut spaces = vec![""];
        let mut space = owner.namespace.as_str();
        while !space.is_empty() {
            spaces.push(space);
            space = space.rsplit_once('.').map_or("", |(above, _)| above);
        }
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        let under = |wanted: &mut BTreeSet<String>, tail: &str| {
            for space in &spaces {
                wanted.insert(match *space {
                    "" => tail.to_owned(),
                    space => format!("{space}.{tail}"),
                });
            }
        };
        under(&mut wanted, written);
        // `Outer.Nested` where the namespace around has `Outer`: C# takes it
        // before any `using`. A plain name, and one an outer namespace has
        // too, stay a choice.
        let inner = format!("{}.{written}", owner.namespace);
        let found = pick(&|name| wanted.contains(name));
        if written.contains('.') && found.len() == 1 && full_name(found[0]) == inner {
            return found;
        }
        let (first, rest) = written.split_at(written.find('.').unwrap_or(written.len()));
        for import in self.imported(self.path(&owner.id).unwrap_or_default()) {
            if let Some((alias, target)) = import.split_once('=') {
                if alias.trim() == first {
                    under(&mut wanted, &format!("{}{rest}", target.trim()));
                }
            } else {
                let space = import.strip_prefix("static ").unwrap_or(import);
                under(&mut wanted, &format!("{space}.{written}"));
            }
        }
        pick(&|name| wanted.contains(name))
    }

    /// The lookup of the route guards: a name that two types of the project
    /// share is not sure, whatever is imported. It stays the narrow one, so
    /// that a route never opens on a choice between two types.
    pub(super) fn find_strict(&self, name: &str, scope: Option<&Symbol>) -> Option<&'a Symbol> {
        let name = self.generics.name(name).unwrap_or(name);
        let mut prefix = scope.map(|s| qualified(&s.id).to_owned());
        while let Some(at) = prefix {
            let wanted = format!("{at}.{name}");
            if let Some(found) = self.only(|s| qualified(&s.id) == wanted) {
                return Some(found);
            }
            prefix = at.rsplit_once('.').map(|(above, _)| above.to_owned());
        }
        self.only(|s| {
            let own = qualified(&s.id);
            own == name || name == format!("{}.{own}", s.namespace)
        })
    }

    /// The single type that matches; the parts of a partial type are one.
    fn only(&self, matches: impl Fn(&Symbol) -> bool) -> Option<&'a Symbol> {
        let mut found = self.types.iter().copied().filter(|s| matches(s));
        let first = found.next()?;
        found
            .all(|s| has(s, "partial") && s.namespace == first.namespace)
            .then_some(first)
    }

    /// Why a written type has no mapping, for the report.
    pub(super) fn why_unmapped(&self, written: &str, scope: Option<&Symbol>) -> String {
        if let Some(why) = self.generics.why_not(written) {
            return why.to_owned();
        }
        let names = written.split(|c: char| !(c.is_alphanumeric() || "_.:".contains(c)));
        for name in names.filter(|n| !n.is_empty()) {
            if let Lookup::Many(found) = self.lookup(name, scope) {
                let mut all: Vec<String> = found.into_iter().map(full_name).collect();
                all.sort();
                all.dedup();
                return format!("`{name}` is ambiguous: {}", all.join(", "));
            }
        }
        format!("type `{written}` has no mapping")
    }

    /// The type of a stub's signature: what has no mapping becomes a
    /// placeholder, inside the `?`, array or list around it. The flag is false
    /// if a placeholder is in it.
    pub(super) fn ty_of_stub(
        &self,
        written: &str,
        scope: Option<&Symbol>,
        generics: &[&str],
    ) -> (Ty, bool) {
        let written = written.trim();
        let generic_here = written
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| generics.contains(&word));
        if !generic_here && let Some(ty) = self.ty(written, scope) {
            return (ty, true);
        }
        let inside = |inner: &str| self.ty_of_stub(inner, scope, generics);
        // As deep as `ty` reads.
        if written.len() <= 500 {
            if let Some(inner) = written.strip_suffix('?') {
                let (ty, mapped) = inside(inner);
                return (Ty::Option(Box::new(ty)), mapped);
            }
            if let Some(inner) = written.strip_suffix("[]") {
                let (ty, mapped) = inside(inner);
                return (Ty::Vec(Box::new(ty)), mapped);
            }
            let (head, args) = generic(written);
            if let ("List" | "IList" | "IEnumerable" | "ICollection", [inner]) =
                (head, args.as_slice())
            {
                let (ty, mapped) = inside(inner);
                return (Ty::Vec(Box::new(ty)), mapped);
            }
        }
        (Ty::Unmapped, false)
    }

    pub(super) fn kind(&self, symbol: &Symbol) -> Kind {
        self.kind_within(symbol, 0)
    }

    fn kind_within(&self, symbol: &Symbol, depth: usize) -> Kind {
        match symbol.kind {
            SymbolKind::Interface => return Kind::Interface,
            SymbolKind::Enum if attribute_names(&symbol.attributes).contains(&"Flags".into()) => {
                return Kind::Unsupported("BE-X007");
            }
            SymbolKind::Enum => return Kind::Enum,
            _ => {}
        }
        let named = symbol.name.ends_with("Controller")
            || attribute_names(&symbol.attributes).contains(&"ApiController".into());
        let mut controller = named;
        let refused = self.inherited.refused(&symbol.id, depth == 0);
        for base in &symbol.bases {
            let (head, _) = generic(self.closed_base(base));
            let interface = self.find(head, Some(symbol));
            match interface {
                Some(found) if found.kind == SymbolKind::Interface => continue,
                Some(found) => {
                    // Checked first: `class A : A` is a cycle.
                    if depth >= 16 {
                        return Kind::Unsupported("BE-X006");
                    }
                    return match self.kind_within(found, depth + 1) {
                        Kind::Exception => Kind::Exception,
                        _ if named => Kind::Unsupported(BASED_CONTROLLER),
                        // Its members are taken over, unless something says no.
                        Kind::Data | Kind::Static if refused.is_none() => continue,
                        _ => Kind::Unsupported("BE-X006"),
                    };
                }
                None if super::fast::base(self, base) => continue,
                None => {}
            }
            let last = head.rsplit('.').next().unwrap_or(head);
            let mut letters = last.chars();
            if last.ends_with("Exception") {
                return Kind::Exception;
            } else if matches!(last, "ControllerBase" | "Controller") {
                controller = true;
            } else if last.ends_with("DbContext") {
                return Kind::Unsupported("BE-X002");
            } else if !(letters.next() == Some('I')
                && letters.next().is_some_and(char::is_uppercase))
            {
                return Kind::Unsupported("BE-X007");
            }
        }
        if !symbol.type_params.is_empty() {
            Kind::Unsupported("BE-X007")
        } else if refused.is_some()
            || (has(symbol, "abstract")
                && self.members(&symbol.id).iter().any(|m| has(m, "abstract")))
        {
            Kind::Unsupported("BE-X006")
        } else if controller {
            Kind::Controller
        } else if has(symbol, "static") {
            Kind::Static
        } else {
            Kind::Data
        }
    }

    /// The type as written in C#; `None` is `BE-X008`.
    pub(super) fn ty(&self, written: &str, scope: Option<&Symbol>) -> Option<Ty> {
        let written = written.trim();
        // `int[][][]..` is read one level at a time.
        if written.len() > 500 {
            return None;
        }
        if let Some(inner) = written.strip_suffix('?') {
            return Some(Ty::Option(Box::new(self.ty(inner, scope)?)));
        }
        if let Some(inner) = written.strip_suffix("[]") {
            return Some(Ty::Vec(Box::new(self.ty(inner, scope)?)));
        }
        if let Some(made) = self.generics.name(written) {
            return self.ty(made, scope);
        }
        let (head, args) = generic(written);
        let arg = |i: usize| args.get(i).and_then(|a| self.ty(a, scope)).map(Box::new);
        let simple = match (head, args.len()) {
            ("void", 0) => Ty::Unit,
            ("bool", 0) => Ty::Bool,
            ("int", 0) => Ty::Int("i32"),
            ("long", 0) => Ty::Int("i64"),
            ("short", 0) => Ty::Int("i16"),
            ("byte", 0) => Ty::Int("u8"),
            ("sbyte", 0) => Ty::Int("i8"),
            ("uint", 0) => Ty::Int("u32"),
            ("ulong", 0) => Ty::Int("u64"),
            ("double", 0) => Ty::Float("f64"),
            ("float", 0) => Ty::Float("f32"),
            ("decimal", 0) => Ty::Decimal,
            ("string" | "String", 0) => Ty::Str,
            ("char", 0) => Ty::Char,
            ("PasswordVerificationResult", 0)
                if self.token().is_some_and(|t| t.hasher.is_some())
                    && !self.declares("PasswordVerificationResult") =>
            {
                Ty::Enum(SymbolId(super::token::VERIFIED.to_owned()))
            }
            ("Guid", 0) => Ty::Guid,
            ("DateTime", 0) => Ty::DateTime,
            ("DateTimeOffset", 0) => Ty::DateTimeOffset,
            ("DateOnly", 0) => Ty::Date,
            ("TimeOnly", 0) => Ty::Time,
            ("TimeSpan", 0) => Ty::Span,
            ("object" | "dynamic", 0) => Ty::Json,
            (
                "List"
                | "IList"
                | "IEnumerable"
                | "ICollection"
                | "IReadOnlyList"
                | "IReadOnlyCollection",
                1,
            ) => Ty::Vec(arg(0)?),
            ("Dictionary" | "IDictionary" | "IReadOnlyDictionary", 2) => Ty::Map(arg(0)?, arg(1)?),
            ("HashSet", 1) => Ty::Set(arg(0)?),
            ("IMediator" | "ISender", 0) if self.find(head, scope).is_none() => Ty::Sender,
            ("IActionResult", 0) => Ty::Response(None),
            ("ObjectResult", 0) if self.accounts() && self.find(head, scope).is_none() => {
                Ty::Response(None)
            }
            ("ActionResult", 0) => Ty::Response(None),
            ("ActionResult", 1) => Ty::Response(Some(arg(0)?)),
            (_, 0) => {
                let found = self.find(head, scope)?;
                match self.kind(found) {
                    Kind::Data | Kind::Controller => Ty::Class(found.id.clone()),
                    Kind::Enum => Ty::Enum(found.id.clone()),
                    _ => return None,
                }
            }
            _ => return None,
        };
        // Keys of a Rust hash map or set must be hashable.
        match &simple {
            Ty::Map(key, _) | Ty::Set(key) if !self.hashable(key) => None,
            _ => Some(simple),
        }
    }

    fn hashable(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Str | Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Guid | Ty::Enum(_) | Ty::Decimal
        )
    }

    /// Return type of a method: `Task<T>` and `ValueTask<T>` are `T`.
    pub(super) fn returns(&self, method: &Symbol, scope: Option<&Symbol>) -> Option<(bool, Ty)> {
        let written = method.type_name.as_deref().unwrap_or("void").trim();
        let (head, args) = generic(written);
        let task = matches!(head, "Task" | "ValueTask") && args.len() <= 1;
        let inner = match (task, args.first()) {
            (true, Some(inner)) => self.ty(inner, scope)?,
            (true, None) => Ty::Unit,
            (false, _) => self.ty(written, scope)?,
        };
        Some((task || has(method, "async"), inner))
    }

    /// Short name if `uses` brings the type in, else the full path.
    pub(super) fn name(&self, id: &SymbolId, uses: &BTreeSet<String>) -> String {
        let path = self.layout.type_path(id).unwrap_or_default();
        let line = format!("use {path};");
        match self.layout.placed(id) {
            Some(placed) if uses.contains(&line) => placed.name.clone(),
            _ => path,
        }
    }

    pub(super) fn rust(&self, ty: &Ty, uses: &BTreeSet<String>) -> String {
        let of = |t: &Ty| self.rust(t, uses);
        match ty {
            Ty::Unit => "()".into(),
            Ty::Bool => "bool".into(),
            Ty::Int(name) | Ty::Float(name) => (*name).into(),
            Ty::Decimal => "rust_decimal::Decimal".into(),
            Ty::Str => "String".into(),
            Ty::Char => "char".into(),
            Ty::Guid => "uuid::Uuid".into(),
            Ty::DateTime => "chrono::DateTime<chrono::Utc>".into(),
            Ty::DateTimeOffset => "chrono::DateTime<chrono::FixedOffset>".into(),
            Ty::Date => "chrono::NaiveDate".into(),
            Ty::Time => "chrono::NaiveTime".into(),
            Ty::Span => "chrono::TimeDelta".into(),
            Ty::Json => "serde_json::Value".into(),
            Ty::Vec(t) => format!("Vec<{}>", of(t)),
            Ty::Map(k, v) => format!("std::collections::HashMap<{}, {}>", of(k), of(v)),
            Ty::Set(t) => format!("std::collections::HashSet<{}>", of(t)),
            Ty::Option(t) => format!("Option<{}>", of(t)),
            Ty::Enum(id) if id.0 == super::token::VERIFIED => "crate::conv_auth::Verified".into(),
            Ty::Class(id) | Ty::Enum(id) => self.name(id, uses),
            Ty::Response(_) => "axum::response::Response".into(),
            Ty::Sender => "crate::conv_runtime::Sender".into(),
            Ty::Shared(id) if self.is_caller(id) => "crate::conv_db::Caller".into(),
            Ty::Shared(id) if self.is_context(id) => format!(
                "std::sync::Arc<crate::conv_db::Context<{}>>",
                self.name(id, uses)
            ),
            Ty::Shared(id) => format!("std::sync::Arc<{}>", self.name(id, uses)),
            Ty::Unmapped => "crate::conv_runtime::Unmapped".into(),
        }
    }

    /// Auto properties and instance fields, then the parameters of a record,
    /// as (source name, output name, type, symbol).
    pub(super) fn fields(&self, owner: &Symbol) -> Vec<Field<'a>> {
        self.shared_fields(owner).to_vec()
    }

    /// The same without a copy, for the walks over every type a type holds.
    fn shared_fields(&self, owner: &Symbol) -> Rc<[Field<'a>]> {
        let Some(owner) = self.symbol(&owner.id) else {
            return Rc::default();
        };
        if let Some(found) = self.fields.borrow().get(&owner.id) {
            return Rc::clone(found);
        }
        let found: Rc<[Field<'a>]> = self.read_fields(owner).into();
        self.fields
            .borrow_mut()
            .insert(&owner.id, Rc::clone(&found));
        found
    }

    fn read_fields(&self, owner: &'a Symbol) -> Vec<Field<'a>> {
        let mut fields = Vec::new();
        if owner.kind == SymbolKind::Record {
            for param in &owner.params {
                fields.push(Field {
                    source: param.name.clone(),
                    name: ident(&param.name),
                    ty: self.ty(&param.type_name, Some(owner)),
                    written: param.type_name.clone(),
                    attributes: param.attributes.clone(),
                    default: param.default.clone(),
                    symbol: None,
                });
            }
        }
        // A sender a class takes in its own line is a field of it.
        if owner.kind != SymbolKind::Record {
            for param in &owner.params {
                let kept = self.given(&param.type_name, owner);
                if let Some(ty @ (Ty::Sender | Ty::Shared(_))) = kept {
                    fields.push(Field {
                        source: param.name.clone(),
                        name: ident(&param.name),
                        ty: Some(ty),
                        written: param.type_name.clone(),
                        attributes: Vec::new(),
                        default: None,
                        symbol: None,
                    });
                }
            }
        }
        for member in self.members(&owner.id) {
            let auto = member.kind == SymbolKind::Property
                && !self.computed(owner, &member.name)
                && !has(member, "abstract");
            let field = member.kind == SymbolKind::Field;
            if !(auto || field) || has(member, "static") || has(member, "const") {
                continue;
            }
            fields.push(Field {
                source: member.name.clone(),
                name: self
                    .layout
                    .placed(&member.id)
                    .map_or_else(|| ident(&member.name), |p| p.name.clone()),
                ty: self.field_of(self.declaring(owner, member), member),
                written: member.type_name.clone().unwrap_or_default(),
                attributes: member.attributes.clone(),
                default: None,
                symbol: Some(member),
            });
        }
        fields
    }

    /// The class that declares a member of `owner`: names are read there.
    fn declaring<'s>(&self, owner: &'s Symbol, member: &Symbol) -> &'s Symbol
    where
        'a: 's,
    {
        member
            .parent
            .as_ref()
            .filter(|_| self.inherited.has(&owner.id, &member.id))
            .and_then(|id| self.symbol(id))
            .unwrap_or(owner)
    }

    /// A field that keeps what a constructor is given holds the same
    /// reference; any other has its written type.
    fn field_of(&self, owner: &Symbol, member: &Symbol) -> Option<Ty> {
        let written = member.type_name.as_deref()?;
        let fixed = has(member, "readonly") || member.kind == SymbolKind::Property;
        if fixed
            && self.members(&owner.id).iter().any(|m| {
                m.kind == SymbolKind::Constructor && m.params.iter().any(|p| p.type_name == written)
            })
            && let Some(shared) = self.injected(written, owner)
        {
            return Some(shared);
        }
        self.ty(written, Some(owner))
    }

    /// A property with a get or set that has code.
    pub(super) fn computed(&self, owner: &Symbol, property: &str) -> bool {
        let declared = self
            .members(&owner.id)
            .iter()
            .find(|m| m.kind == SymbolKind::Property && m.name == property)
            .map_or_else(|| &owner.id, |m| &m.id);
        let prefix = match declared == &owner.id {
            true => format!("{}.{property}.", qualified(&owner.id)),
            false => format!("{}.", qualified(declared)),
        };
        self.members(&owner.id)
            .iter()
            .any(|m| qualified(&m.id).starts_with(&prefix))
    }

    /// The computed properties of a class .NET writes in JSON: public, not
    /// static, with a getter and nothing else, as (property, getter). `None`:
    /// one has code to set it, which this rule does not read.
    pub(super) fn getters(&self, owner: &Symbol) -> Option<Vec<(&'a Symbol, &'a Symbol)>> {
        let mut found = Vec::new();
        for member in self.members(&owner.id) {
            if member.kind != SymbolKind::Property || !self.computed(owner, &member.name) {
                continue;
            }
            let prefix = format!("{}.", qualified(&member.id));
            let [accessor] = self
                .members(&owner.id)
                .iter()
                .filter(|m| qualified(&m.id).starts_with(&prefix))
                .collect::<Vec<_>>()[..]
            else {
                return None;
            };
            if accessor.name != "get" {
                return None;
            }
            if has(member, "public") && !has(member, "static") {
                found.push((*member, *accessor));
            }
        }
        Some(found)
    }

    /// The warnings a value of this type carries with it, through lists and
    /// the fields of classes: W007, W008, W009 (`char`).
    pub(super) fn carried(&self, ty: &Ty, codes: &mut BTreeSet<&'static str>) {
        self.walk_type(ty, &mut BTreeSet::new(), &mut |t| {
            codes.extend(match t {
                Ty::DateTime | Ty::DateTimeOffset => Some("BE-W007"),
                Ty::Map(..) | Ty::Set(_) => Some("BE-W008"),
                Ty::Char => Some("BE-W009"),
                _ => None,
            });
        });
    }

    /// Whether the type, or anything it holds, matches.
    pub(super) fn holds(&self, ty: &Ty, wanted: fn(&Ty) -> bool) -> bool {
        let mut found = false;
        self.walk_type(ty, &mut BTreeSet::new(), &mut |t| found |= wanted(t));
        found
    }

    fn walk_type(&self, ty: &Ty, seen: &mut BTreeSet<SymbolId>, visit: &mut dyn FnMut(&Ty)) {
        visit(ty);
        match ty {
            Ty::Vec(t) | Ty::Set(t) | Ty::Option(t) | Ty::Response(Some(t)) => {
                self.walk_type(t, seen, visit);
            }
            Ty::Map(k, v) => {
                self.walk_type(k, seen, visit);
                self.walk_type(v, seen, visit);
            }
            Ty::Class(id) if seen.insert(id.clone()) => {
                let Some(owner) = self.symbol(id) else {
                    return;
                };
                for field in self.shared_fields(owner).iter() {
                    if let Some(t) = &field.ty {
                        self.walk_type(t, seen, visit);
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether the written struct or enum derives serde.
    pub(super) fn serialisable(&self, ty: &Ty) -> bool {
        self.serial_within(ty, &mut BTreeSet::new(), None)
    }

    /// Whether a request body can be read into it: as [`Self::serialisable`],
    /// and also a class that `reads` itself through its setters (row 2987).
    pub(super) fn deserialisable(&self, ty: &Ty, reads: &dyn Fn(&Symbol) -> bool) -> bool {
        self.serial_within(ty, &mut BTreeSet::new(), Some(reads))
    }

    fn serial_within(
        &self,
        ty: &Ty,
        seen: &mut BTreeSet<SymbolId>,
        reads: Option<&dyn Fn(&Symbol) -> bool>,
    ) -> bool {
        match ty {
            Ty::Span | Ty::Response(_) => false,
            Ty::Vec(t) if **t == Ty::Int("u8") => false,
            Ty::Vec(t) | Ty::Set(t) | Ty::Option(t) => self.serial_within(t, seen, reads),
            Ty::Map(k, v) => {
                self.serial_within(k, seen, reads) && self.serial_within(v, seen, reads)
            }
            Ty::Class(id) => {
                if !seen.insert(id.clone()) {
                    return true;
                }
                let Some(owner) = self.symbol(id) else {
                    return false;
                };
                if reads.is_some_and(|reads| reads(owner)) {
                    return self.kind(owner) == Kind::Data
                        && self.fields(owner).iter().all(|f| {
                            f.ty.as_ref()
                                .is_some_and(|t| self.serial_within(t, seen, reads))
                        });
                }
                let Some(getters) = self.getters(owner) else {
                    return false;
                };
                // A constructor of the class runs when .NET reads it, and may
                // set or check values.
                let built = owner.kind != SymbolKind::Record
                    && self
                        .members(id)
                        .iter()
                        .any(|m| m.kind == SymbolKind::Constructor && !has(m, "static"));
                self.kind(owner) == Kind::Data
                    && getters.iter().all(|(property, _)| {
                        attribute_names(&property.attributes)
                            .iter()
                            .any(|a| a == "JsonIgnore")
                            // Writing it would call the stub and panic.
                            || !self.unready.contains(&format!(
                                "{}.{}",
                                qualified(&owner.id),
                                property.name
                            )) && property
                                .type_name
                                .as_deref()
                                .and_then(|t| self.ty(t, Some(owner)))
                                .is_some_and(|t| self.serial_within(&t, seen, reads))
                    })
                    && !built
                    && (owner.kind == SymbolKind::Record || owner.params.is_empty())
                    && self.shared_fields(owner).iter().all(|f| {
                        if !matches!(
                            ignore_condition(f).as_deref(),
                            None | Some("Always" | "Never" | "WhenWritingNull")
                        ) {
                            return false;
                        }
                        let ignored = not_in_json(f);
                        f.ty.as_ref().is_some_and(|t| {
                            // A member that is never written only needs a
                            // value when the object is read: these have one.
                            if ignored && matches!(t, Ty::Option(_) | Ty::Vec(_)) {
                                return true;
                            }
                            !(ignored && matches!(t, Ty::Class(_)))
                                && self.serial_within(t, seen, reads)
                        })
                    })
            }
            _ => true,
        }
    }
}

/// Whether .NET leaves the member out of JSON: `[JsonIgnore]`, a member that
/// is not public, or a public field without `[JsonInclude]`.
pub(super) fn not_in_json(field: &Field<'_>) -> bool {
    let names = attribute_names(&field.attributes);
    if names.iter().any(|a| a == "JsonIgnore")
        && matches!(ignore_condition(field).as_deref(), None | Some("Always"))
    {
        return true;
    }
    // A parameter of a record is a public property.
    field.symbol.is_some_and(|s| {
        !names.iter().any(|a| a == "JsonInclude")
            && (s.kind == SymbolKind::Field || !has(s, "public"))
    })
}

/// `Never` of `[JsonIgnore(Condition = JsonIgnoreCondition.Never)]`.
pub(super) fn ignore_condition(field: &Field<'_>) -> Option<String> {
    let value = attribute_list(&field.attributes)
        .into_iter()
        .filter(|(name, _)| name == "JsonIgnore")
        .flat_map(|(_, arguments)| arguments)
        .find(|a| a.name.as_deref() == Some("Condition"))?;
    value
        .written
        .rsplit('.')
        .next()
        .map(|v| v.trim().to_owned())
}

/// Attributes of a member of an input that neither check nor bind a value.
const PLAIN_MEMBER: &[&str] = &[
    "JsonPropertyName",
    "JsonIgnore",
    "JsonInclude",
    "JsonRequired",
    "JsonPropertyOrder",
];
/// Interfaces of the framework that ASP.NET does not act on.
const PLAIN_BASE: &[&str] = &["IDisposable", "IEquatable", "IComparable"];

impl Project<'_> {
    /// Why ASP.NET would check or bind a value of this type in a way of its
    /// own, which the handler does not: the code of the closed action.
    pub(super) fn checked_input(
        &self,
        ty: &Ty,
        reads: &dyn Fn(&Symbol) -> bool,
    ) -> Option<&'static str> {
        let mut found = None;
        self.walk_type(ty, &mut BTreeSet::new(), &mut |t| {
            let code = match t {
                Ty::Class(id) => self
                    .symbol(id)
                    .and_then(|c| self.checked_class(c, 0, reads)),
                Ty::Enum(id) => self.symbol(id).and_then(|e| {
                    attribute_names(&e.attributes)
                        .iter()
                        .any(|a| a != "JsonConverter")
                        .then_some("BE-X007")
                }),
                _ => None,
            };
            found = found.or(code);
        });
        found
    }

    /// `IRequest` of the Mediator package as `class` names it: no members, and
    /// ASP.NET does not act on it.
    fn marker(&self, class: &Symbol, head: &str) -> bool {
        self.path(&class.id)
            .is_some_and(|path| self.markers.contains(&format!("{path}|{head}")))
    }

    fn checked_class(
        &self,
        class: &Symbol,
        depth: usize,
        reads: &dyn Fn(&Symbol) -> bool,
    ) -> Option<&'static str> {
        let marked = !attribute_names(&class.attributes).is_empty()
            || self.fields(class).iter().any(|f| {
                attribute_names(&f.attributes)
                    .iter()
                    .any(|a| !PLAIN_MEMBER.contains(&a.as_str()))
            });
        if marked || depth > 8 {
            return Some("BE-X011");
        }
        // Computed members are written in an answer, never read from a request,
        // but for setters that only store and flag.
        if !reads(class) && self.getters(class).is_none_or(|found| !found.is_empty()) {
            return Some("BE-X012");
        }
        class.bases.iter().find_map(|base| {
            let (head, _) = generic(base);
            match self.find_strict(head, Some(class)) {
                Some(found) => self.checked_class(found, depth + 1, reads),
                // `IValidatableObject` and the like run on every request.
                None => {
                    (!PLAIN_BASE.contains(&head) && !self.marker(class, head)).then_some("BE-X011")
                }
            }
        })
    }
}

#[derive(Clone)]
pub(super) struct Field<'a> {
    pub(super) source: String,
    pub(super) name: String,
    pub(super) ty: Option<Ty>,
    pub(super) written: String,
    pub(super) attributes: Vec<String>,
    /// The default of a record parameter, as written.
    pub(super) default: Option<String>,
    /// `None` for a parameter of a record.
    pub(super) symbol: Option<&'a Symbol>,
}
