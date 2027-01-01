//! The exact shape of a FastEndpoints class (rule 2.15b, row 3010). Anything
//! that is not listed here keeps the address of the class closed.
//!
//! FastEndpoints 9.0.0: a class asks for a login unless `Configure` says
//! `AllowAnonymous`, runs the validator of its request before the handler and
//! binds every public property of the request from the body, the route and the
//! query.

use tree_sitter::Node;

/// What an endpoint of the exact shape binds: the properties of its request,
/// in the order of the request's constructor. Empty without a request.
pub(super) type Bound = Vec<String>;

/// One class declaration of the project with the text it was read from.
#[derive(Clone, Copy)]
pub(super) struct Declared<'t> {
    pub(super) node: Node<'t>,
    pub(super) text: &'t str,
}

fn named(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|n| !n.kind().ends_with("comment"))
        .collect()
}

fn kind<'t>(node: Node<'t>, kind: &str) -> Vec<Node<'t>> {
    named(node)
        .into_iter()
        .filter(|n| n.kind() == kind)
        .collect()
}

impl<'t> Declared<'t> {
    fn of(&self, node: Node<'_>) -> &'t str {
        self.text.get(node.byte_range()).unwrap_or("")
    }

    fn field(&self, node: Node<'_>, field: &str) -> &'t str {
        node.child_by_field_name(field).map_or("", |n| self.of(n))
    }

    fn name(&self) -> &'t str {
        self.field(self.node, "name")
    }

    fn modifiers(&self, node: Node<'_>) -> Vec<&'t str> {
        kind(node, "modifier").iter().map(|m| self.of(*m)).collect()
    }

    fn bases(&self) -> Vec<Node<'t>> {
        kind(self.node, "base_list")
            .first()
            .map(|list| named(*list))
            .unwrap_or_default()
    }

    fn members(&self) -> Vec<Node<'t>> {
        self.node
            .child_by_field_name("body")
            .map(named)
            .unwrap_or_default()
    }

    fn plain_class(&self) -> bool {
        self.node.kind() == "class_declaration"
            && kind(self.node, "attribute_list").is_empty()
            && kind(self.node, "type_parameter_list").is_empty()
            && !self
                .modifiers(self.node)
                .iter()
                .any(|m| matches!(*m, "partial" | "static"))
    }
}

/// The request and answer types written in `Endpoint<..>` or
/// `EndpointWithoutRequest<..>`.
fn base(written: &str) -> Option<(Option<String>, String)> {
    let (head, rest) = written.split_once('<')?;
    let inner = rest.strip_suffix('>')?;
    let mut depth = 0;
    let mut parts = vec![String::new()];
    for c in inner.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = parts.last_mut()
            && !c.is_whitespace()
        {
            last.push(c);
        }
    }
    match (head.trim(), parts.as_slice()) {
        ("Endpoint", [request, answer]) => Some((Some(request.clone()), answer.clone())),
        ("EndpointWithoutRequest", [answer]) => Some((None, answer.clone())),
        _ => None,
    }
}

/// One string literal with no escape.
fn literal(written: &str) -> bool {
    written
        .strip_prefix('"')
        .and_then(|w| w.strip_suffix('"'))
        .is_some_and(|w| !w.contains(['"', '\\']))
}

