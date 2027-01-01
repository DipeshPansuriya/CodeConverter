//! What ASP.NET checks of a body before an action runs (rule book 2.13f).
//! A property or parameter of a reference type that is not marked `?` has an
//! implicit `[Required(AllowEmptyStrings = true)]`: a missing value or `null`
//! is refused, `""` and white space are accepted.
//! <https://learn.microsoft.com/en-us/aspnet/core/mvc/models/validation#non-nullable-reference-types-and-required-attribute>
//! and `DataAnnotationsMetadataProvider` of dotnet/aspnetcore. The generated
//! app checks the same and sends the same answer; where it cannot, the route
//! stays closed with the reason.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{Symbol, SymbolId, SymbolKind};
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::body;
use super::items::{File, camel_case};
use super::types::{Ty, attribute_list, attribute_names, has, not_in_json};
use crate::csharp::syntax;

/// The frameworks whose answer to a refused body is known to be the one
/// written here.
const FRAMEWORKS: &[&str] = &["net8.0", "net9.0", "net10.0"];

/// What the project says about its inputs, read over all its files.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Inputs {
    /// Every project of the web app targets one of [`FRAMEWORKS`].
    pub(super) framework: bool,
    /// Files where nullable reference types are on from the first type on.
    pub(super) annotated: BTreeSet<String>,
    /// `path:line:name` of a property with a start value; true when the value
    /// is `null` or `default`.
    pub(super) starts: BTreeMap<String, bool>,
    /// `path:line:name` of a property whose setter stores its backing field,
    /// in one of the shapes of [`setter`].
    pub(super) setters: BTreeMap<String, Setter>,
}

/// `get => _f; set { _f = <value>; FSet = true; }`: all a setter may do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::csharp) struct Setter {
    /// The backing field, which the getter returns as it is.
    pub(super) field: String,
    /// `value?.Trim()`.
    pub(super) trims: bool,
    /// The text stored for `null`, of `value ?? ".."`.
    pub(super) for_null: Option<String>,
    /// The `bool` properties set to `true`.
    pub(super) flags: Vec<String>,
}

