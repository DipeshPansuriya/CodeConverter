//! The pipeline behaviours of the project (rule book 2.13c). The one behaviour
//! that is written runs the validators of the request and nothing else; it is
//! known by its whole shape, never by its name. Every other way of putting code
//! between a sender and a handler stops every send.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use conv_core::model::{Project as Sources, Symbol, SymbolKind};
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Tree};

use super::dispatch::BETWEEN;
use super::items::File;
use super::saving;
use super::setup;
use super::types::{Ty, is_type};
use crate::csharp::syntax;

/// What the project puts around a send.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(in crate::csharp) struct Pipeline {
    /// The behaviours that run the validators, in the order they run.
    pub(super) validation: Vec<String>,
    /// Behaviours that only pass a marked request on, each with its marker
    /// (row 2921).
    pub(super) through: BTreeMap<String, String>,
    /// Those of `through` that run every other request in a transaction.
    #[serde(default)]
    pub(super) writes: BTreeMap<String, saving::Transaction>,
    /// The classes of the validation shape, also while another one stops
    /// every send.
    pub(super) matched: BTreeSet<String>,
    /// Why no request may be sent.
    pub(in crate::csharp) blocked: Option<String>,
    /// The files that declare a validator, to read one from another file.
    pub(super) validator_files: BTreeMap<String, String>,
}

pub(super) struct Read<'a> {
    pub(super) path: &'a str,
    pub(super) text: &'a str,
    pub(super) tree: Tree,
}

impl<'a> Read<'a> {
    pub(super) fn text(&self, node: Node<'_>) -> &'a str {
        syntax::source(node, self.text)
    }

    pub(super) fn field(&self, node: Node<'_>, name: &str) -> &'a str {
        node.child_by_field_name(name).map_or("", |n| self.text(n))
    }

    /// The tokens of a node written one way ([`syntax::canonical`]): what
    /// every shape of code is compared with.
    pub(super) fn tight(&self, node: Node<'_>) -> String {
        syntax::canonical(node, self.text)
    }

    pub(super) fn tight_field(&self, node: Node<'_>, name: &str) -> String {
        node.child_by_field_name(name)
            .map_or_else(String::new, |n| self.tight(n))
    }
}

pub(super) fn walk(node: Node<'_>) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    let mut work = vec![node];
    while let Some(node) = work.pop() {
        out.push(node);
        let mut at = node.walk();
        let mut below: Vec<_> = node.children(&mut at).collect();
        below.reverse();
        work.extend(below);
    }
    out
}

pub(super) fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut at = node.walk();
    node.named_children(&mut at)
        .filter(|c| c.kind() != "comment" && c.kind() != "documentation_comment")
        .collect()
}

pub(super) fn child<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    named_children(node).into_iter().find(|c| c.kind() == kind)
}

/// The last part of a dotted name, without its type arguments.
pub(super) fn head(written: &str) -> &str {
    let plain = written.split(['<', '(']).next().unwrap_or(written).trim();
    plain.rsplit('.').next().unwrap_or(plain)
}

/// Read every source file of the project.
pub(in crate::csharp) fn pipeline(project: &Sources) -> Pipeline {
    let mut files = Vec::new();
    // The test projects the gate leaves out (row 2921): what they do to a
    // sender is not done in the app.
    let tests = match setup::reviewed() {
        true => crate::csharp::gate::tests_apart(project),
        false => Default::default(),
    };
    for file in &project.files {
        if !file.path.to_ascii_lowercase().ends_with(".cs") || tests.contains_key(&file.path) {
            continue;
        }
        let text = file.text.trim_start_matches('\u{feff}');
        match syntax::parse(text) {
            Some(tree) => files.push(Read {
                path: &file.path,
                text,
                tree,
            }),
            None if BETWEEN.iter().any(|n| text.contains(n)) => {
                return blocked(format!("{}: it cannot be read", file.path));
            }
            None => {}
        }
    }
    let matched: BTreeSet<String> = files
        .iter()
        .flat_map(|file| {
            walk(file.tree.root_node())
                .into_iter()
                .filter(|n| {
                    validation(file, *n).is_some()
                        || (setup::reviewed() && read_through(&files, file, *n).is_some())
                })
                .map(|n| file.field(n, "name").to_owned())
        })
        .collect();
    let mut out = match understood(&files) {
        Ok(mut found) => {
            if !found.validation.is_empty() {
                for file in &project.files {
                    if file.text.contains("AbstractValidator<") {
                        found
                            .validator_files
                            .insert(file.path.clone(), file.text.clone());
                    }
                }
            }
            found
        }
        Err(why) => blocked(why),
    };
    out.matched = matched;
    out
}