fn statements(body: Node<'_>) -> Option<Vec<Node<'_>>> {
    named(body)
        .into_iter()
        .map(|s| match s.kind() {
            "expression_statement" => s.named_child(0),
            _ => None,
        })
        .collect()
}

/// `d => d.Produces<X>().WithTags("y")`: it only describes the address. The
/// builder can also ask for a login or add a filter, so no other call passes.
fn describes(class: &Declared<'_>, lambda: Node<'_>) -> bool {
    let written: String = class.of(lambda).split_whitespace().collect();
    let Some((parameter, mut rest)) = written.split_once("=>") else {
        return false;
    };
    let Some(after) = rest.strip_prefix(parameter) else {
        return false;
    };
    rest = after;
    while !rest.is_empty() {
        let Some((call, next)) = rest.split_once(')') else {
            return false;
        };
        let Some((name, argument)) = call.split_once('(') else {
            return false;
        };
        let produces = name
            .strip_prefix(".Produces<")
            .and_then(|n| n.strip_suffix('>'))
            .is_some_and(|t| t.chars().all(|c| c.is_alphanumeric() || c == '_'));
        if !(produces && argument.is_empty() || name == ".WithTags" && literal(argument)) {
            return false;
        }
        rest = next;
    }
    true
}

/// Exactly one `Get("..")`, one `AllowAnonymous()` and at most one
/// `Description`.
fn configure(class: &Declared<'_>, method: Node<'_>) -> bool {
    if class.modifiers(method) != ["public", "override"]
        || !class.field(method, "parameters").eq("()")
    {
        return false;
    }
    let Some(calls) = method
        .child_by_field_name("body")
        .filter(|b| b.kind() == "block")
        .and_then(statements)
    else {
        return false;
    };
    let (mut get, mut anonymous, mut described) = (0, 0, 0);
    for call in calls {
        if call.kind() != "invocation_expression" {
            return false;
        }
        let arguments: Vec<Node<'_>> = call
            .child_by_field_name("arguments")
            .map(named)
            .unwrap_or_default();
        match (class.field(call, "function"), arguments.as_slice()) {
            ("Get", [path]) if literal(class.of(*path)) => get += 1,
            ("AllowAnonymous", []) => anonymous += 1,
            ("Description", [lambda])
                if lambda.named_child(0).is_some_and(|l| describes(class, l)) =>
            {
                described += 1;
            }
            _ => return false,
        }
    }
    get == 1 && anonymous == 1 && described <= 1
}

/// The request: `int` auto properties, each set by the one constructor from a
/// parameter of its name, and bases that add no property.
fn request<'t>(name: &str, classes: &dyn Fn(&str) -> Vec<Declared<'t>>) -> Option<Bound> {
    let [class] = classes(name)[..] else {
        return None;
    };
    if !class.plain_class() || class.modifiers(class.node).contains(&"abstract") {
        return None;
    }
    let mut base = class.bases();
    let mut source = class;
    for _ in 0..4 {
        let [one] = base[..] else {
            if base.is_empty() {
                break;
            }
            return None;
        };
        let written = one.utf8_text(source.text.as_bytes()).ok()?;
        let [found] = classes(written)[..] else {
            return None;
        };
        let silent = found.plain_class()
            && found.members().iter().all(|m| match m.kind() {
                "field_declaration" | "method_declaration" => {
                    kind(*m, "attribute_list").is_empty()
                        && (m.kind() == "method_declaration"
                            || !found.modifiers(*m).contains(&"public"))
                }
                _ => false,
            });
        if !silent || !found.bases().iter().all(|b| found.of(*b) == "BaseMessage") {
            return None;
        }
        base = found.bases();
        source = found;
        if !base.is_empty() {
            let [next] = classes("BaseMessage")[..] else {
                return None;
            };
            if !next.plain_class()
                || !next.bases().is_empty()
                || !next.members().iter().all(|m| {
                    m.kind() == "method_declaration"
                        || m.kind() == "field_declaration"
                            && !next.modifiers(*m).contains(&"public")
                })
            {
                return None;
            }
            break;
        }
    }
    let mut properties = Vec::new();
    let mut constructor = None;
    for member in class.members() {
        if !kind(member, "attribute_list").is_empty() {
            return None;
        }
        match member.kind() {
            "property_declaration" => {
                let accessors: String = class
                    .field(member, "accessors")
                    .split_whitespace()
                    .collect();
                if class.modifiers(member) != ["public"]
                    || class.field(member, "type") != "int"
                    || !matches!(accessors.as_str(), "{get;init;}" | "{get;set;}")
                    || member.child_by_field_name("value").is_some()
                {
                    return None;
                }
                properties.push(class.field(member, "name"));
            }
            "constructor_declaration" if constructor.is_none() => constructor = Some(member),
            _ => return None,
        }
    }
    let constructor = constructor?;
    if class.modifiers(constructor) != ["public"]
        || !kind(constructor, "constructor_initializer").is_empty()
    {
        return None;
    }
    let mut taken = Vec::new();
    for parameter in constructor
        .child_by_field_name("parameters")
        .map(named)
        .unwrap_or_default()
    {
        if parameter.kind() != "parameter"
            || class.field(parameter, "type") != "int"
            || class.of(parameter).contains('=')
        {
            return None;
        }
        taken.push(class.field(parameter, "name"));
    }
    let set: Vec<String> = constructor
        .child_by_field_name("body")
        .filter(|b| b.kind() == "block")
        .and_then(statements)?
        .iter()
        .map(|s| class.of(*s).split_whitespace().collect())
        .collect();
    let mut bound = Vec::new();
    for parameter in &taken {
        let property = properties
            .iter()
            .find(|p| p.eq_ignore_ascii_case(parameter))?;
        if !set.contains(&format!("{property}={parameter}")) {
            return None;
        }
        bound.push((*property).to_owned());
    }
    (bound.len() == properties.len() && set.len() == taken.len() && !bound.is_empty())
        .then_some(bound)
}

