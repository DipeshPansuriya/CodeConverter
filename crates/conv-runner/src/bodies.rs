//! What a request body looks like, read from the old app's controllers, for an
//! app without an OpenAPI document. The graph holds no request types, so the C#
//! source is parsed here. Only what is certain is used: a controller action
//! whose parameters are all understood, and a body type declared once in the
//! source with fields of known types. Anything else gives the reason instead.
//! Every value is made up.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};
use tree_sitter::{Node, Parser, Tree};

const MOST_FILES: usize = 5_000;
const LARGEST: u64 = 512 * 1024;
const MOST_TOTAL: u64 = 32 * 1024 * 1024;
const DEEPEST: u8 = 4;
const MOST_FIELDS: usize = 40;
const MOST_NAME: usize = 80;
/// Values in one body: 40 fields in 40 fields would be millions.
const MOST_VALUES: usize = 500;

/// One action of a controller.
pub(crate) struct Action {
    pub method: String,
    pub path: String,
    /// `Ok(None)`: it takes no body.
    pub body: Result<Option<Bodies>, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bodies {
    pub good: Value,
    /// The good one without a required field, and which.
    pub missing: Option<(String, Value)>,
    /// The good one with one field of the wrong type, and which.
    pub wrong: Option<(String, Value)>,
}

struct File {
    text: String,
    tree: Tree,
}

/// A class, record, struct or enum of the source.
struct Declared<'a> {
    /// With the types around it: `Create.Command`.
    name: String,
    node: Node<'a>,
    text: &'a str,
}

fn read(source: &Path) -> Vec<File> {
    let mut parser = Parser::new();
    let mut files = Vec::new();
    if parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_err()
    {
        return files;
    }
    let mut folders = vec![source.to_path_buf()];
    let mut total = 0;
    while let Some(folder) = folders.pop() {
        let mut entries: Vec<_> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            // `file_type` does not follow a link.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() && !["bin", "obj", ".git", "node_modules"].contains(&name.as_str()) {
                folders.push(entry.path());
            } else if kind.is_file() && name.ends_with(".cs") {
                let size = entry.metadata().map_or(u64::MAX, |m| m.len());
                if size > LARGEST || total + size > MOST_TOTAL || files.len() >= MOST_FILES {
                    continue;
                }
                total += size;
                if let Ok(text) = fs::read_to_string(entry.path())
                    && let Some(tree) = parser.parse(&text, None)
                {
                    files.push(File { text, tree });
                }
            }
        }
    }
    files
}

/// Every node below `top`, without recursion.
fn all<'a>(top: Node<'a>) -> Vec<Node<'a>> {
    let mut found = vec![top];
    let mut at = 0;
    while at < found.len() {
        let node = found[at];
        let mut cursor = node.walk();
        found.extend(node.named_children(&mut cursor));
        at += 1;
    }
    found
}

fn children<'a>(node: Node<'a>, kind: &str) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| c.kind() == kind)
        .collect()
}

fn said<'a>(node: Node<'_>, text: &'a str) -> &'a str {
    &text[node.byte_range()]
}

fn field<'a>(node: Node<'_>, name: &str, text: &'a str) -> &'a str {
    node.child_by_field_name(name).map_or("", |n| said(n, text))
}

/// The attributes of a declaration: name and first string argument.
fn attributes(node: Node<'_>, text: &str) -> Vec<(String, Option<String>)> {
    children(node, "attribute_list")
        .into_iter()
        .flat_map(|list| children(list, "attribute"))
        .map(|a| {
            let name = field(a, "name", text);
            let name = name.rsplit('.').next().unwrap_or(name);
            let value = said(a, text).split('"').nth(1).map(str::to_string);
            (name.trim_end_matches("Attribute").to_string(), value)
        })
        .collect()
}