fn blocked(why: String) -> Pipeline {
    Pipeline {
        blocked: Some(why),
        ..Pipeline::default()
    }
}

/// One place where a behaviour is registered.
struct Registered {
    class: String,
    file: usize,
    /// The method or lambda it stands in.
    container: usize,
    at: usize,
}

fn understood(files: &[Read<'_>]) -> Result<Pipeline, String> {
    // The classes that are validation behaviours, and their names.
    let mut known: BTreeMap<String, (usize, Range<usize>, Range<usize>)> = BTreeMap::new();
    let mut declared: BTreeMap<String, usize> = BTreeMap::new();
    for (at, file) in files.iter().enumerate() {
        for node in walk(file.tree.root_node()) {
            if !node.kind().ends_with("_declaration") {
                continue;
            }
            let is_a_type = matches!(
                node.kind(),
                "class_declaration"
                    | "record_declaration"
                    | "struct_declaration"
                    | "interface_declaration"
                    | "enum_declaration"
                    | "delegate_declaration"
            );
            if !is_a_type {
                continue;
            }
            let name = file.field(node, "name").to_owned();
            *declared.entry(name.clone()).or_default() += 1;
            if let Some(bases) = validation(file, node) {
                known.insert(name, (at, node.byte_range(), bases));
            }
        }
    }
    let mut registered = Vec::new();
    let mut accounted: Vec<Vec<Range<usize>>> = files.iter().map(|_| Vec::new()).collect();
    let mut validators_added = false;
    for (at, file) in files.iter().enumerate() {
        for node in walk(file.tree.root_node()) {
            if let Some((names, held)) = registration(file, node)? {
                let container = container_of(node).ok_or_else(|| {
                    format!("{}: a behaviour is registered under a condition", file.path)
                })?;
                for (n, class) in names.into_iter().enumerate() {
                    registered.push(Registered {
                        class,
                        file: at,
                        container,
                        at: node.start_byte() + n,
                    });
                }
                accounted[at].push(held);
            }
            validators_added |= adds_validators(file, node)?;
        }
    }
    registered.sort_by_key(|r| (r.file, r.at));
    for pair in registered.windows(2) {
        if (pair[0].file, pair[0].container) != (pair[1].file, pair[1].container) {
            return Err(format!(
                "behaviours are registered in more than one place ({}, {}), so their order is not known",
                files[pair[0].file].path, files[pair[1].file].path
            ));
        }
    }
    let mut out = Pipeline::default();
    for one in &registered {
        let path = files[one.file].path;
        if setup::reviewed()
            && declared.get(&one.class) == Some(&1)
            && let Some((file, marker, bases)) = files.iter().enumerate().find_map(|(at, file)| {
                walk(file.tree.root_node())
                    .into_iter()
                    .filter(|n| file.field(*n, "name") == one.class)
                    .find_map(|n| read_through(files, file, n))
                    .map(|(marker, bases)| (at, marker, bases))
            })
        {
            // A type of the project could be meant instead of the library's.
            for name in [
                "IPipelineBehavior",
                "MessageHandlerDelegate",
                "RequestHandlerDelegate",
            ] {
                if declared.contains_key(name) {
                    return Err(format!("`{name}` is a type of the project"));
                }
            }
            let written = walk(files[file].tree.root_node())
                .into_iter()
                .filter(|n| n.kind() == "class_declaration")
                .find(|n| files[file].field(*n, "name") == one.class)
                .and_then(|n| saving::transaction(files, &files[file], n, &marker));
            if let Some(written) = written {
                out.writes.insert(one.class.clone(), written);
            }
            if out.through.insert(one.class.clone(), marker).is_some() {
                return Err(format!("{path}: `{}` is registered twice", one.class));
            }
            accounted[file].push(bases);
            continue;
        }
        if !known.contains_key(&one.class) || declared.get(&one.class) != Some(&1) {
            return Err(format!(
                "{path}: the behaviour `{}` does more than run the validators, or is not read",
                one.class
            ));
        }
        if out.validation.contains(&one.class) {
            return Err(format!("{path}: `{}` is registered twice", one.class));
        }
        // The validators run before the transaction begins, or not at all
        // inside it: no write is sent.
        out.writes.clear();
        out.validation.push(one.class.clone());
    }
    for name in &out.validation {
        let (file, _, bases) = &known[name];
        accounted[*file].push(bases.clone());
    }
    for (at, file) in files.iter().enumerate() {
        let mut bytes = file.text.as_bytes().to_vec();
        for held in &accounted[at] {
            bytes[held.clone()].fill(b' ');
        }
        let rest = String::from_utf8_lossy(&bytes);
        if let Some(name) = BETWEEN.iter().find(|n| rest.contains(**n)) {
            return Err(format!("{}: {name}", file.path));
        }
    }
    if out.validation.is_empty() {
        return Ok(out);
    }
    // A type of the project could be meant instead of the library's.
    for name in [
        "IPipelineBehavior",
        "IValidator",
        "AbstractValidator",
        "ValidationContext",
        "ValidationException",
    ] {
        if declared.contains_key(name) {
            return Err(format!("`{name}` is a type of the project"));
        }
    }
    // Only the behaviour may ask for the validators: nothing else may add,
    // replace or wrap one.
    for (at, file) in files.iter().enumerate() {
        let mut bytes = file.text.as_bytes().to_vec();
        for (in_file, class, _) in known.values() {
            if *in_file == at {
                bytes[class.clone()].fill(b' ');
            }
        }
        if String::from_utf8_lossy(&bytes).contains("IValidator") {
            return Err(format!(
                "{}: `IValidator` is used, so which validators run is not known",
                file.path
            ));
        }
    }
    // A validator with a base of a package would not be found.
    for file in files {
        for node in walk(file.tree.root_node()) {
            let rule = node.kind() == "invocation_expression"
                && node.child_by_field_name("function").is_some_and(|f| {
                    let name = head(file.text(f));
                    name == "RuleFor" || name == "RuleForEach"
                });
            if !rule {
                continue;
            }
            let mut at = node.parent();
            while let Some(class) = at.filter(|a| a.kind() != "class_declaration") {
                at = class.parent();
            }
            let plain = at
                .and_then(|class| child(class, "base_list"))
                .is_some_and(|b| file.tight(b).starts_with(":AbstractValidator<"));
            if !plain {
                return Err(format!(
                    "{}: rules are declared in a class that is not a plain validator",
                    file.path
                ));
            }
        }
    }
    if !validators_added {
        return Err("how the validators are registered is not read".into());
    }
    Ok(out)
}

/// The classes a registration names, and the text it takes.
type Found = (Vec<String>, Range<usize>);

/// `options.PipelineBehaviors = [typeof(A<,>)]`, `c.AddOpenBehavior(typeof(A<,>))`
/// or `services.AddTransient(typeof(IPipelineBehavior<,>), typeof(A<,>))`:
/// the classes, and the text that is now understood.
fn registration(file: &Read<'_>, node: Node<'_>) -> Result<Option<Found>, String> {
    let class = |written: &str| -> Option<String> {
        let inner = written.strip_prefix("typeof(")?.strip_suffix(')')?;
        let (name, arguments) = inner.split_once('<')?;
        (arguments == ",>").then(|| head(name).to_owned())
    };
    let unread = || format!("{}: a registration of a behaviour is not read", file.path);
    if node.kind() == "assignment_expression" {
        if !file
            .tight_field(node, "left")
            .ends_with(".PipelineBehaviors")
        {
            return Ok(None);
        }
        let right = node.child_by_field_name("right").ok_or_else(unread)?;
        let items = match right.kind() {
            "collection_expression" => named_children(right),
            "array_creation_expression" | "implicit_array_creation_expression" => {
                child(right, "initializer_expression")
                    .map(named_children)
                    .ok_or_else(unread)?
            }
            _ => return Err(unread()),
        };
        let mut names = Vec::new();
        for item in items {
            names.push(class(&file.tight(item)).ok_or_else(unread)?);
        }
        if file.text(node).split_once('=').is_none() || file.tight(node).contains("+=") {
            return Err(unread());
        }
        return Ok(Some((names, node.byte_range())));
    }
    if node.kind() != "invocation_expression" {
        return Ok(None);
    }
    let Some(function) = node
        .child_by_field_name("function")
        .filter(|f| f.kind() == "member_access_expression")
    else {
        return Ok(None);
    };
    let receiver = file.field(function, "expression");
    let method = file.field(function, "name");
    let arguments: Vec<String> = node
        .child_by_field_name("arguments")
        .map(named_children)
        .unwrap_or_default()
        .into_iter()
        .map(|a| file.tight(a))
        .collect();
    let open = method == "AddOpenBehavior" && arguments.len() == 1;
    let added = matches!(method, "AddTransient" | "AddScoped")
        && arguments.len() == 2
        && arguments[0] == "typeof(IPipelineBehavior<,>)";
    if !open && !added {
        return Ok(None);
    }
    // The receiver is a plain name: nothing before it chooses or changes.
    if !receiver
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        return Err(unread());
    }
    let name = arguments.last().and_then(|a| class(a)).ok_or_else(unread)?;
    Ok(Some((vec![name], node.byte_range())))
}