fn word(text: &str) -> Option<&str> {
    let text = text.strip_prefix("this.").unwrap_or(text);
    (!text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then_some(text)
}

/// The accessors, without white space: `{get=>_f;set{_f=value;XSet=true;}}`.
pub(super) fn setter(accessors: &str) -> Option<Setter> {
    let written: String = accessors.split_whitespace().collect();
    let inner = written.strip_prefix('{')?.strip_suffix('}')?;
    let (read, rest) = match inner.strip_prefix("get=>") {
        Some(rest) => rest.split_once(';')?,
        None => inner.strip_prefix("get{return")?.split_once(";}")?,
    };
    let body = match rest.strip_prefix("set=>") {
        Some(one) => one,
        None => rest.strip_prefix("set{")?.strip_suffix('}')?,
    };
    let mut statements = body.strip_suffix(';')?.split(';');
    let mut out = Setter {
        field: word(read)?.to_owned(),
        ..Setter::default()
    };
    let (target, value) = statements.next()?.split_once('=')?;
    if word(target)? != out.field || out.field == "value" {
        return None;
    }
    let (value, for_null) = match value.split_once("??") {
        Some((value, for_null)) => (value, Some(for_null)),
        None => (value, None),
    };
    out.trims = match value {
        "value" => false,
        "value?.Trim()" => true,
        _ => return None,
    };
    out.for_null = match for_null {
        None => None,
        Some("\"\"" | "string.Empty") => Some(String::new()),
        Some(_) => return None,
    };
    for statement in statements {
        let flag = word(statement.strip_suffix("=true")?)?;
        if flag == out.field || out.flags.iter().any(|f| f == flag) {
            return None;
        }
        out.flags.push(flag.to_owned());
    }
    Some(out)
}

/// Whether the class of `property` declares `field` with no start value.
fn starts_empty(property: Node<'_>, field: &str, text: &str) -> bool {
    property.parent().is_some_and(|list| {
        body::children(list)
            .into_iter()
            .filter(|m| m.kind() == "field_declaration")
            .flat_map(body::children)
            .filter(|m| m.kind() == "variable_declaration")
            .flat_map(body::children)
            .any(|d| d.kind() == "variable_declarator" && syntax::source(d, text).trim() == field)
    })
}

impl Inputs {
    /// Reads one file. `project_nullable` is what its project file says.
    pub(super) fn read(
        &mut self,
        path: &str,
        text: &str,
        project_nullable: bool,
        nodes: &[Node<'_>],
    ) {
        if annotated(text, project_nullable) {
            self.annotated.insert(path.to_owned());
        }
        for node in nodes {
            if node.kind() != "property_declaration" {
                continue;
            }
            let name = node
                .child_by_field_name("name")
                .map_or("", |n| syntax::source(n, text));
            let key = format!("{path}:{}:{name}", node.start_position().row + 1);
            if let Some(found) = node
                .child_by_field_name("accessors")
                .and_then(|list| setter(syntax::source(list, text)))
                .filter(|found| starts_empty(*node, &found.field, text))
            {
                self.setters.insert(key.clone(), found);
            }
            let Some(value) = node.child_by_field_name("value") else {
                continue;
            };
            let value = syntax::source(value, text).trim_end_matches('!').trim();
            let none = value == "null" || value.starts_with("default");
            self.starts.insert(key, none);
        }
    }

    pub(super) fn frameworks(&mut self, targets: impl Iterator<Item = Option<String>>) {
        let mut any = false;
        let mut all = true;
        for target in targets {
            any = true;
            all &= target.is_some_and(|t| FRAMEWORKS.contains(&t.as_str()));
        }
        self.framework = any && all;
    }
}

/// A property of a body whose setter has code.
pub(super) struct Bound<'a> {
    pub(super) property: &'a Symbol,
    pub(super) source: String,
    json: String,
    /// The Rust name of the backing field, and the type inside its `Option`.
    pub(super) field: String,
    pub(super) ty: Ty,
    pub(super) setter: Setter,
    /// The Rust names of the flags.
    flags: Vec<String>,
}

fn json_name(attributes: &[String], source: &str) -> String {
    attribute_list(attributes)
        .into_iter()
        .find(|(a, _)| a == "JsonPropertyName")
        .and_then(|(_, arguments)| arguments.into_iter().next()?.value)
        .unwrap_or_else(|| camel_case(source.trim_start_matches('@')))
}

/// The properties of a plain class that have a setter with code, when every
/// one of them has a shape of [`setter`] and the rest of the class can be read
/// beside them. `None`: not such a class.
pub(super) fn bound<'a>(
    file: &File<'a, '_>,
    inputs: &Inputs,
    owner: &'a Symbol,
) -> Option<Vec<Bound<'a>>> {
    let project = &file.project;
    if owner.kind != SymbolKind::Class || !owner.bases.is_empty() || !owner.params.is_empty() {
        return None;
    }
    let fields = project.fields(owner);
    let mut out: Vec<Bound<'a>> = Vec::new();
    let mut flags = BTreeSet::new();
    for member in project.members(&owner.id) {
        if member.kind == SymbolKind::Constructor {
            return None;
        }
        if member.kind != SymbolKind::Property || !project.computed(owner, &member.name) {
            continue;
        }
        let path = project.path(&member.id)?;
        let key = format!("{path}:{}:{}", member.span.start_line, member.name);
        let setter = inputs.setters.get(&key)?.clone();
        if !has(member, "public")
            || has(member, "static")
            || attribute_names(&member.attributes)
                .iter()
                .any(|a| a != "JsonPropertyName")
            || out.iter().any(|b| b.setter.field == setter.field)
        {
            return None;
        }
        let field = fields.iter().find(|f| f.source == setter.field)?;
        let Some(Ty::Option(ty)) = &field.ty else {
            return None;
        };
        if (setter.trims || setter.for_null.is_some()) && **ty != Ty::Str {
            return None;
        }
        let mut names = Vec::new();
        for flag in &setter.flags {
            let found = fields.iter().find(|f| f.source == *flag)?;
            // A flag the body could set itself is not one.
            if found.ty != Some(Ty::Bool) || !not_in_json(found) || !flags.insert(flag.clone()) {
                return None;
            }
            names.push(found.name.clone());
        }
        out.push(Bound {
            property: member,
            source: member.name.clone(),
            json: json_name(&member.attributes, &member.name),
            field: field.name.clone(),
            ty: (**ty).clone(),
            setter,
            flags: names,
        });
    }
    (!out.is_empty()).then_some(out)
}

