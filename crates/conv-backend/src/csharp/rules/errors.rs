//! The error handling middleware of the project (rule book 2.13d): an
//! exception type to a status and a body. The class is read whole against one
//! shape; anything else in it and it is not converted.

use std::collections::BTreeMap;

use conv_core::model::{OutputFile, Part, Project as Sources};
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::behaviours::{Read, canon, child, head, named_children, walk};
use crate::csharp::syntax;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Handler {
    /// The name of the middleware class.
    pub(in crate::csharp) class: String,
    pub(super) cases: Vec<Case>,
}

/// What one section of the `switch` answers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) enum Case {
    /// An exception of the project that keeps a status and the errors to send.
    Kept { exception: String },
    /// `ValidationException`: the failures grouped by field.
    Validation {
        status: u16,
        camel: bool,
        distinct: bool,
    },
    /// Everything else: 500 and this text.
    Other { text: String },
}

/// The last layer of the generated router.
const LAYER: &str = "        .layer(axum::middleware::from_fn(crate::conv_runtime::catch_panic))\n";

/// Put the handler around the router: it sees every error the routes answer.
pub(super) fn wrap(router: &mut OutputFile, handler: &Handler) {
    let around = format!("{LAYER}        .layer(axum::middleware::map_response(conv_on_error))\n");
    let mut wrapped = false;
    for part in &mut router.parts {
        if part.text.contains(LAYER) {
            part.text = part.text.replace(LAYER, &around);
            wrapped = true;
        }
    }
    if wrapped {
        router.parts.push(Part::fixed(function(handler)));
    }
}

fn function(handler: &Handler) -> String {
    let mut arms = String::new();
    for case in &handler.cases {
        arms.push_str(&match case {
            Case::Kept { exception } => format!(
                "        {exception:?} => {{\n            let errors = thrown.value.as_deref().map_or_else(|| String::from(\"null\"), ToString::to_string);\n            crate::conv_runtime::error_body(thrown.status, errors)\n        }}\n"
            ),
            Case::Validation { status, camel, distinct } => {
                let field = if *camel {
                    "crate::conv_runtime::camel_field"
                } else {
                    "str::to_string"
                };
                format!(
                    "        \"ValidationException\" => match thrown.value.as_deref().and_then(|v| crate::conv_runtime::grouped(v, {field}, {distinct})) {{\n            Some(errors) => crate::conv_runtime::error_body(axum::http::StatusCode::from_u16({status}).unwrap_or(thrown.status), errors),\n            None => crate::conv_runtime::problem(axum::http::StatusCode::NOT_IMPLEMENTED),\n        }},\n"
                )
            }
            Case::Other { text } => format!(
                "        _ => crate::conv_runtime::error_body(axum::http::StatusCode::INTERNAL_SERVER_ERROR, serde_json::Value::from({text:?}).to_string()),\n"
            ),
        });
    }
    format!(
        "\n// The error handler of the original ({}). What is not converted and what\n// is no exception there stays as it is.\nasync fn conv_on_error(response: axum::response::Response) -> axum::response::Response {{\n    use crate::conv_runtime::Thrown;\n    let Some(thrown) = response.extensions().get::<Thrown>().cloned() else {{\n        return response;\n    }};\n    if thrown.kind.starts_with(\"BE-\") || thrown.kind == \"Binding\" {{\n        return response;\n    }}\n    match thrown.kind {{\n{arms}    }}\n}}\n",
        handler.class
    )
}