/// The method or lambda a statement stands in with no condition between.
fn container_of(node: Node<'_>) -> Option<usize> {
    let mut at = node;
    let mut statement = false;
    while let Some(parent) = at.parent() {
        match parent.kind() {
            "expression_statement" => statement = true,
            "block" | "arrow_expression_clause" => {}
            "lambda_expression" | "method_declaration" | "local_function_statement" => {
                return Some(parent.start_byte());
            }
            "global_statement" => return statement.then_some(0),
            _ => return None,
        }
        at = parent;
    }
    None
}

/// Whether the node adds every validator of an assembly. Another way of
/// adding them is not read.
fn adds_validators(file: &Read<'_>, node: Node<'_>) -> Result<bool, String> {
    if node.kind() != "invocation_expression" {
        return Ok(false);
    }
    let Some(function) = node
        .child_by_field_name("function")
        .filter(|f| f.kind() == "member_access_expression")
    else {
        return Ok(false);
    };
    let name = file.field(function, "name");
    let method = name.split('<').next().unwrap_or(name).trim();
    if !method.starts_with("AddValidator") {
        return Ok(false);
    }
    let arguments = file.tight_field(node, "arguments");
    let generic = name.contains('<');
    let whole = match method {
        "AddValidatorsFromAssemblyContaining" => {
            (generic && arguments == "()")
                || (!generic && arguments.starts_with("(typeof(") && !arguments.contains(','))
        }
        "AddValidatorsFromAssembly" => {
            arguments == "(Assembly.GetExecutingAssembly())"
                || (arguments.starts_with("(typeof(") && arguments.ends_with(".Assembly)"))
                    && !arguments.contains(',')
        }
        _ => false,
    };
    if whole && container_of(node).is_some() {
        Ok(true)
    } else {
        Err(format!(
            "{}: how the validators are registered is not read ({method})",
            file.path
        ))
    }
}