/// `Deserialize` of a class with setters that have code: a property the body
/// names runs its setter, also for `null`; one it does not name runs nothing.
/// `types` gives the Rust type of a field.
pub(super) fn reader(
    file: &File<'_, '_>,
    inputs: &Inputs,
    owner: &Symbol,
    name: &str,
    types: impl Fn(&Ty) -> String,
) -> Option<String> {
    let owner = file.project.symbol(&owner.id)?;
    let bound = bound(file, inputs, owner)?;
    let mut empty = String::new();
    let mut set = String::new();
    // One named value of the body, taken as the type the field has.
    let take = |json: &str, ty: String| {
        format!(
            "        if let Some(conv_value) = conv_read.remove({json:?}) {{\n            let conv_value: {ty} = serde_json::from_value(conv_value).map_err(serde::de::Error::custom)?;\n"
        )
    };
    for field in file.project.fields(owner) {
        let ty = field.ty.as_ref()?;
        let stored = bound.iter().any(|b| b.field == field.name);
        let flag = bound.iter().any(|b| b.flags.contains(&field.name));
        match ty {
            Ty::Bool => empty.push_str(&format!("            {}: false,\n", field.name)),
            Ty::Option(_) => empty.push_str(&format!("            {}: None,\n", field.name)),
            // Another start value would be lost.
            _ => return None,
        }
        let starts = field.symbol.is_some_and(|s| {
            file.project.path(&s.id).is_some_and(|path| {
                inputs
                    .starts
                    .contains_key(&format!("{path}:{}:{}", s.span.start_line, s.name))
            })
        });
        if starts {
            return None;
        }
        // Read from the body by itself: a public property that .NET can set.
        let plain = field.symbol.is_some_and(|s| {
            s.kind == SymbolKind::Property
                && has(s, "public")
                && !not_in_json(&field)
                && file.node(s).is_some_and(|n| {
                    n.child_by_field_name("accessors").is_some_and(|a| {
                        let written: String = body::text(file, a).split_whitespace().collect();
                        matches!(written.as_str(), "{get;set;}" | "{get;init;}")
                    })
                })
        });
        if !stored && !flag && plain {
            set.push_str(&take(
                &json_name(&field.attributes, &field.source),
                types(ty),
            ));
            set.push_str(&format!(
                "            conv_out.{} = conv_value;\n        }}\n",
                field.name
            ));
        }
    }
    for b in &bound {
        let local = &b.field;
        set.push_str(&take(&b.json, format!("Option<{}>", types(&b.ty))));
        let mut value = "conv_value".to_owned();
        if b.setter.trims {
            value = format!("{value}.map(|v| v.trim().to_string())");
        }
        if let Some(text) = &b.setter.for_null {
            value = format!("{value}.or_else(|| Some(String::from({text:?})))");
        }
        set.push_str(&format!("            conv_out.{local} = {value};\n"));
        for flag in &b.flags {
            set.push_str(&format!("            conv_out.{flag} = true;\n"));
        }
        set.push_str("        }\n");
    }
    Some(format!(
        "impl<'de> serde::Deserialize<'de> for {name} {{\n    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {{\n        let mut conv_read = <serde_json::Map<String, serde_json::Value> as serde::Deserialize>::deserialize(deserializer)?;\n        let mut conv_out = {name} {{\n{empty}        }};\n{set}        Ok(conv_out)\n    }}\n}}\n"
    ))
}