fn bases<'a>(node: Node<'_>, text: &'a str) -> Vec<&'a str> {
    children(node, "base_list")
        .into_iter()
        .flat_map(|list| {
            let mut cursor = list.walk();
            list.named_children(&mut cursor)
                .map(|b| said(b, text))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn declared(files: &[File]) -> Vec<Declared<'_>> {
    const KINDS: [&str; 4] = [
        "class_declaration",
        "record_declaration",
        "struct_declaration",
        "enum_declaration",
    ];
    let mut found = Vec::new();
    for file in files {
        for node in all(file.tree.root_node()) {
            if !KINDS.contains(&node.kind()) {
                continue;
            }
            let mut name = field(node, "name", &file.text).to_string();
            let mut up = node.parent();
            while let Some(around) = up {
                if KINDS.contains(&around.kind()) {
                    name = format!("{}.{name}", field(around, "name", &file.text));
                }
                up = around.parent();
            }
            found.push(Declared {
                name,
                node,
                text: &file.text,
            });
        }
    }
    found
}

/// The one type written as `name` from inside `from`: the nearest first.
fn find<'t, 'a>(types: &'t [Declared<'a>], from: &str, name: &str) -> Option<&'t Declared<'a>> {
    let mut around = from;
    while !around.is_empty() {
        let full = format!("{around}.{name}");
        let mut near = types.iter().filter(|t| t.name == full);
        if let Some(one) = near.next() {
            return near.next().is_none().then_some(one);
        }
        around = around.rsplit_once('.').map_or("", |a| a.0);
    }
    let tail = format!(".{name}");
    let mut found = types
        .iter()
        .filter(|t| t.name == name || t.name.ends_with(&tail));
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

/// A value of a type that is not declared in the source.
fn simple(written: &str) -> Option<Value> {
    Some(match written.strip_prefix("System.").unwrap_or(written) {
        "string" | "String" => json!("made-up"),
        "int" | "long" | "short" | "byte" | "Int32" | "Int64" => json!(1),
        "decimal" | "double" | "float" => json!(1.5),
        "bool" => json!(true),
        "Guid" => json!("00000000-0000-4000-8000-000000000001"),
        "DateTime" | "DateTimeOffset" => json!("2001-02-03T04:05:06Z"),
        "DateOnly" => json!("2001-02-03"),
        _ => return None,
    })
}

/// The item type of a list.
fn item(written: &str) -> Option<&str> {
    if let Some(of) = written.strip_suffix("[]") {
        return Some(of);
    }
    let (list, of) = written.split_once('<')?;
    [
        "List",
        "IList",
        "IReadOnlyList",
        "IEnumerable",
        "ICollection",
        "IReadOnlyCollection",
    ]
    .contains(&list)
    .then(|| of.strip_suffix('>'))?
}

/// One property of a body as it is sent.
struct Property {
    name: String,
    written: String,
    required: bool,
}

fn properties(of: &Declared<'_>) -> Result<Vec<Property>, String> {
    let (node, text) = (of.node, of.text);
    let not = |why: &str| Err(format!("`{}` {why}", of.name));
    if bases(node, text).iter().any(|b| {
        let mut letters = b.chars();
        !(letters.next() == Some('I') && letters.next().is_some_and(char::is_uppercase))
    }) {
        return not("has a base class");
    }
    if attributes(node, text)
        .iter()
        .any(|a| a.0.starts_with("Json"))
    {
        return not("is written in a way of its own");
    }
    let mut found = Vec::new();
    let mut add = |at: Node<'_>, required: bool| -> Result<(), String> {
        let marks = attributes(at, text);
        if marks.iter().any(|a| a.0 == "JsonIgnore") {
            return Ok(());
        }
        if marks.iter().any(|a| a.0 == "JsonConverter") {
            return Err(format!("`{}` has a converter of its own", of.name));
        }
        let written = field(at, "type", text).replace(' ', "");
        let name = field(at, "name", text);
        let renamed = marks
            .iter()
            .find(|a| a.0 == "JsonPropertyName")
            .and_then(|a| a.1.clone());
        let name = renamed.unwrap_or_else(|| {
            let mut letters = name.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_lowercase().chain(letters).collect()
            })
        });
        if name.is_empty() || name.len() > MOST_NAME || found.len() >= MOST_FIELDS {
            return Err(format!("`{}` is too large", of.name));
        }
        found.push(Property {
            required: required || marks.iter().any(|a| a.0 == "Required"),
            name,
            written,
        });
        Ok(())
    };
    // A positional record.
    for list in children(node, "parameter_list") {
        for one in children(list, "parameter") {
            let open = field(one, "type", text).ends_with('?') || said(one, text).contains('=');
            add(one, !open)?;
        }
    }
    for list in children(node, "declaration_list") {
        for one in children(list, "property_declaration") {
            let modifiers: Vec<&str> = children(one, "modifier")
                .into_iter()
                .map(|m| said(m, text))
                .collect();
            let settable = children(one, "accessor_list").into_iter().any(|a| {
                let a = said(a, text);
                a.contains("set;") || a.contains("init;")
            });
            if !modifiers.contains(&"public") || modifiers.contains(&"static") || !settable {
                continue;
            }
            let open = field(one, "type", text).ends_with('?')
                || one.child_by_field_name("value").is_some();
            add(one, !open || modifiers.contains(&"required"))?;
        }
    }
    Ok(found)
}

