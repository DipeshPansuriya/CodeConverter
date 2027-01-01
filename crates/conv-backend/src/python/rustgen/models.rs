//! Pydantic models and string enums as Rust types. A type that is not certain
//! is not guessed: the model says why, and what needs it stays closed.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::python::index::{Index, Value, arguments, bare, children, subscripted};
use crate::rustgen::ident;

/// A type of the source.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::python) enum Ty {
    Str,
    Int,
    Float,
    Bool,
    Date,
    DateTime,
    Uuid,
    /// A string whose checks or writing are not reproduced, by its name.
    Checked(String),
    List(Box<Ty>),
    Dict(Box<Ty>),
    Optional(Box<Ty>),
    /// A model class with the arguments of a generic one.
    Model(usize, Vec<Ty>),
    Enum(usize),
    /// A type parameter of a generic model.
    Param(String),
}

pub(in crate::python) struct Field {
    pub name: String,
    pub alias: String,
    pub ty: Ty,
    /// The Rust value when it is left out; none: required.
    pub default: Option<String>,
    /// `("ge", "1")`, `("min_length", "3")`.
    pub limits: Vec<(&'static str, String)>,
}

#[derive(Default)]
pub(in crate::python) struct Model {
    pub name: String,
    pub params: Vec<String>,
    pub fields: Vec<Field>,
    /// Members of a string enum: variant and value.
    pub members: Vec<(String, String)>,
    /// `allow_population_by_field_name`.
    pub by_name: bool,
    /// Datetimes are written with `Z`.
    pub utc_z: bool,
    /// Why no Rust type is written.
    pub refused: Option<String>,
    /// Why input cannot be checked as the original checks it.
    pub unsure_in: Option<String>,
    /// Why an object cannot be made as the original makes it.
    pub unsure_out: Option<String>,
}

pub(in crate::python) struct Models<'m, 'a> {
    pub index: &'m Index<'a>,
    pub(in crate::python) found: BTreeMap<usize, Model>,
    open: BTreeSet<usize>,
    /// The project is on pydantic 2.
    pub two: bool,
}

/// Last names, as `Index::inherits` takes them.
const MODEL_BASES: [&str; 3] = ["BaseModel", "GenericModel", "BaseSettings"];
const ENUM_BASES: [&str; 1] = ["Enum"];

/// The text of a node without its spaces.
fn packed(index: &Index<'_>, module: usize, node: Node<'_>) -> String {
    let text = &index.text(module)[node.byte_range()];
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

pub(in crate::python) fn number(text: &str) -> Option<String> {
    let plain = text.replace('_', "");
    let whole = plain.strip_prefix('-').unwrap_or(&plain);
    if !whole.is_empty() && whole.bytes().all(|b| b.is_ascii_digit()) {
        let leading = whole.len() > 1 && whole.starts_with('0');
        return (!leading && plain.parse::<i64>().is_ok()).then_some(plain);
    }
    None
}

/// A Python string literal as its value; none for prefixes and odd escapes.
pub(in crate::python) fn string_literal(text: &str) -> Option<String> {
    let quote = text.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let triple: String = [quote; 3].iter().collect();
    let body = if text.len() >= 6 && text.starts_with(&triple) {
        text.strip_prefix(&triple)?.strip_suffix(&triple)?
    } else {
        text.strip_prefix(quote)?.strip_suffix(quote)?
    };
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            '\\' => '\\',
            '\'' => '\'',
            '"' => '"',
            _ => return None,
        });
    }
    Some(out)
}

impl<'m, 'a> Models<'m, 'a> {
    pub fn new(index: &'m Index<'a>, two: bool) -> Self {
        let mut models = Self {
            index,
            found: BTreeMap::new(),
            open: BTreeSet::new(),
            two,
        };
        for class in 0..index.classes.len() {
            // Settings are written apart: their defaults may be secrets.
            if (models.is_model(class) && !models.is_settings(class)) || models.is_enum(class) {
                models.model(class);
            }
        }
        models.name_apart();
        models
    }