/// The names declared inside the method, numbered in the order they appear,
/// with the given names set first: two bodies that differ only in how they
/// name things give the same text.
pub(super) fn canon(text: &str, node: Node<'_>, given: &BTreeMap<&str, &str>) -> String {
    let mut declared: BTreeSet<&str> = BTreeSet::new();
    for at in walk(node) {
        let name = match at.kind() {
            "variable_declarator" => at.child_by_field_name("name"),
            "lambda_expression" => at.child_by_field_name("parameters"),
            _ => None,
        };
        if let Some(name) = name {
            declared.extend(
                walk(name)
                    .into_iter()
                    .filter(|n| n.child_count() == 0 && n.kind().ends_with("identifier"))
                    .map(|n| syntax::source(n, text)),
            );
            if name.child_count() == 0 {
                declared.insert(syntax::source(name, text));
            }
        }
    }
    let mut numbers: BTreeMap<&str, usize> = BTreeMap::new();
    let mut out = String::new();
    for at in walk(node) {
        if at.child_count() != 0 || at.kind().ends_with("comment") {
            continue;
        }
        let written = syntax::source(at, text);
        let member = at.parent().is_some_and(|p| {
            p.kind() == "member_access_expression" && p.child_by_field_name("name") == Some(at)
        });
        match given.get(written) {
            Some(name) if !member => out.push_str(name),
            _ if !member && declared.contains(written) => {
                let next = numbers.len();
                let number = *numbers.entry(written).or_insert(next);
                out.push_str(&format!("${number}"));
            }
            _ => out.push_str(written),
        }
        out.push(' ');
    }
    out
}