fn value(
    types: &[Declared<'_>],
    from: &str,
    written: &str,
    depth: u8,
    room: &mut usize,
) -> Result<Value, String> {
    *room = room.checked_sub(1).ok_or("the body would be too large")?;
    let written = written.trim_end_matches('?');
    if let Some(value) = simple(written) {
        return Ok(value);
    }
    if depth >= DEEPEST {
        return Err("the body is nested too deep".into());
    }
    if let Some(of) = item(written) {
        return Ok(json!([value(types, from, of, depth + 1, room)?]));
    }
    let shown: String = written.chars().take(MOST_NAME).collect();
    let found = find(types, from, written)
        .ok_or_else(|| format!("the type `{shown}` is not declared exactly once in the source"))?;
    if found.node.kind() == "enum_declaration" {
        // The first name has the number 0 unless numbers are written.
        return match said(found.node, found.text).contains('=') {
            false => Ok(json!(0)),
            true => Err(format!("the numbers of `{shown}` are its own")),
        };
    }
    let mut all = Map::new();
    for one in properties(found)? {
        let made = value(types, &found.name, &one.written, depth + 1, room)?;
        all.insert(one.name, made);
    }
    if all.is_empty() {
        return Err(format!("`{shown}` has no field that is read"));
    }
    Ok(Value::Object(all))
}

/// The fields a validator says must be there, as paths of the body.
fn validated(types: &[Declared<'_>], body: &Declared<'_>) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for one in types {
        let of_body = bases(one.node, one.text).iter().any(|b| {
            b.strip_prefix("AbstractValidator<")
                .and_then(|b| b.strip_suffix('>'))
                .and_then(|name| find(types, &one.name, name))
                .is_some_and(|t| t.name == body.name)
        });
        if !of_body {
            continue;
        }
        for node in all(one.node) {
            if node.kind() != "expression_statement" {
                continue;
            }
            let line = said(node, one.text);
            let must = [".NotEmpty(", ".NotNull("];
            if !line.starts_with("RuleFor(")
                || !must.iter().any(|m| line.contains(m))
                || line.contains(".When(")
                || line.contains(".Unless(")
            {
                continue;
            }
            if let Some(path) = line
                .split_once("=>")
                .and_then(|(_, rest)| rest.split_once(')'))
                .and_then(|(path, _)| path.trim().split_once('.'))
            {
                found.push(path.1.split('.').map(str::to_string).collect());
            }
        }
    }
    found
}

/// The value at `path`, without caring for the case of the names.
fn at<'a>(value: &'a mut Value, path: &[String]) -> Option<(&'a mut Map<String, Value>, String)> {
    let (first, rest) = path.split_first()?;
    let object = value.as_object_mut()?;
    let key = object
        .keys()
        .find(|k| k.eq_ignore_ascii_case(first))?
        .clone();
    if rest.is_empty() {
        return Some((object, key));
    }
    at(object.get_mut(&key)?, rest)
}

/// The first field, also a nested one, that a wrong value can be put in: one
/// that is not a text before a text.
fn wrong(good: &Value) -> Option<(String, Value)> {
    fn paths(value: &Value, before: &[String], into: &mut Vec<Vec<String>>) {
        for (name, inner) in value.as_object().into_iter().flatten() {
            let path = [before, std::slice::from_ref(name)].concat();
            if inner.is_object() {
                paths(inner, &path, into);
            } else {
                into.push(path);
            }
        }
    }
    let mut found = Vec::new();
    paths(good, &[], &mut found);
    let mut body = good.clone();
    let text = |path: &[String]| {
        let mut here = good;
        for name in path {
            here = &here[name.as_str()];
        }
        here.is_string()
    };
    let path = found
        .iter()
        .find(|p| !text(p))
        .or_else(|| found.first())?
        .clone();
    let (object, key) = at(&mut body, &path)?;
    let put = if text(&path) {
        json!(12345)
    } else {
        json!("made-up-wrong")
    };
    object.insert(key, put);
    Some((path.join("."), body))
}