/// The class of this name, if it is an error handler of the known shape.
pub(super) fn handler(project: &Sources, name: &str) -> Option<Handler> {
    let mut reads = Vec::new();
    for file in &project.files {
        let path = file.path.to_ascii_lowercase();
        // A resource file could give a text of the localizer another meaning.
        if [".resx", ".resources", ".restext", ".po"]
            .iter()
            .any(|e| path.ends_with(e))
        {
            return None;
        }
        if !path.ends_with(".cs") {
            continue;
        }
        let text = file.text.trim_start_matches('\u{feff}');
        reads.push(Read {
            path: &file.path,
            text,
            tree: syntax::parse(text)?,
        });
    }
    let unread = project.skipped.iter().any(|s| {
        let path = s.path.to_ascii_lowercase();
        path.ends_with(".resx") || path.ends_with(".resources")
    });
    if unread {
        return None;
    }
    let mut types: BTreeMap<&str, Vec<(usize, Node<'_>)>> = BTreeMap::new();
    for (at, file) in reads.iter().enumerate() {
        for node in walk(file.tree.root_node()) {
            if matches!(
                node.kind(),
                "class_declaration"
                    | "record_declaration"
                    | "struct_declaration"
                    | "interface_declaration"
            ) {
                types
                    .entry(bare(file.field(node, "name")))
                    .or_default()
                    .push((at, node));
            }
        }
    }
    // A name of the library that the project declares means the project's.
    if [
        "JsonSerializer",
        "ValidationException",
        "StatusCodes",
        "HttpStatusCode",
        "HttpContext",
        "IStringLocalizer",
        "ILogger",
        "RequestDelegate",
        "Task",
    ]
    .iter()
    .any(|n| types.contains_key(n))
    {
        return None;
    }
    let [(at, class)] = types.get(name)?.as_slice() else {
        return None;
    };
    Reader {
        files: &reads,
        types: &types,
    }
    .class(&reads[*at], *class, name)
}

struct Reader<'a, 't> {
    files: &'a [Read<'a>],
    types: &'a BTreeMap<&'a str, Vec<(usize, Node<'t>)>>,
}

/// `@name` is `name`.
fn bare(written: &str) -> &str {
    written.trim_start_matches('@')
}

/// The node's tokens equal the expected C#, with the given names replaced.
fn same(file: &Read<'_>, node: Node<'_>, expected: &str) -> bool {
    let text = format!("class C {{ void H() {{ {expected} }} }}");
    let Some(tree) = syntax::parse(&text) else {
        return false;
    };
    let Some(block) = walk(tree.root_node())
        .into_iter()
        .find(|n| n.kind() == "block")
    else {
        return false;
    };
    let wanted: Vec<String> = named_children(block)
        .into_iter()
        .map(|n| tokens(&text, n))
        .collect();
    tokens(file.text, node) == wanted.join("")
}

fn tokens(text: &str, node: Node<'_>) -> String {
    canon(text, node, &BTreeMap::new())
}

/// `name` of a type and a name, for each parameter.
fn parameters<'a>(file: &Read<'a>, list: Node<'_>) -> Vec<(String, &'a str)> {
    named_children(list)
        .into_iter()
        .map(|p| (file.tight_field(p, "type"), file.field(p, "name")))
        .collect()
}