/// The bodies of `Handle` that run the validators and nothing else.
fn templates() -> Vec<String> {
    let context = "var context = new ValidationContext<TRequest>(request);";
    let results = [
        "var failures = validators.Select(v => v.Validate(context)).SelectMany(r => r.Errors).Where(f => f != null).ToList();",
        "var failures = validators.Select(v => v.Validate(context)).SelectMany(r => r.Errors).ToList();",
        "var results = await Task.WhenAll(validators.Select(v => v.ValidateAsync(context, token))); var failures = results.SelectMany(r => r.Errors).Where(f => f != null).ToList();",
        "var results = await Task.WhenAll(validators.Select(v => v.ValidateAsync(context, token))); var failures = results.Where(r => r.Errors.Any()).SelectMany(r => r.Errors).ToList();",
    ];
    let thrown = "throw new ValidationException(failures);";
    let mut checks = Vec::new();
    for test in [
        "failures.Count != 0",
        "failures.Count > 0",
        "failures.Any()",
    ] {
        checks.push(format!("if ({test}) {{ {thrown} }}"));
        checks.push(format!("if ({test}) {thrown}"));
    }
    let nexts = [
        "return await next(request, token);",
        "return await next();",
        "return await next(token);",
    ];
    let mut out = Vec::new();
    for found in results {
        for check in &checks {
            for next in nexts {
                let body = format!("{context} {found} {check}");
                out.push(format!("{body} {next}"));
                out.push(format!("if (validators.Any()) {{ {body} }} {next}"));
            }
        }
    }
    out
}

fn canonical_templates() -> &'static BTreeSet<String> {
    static ALL: std::sync::LazyLock<BTreeSet<String>> = std::sync::LazyLock::new(|| {
        let given = BTreeMap::from([
            ("TRequest", "$T"),
            ("request", "$request"),
            ("next", "$next"),
            ("token", "$token"),
            ("validators", "$validators"),
        ]);
        templates()
            .iter()
            .filter_map(|body| {
                let text = format!("class C {{ async void H() {{ {body} }} }}");
                let tree = syntax::parse(&text)?;
                let block = walk(tree.root_node())
                    .into_iter()
                    .find(|n| n.kind() == "block")?;
                Some(canon(&text, block, &given))
            })
            .collect()
    });
    &ALL
}