/// Whether [`reader`] writes how the class is read from a body.
pub(super) fn reads_itself(file: &File<'_, '_>, inputs: &Inputs, owner: &Symbol) -> bool {
    reader(file, inputs, owner, "", |_| String::new()).is_some()
}

/// How .NET reads this enum: by name (`Some(true)`, its own
/// `JsonStringEnumConverter`), by number (`Some(false)`, no converter), or
/// not known.
pub(super) fn enum_by_name(attributes: &[String]) -> Option<bool> {
    let converter = attribute_list(attributes)
        .into_iter()
        .find(|(name, _)| name == "JsonConverter");
    let Some((_, arguments)) = converter else {
        return Some(false);
    };
    let [argument] = arguments.as_slice() else {
        return None;
    };
    let written: String = argument.written.split_whitespace().collect();
    let named = written.strip_prefix("typeof(")?.strip_suffix(')')?;
    let named = named.split_once('<').map_or(named, |(head, _)| head);
    let short = named
        .strip_prefix("System.Text.Json.Serialization.")
        .unwrap_or(named);
    (short == "JsonStringEnumConverter").then_some(true)
}

/// Text, a flag, a number, an object, or a list or map of these. A date, an
/// id of 128 bits or a list of bytes is written in more ways here than .NET
/// reads.
fn narrow(ty: &Ty) -> bool {
    match ty {
        Ty::Str | Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::Class(_) => true,
        Ty::Vec(item) if matches!(item.as_ref(), Ty::Int("u8")) => false,
        Ty::Option(inner) | Ty::Vec(inner) | Ty::Set(inner) | Ty::Map(_, inner) => narrow(inner),
        _ => false,
    }
}

/// On for the whole of every type: the project turns it on and the file says
/// nothing, or the file turns it on before its first type and says no more.
fn annotated(text: &str, project: bool) -> bool {
    let mut declared = false;
    let mut said = false;
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        let mut words = line.split_whitespace();
        if words.next() == Some("#nullable") {
            if words.next() != Some("enable") || words.next().is_some() || declared {
                return false;
            }
            said = true;
        } else if !line.starts_with("//") {
            declared |= line
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|w| matches!(w, "class" | "record" | "struct"));
        }
    }
    said || project
}

/// How one member is checked, and what stands below it.
struct Checks<'a, 'b, 'i> {
    file: &'b File<'a, 'b>,
    inputs: &'i Inputs,
    types: Vec<SymbolId>,
    written: Vec<String>,
    /// Only types whose reader takes nothing .NET refuses.
    strict: bool,
}

const MEMBER: &str = "crate::conv_runtime::member";
const SHAPE: &str = "crate::conv_runtime::Shape";

/// The table the generated handler checks a body of `class` with, or why the
/// body cannot be checked as ASP.NET checks it.
pub(super) fn table(
    file: &File<'_, '_>,
    inputs: &Inputs,
    class: &SymbolId,
    strict: bool,
) -> Result<String, String> {
    if !inputs.framework {
        return Err("the answer of ASP.NET to a refused body is known for net8.0 to net10.0, and the project is not shown to be one of them".into());
    }
    let mut checks = Checks {
        file,
        inputs,
        types: vec![class.clone()],
        written: Vec::new(),
        strict,
    };
    while checks.written.len() < checks.types.len() {
        if checks.types.len() > 32 {
            return Err("the body holds too many types to check".into());
        }
        let members = checks.members(&checks.types[checks.written.len()].clone())?;
        checks.written.push(members);
    }
    Ok(format!("&[{}]", checks.written.join(", ")))
}