/// What the endpoint `class` binds; `None` if anything in it is not known.
/// `classes` finds the declarations of a name, `validated` says whether the
/// project has a validator of that type.
pub(super) fn exact<'t>(
    class: Declared<'t>,
    classes: &dyn Fn(&str) -> Vec<Declared<'t>>,
    validated: &dyn Fn(&str) -> bool,
) -> Option<Bound> {
    if !class.plain_class()
        || class.modifiers(class.node).contains(&"abstract")
        || !class.modifiers(class.node).contains(&"public")
        || classes(class.name()).len() != 1
    {
        return None;
    }
    let bases = class.bases();
    let [one] = bases[..] else { return None };
    let (asked, answer) = base(class.of(one))?;
    let (mut configured, mut handled) = (false, false);
    for member in class.members() {
        match member.kind() {
            "field_declaration" | "constructor_declaration" => {
                if class.modifiers(member).contains(&"static") {
                    return None;
                }
            }
            "method_declaration" => {
                if !kind(member, "attribute_list").is_empty() {
                    return None;
                }
                match class.field(member, "name") {
                    "Configure" if !configured && configure(&class, member) => configured = true,
                    "ExecuteAsync" if !handled => {
                        let parameters: Vec<&str> = member
                            .child_by_field_name("parameters")
                            .map(named)
                            .unwrap_or_default()
                            .iter()
                            .map(|p| class.field(*p, "type"))
                            .collect();
                        let taken = match &asked {
                            Some(asked) => vec![asked.as_str(), "CancellationToken"],
                            None => vec!["CancellationToken"],
                        };
                        let returns: String =
                            class.field(member, "returns").split_whitespace().collect();
                        if parameters != taken
                            || returns != format!("Task<{answer}>")
                            || class.modifiers(member) != ["public", "override", "async"]
                        {
                            return None;
                        }
                        handled = true;
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    if !configured || !handled {
        return None;
    }
    match asked {
        None => Some(Vec::new()),
        Some(asked) if !validated(&asked) => request(&asked, classes),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound(configure: &str, request: &str) -> Option<Bound> {
        let text = format!(
            "{request}\npublic class Get(IShelf shelf) : Endpoint<ById, Results<Ok<Book>, NotFound>>\n{{\n    public override void Configure()\n    {{\n{configure}\n    }}\n    public override async Task<Results<Ok<Book>, NotFound>> ExecuteAsync(ById r, CancellationToken ct) {{ return TypedResults.NotFound(); }}\n}}\n"
        );
        let tree = crate::csharp::syntax::parse(&text).expect("parses");
        let mut declared = Vec::new();
        let mut at = tree.root_node().walk();
        for node in tree.root_node().named_children(&mut at) {
            declared.push(Declared { node, text: &text });
        }
        let found = |name: &str| {
            let all = declared.iter().copied();
            all.filter(|d| d.name() == name).collect::<Vec<_>>()
        };
        let [class] = found("Get")[..] else {
            return None;
        };
        exact(class, &found, &|_| false)
    }

    const REQUEST: &str = "public class ById {\n/// <summary>id</summary>\n public int Id { get; init; } public ById(int id) { Id = id; } }";

    #[test]
    fn only_the_exact_shape_is_read() {
        let open = "Get(\"api/books/{id}\"); AllowAnonymous();";
        assert_eq!(bound(open, REQUEST), Some(vec!["Id".to_owned()]));
        for configure in [
            "Get(\"api/books/{id}\");",
            "Get(\"api/books/{id}\"); AllowAnonymous(); Roles(\"Admin\");",
            "Get(\"api/books/{id}\"); AllowAnonymous(); Version(1);",
            "Get(\"api/books/{id}\"); AllowAnonymous(); Description(d => d.RequireAuthorization());",
            "Get(\"api/books/{id}\"); if (x) AllowAnonymous();",
        ] {
            assert_eq!(bound(configure, REQUEST), None, "{configure}");
        }
        let more = REQUEST.replace(
            "public ById(int id)",
            "public string Word { get; set; } public ById(int id)",
        );
        assert_eq!(bound(open, &more), None);
    }
}