/// The base list of a class that is a validation behaviour, or `None`.
fn validation(file: &Read<'_>, class: Node<'_>) -> Option<Range<usize>> {
    if class.kind() != "class_declaration" || class.has_error() {
        return None;
    }
    let mut type_params = Vec::new();
    let mut primary = Vec::new();
    let mut bases = None;
    let mut body = None;
    for part in named_children(class) {
        match part.kind() {
            "modifier" => {
                if !matches!(file.text(part), "public" | "internal" | "sealed") {
                    return None;
                }
            }
            "identifier" => {}
            "type_parameter_list" => {
                type_params = named_children(part)
                    .into_iter()
                    .map(|p| file.text(p))
                    .collect();
            }
            "parameter_list" => primary = named_children(part),
            "base_list" => bases = Some(part),
            "declaration_list" => body = Some(part),
            "type_parameter_constraints_clause" => {}
            _ => return None,
        }
    }
    let [request, response] = type_params.as_slice() else {
        return None;
    };
    let bases = bases?;
    let written = file.tight(bases);
    if written != format!(":IPipelineBehavior<{request},{response}>") {
        return None;
    }
    // A constraint leaves some requests out: only the ones every request meets.
    for clause in named_children(class) {
        if clause.kind() != "type_parameter_constraints_clause" {
            continue;
        }
        let written = file.tight(clause);
        let held = written.strip_prefix(&format!("where {request}:"))?;
        let held = held.replace(&format!("IRequest<{response}>"), "IBaseRequest");
        if !held
            .split(',')
            .all(|c| matches!(c, "notnull" | "IMessage" | "IBaseRequest"))
        {
            return None;
        }
    }
    let mut fields = Vec::new();
    let mut constructor = None;
    let mut handle = None;
    for member in named_children(body?) {
        match member.kind() {
            "field_declaration" => fields.push(member),
            "constructor_declaration" if constructor.is_none() => constructor = Some(member),
            "method_declaration" if handle.is_none() => handle = Some(member),
            _ => return None,
        }
    }
    let wanted = format!("IEnumerable<IValidator<{request}>>");
    let parameters = match constructor {
        Some(c) if primary.is_empty() => named_children(c.child_by_field_name("parameters")?),
        None => primary.clone(),
        Some(_) => return None,
    };
    let [injected] = parameters.as_slice() else {
        return None;
    };
    if file.tight_field(*injected, "type") != wanted {
        return None;
    }
    let injected = file.field(*injected, "name");
    // Where the validators are kept: the parameter, or one field of it.
    let copies = |value: &str| {
        value == injected
            || value == format!("[..{injected}]")
            || value == format!("{injected}.ToList()")
            || value == format!("{injected}.ToArray()")
    };
    let kept = match (fields.as_slice(), constructor) {
        ([], None) => injected.to_owned(),
        ([field], None) => {
            let declarator = walk(*field)
                .into_iter()
                .find(|n| n.kind() == "variable_declarator")?;
            let written = file.tight(declarator);
            let (name, value) = written.split_once('=')?;
            copies(value).then(|| name.to_owned())?
        }
        ([field], Some(c)) => {
            let declarator = walk(*field)
                .into_iter()
                .find(|n| n.kind() == "variable_declarator")?;
            let name = file.text(declarator);
            if name.contains('=') {
                return None;
            }
            let held = c.child_by_field_name("body")?;
            let statements = match held.kind() {
                "block" => named_children(held),
                _ => vec![held],
            };
            let [one] = statements.as_slice() else {
                return None;
            };
            let written = file.tight(*one);
            let (left, value) = written.trim_end_matches(';').split_once('=')?;
            let left = left.trim_start_matches("this.");
            (left == name.trim() && copies(value)).then(|| name.trim().to_owned())?
        }
        _ => return None,
    };
    let handle = handle?;
    if child(handle, "attribute_list").is_some() || file.field(handle, "name") != "Handle" {
        return None;
    }
    let returns = file.tight_field(handle, "returns");
    let returns = returns.trim_start_matches("System.Threading.Tasks.");
    if returns != format!("Task<{response}>") && returns != format!("ValueTask<{response}>") {
        return None;
    }
    let (mut message, mut next, mut token) = (None, None, None);
    for p in named_children(handle.child_by_field_name("parameters")?) {
        let ty = file.tight_field(p, "type");
        let name = file.field(p, "name");
        let slot = if ty == *request {
            &mut message
        } else if ty == format!("RequestHandlerDelegate<{response}>")
            || ty == format!("MessageHandlerDelegate<{request},{response}>")
            || ty == format!("MessageHandlerDelegate<{response}>")
        {
            &mut next
        } else if ty == "CancellationToken" {
            &mut token
        } else {
            return None;
        };
        if slot.replace(name).is_some() {
            return None;
        }
    }
    let given = BTreeMap::from([
        (*request, "$T"),
        (message?, "$request"),
        (next?, "$next"),
        (token?, "$token"),
        (kept.as_str(), "$validators"),
    ]);
    if given.len() != 5 {
        return None;
    }
    let block = handle
        .child_by_field_name("body")
        .filter(|b| b.kind() == "block")?;
    canonical_templates()
        .contains(&canon(file.text, block, &given))
        .then(|| bases.byte_range())
}