impl<'a, 't> Reader<'a, 't> {
    fn class(&self, file: &Read<'a>, class: Node<'t>, name: &str) -> Option<Handler> {
        if class.has_error() {
            return None;
        }
        let mut primary = None;
        let mut body = None;
        for part in named_children(class) {
            match part.kind() {
                "modifier" => {
                    if !matches!(file.text(part), "public" | "internal" | "sealed") {
                        return None;
                    }
                }
                "identifier" => {}
                "parameter_list" => primary = Some(part),
                "declaration_list" => body = Some(part),
                _ => return None,
            }
        }
        let injected = parameters(file, primary?);
        let named = |wanted: &str| injected.iter().find(|(t, _)| t == wanted).map(|(_, n)| *n);
        let next = named("RequestDelegate")?;
        let logger = named(&format!("ILogger<{name}>"));
        let localizer = named(&format!("IStringLocalizer<{name}>"));
        if injected.len() != 1 + usize::from(logger.is_some()) + usize::from(localizer.is_some()) {
            return None;
        }
        let mut methods = BTreeMap::new();
        let mut logs = Vec::new();
        for member in named_children(body?) {
            match member.kind() {
                "method_declaration" => {
                    if child(member, "attribute_list").is_some()
                        || methods.insert(file.field(member, "name"), member).is_some()
                    {
                        return None;
                    }
                }
                // A delegate that only writes to the log.
                "field_declaration" => {
                    let written = file.tight(member);
                    let start = written.strip_prefix("private static readonly Action<")?;
                    let (_, rest) = start.split_once('=')?;
                    if !rest.starts_with("LoggerMessage.Define") {
                        return None;
                    }
                    let declarator = walk(member)
                        .into_iter()
                        .find(|n| n.kind() == "variable_declarator")?;
                    logs.push(file.field(declarator, "name"));
                }
                _ => return None,
            }
        }
        let invoke = methods
            .remove("Invoke")
            .or_else(|| methods.remove("InvokeAsync"))?;
        let [(ty, context)] = parameters(file, invoke.child_by_field_name("parameters")?)
            .as_slice()
            .to_owned()
            .try_into()
            .ok()?;
        if ty != "HttpContext" || file.tight_field(invoke, "returns") != "Task" {
            return None;
        }
        // `try { await next(context); } catch (Exception ex) { await H(..); }`.
        let block = invoke.child_by_field_name("body")?;
        let [tried] = named_children(block)
            .as_slice()
            .to_owned()
            .try_into()
            .ok()?;
        let tried: Node<'_> = tried;
        let [inside, caught] = named_children(tried)
            .as_slice()
            .to_owned()
            .try_into()
            .ok()?;
        let caught: Node<'_> = caught;
        if tried.kind() != "try_statement" || caught.kind() != "catch_clause" {
            return None;
        }
        if !same(file, inside, &format!("{{ await {next}({context}); }}")) {
            return None;
        }
        let [declared, handled] = named_children(caught)
            .as_slice()
            .to_owned()
            .try_into()
            .ok()?;
        let declared: Node<'_> = declared;
        let exception = file.field(declared, "name");
        if file.tight_field(declared, "type") != "Exception" || exception.is_empty() {
            return None;
        }
        let [statement] = named_children(handled)
            .as_slice()
            .to_owned()
            .try_into()
            .ok()?;
        let statement: Node<'_> = statement;
        let call = walk(statement)
            .into_iter()
            .find(|n| n.kind() == "invocation_expression")?;
        let method = file.field(call, "function");
        let passed: Vec<String> = named_children(call.child_by_field_name("arguments")?)
            .into_iter()
            .map(|a| file.tight(a))
            .collect();
        if !same(
            file,
            statement,
            &format!("await {method}({});", passed.join(", ")),
        ) || passed.first().map(String::as_str) != Some(context)
            || passed.get(1).map(String::as_str) != Some(exception)
        {
            return None;
        }
        let handle = methods.remove(method)?;
        // What is passed on keeps its name, so that it means the same there.
        let taken = parameters(file, handle.child_by_field_name("parameters")?);
        if taken.len() != passed.len()
            || taken[0] != ("HttpContext".into(), context)
            || taken[1].0 != "Exception"
        {
            return None;
        }
        for ((ty, name_there), given) in taken.iter().zip(&passed).skip(2) {
            let wanted = if Some(*name_there) == logger {
                format!("ILogger<{name}>")
            } else if Some(*name_there) == localizer {
                format!("IStringLocalizer<{name}>")
            } else {
                return None;
            };
            if given != name_there || *ty != wanted {
                return None;
            }
        }
        if !file.tight(handle).starts_with("private static async Task") {
            return None;
        }
        let names = Names {
            context,
            exception: taken[1].1,
            logger: taken
                .iter()
                .any(|(_, n)| Some(*n) == logger)
                .then_some(logger)?,
            localizer: taken
                .iter()
                .any(|(_, n)| Some(*n) == localizer)
                .then_some(localizer)?,
            logs,
        };
        let block = handle.child_by_field_name("body")?;
        let [result, switch, kind, written] = named_children(block)
            .as_slice()
            .to_owned()
            .try_into()
            .ok()?;
        let (switch, result): (Node<'_>, Node<'_>) = (switch, result);
        let answer = walk(result)
            .into_iter()
            .find(|n| n.kind() == "variable_declarator")
            .map(|n| file.field(n, "name"))?;
        if !(same(file, result, &format!("string? {answer};"))
            || same(file, result, &format!("string {answer};")))
            || !same(
                file,
                kind,
                &format!("{context}.Response.ContentType = \"application/json\";"),
            )
            || !same(
                file,
                written,
                &format!("await {context}.Response.WriteAsync({answer});"),
            )
            || switch.kind() != "switch_statement"
            || file.tight_field(switch, "value").trim_matches(['(', ')']) != names.exception
        {
            return None;
        }
        let mut cases = Vec::new();
        for section in named_children(switch.child_by_field_name("body")?) {
            cases.push(self.section(file, section, &names, answer, &mut methods)?);
        }
        // Every method is one that was read; the last section takes the rest.
        let rest = matches!(cases.last(), Some(Case::Other { .. }));
        let others = cases
            .iter()
            .filter(|c| matches!(c, Case::Other { .. }))
            .count();
        (methods.is_empty() && rest && others == 1).then(|| Handler {
            class: name.to_owned(),
            cases,
        })
    }