    /// To read one type; the classes it names are read again.
    pub fn new_empty(index: &'m Index<'a>, two: bool) -> Self {
        Self {
            index,
            found: BTreeMap::new(),
            open: BTreeSet::new(),
            two,
        }
    }

    pub fn is_model(&self, class: usize) -> bool {
        self.index.inherits(class, &MODEL_BASES)
    }

    pub fn is_settings(&self, class: usize) -> bool {
        self.index.inherits(class, &["BaseSettings"])
    }

    fn is_enum(&self, class: usize) -> bool {
        self.index.inherits(class, &ENUM_BASES)
    }

    /// Two classes of one name are told apart by their module.
    fn name_apart(&mut self) {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for m in self.found.values() {
            *seen.entry(m.name.clone()).or_default() += 1;
        }
        for (class, m) in &mut self.found {
            if seen[&m.name] > 1 {
                m.name = format!("{}{class}", m.name);
            }
        }
    }

    /// What an annotation written in `scope` means.
    pub fn ty(&mut self, scope: usize, node: Node<'a>, params: &[String]) -> Result<Ty, String> {
        let index = self.index;
        let node = bare(node);
        let written = index.source(scope, node);
        let refused = || format!("the type {written} is not certain");
        if node.kind() == "none" {
            return Err(refused());
        }
        if node.kind() == "binary_operator" || node.kind() == "union_type" {
            let parts = children(node);
            let [left, right] = parts[..] else {
                return Err(refused());
            };
            let (none, other): (Vec<_>, Vec<_>) = [left, right]
                .into_iter()
                .partition(|n| bare(*n).kind() == "none");
            return match (none.len(), other.first()) {
                (1, Some(other)) => Ok(optional(self.ty(scope, *other, params)?)),
                _ => Err(refused()),
            };
        }
        if let Some((base, args)) = subscripted(node) {
            let name = self.type_name(scope, base);
            if name.is_none()
                && let Value::Class(class) = index.eval(scope, base, 1)
                && self.is_model(class)
            {
                let args = args
                    .iter()
                    .map(|a| self.ty(scope, *a, params))
                    .collect::<Result<Vec<_>, _>>()?;
                self.model(class);
                return Ok(Ty::Model(class, args));
            }
            return match (name.as_deref(), &args[..]) {
                (Some("Optional"), [of]) => Ok(optional(self.ty(scope, *of, params)?)),
                (Some("List" | "list"), [of]) => {
                    Ok(Ty::List(Box::new(self.ty(scope, *of, params)?)))
                }
                (Some("Dict" | "dict"), [key, of]) => match self.ty(scope, *key, params)? {
                    Ty::Str => Ok(Ty::Dict(Box::new(self.ty(scope, *of, params)?))),
                    _ => Err(refused()),
                },
                (Some("Annotated"), [of, ..]) => self.ty(scope, *of, params),
                (Some("Union"), [a, b]) => {
                    let other = match (bare(*a).kind(), bare(*b).kind()) {
                        ("none", "none") => return Err(refused()),
                        ("none", _) => *b,
                        (_, "none") => *a,
                        _ => return Err(refused()),
                    };
                    Ok(optional(self.ty(scope, other, params)?))
                }
                _ => Err(refused()),
            };
        }
        if let Some(param) = params.iter().find(|p| *p == written) {
            return Ok(Ty::Param(param.clone()));
        }
        if let Value::Class(class) = index.eval(scope, node, 1) {
            if self.is_enum(class) {
                self.model(class);
                return Ok(Ty::Enum(class));
            }
            if self.is_model(class) && self.open.contains(&class) {
                return Err(format!("{written} holds itself"));
            }
            if self.is_model(class) {
                self.model(class);
                return match self.found.get(&class) {
                    Some(m) if m.params.is_empty() => Ok(Ty::Model(class, Vec::new())),
                    _ => Err(refused()),
                };
            }
            return Err(refused());
        }
        match self.type_name(scope, node).as_deref() {
            Some("str") => Ok(Ty::Str),
            Some("int") => Ok(Ty::Int),
            Some("float") => Ok(Ty::Float),
            Some("bool") => Ok(Ty::Bool),
            Some("datetime") => Ok(Ty::DateTime),
            Some("date") => Ok(Ty::Date),
            Some("UUID") => Ok(Ty::Uuid),
            Some(
                name @ ("EmailStr" | "HttpUrl" | "AnyUrl" | "SecretStr" | "PostgresDsn"
                | "AnyHttpUrl"),
            ) => Ok(Ty::Checked(name.to_owned())),
            _ => Err(refused()),
        }
    }