/// The marker and the base list of a behaviour whose `Handle` starts with
/// `if (request is Marker) { return await next(..); }` and that does nothing
/// else for such a request: its constructor takes contexts and loggers only and
/// it has no other member.
fn read_through(
    files: &[Read<'_>],
    file: &Read<'_>,
    class: Node<'_>,
) -> Option<(String, Range<usize>)> {
    if class.kind() != "class_declaration" || class.has_error() {
        return None;
    }
    let (mut types, mut primary, mut bases, mut body) = (Vec::new(), Vec::new(), None, None);
    for part in named_children(class) {
        match part.kind() {
            "modifier" => {
                matches!(file.text(part), "public" | "internal" | "sealed").then_some(())?;
            }
            "identifier" | "type_parameter_constraints_clause" | "comment" => {}
            "type_parameter_list" => {
                types = named_children(part)
                    .into_iter()
                    .map(|p| file.text(p))
                    .collect();
            }
            "parameter_list" => primary = named_children(part),
            "base_list" => bases = Some(part),
            "declaration_list" => body = Some(part),
            _ => return None,
        }
    }
    let [request, response] = types.as_slice() else {
        return None;
    };
    let bases = bases?;
    (file.tight(bases) == format!(":IPipelineBehavior<{request},{response}>")).then_some(())?;
    primary
        .into_iter()
        .filter(|p| p.kind() != "comment")
        .all(|p| {
            let written = file.field(p, "type");
            written.starts_with("ILogger<") || is_context(files, written, 0)
        })
        .then_some(())?;
    let members: Vec<Node<'_>> = named_children(body?)
        .into_iter()
        .filter(|m| m.kind() != "comment")
        .collect();
    let [handle] = members.as_slice() else {
        return None;
    };
    (handle.kind() == "method_declaration"
        && file.field(*handle, "name") == "Handle"
        && child(*handle, "attribute_list").is_none())
    .then_some(())?;
    let parameters: Vec<Node<'_>> = named_children(handle.child_by_field_name("parameters")?)
        .into_iter()
        .filter(|p| p.kind() != "comment")
        .collect();
    let [asked, next, token] = parameters.as_slice() else {
        return None;
    };
    (file.field(*asked, "type") == *request).then_some(())?;
    let delegate = file.tight_field(*next, "type");
    let with_request = delegate == format!("MessageHandlerDelegate<{request},{response}>");
    (with_request || delegate == format!("RequestHandlerDelegate<{response}>")).then_some(())?;
    let block = handle
        .child_by_field_name("body")
        .filter(|b| b.kind() == "block")?;
    let first = named_children(block)
        .into_iter()
        .find(|s| s.kind() != "comment")?;
    (first.kind() == "if_statement" && first.child_by_field_name("alternative").is_none())
        .then_some(())?;
    let asked = file.field(*asked, "name");
    let condition = first.child_by_field_name("condition")?;
    let words: Vec<&str> = file.text(condition).split_whitespace().collect();
    let [left, "is", marker] = words.as_slice() else {
        return None;
    };
    (*left == asked).then_some(())?;
    // The one interface of this name in the project.
    let declared: Vec<&str> = files
        .iter()
        .flat_map(|f| {
            walk(f.tree.root_node())
                .into_iter()
                .filter(|n| n.kind().ends_with("_declaration") && f.field(*n, "name") == *marker)
                .map(|n| n.kind())
        })
        .collect();
    (declared == ["interface_declaration"]).then_some(())?;
    let then: Vec<Node<'_>> = named_children(first.child_by_field_name("consequence")?)
        .into_iter()
        .filter(|s| s.kind() != "comment")
        .collect();
    let [only] = then.as_slice() else {
        return None;
    };
    let next = file.field(*next, "name");
    let expected = match with_request {
        true => format!(
            "return await {next}({asked},{});",
            file.field(*token, "name")
        ),
        false => format!("return await {next}();"),
    };
    (file.tight(*only) == expected).then(|| ((*marker).to_owned(), bases.byte_range()))
}

/// Whether the project class of this name is a `DbContext`, through its bases.
fn is_context(files: &[Read<'_>], name: &str, depth: usize) -> bool {
    depth < 6
        && files.iter().any(|f| {
            walk(f.tree.root_node()).into_iter().any(|n| {
                n.kind() == "class_declaration"
                    && f.field(n, "name") == name
                    && child(n, "base_list").is_some_and(|list| {
                        named_children(list).into_iter().any(|b| {
                            let written = f.text(b);
                            let head = written.split(['<', '(']).next().unwrap_or(written).trim();
                            head == "DbContext" || is_context(files, head, depth + 1)
                        })
                    })
            })
        })
}

/// The transaction this request runs in; `None` for one passed on as it is.
/// [`passes`] has already refused one that no transaction is written for.
pub(super) fn transaction(file: &File<'_, '_>, request: &Symbol) -> Option<saving::Transaction> {
    let kept = file.index.settings.get(super::path::AROUND);
    let pipeline = super::path::read(kept.map(String::as_str)).pipeline;
    let (behaviour, written) = pipeline.writes.iter().next()?;
    let marker = pipeline.through.get(behaviour)?;
    (!marks(file, request, marker)).then(|| written.clone())
}

fn marks(file: &File<'_, '_>, request: &Symbol, marker: &str) -> bool {
    request.bases.iter().any(|base| {
        file.project
            .find(base, Some(request))
            .is_some_and(|found| found.kind == SymbolKind::Interface && found.name == marker)
    })
}

/// Whether every behaviour that only passes some requests on passes this one.
pub(super) fn passes(file: &File<'_, '_>, request: &Symbol) -> Result<(), String> {
    let kept = file.index.settings.get(super::path::AROUND);
    let application = super::path::read(kept.map(String::as_str));
    for (behaviour, marker) in &application.pipeline.through {
        let marked = marks(file, request, marker);
        let written = saving::opens_on(file.project.facts().map(|f| f.dialect()))
            && application.pipeline.writes.len() == 1
            && application.pipeline.writes.contains_key(behaviour);
        if !marked && !written {
            return Err(format!(
                "`{behaviour}` does more than pass `{}` on: it has no `{marker}`",
                request.name
            ));
        }
    }
    Ok(())
}

/// What runs before the handler of one request: the statements, empty when no
/// behaviour validates or the request has no validator.
pub(super) fn checks(file: &File<'_, '_>, request: &Symbol) -> Result<String, String> {
    let application = super::path::read(
        file.index
            .settings
            .get(super::path::AROUND)
            .map(String::as_str),
    );
    let pipeline = &application.pipeline;
    if let Some(why) = &pipeline.blocked {
        return Err(why.clone());
    }
    passes(file, request)?;
    if pipeline.validation.is_empty() {
        return Ok(String::new());
    }
    let Some(validator) = validators(file, request)? else {
        return Ok(String::new());
    };
    super::validators::write(file, validator)?;
    let of = file
        .project
        .layout
        .type_path(&validator.id)
        .ok_or_else(|| format!("`{}` has no place in the output", validator.name))?;
    // Each behaviour of the list validates on its own, and the first that
    // fails ends the request.
    let one = format!(
        "{{\n            let mut failures = Vec::new();\n            {of}::new()?.conv_validate(&message, \"\", &mut failures)?;\n            if !failures.is_empty() {{\n                return Err(AppError::validation(failures));\n            }}\n        }}\n        "
    );
    Ok(one.repeat(pipeline.validation.len()))
}

/// The validators that run for one request, or why they cannot be run.
pub(super) fn validators<'a>(
    file: &File<'a, '_>,
    request: &Symbol,
) -> Result<Option<&'a Symbol>, String> {
    let all: Vec<&'a Symbol> = file
        .project
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .filter(|s| is_type(s.kind))
        .collect();
    // Every class that validates, through any base of the project.
    let mut names: BTreeSet<&str> =
        BTreeSet::from(["IValidator", "AbstractValidator", "InlineValidator"]);
    loop {
        let before = names.len();
        for class in &all {
            if class.bases.iter().any(|b| names.contains(head(b))) {
                names.insert(class.name.as_str());
            }
        }
        if names.len() == before {
            break;
        }
    }
    let mut found = None;
    for class in &all {
        if !class.bases.iter().any(|b| names.contains(head(b))) {
            continue;
        }
        let target = super::validators::target(class)
            .filter(|_| class.kind == SymbolKind::Class && class.type_params.is_empty())
            .and_then(|written| file.project.ty(written, Some(class)));
        let Some(Ty::Class(id)) = target else {
            return Err(format!(
                "`{}` is a validator of a shape that is not read",
                class.name
            ));
        };
        if id == request.id && found.replace(*class).is_some() {
            return Err(format!(
                "`{}` has more than one validator, and their order is not known",
                request.name
            ));
        }
    }
    Ok(found)
}