impl Checks<'_, '_, '_> {
    fn members(&mut self, id: &SymbolId) -> Result<String, String> {
        let project = &self.file.project;
        let owner = project
            .symbol(id)
            .ok_or("a type of the body is not found")?;
        let name = &owner.name;
        if owner.bases.iter().any(|b| {
            project
                .find_strict(b.split('<').next().unwrap_or(b), Some(owner))
                .is_some_and(|s| s.kind != SymbolKind::Interface)
        }) {
            return Err(format!(
                "{name} has a base class: what is checked of it is not read"
            ));
        }
        let owner_path = project.path(id).unwrap_or_default().to_owned();
        let fields = project.fields(owner);
        let mut out = Vec::new();
        for field in &fields {
            let at = field.symbol;
            let what = format!("{name}.{}", field.source);
            let property = at.is_some_and(|s| s.kind == SymbolKind::Property);
            // Only a public property is checked.
            if at.is_some_and(|s| !has(s, "public")) {
                continue;
            }
            let Some(ty) = &field.ty else {
                return Err(format!("{what}: its type has no mapping"));
            };
            let plain = match ty {
                Ty::Option(inner) => inner.as_ref(),
                other => other,
            };
            let reference = self.reference(plain, &field.written, &what)?;
            let nullable =
                field.written.trim_end().ends_with('?') || field.written.starts_with("Nullable<");
            let path = at
                .and_then(|s| project.path(&s.id))
                .map_or_else(|| owner_path.clone(), str::to_owned);
            let annotated = self.inputs.annotated.contains(&path);
            // Whether the member starts with a value that is not null.
            let start = match at {
                Some(s) => self
                    .inputs
                    .starts
                    .get(&format!("{path}:{}:{}", s.span.start_line, s.name))
                    .map(|none| !none),
                None => None,
            };
            if reference && !annotated && start != Some(true) {
                return Err(format!(
                    "{what}: nullable reference types are not shown to be on, so ASP.NET may accept null here"
                ));
            }
            if at.is_none() && field.default.is_some() && reference && !nullable {
                return Err(format!(
                    "{what}: a parameter with a default is not required, so ASP.NET accepts null here"
                ));
            }
            let required = reference && !nullable;
            if at.is_some() && !property {
                if required {
                    return Err(format!("{what}: a field is not checked by ASP.NET"));
                }
                continue;
            }
            let hidden = not_in_json(field);
            let unset = property && at.is_some_and(|s| self.no_setter(s));
            if required && (hidden || unset) && start != Some(true) {
                return Err(format!(
                    "{what}: it is required and never read from the body"
                ));
            }
            if hidden {
                continue;
            }
            if self.strict && !narrow(plain) {
                return Err(format!(
                    "{what}: a value of this type may be read here and refused by .NET"
                ));
            }
            let shape = self.shape(plain, &what)?;
            if start == Some(true) && shape.contains("Object") {
                return Err(format!("{what}: the object it starts with is checked too"));
            }
            // A missing `required` member is refused by the reader, with a
            // text of its own.
            let demanded = at.is_some_and(|s| has(s, "required"))
                || attribute_names(&field.attributes)
                    .iter()
                    .any(|a| a == "JsonRequired");
            let json = attribute_list(&field.attributes)
                .into_iter()
                .find(|(a, _)| a == "JsonPropertyName")
                .and_then(|(_, arguments)| arguments.into_iter().next()?.value)
                .unwrap_or_else(|| camel_case(&field.source));
            out.push(format!(
                "{MEMBER}({}, {}, {}, {required}, {shape})",
                syntax::rust_string(&json),
                syntax::rust_string(field.source.trim_start_matches('@')),
                required && start != Some(true) && !demanded,
            ));
        }
        for bound in bound(self.file, self.inputs, owner).unwrap_or_default() {
            let what = format!("{name}.{}", bound.source);
            if self.strict && !narrow(&bound.ty) {
                return Err(format!(
                    "{what}: a value of this type may be read here and refused by .NET"
                ));
            }
            let shape = self.shape(&bound.ty, &what)?;
            out.push(format!(
                "{MEMBER}({}, {}, false, false, {shape})",
                syntax::rust_string(&bound.json),
                syntax::rust_string(&bound.source),
            ));
        }
        Ok(format!("&[{}]", out.join(", ")))
    }

    /// Declared with no `set` and no `init`.
    fn no_setter(&self, property: &Symbol) -> bool {
        self.file.node(property).is_some_and(|n| {
            n.child_by_field_name("accessors").is_some_and(|list| {
                !body::children(list).into_iter().any(|a| {
                    let written = body::text(self.file, a);
                    written
                        .trim_end_matches(';')
                        .split_whitespace()
                        .any(|w| w == "set" || w == "init")
                })
            })
        })
    }

    fn reference(&self, ty: &Ty, written: &str, what: &str) -> Result<bool, String> {
        let written = written.trim().trim_end_matches('?');
        Ok(match ty {
            _ if written.starts_with("ImmutableArray") => {
                return Err(format!(
                    "{what}: `{written}` is a value type that is not read"
                ));
            }
            Ty::Str | Ty::Vec(_) | Ty::Map(..) | Ty::Set(_) => true,
            Ty::Json if written == "object" => true,
            Ty::Json if written.ends_with("JsonElement") => false,
            Ty::Json => return Err(format!("{what}: `{written}` is not read")),
            Ty::Class(id) => {
                let symbol = self.file.project.symbol(id);
                !symbol.is_some_and(|s| s.kind == SymbolKind::Struct || has(s, "struct"))
            }
            _ => false,
        })
    }

    fn shape(&mut self, ty: &Ty, what: &str) -> Result<String, String> {
        let value = format!("{SHAPE}::Value");
        Ok(match ty {
            Ty::Option(inner) => self.shape(inner, what)?,
            Ty::Class(id) => {
                let at = match self.types.iter().position(|t| t == id) {
                    Some(at) => at,
                    None => {
                        self.types.push(id.clone());
                        self.types.len() - 1
                    }
                };
                format!("{SHAPE}::Object({at})")
            }
            Ty::Vec(item) | Ty::Set(item) => match self.shape(item, what)? {
                item if item == value => value,
                item => format!("{SHAPE}::List(&{item})"),
            },
            Ty::Map(key, item) => {
                // .NET and serde do not read the same text as another key.
                if **key != Ty::Str {
                    return Err(format!("{what}: a key that is not text is not checked"));
                }
                match self.shape(item, what)? {
                    item if item == value => value,
                    item if item.contains("Object") => {
                        return Err(format!("{what}: a dictionary of objects is not checked"));
                    }
                    item => format!("{SHAPE}::Map(&{item})"),
                }
            }
            Ty::Enum(id) => {
                let project = &self.file.project;
                let symbol = project.symbol(id);
                let renamed = project.members(id).iter().any(|m| !m.attributes.is_empty());
                if renamed || symbol.is_none_or(|s| enum_by_name(&s.attributes).is_none()) {
                    return Err(format!("{what}: how .NET reads this enum is not known"));
                }
                value
            }
            Ty::Int(name) => format!("{SHAPE}::Whole({})", name.starts_with('i')),
            Ty::Float(name) => format!("{SHAPE}::Real({})", *name == "f32"),
            Ty::Decimal => format!("{SHAPE}::Decimal"),
            Ty::Guid => format!("{SHAPE}::Guid"),
            Ty::DateTime | Ty::DateTimeOffset => format!("{SHAPE}::Stamp"),
            Ty::Date => format!("{SHAPE}::Date"),
            Ty::Time => format!("{SHAPE}::Time"),
            Ty::Char => format!("{SHAPE}::Char"),
            // Text, flags and any JSON are read the same.
            _ => value,
        })
    }
}