    /// The name of a builtin, or of something of `typing`, `datetime`, `uuid`
    /// or `pydantic`; none for anything the project binds itself.
    fn type_name(&self, scope: usize, node: Node<'a>) -> Option<String> {
        let index = self.index;
        match index.eval(scope, node, 1) {
            Value::External(full) | Value::Made(full) => {
                let (module, name) = full.rsplit_once('.').unwrap_or(("", &full));
                let root = module.split('.').next().unwrap_or("");
                [
                    "typing",
                    "typing_extensions",
                    "datetime",
                    "uuid",
                    "pydantic",
                    "builtins",
                    "",
                ]
                .contains(&root)
                .then(|| name.to_owned())
            }
            _ => None,
        }
    }

    pub fn model(&mut self, class: usize) {
        if self.found.contains_key(&class) || !self.open.insert(class) {
            return;
        }
        let made = if self.is_enum(class) {
            self.enumeration(class)
        } else {
            self.read(class)
        };
        self.open.remove(&class);
        self.found.insert(class, made);
    }

    fn enumeration(&self, class: usize) -> Model {
        let index = self.index;
        let c = &index.classes[class];
        let mut made = Model {
            name: c.name.to_owned(),
            ..Model::default()
        };
        for (name, _, value) in &c.fields {
            if name.starts_with('_') {
                continue;
            }
            let text = value.and_then(|v| string_literal(&index.text(c.module)[v.byte_range()]));
            match text {
                Some(text) if !made.members.iter().any(|(_, v)| *v == text) => {
                    made.members.push(((*name).to_owned(), text));
                }
                _ => made.refused = Some(format!("{}.{name} is not a plain string", c.name)),
            }
        }
        if !c.methods.is_empty() {
            made.unsure_in = Some(format!("{} has methods", c.name));
        }
        made
    }