    fn section<'n>(
        &self,
        file: &Read<'a>,
        section: Node<'n>,
        names: &Names<'_>,
        answer: &str,
        methods: &mut BTreeMap<&'a str, Node<'n>>,
    ) -> Option<Case> {
        let parts = named_children(section);
        let first = *parts.first()?;
        let default = !first.kind().ends_with("pattern");
        let (pattern, statements) = if default {
            (None, parts.as_slice())
        } else {
            (Some(first), &parts[1..])
        };
        let label = file.tight(section);
        if default && !label.starts_with("default:") {
            return None;
        }
        let context = names.context;
        let status = statements.first()?;
        let last = statements.last()?;
        if !same(file, *last, "break;") {
            return None;
        }
        let sets = |value: &str| {
            same(
                file,
                *status,
                &format!("{context}.Response.StatusCode = {value};"),
            )
        };
        let Some(pattern) = pattern else {
            if !(sets("(int)HttpStatusCode.InternalServerError")
                || sets("StatusCodes.Status500InternalServerError"))
            {
                return None;
            }
            let (answered, logged) = match statements {
                [_, answered, _] => (*answered, None),
                [_, logged, answered, _] => (*answered, Some(*logged)),
                _ => return None,
            };
            if let Some(logged) = logged {
                let line = file.tight(logged);
                let logger = names.logger?;
                let delegate = names
                    .logs
                    .iter()
                    .any(|l| line.starts_with(&format!("{l}({logger},\"")));
                let direct = line.starts_with(&format!("{logger}.Log"));
                let ends = line.ends_with(&format!(",{});", names.exception));
                let calls = walk(logged)
                    .into_iter()
                    .filter(|n| n.kind() == "invocation_expression")
                    .count();
                let simple = calls == 1 && logged.kind() == "expression_statement";
                if !simple || !(delegate && ends || direct) {
                    return None;
                }
            }
            return self.other(file, answered, names, answer);
        };
        let [_, answered, _] = statements else {
            return None;
        };
        let pattern = file.text(pattern);
        let mut words = pattern.split_whitespace();
        let (ty, bound) = (words.next()?, words.next()?);
        if words.next().is_some() {
            return None;
        }
        let serialize = |value: &str| {
            same(
                file,
                *answered,
                &format!("{answer} = JsonSerializer.Serialize(new {{ errors = {value} }});"),
            ) || same(
                file,
                *answered,
                &format!("{answer} = JsonSerializer.Serialize(new {{ errors = {value}, }});"),
            )
        };
        if matches!(
            ty,
            "ValidationException" | "FluentValidation.ValidationException"
        ) {
            let code = file.tight(*status);
            let code: u16 = code
                .strip_prefix(&format!("{context}.Response.StatusCode=StatusCodes.Status"))?
                .get(..3)?
                .parse()
                .ok()?;
            let full = match code {
                400 => "StatusCodes.Status400BadRequest",
                422 => "StatusCodes.Status422UnprocessableEntity",
                _ => return None,
            };
            if !sets(full) {
                return None;
            }
            // The method that turns a property path into a field name.
            let line = file.tight(*answered);
            let after = line.split_once(".GroupBy(e=>")?.1;
            let key = after.split_once("e.PropertyName")?.0;
            let (camel, key) = if key.is_empty() {
                (false, "e.PropertyName".to_owned())
            } else {
                let method = key.strip_suffix('(')?;
                let declared = methods.remove(method)?;
                if !field_name(file, declared) {
                    return None;
                }
                (true, format!("{method}(e.PropertyName)"))
            };
            for distinct in [true, false] {
                let once = if distinct { ".Distinct()" } else { "" };
                let value = format!(
                    "{bound}.Errors.GroupBy(e => {key}).ToDictionary(g => g.Key, g => g.Select(e => e.ErrorMessage){once}.ToArray())"
                );
                if serialize(&value) {
                    return Some(Case::Validation {
                        status: code,
                        camel,
                        distinct,
                    });
                }
            }
            return None;
        }
        let [status_name, value_name] = self.kept(ty)?;
        (sets(&format!("(int){bound}.{status_name}"))
            && serialize(&format!("{bound}.{value_name}")))
        .then(|| Case::Kept {
            exception: ty.to_owned(),
        })
    }

    /// `errors = localizer[Constant].Value` or `errors = "text"`.
    fn other(
        &self,
        file: &Read<'a>,
        answered: Node<'_>,
        names: &Names<'_>,
        answer: &str,
    ) -> Option<Case> {
        let line = file.tight(answered);
        let value = line
            .strip_prefix(&format!("{answer}=JsonSerializer.Serialize(new{{errors="))?
            .strip_suffix("});")?
            .trim_end_matches(',');
        let (written, text) = match names.localizer {
            Some(localizer) if value.starts_with(localizer) => {
                let constant = value
                    .strip_prefix(localizer)?
                    .strip_prefix('[')?
                    .strip_suffix("].Value")?;
                // With no resource file the localizer gives back the key.
                (
                    format!("{localizer}[{constant}].Value"),
                    self.constant(constant)?,
                )
            }
            _ => {
                let text = value.strip_prefix('"')?.strip_suffix('"')?;
                (value.to_owned(), text.to_owned())
            }
        };
        if text.contains(['"', '\\', '{']) {
            return None;
        }
        same(
            file,
            answered,
            &format!("{answer} = JsonSerializer.Serialize(new {{ errors = {written} }});"),
        )
        .then_some(Case::Other { text })
    }

    /// The text of `Class.NAME`: a literal, or `nameof` of itself.
    fn constant(&self, written: &str) -> Option<String> {
        let (class, name) = written.split_once('.')?;
        let [(at, node)] = self.types.get(class)?.as_slice() else {
            return None;
        };
        let file = &self.files[*at];
        let declarator = walk(*node)
            .into_iter()
            .find(|n| n.kind() == "variable_declarator" && file.field(*n, "name") == name)?;
        let field = declarator.parent()?.parent()?;
        let constant = named_children(field)
            .into_iter()
            .any(|c| c.kind() == "modifier" && file.text(c) == "const");
        let kind = child(field, "variable_declaration")?;
        if !constant || file.tight_field(kind, "type") != "string" {
            return None;
        }
        let given = *named_children(declarator).get(1)?;
        let value = file.text(given);
        if file.tight(given) == format!("nameof({name})") {
            return Some(name.to_owned());
        }
        value
            .strip_prefix('"')?
            .strip_suffix('"')
            .filter(|v| !v.contains(['"', '\\']))
            .map(str::to_owned)
    }

    /// The names of the status and the value a project exception keeps, when
    /// it is made through its primary constructor `(HttpStatusCode, object?)`
    /// and has no class derived from it.
    fn kept(&self, name: &str) -> Option<[String; 2]> {
        let [(at, class)] = self.types.get(name)?.as_slice() else {
            return None;
        };
        let file = &self.files[*at];
        let derived = self.types.values().flatten().any(|(at, node)| {
            child(*node, "base_list").is_some_and(|b| {
                named_children(b)
                    .into_iter()
                    .any(|base| bare(head(self.files[*at].text(base))) == name)
            })
        });
        if derived {
            return None;
        }
        let [(status, code), (object, errors)] = parameters(file, child(*class, "parameter_list")?)
            .as_slice()
            .to_owned()
            .try_into()
            .ok()?;
        if status != "HttpStatusCode" || object.trim_end_matches('?') != "object" {
            return None;
        }
        let body = class.child_by_field_name("body")?;
        let started = |parameter: &str| {
            let mut found = named_children(body)
                .into_iter()
                .filter(|m| m.kind() == "property_declaration")
                .filter(|m| file.tight(*m).ends_with(&format!("{{get;}}={parameter};")))
                .map(|m| file.field(m, "name").to_owned());
            let one = found.next()?;
            found.next().is_none().then_some(one)
        };
        Some([started(code)?, started(errors)?])
    }
}

struct Names<'a> {
    context: &'a str,
    exception: &'a str,
    logger: Option<&'a str>,
    localizer: Option<&'a str>,
    logs: Vec<&'a str>,
}

/// `name.Split('.')[^1]` with its first letter in lower case.
fn field_name(file: &Read<'_>, method: Node<'_>) -> bool {
    let Some(list) = method.child_by_field_name("parameters") else {
        return false;
    };
    let [(ty, path)] = match <[(String, &str); 1]>::try_from(parameters(file, list)) {
        Ok(one) => one,
        Err(_) => return false,
    };
    let Some(body) = method.child_by_field_name("body") else {
        return false;
    };
    let head = file.tight(method);
    let local = walk(body)
        .into_iter()
        .find(|n| n.kind() == "variable_declarator")
        .map(|n| file.field(n, "name"));
    let Some(local) = local else {
        return false;
    };
    let wanted = format!(
        "{{ var {local} = {path}.Split('.')[^1]; return {local}.Length == 0 ? {local} : char.ToLowerInvariant({local}[0]) + {local}[1..]; }}"
    );
    ty == "string" && head.starts_with("private static string") && same(file, body, &wanted)
}