fn bodies(types: &[Declared<'_>], from: &str, written: &str) -> Result<Bodies, String> {
    let good = value(types, from, written, 0, &mut MOST_VALUES.clone())?;
    let name = written.trim_end_matches('?');
    let required = find(types, from, name).map(|body| {
        let mut required = validated(types, body);
        let own = properties(body).unwrap_or_default();
        required.extend(own.into_iter().filter(|p| p.required).map(|p| vec![p.name]));
        required
    });
    let missing = required.into_iter().flatten().find_map(|path| {
        let mut body = good.clone();
        let (object, key) = at(&mut body, &path)?;
        object.remove(&key);
        Some((path.join("."), body))
    });
    Ok(Bodies {
        wrong: wrong(&good),
        good,
        missing,
    })
}

/// The body an action takes, from all of its parameters.
fn parameters(
    types: &[Declared<'_>],
    class: &Declared<'_>,
    method: Node<'_>,
    path: &str,
    api: bool,
) -> Result<Option<Bodies>, String> {
    let text = class.text;
    let mut body = None;
    let lists = method.child_by_field_name("parameters").into_iter();
    for one in lists.flat_map(|l| children(l, "parameter")) {
        let marks = attributes(one, text);
        let has = |name: &str| marks.iter().any(|a| a.0 == name);
        let written = field(one, "type", text).replace(' ', "");
        let bare = written.trim_end_matches('?');
        let name = field(one, "name", text);
        let in_path = path.split('/').any(|p| {
            p.trim_start_matches('{')
                .split(['}', ':', '?'])
                .next()
                .is_some_and(|p| p.eq_ignore_ascii_case(name))
        });
        let takes_body = has("FromBody");
        let elsewhere = ["FromQuery", "FromRoute", "FromHeader", "FromServices"];
        if !takes_body
            && (elsewhere.iter().any(|m| has(m))
                || bare == "CancellationToken"
                || simple(bare).is_some()
                || in_path
                || find(types, &class.name, bare)
                    .is_some_and(|t| t.node.kind() == "enum_declaration"))
        {
            continue;
        }
        // `[ApiController]` takes a type of the app from the body.
        let complex = find(types, &class.name, bare).is_some() || item(bare).is_some();
        if (!takes_body && !(api && complex)) || body.is_some() {
            return Err("it is not certain where its parameters come from".into());
        }
        body = Some(bodies(types, &class.name, &written)?);
    }
    Ok(body)
}

/// Every action of every controller in `source`.
pub(crate) fn actions(source: &Path) -> Vec<Action> {
    let files = read(source);
    let types = declared(&files);
    // Another writing of the names would make every made body wrong.
    let own_names = files
        .iter()
        .any(|f| f.text.contains("PropertyNamingPolicy"));
    let mut found = Vec::new();
    for class in &types {
        let marks = attributes(class.node, class.text);
        let api = marks.iter().any(|a| a.0 == "ApiController");
        let routes: Vec<&String> = marks
            .iter()
            .filter(|a| a.0 == "Route")
            .filter_map(|a| a.1.as_ref())
            .collect();
        let controller = field(class.node, "name", class.text)
            .trim_end_matches("Controller")
            .to_string();
        let prefix = match routes[..] {
            [] => String::new(),
            [one] => one.replace("[controller]", &controller),
            _ => continue,
        };
        let lists = children(class.node, "declaration_list").into_iter();
        for method in lists.flat_map(|l| children(l, "method_declaration")) {
            for (mark, template) in attributes(method, class.text) {
                let verb = match mark.as_str() {
                    "HttpGet" => "GET",
                    "HttpPost" => "POST",
                    "HttpPut" => "PUT",
                    "HttpPatch" => "PATCH",
                    "HttpDelete" => "DELETE",
                    _ => continue,
                };
                let template = template.unwrap_or_default();
                let action = field(method, "name", class.text);
                let path = match template.strip_prefix('/') {
                    Some(own) => own.to_string(),
                    None => format!("{prefix}/{template}"),
                };
                let path = path
                    .replace("[controller]", &controller)
                    .replace("[action]", action)
                    .trim_matches('/')
                    .to_string();
                let body = match parameters(&types, class, method, &path, api) {
                    Ok(Some(_)) if own_names => {
                        Err("the app writes the names in JSON its own way".into())
                    }
                    other => other,
                };
                found.push(Action {
                    method: verb.into(),
                    path: format!("/{path}"),
                    body,
                });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
[ApiController]
[Route("api/[controller]")]
public class OrdersController : ControllerBase
{
    [HttpPost] public object Create([FromBody] Make.Command command) => null;
    [HttpPost("{id:guid}/cancel")] public object Cancel(Guid id, [FromQuery] string? reason) => null;
    [HttpPut("{id}")] public object Put(int id, Outside thing) => null;
    [HttpPatch("{id}")] public object Patch(int id, Looped thing) => null;
}
public class Make
{
    public record Command(string CustomerName, List<Line> Lines, string? Note);
}
public record Line(string Sku, int Quantity);
public class Looped { public Looped Next { get; set; } }
public record Wide(B A0, B A1, B A2, B A3, B A4, B A5, B A6, B A7);
public record B(C A0, C A1, C A2, C A3, C A4, C A5, C A6, C A7);
public record C(Line A0, Line A1, Line A2, Line A3, Line A4, Line A5, Line A6, Line A7);
public class WideController
{
    [HttpPost("/wide")] public object Create([FromBody] Wide wide) => null;
}
public class UsersController
{
    [HttpPost("/users")] public object Create([FromBody] Register.Command command) => null;
}
public class Register
{
    public class Data { public string? Username { get; set; } public string? Bio { get; set; } }
    public record Command(Data User) : IRequest<object>;
    public class Check : AbstractValidator<Command>
    {
        public Check() { RuleFor(x => x.User.Username).NotNull(); }
    }
}
"#;

    fn found() -> Vec<Action> {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Made.cs"), SOURCE).unwrap();
        actions(dir.path())
    }

    fn of<'a>(all: &'a [Action], method: &str, path: &str) -> &'a Result<Option<Bodies>, String> {
        &all.iter()
            .find(|a| a.method == method && a.path == path)
            .unwrap_or_else(|| panic!("{method} {path}"))
            .body
    }

    #[test]
    fn a_good_a_missing_and_a_wrong_body_come_from_the_types() {
        let all = found();
        let made = of(&all, "POST", "/api/Orders").clone().unwrap().unwrap();
        assert_eq!(
            made.good,
            json!({"customerName": "made-up", "lines": [{"sku": "made-up", "quantity": 1}], "note": "made-up"})
        );
        let (name, body) = made.missing.unwrap();
        assert_eq!(
            (name.as_str(), body.get("customerName")),
            ("customerName", None)
        );
        let (name, body) = made.wrong.unwrap();
        assert_eq!(
            (name.as_str(), &body["lines"]),
            ("lines", &json!("made-up-wrong"))
        );
        assert_eq!(of(&all, "POST", "/api/Orders/{id:guid}/cancel"), &Ok(None));
    }

    #[test]
    fn a_validator_says_what_is_required() {
        let all = found();
        let made = of(&all, "POST", "/users").clone().unwrap().unwrap();
        let (name, body) = made.missing.unwrap();
        assert_eq!(name, "User.Username");
        assert_eq!(body, json!({"user": {"bio": "made-up"}}));
        assert_eq!(made.wrong.unwrap().1["user"]["bio"], 12345);
    }

    #[test]
    fn what_is_not_certain_is_said() {
        let all = found();
        let put = of(&all, "PUT", "/api/Orders/{id}").clone().unwrap_err();
        assert!(put.contains("not certain"), "{put}");
        let patch = of(&all, "PATCH", "/api/Orders/{id}").clone().unwrap_err();
        assert!(patch.contains("too deep"), "{patch}");
        let wide = of(&all, "POST", "/wide").clone().unwrap_err();
        assert!(wide.contains("too large"), "{wide}");
    }
}