    fn read(&mut self, class: usize) -> Model {
        let index = self.index;
        let mut made = Model {
            name: index.classes[class].name.to_owned(),
            ..Model::default()
        };
        let mut lineage = index.lineage(class);
        lineage.reverse();
        // Type parameters of a generic model.
        for base in &index.classes[class].bases {
            if let Some((of, args)) = subscripted(*base) {
                let module = index.classes[class].module;
                let written = &index.text(module)[of.byte_range()];
                if written.ends_with("Generic") || written.ends_with("GenericModel") {
                    made.params.extend(
                        args.iter()
                            .map(|a| index.text(module)[a.byte_range()].to_owned()),
                    );
                }
            }
        }
        let mut camel = false;
        for at in &lineage {
            self.config(*at, &mut made, &mut camel);
        }
        let mut fields: Vec<(&'a str, usize, Option<Node<'a>>, Option<Node<'a>>)> = Vec::new();
        for at in &lineage {
            let c = &index.classes[*at];
            for (name, annotation, value) in &c.fields {
                if name.starts_with('_') || *name == "model_config" {
                    continue;
                }
                let entry = (*name, *at, *annotation, *value);
                match fields.iter_mut().find(|f| f.0 == *name) {
                    Some(kept) => *kept = entry,
                    None => fields.push(entry),
                }
            }
        }
        for (name, at, annotation, value) in fields {
            let scope = index.classes[at].outer;
            let Some(annotation) = annotation else {
                made.refused = Some(format!("{}.{name} has no type", made.name));
                continue;
            };
            if index.source(scope, annotation).starts_with("ClassVar") {
                continue;
            }
            match self.field(scope, name, annotation, value, &made.params) {
                Ok((mut field, explicit)) => {
                    if !explicit && camel {
                        field.alias = camel_case(name);
                    }
                    made.fields.push(field);
                }
                Err(why) => made.refused = Some(format!("{}.{name}: {why}", made.name)),
            }
        }
        for field in &made.fields {
            if let Some(why) = self.unsure(&field.ty, true) {
                made.unsure_in.get_or_insert(why);
            }
            if let Some(why) = self.unsure(&field.ty, false) {
                made.unsure_out.get_or_insert(why);
            }
        }
        if let Some(why) = &made.refused {
            made.unsure_in = Some(why.clone());
            made.unsure_out = Some(why.clone());
        }
        if self.two {
            made.unsure_in
                .get_or_insert_with(|| "the checks of pydantic 2 are not reproduced".into());
        }
        made
    }

    /// Why a value of this type cannot be read (`input`) or made.
    pub fn unsure(&self, ty: &Ty, input: bool) -> Option<String> {
        match ty {
            Ty::Checked(name) => Some(format!("{name} is not reproduced")),
            Ty::Date | Ty::DateTime | Ty::Uuid if input => {
                Some("the reading of dates, times and UUIDs is not reproduced".into())
            }
            Ty::List(of) | Ty::Dict(of) | Ty::Optional(of) => self.unsure(of, input),
            Ty::Model(class, args) => {
                let m = self.found.get(class);
                let own = match m {
                    Some(m) if input => m.unsure_in.clone(),
                    Some(m) => m.unsure_out.clone(),
                    None => Some("a model that holds itself".into()),
                };
                own.or_else(|| args.iter().find_map(|a| self.unsure(a, input)))
            }
            Ty::Enum(class) => {
                let m = self.found.get(class)?;
                m.refused.clone().or_else(|| m.unsure_in.clone())
            }
            _ => None,
        }
    }

    /// `class Config`, `model_config` and validators of one class of the chain.
    fn config(&mut self, class: usize, made: &mut Model, camel: &mut bool) {
        let index = self.index;
        let c = &index.classes[class];
        let module = c.module;
        let mut unsure = |why: String| {
            made.unsure_in.get_or_insert(why.clone());
            made.unsure_out.get_or_insert(why);
        };
        for (name, at) in &c.methods {
            let function = &index.functions[*at];
            let checks = function.decorators.iter().any(|d| {
                let text = packed(index, module, *d);
                let head = text.split('(').next().unwrap_or("");
                head.ends_with("validator") || head.ends_with("computed_field")
            });
            if checks || ["__init__", "__post_init__", "model_post_init"].contains(name) {
                unsure(format!(
                    "{}.{name} is a validator that is not converted",
                    c.name
                ));
            }
        }
        if c.fields.iter().any(|(name, ..)| *name == "model_config") {
            unsure(format!("model_config of {} is not converted", c.name));
        }
        let classes: Vec<Node<'a>> = children(c.body)
            .into_iter()
            .filter(|n| n.kind() == "class_definition")
            .filter(|n| {
                let name = n.child_by_field_name("name");
                name.is_some_and(|name| &index.text(module)[name.byte_range()] == "Config")
            })
            .collect();
        for config in classes {
            let Some(body) = config.child_by_field_name("body") else {
                continue;
            };
            for statement in children(body) {
                let text = packed(index, module, statement);
                match text.as_str() {
                    "pass" | "orm_mode=True" => {}
                    "allow_population_by_field_name=True" => made.by_name = true,
                    _ if text.starts_with("env_file=") || text.starts_with("env_prefix=") => {}
                    _ => {
                        let pair = children(statement).first().copied().and_then(|a| {
                            Some((
                                a.child_by_field_name("left")?,
                                a.child_by_field_name("right")?,
                            ))
                        });
                        let key = pair.map(|(l, _)| packed(index, module, l));
                        match (key.as_deref(), pair) {
                            (Some("alias_generator"), Some((_, right)))
                                if self.is_camel(c.outer, module, right) =>
                            {
                                *camel = true;
                            }
                            (Some("json_encoders"), Some((_, right)))
                                if self.is_utc_z(c.outer, module, right) =>
                            {
                                made.utc_z = true;
                            }
                            _ => {
                                let why = format!(
                                    "a Config setting of {} is not converted: {}",
                                    c.name,
                                    key.unwrap_or_default()
                                );
                                made.refused = Some(why);
                            }
                        }
                    }
                }
            }
        }
    }

    /// The text of the one statement of the function a node names.
    fn one_line(&self, scope: usize, node: Node<'a>) -> Option<(String, Vec<&'a str>)> {
        let index = self.index;
        let Value::Function(f) = index.eval(scope, node, 1) else {
            return None;
        };
        let function = &index.functions[f];
        if !function.decorators.is_empty() {
            return None;
        }
        let [only] = children(function.body)[..] else {
            return None;
        };
        let names = function.parameters.iter().map(|p| p.name).collect();
        Some((packed(index, function.module, only), names))
    }

    fn is_camel(&self, scope: usize, _module: usize, node: Node<'a>) -> bool {
        let Some((body, names)) = self.one_line(scope, node) else {
            return false;
        };
        let [name] = names[..] else {
            return false;
        };
        let wanted = format!(
            "return\"\".join(wordifindex==0elseword.capitalize()forindex,wordinenumerate({name}.split(\"_\")))"
        );
        body == wanted
    }

    fn is_utc_z(&self, scope: usize, module: usize, node: Node<'a>) -> bool {
        let [pair] = children(node)[..] else {
            return false;
        };
        let (Some(key), Some(value)) = (
            pair.child_by_field_name("key"),
            pair.child_by_field_name("value"),
        ) else {
            return false;
        };
        if packed(self.index, module, key) != "datetime.datetime" {
            return false;
        }
        let Some((body, names)) = self.one_line(scope, value) else {
            return false;
        };
        let [dt] = names[..] else {
            return false;
        };
        body == format!(
            "return{dt}.replace(tzinfo=datetime.timezone.utc).isoformat().replace(\"+00:00\",\"Z\")"
        )
    }

    /// One field, and whether its alias is written.
    fn field(
        &mut self,
        scope: usize,
        name: &str,
        annotation: Node<'a>,
        value: Option<Node<'a>>,
        params: &[String],
    ) -> Result<(Field, bool), String> {
        let index = self.index;
        let module = index.scopes[scope].module;
        let mut ty = self.ty(scope, annotation, params)?;
        let (mut alias, mut explicit, mut limits) = (name.to_owned(), false, Vec::new());
        let mut default = value;
        let mut field_of = value.filter(|v| is_call_to(index, scope, *v, "Field"));
        // `Annotated[int, Field(ge=1)]`.
        if let Some((base, args)) = subscripted(annotation)
            && index.source(scope, base).ends_with("Annotated")
        {
            let extra = args
                .iter()
                .skip(1)
                .find(|a| is_call_to(index, scope, **a, "Field"));
            if args.len() > 1 && (extra.is_none() || args.len() > 2) {
                return Err("its Annotated part is not converted".into());
            }
            field_of = field_of.or(extra.copied());
        }
        if let Some(call) = field_of {
            let (plain, named) = arguments(bare(call), index.text(module));
            if value == Some(call) {
                default = plain
                    .first()
                    .copied()
                    .or_else(|| named.get("default").copied());
            }
            for (key, v) in named {
                let text = &index.text(module)[v.byte_range()];
                match key {
                    "default" | "title" | "description" | "example" | "examples" => {}
                    "alias" => {
                        alias = string_literal(text).ok_or("its alias is not a literal")?;
                        explicit = true;
                    }
                    "default_factory" if text == "list" || text == "dict" => {
                        return Ok((
                            Field {
                                name: name.to_owned(),
                                alias,
                                ty,
                                default: Some("Default::default()".into()),
                                limits,
                            },
                            explicit,
                        ));
                    }
                    "ge" | "gt" | "le" | "lt" if matches!(plain_of(&ty), Ty::Int) => {
                        let n = number(text).ok_or("a limit is not a whole number")?;
                        limits.push((limit_name(key), n));
                    }
                    "min_length" | "max_length" if matches!(plain_of(&ty), Ty::Str) => {
                        let n = number(text).ok_or("a limit is not a whole number")?;
                        limits.push((limit_name(key), n));
                    }
                    _ => return Err(format!("Field({key}=) is not converted")),
                }
            }
        }
        let default = match default {
            None => None,
            Some(v) if v.kind() == "ellipsis" => None,
            Some(v) => {
                if v.kind() == "none" {
                    ty = optional(ty);
                }
                Some(self.literal(scope, v, &ty).ok_or_else(|| {
                    format!(
                        "its default {} is not a literal",
                        index.source(scope, v).chars().take(40).collect::<String>()
                    )
                })?)
            }
        };
        // pydantic 1: `Optional[x]` without a default is not required.
        let default = match (&ty, default, value.is_none() && !self.two) {
            (Ty::Optional(_), None, true) => Some("None".to_owned()),
            (_, default, _) => default,
        };
        Ok((
            Field {
                name: name.to_owned(),
                alias,
                ty,
                default,
                limits,
            },
            explicit,
        ))
    }

    /// A default as Rust, only when it is a literal or a constant of one.
    pub fn literal(&self, scope: usize, node: Node<'a>, ty: &Ty) -> Option<String> {
        let index = self.index;
        let node = bare(node);
        let text = index.source(scope, node);
        if let Ty::Optional(of) = ty {
            return match node.kind() {
                "none" => Some("None".into()),
                _ => Some(format!("Some({})", self.literal(scope, node, of)?)),
            };
        }
        match (node.kind(), ty) {
            ("string", Ty::Str | Ty::Checked(_)) => {
                Some(format!("String::from({:?})", string_literal(text)?))
            }
            ("integer" | "unary_operator", Ty::Int) => Some(format!("{}i64", number(text)?)),
            ("true", Ty::Bool) => Some("true".into()),
            ("false", Ty::Bool) => Some("false".into()),
            ("list", Ty::List(_)) if children(node).is_empty() => Some("Vec::new()".into()),
            ("dictionary", Ty::Dict(_)) if children(node).is_empty() => {
                Some("Default::default()".into())
            }
            ("attribute", Ty::Enum(class)) => {
                let (of, member) = text.rsplit_once('.')?;
                let m = self.found.get(class)?;
                let known = m.members.iter().any(|(n, _)| n == member);
                (known && of == index.classes[*class].name)
                    .then(|| format!("crate::py_models::{}::{}", m.name, ident(member)))
            }
            ("identifier" | "attribute", _) => {
                let (at, value) = index.constant(scope, node)?;
                (value.kind() != "identifier" && value.kind() != "attribute")
                    .then(|| self.literal(at, value, ty))?
            }
            _ => None,
        }
    }

    pub fn rust(&self, ty: &Ty, utc_z: bool) -> String {
        match ty {
            Ty::Str | Ty::Checked(_) => "String".into(),
            Ty::Int => "i64".into(),
            Ty::Float => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::Date => "chrono::NaiveDate".into(),
            Ty::DateTime if utc_z => "crate::conv_py::UtcZ".into(),
            Ty::DateTime => "crate::conv_py::DateTime".into(),
            Ty::Uuid => "uuid::Uuid".into(),
            Ty::List(of) => format!("Vec<{}>", self.rust(of, utc_z)),
            Ty::Dict(of) => format!(
                "std::collections::BTreeMap<String, {}>",
                self.rust(of, utc_z)
            ),
            Ty::Optional(of) => format!("Option<{}>", self.rust(of, utc_z)),
            Ty::Model(class, args) => {
                let name = format!("crate::py_models::{}", self.found[class].name);
                if args.is_empty() {
                    return name;
                }
                let args: Vec<String> = args.iter().map(|a| self.rust(a, utc_z)).collect();
                format!("{name}<{}>", args.join(", "))
            }
            Ty::Enum(class) => format!("crate::py_models::{}", self.found[class].name),
            Ty::Param(name) => name.clone(),
        }
    }

    /// Whether a Rust type can be written for it.
    pub fn written(&self, ty: &Ty) -> bool {
        match ty {
            Ty::List(of) | Ty::Dict(of) | Ty::Optional(of) => self.written(of),
            Ty::Model(class, args) => {
                let found = self.found.get(class);
                found.is_some_and(|m| m.refused.is_none()) && args.iter().all(|a| self.written(a))
            }
            Ty::Enum(class) => self.found.get(class).is_some_and(|m| m.refused.is_none()),
            _ => true,
        }
    }

    /// `src/py_models.rs`.
    pub fn file(&self) -> String {
        let mut out = String::from("//! The pydantic models and string enums of the project.\n");
        for (class, m) in &self.found {
            let c = &self.index.classes[*class];
            let at = format!("{}:{}", self.index.modules[c.module].file.path, c.line);
            let held = m.fields.iter().all(|f| self.written(&f.ty));
            if let Some(why) = &m.refused {
                out.push_str(&format!(
                    "\n// {} ({at}) is not written: {}\n",
                    m.name,
                    one(why)
                ));
                continue;
            }
            if !held {
                out.push_str(&format!(
                    "\n// {} ({at}) is not written: a part is not\n",
                    m.name
                ));
                continue;
            }
            out.push_str(&format!("\n/// {at}\n"));
            if !m.members.is_empty() {
                self.enum_text(m, &mut out);
            } else {
                self.struct_text(m, &mut out);
            }
        }
        out
    }

    fn enum_text(&self, m: &Model, out: &mut String) {
        let name = &m.name;
        out.push_str(&format!(
            "#[derive(Debug, Clone, PartialEq, serde::Serialize)]\npub enum {name} {{\n"
        ));
        for (variant, value) in &m.members {
            out.push_str(&format!(
                "    #[serde(rename = {value:?})]\n    {},\n",
                ident(variant)
            ));
        }
        out.push_str("}\n");
        if m.unsure_in.is_some() {
            return;
        }
        out.push_str(&format!(
            "\nimpl crate::conv_py::FromJson for {name} {{\n    fn from_json(value: &serde_json::Value, errors: &mut crate::conv_py::Errors) -> Option<Self> {{\n        match value.as_str() {{\n"
        ));
        for (variant, value) in &m.members {
            out.push_str(&format!(
                "            Some({value:?}) => Some(Self::{}),\n",
                ident(variant)
            ));
        }
        let members: Vec<String> = m.members.iter().map(|(_, v)| format!("{v:?}")).collect();
        out.push_str(&format!(
            "            _ => {{\n                crate::conv_py::not_a_member(errors, &[{}]);\n                None\n            }}\n        }}\n    }}\n}}\n",
            members.join(", ")
        ));
    }

    fn struct_text(&self, m: &Model, out: &mut String) {
        let name = &m.name;
        let generics = if m.params.is_empty() {
            String::new()
        } else {
            format!("<{}>", m.params.join(", "))
        };
        out.push_str(&format!(
            "#[derive(Debug, Clone, serde::Serialize)]\npub struct {name}{generics} {{\n"
        ));
        for f in &m.fields {
            if f.alias != f.name {
                out.push_str(&format!("    #[serde(rename = {:?})]\n", f.alias));
            }
            out.push_str(&format!(
                "    pub {}: {},\n",
                ident(&f.name),
                self.rust(&f.ty, m.utc_z)
            ));
        }
        out.push_str("}\n");
        if m.unsure_in.is_some() {
            return;
        }
        let bounds: Vec<String> = m
            .params
            .iter()
            .map(|p| format!("{p}: crate::conv_py::FromJson"))
            .collect();
        let bounds = if bounds.is_empty() {
            String::new()
        } else {
            format!("<{}>", bounds.join(", "))
        };
        out.push_str(&format!(
            "\nimpl{bounds} crate::conv_py::FromJson for {name}{generics} {{\n    fn from_json(value: &serde_json::Value, errors: &mut crate::conv_py::Errors) -> Option<Self> {{\n        let Some(object) = value.as_object() else {{\n            errors.add(\"value is not a valid dict\", \"type_error.dict\", None);\n            return None;\n        }};\n        let before = errors.found.len();\n"
        ));
        for (i, f) in m.fields.iter().enumerate() {
            let alias = format!("{:?}", f.alias);
            let found = if m.by_name && f.alias != f.name {
                format!("object.get({alias}).or_else(|| object.get({:?}))", f.name)
            } else {
                format!("object.get({alias})")
            };
            let absent = match &f.default {
                Some(default) => format!("Some({default})"),
                None => format!(
                    "{{\n                errors.at({alias}, |e| e.missing());\n                None\n            }}"
                ),
            };
            out.push_str(&format!(
                "        let v{i}: Option<{}> = match {found} {{\n            Some(v) => errors.at({alias}, |errors| {{\n                let read = crate::conv_py::FromJson::from_json(v, errors);\n{}                read\n            }}),\n            None => {absent},\n        }};\n",
                self.rust(&f.ty, m.utc_z),
                checks(&f.ty, &f.limits, "                "),
            ));
        }
        out.push_str("        if errors.found.len() != before {\n            return None;\n        }\n        Some(Self {\n");
        for (i, f) in m.fields.iter().enumerate() {
            out.push_str(&format!("            {}: v{i}?,\n", ident(&f.name)));
        }
        out.push_str("        })\n    }\n}\n");
    }
}

/// The limits of a value just read into `read`.
pub(super) fn checks(ty: &Ty, limits: &[(&'static str, String)], pad: &str) -> String {
    if limits.is_empty() {
        return String::new();
    }
    let optional = matches!(ty, Ty::Optional(_));
    let held = if optional {
        "if let Some(Some(n)) = &read {"
    } else {
        "if let Some(n) = &read {"
    };
    let mut out = format!("{pad}{held}\n");
    for (name, limit) in limits {
        let line = match *name {
            "min_length" => {
                format!("crate::conv_py::length_limit(errors, n, Some({limit}), None);")
            }
            "max_length" => {
                format!("crate::conv_py::length_limit(errors, n, None, Some({limit}));")
            }
            _ => {
                let op = match *name {
                    "ge" => ">=",
                    "gt" => ">",
                    "le" => "<=",
                    _ => "<",
                };
                format!(
                    "crate::conv_py::number_limit(errors, *n {op} {limit}, {name:?}, serde_json::json!({limit}));"
                )
            }
        };
        out.push_str(&format!("{pad}    {line}\n"));
    }
    out.push_str(&format!("{pad}}}\n"));
    out
}

pub(super) fn limit_name(key: &str) -> &'static str {
    match key {
        "ge" => "ge",
        "gt" => "gt",
        "le" => "le",
        "lt" => "lt",
        "min_length" => "min_length",
        _ => "max_length",
    }
}

pub(super) fn plain_of(ty: &Ty) -> &Ty {
    match ty {
        Ty::Optional(of) => of,
        other => other,
    }
}

pub(in crate::python) fn optional(ty: Ty) -> Ty {
    match ty {
        Ty::Optional(_) => ty,
        other => Ty::Optional(Box::new(other)),
    }
}

/// Whether `node` calls something of this name that is not the project's own.
pub(in crate::python) fn is_call_to(
    index: &Index<'_>,
    scope: usize,
    node: Node<'_>,
    name: &str,
) -> bool {
    let node = bare(node);
    node.kind() == "call"
        && node.child_by_field_name("function").is_some_and(|f| {
            let written = index.source(scope, f);
            written.rsplit('.').next() == Some(name)
        })
}

/// `word.capitalize()` of all parts but the first.
fn camel_case(name: &str) -> String {
    name.split('_')
        .enumerate()
        .map(|(i, word)| {
            if i == 0 {
                return word.to_owned();
            }
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
                }
                None => String::new(),
            }
        })
        .collect()
}

/// A reason on one comment line.
pub(super) fn one(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
