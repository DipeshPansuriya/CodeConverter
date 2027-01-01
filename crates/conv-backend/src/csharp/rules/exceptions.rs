//! An exception constructor makes an `AppError` (rule 2.10): the status and
//! the message, nothing else. One that keeps more stays a stub.

use conv_core::model::{Symbol, SymbolKind};
use tree_sitter::Node;

use super::body::{self, Body};
use super::constructs;
use super::items::File;
use super::translate::{Tx, chains_this, operator};
use super::types::Ty;
use crate::rustgen::ident;

/// Exceptions of the framework that ASP.NET answers with 500.
const PLAIN_EXCEPTIONS: &[&str] = &[
    "Exception",
    "ApplicationException",
    "SystemException",
    "ArgumentException",
    "ArgumentNullException",
    "ArgumentOutOfRangeException",
    "InvalidOperationException",
    "NotSupportedException",
    "NotImplementedException",
    "KeyNotFoundException",
    "FormatException",
];

const FALLBACK: &str = "StatusCode::INTERNAL_SERVER_ERROR";

/// The `HttpStatusCode` of the framework, not a project type of that name.
pub(super) fn is_status(file: &File<'_, '_>, owner: &Symbol, type_name: &str) -> bool {
    type_name == "HttpStatusCode" && file.project.find(type_name, Some(owner)).is_none()
}

fn has_status_name(member: &Symbol) -> bool {
    matches!(member.kind, SymbolKind::Property | SymbolKind::Field)
        && member.name.contains("Status")
}

/// Whether the exception may answer another status than the constructor says:
/// it has a status of its own that the constructor does not set, or passes none
/// to a base that may set one.
fn answers_otherwise(file: &File<'_, '_>, owner: &Symbol, given: bool, set: &[String]) -> bool {
    let own = file
        .project
        .members(&owner.id)
        .iter()
        .any(|m| has_status_name(m) && !set.contains(&m.name));
    own || (!given
        && owner.bases.iter().any(|base| {
            let name = base.rsplit('.').next().unwrap_or(base);
            match file.project.find(base, Some(owner)) {
                Some(found) => found.kind != SymbolKind::Interface,
                None => !PLAIN_EXCEPTIONS.contains(&name) && name.ends_with("Exception"),
            }
        }))
}

/// A parameter with the name and Rust type it is written with.
struct Param {
    source: String,
    name: String,
    ty: Ty,
    status: bool,
}

fn params_of(file: &File<'_, '_>, owner: &Symbol, member: &Symbol) -> Option<Vec<Param>> {
    member
        .params
        .iter()
        .map(|p| {
            let status = is_status(file, owner, &p.type_name);
            let ty = if status {
                // No other rule may read it: only the forms below do.
                Ty::Unmapped
            } else {
                file.project.ty(&p.type_name, Some(owner))?
            };
            Some(Param {
                source: p.name.clone(),
                name: ident(&p.name),
                ty,
                status,
            })
        })
        .collect()
}

pub(super) fn constructor<'t>(
    file: &mut File<'_, 't>,
    owner: &Symbol,
    member: &Symbol,
    node: Node<'t>,
) -> Body {
    let Some(params) = params_of(file, owner, member) else {
        return Body::Stub {
            code: "BE-X008",
            signature: None,
        };
    };
    let written: Vec<String> = params
        .iter()
        .map(|p| {
            let ty = if p.status {
                "axum::http::StatusCode".to_owned()
            } else {
                file.project.rust(&p.ty, &file.uses)
            };
            format!("{}: {ty}", p.name)
        })
        .collect();
    let allow = if params
        .iter()
        .any(|p| p.name.chars().any(char::is_uppercase))
    {
        "    #[allow(non_snake_case)]\n"
    } else {
        ""
    };
    let name = file
        .project
        .layout
        .placed(&member.id)
        .map_or_else(|| ident(&member.name), |p| p.name.clone());
    let signature = format!(
        "{allow}    {}fn {name}({}) -> AppError",
        body::visibility(owner, member),
        written.join(", ")
    );
    match made(file, owner, member, node, &params) {
        Some((value, codes)) => {
            let text = format!("{signature} {{\n        {value}\n    }}\n");
            let account = constructs::recorded(node.child_by_field_name("body"), &[], &text, true);
            Body::Text {
                signature,
                text,
                codes,
                account,
            }
        }
        None => Body::Stub {
            code: "BE-X007",
            signature: Some(signature),
        },
    }
}

/// The expression the constructor returns, and its codes.
fn made<'t>(
    file: &mut File<'_, 't>,
    owner: &Symbol,
    member: &Symbol,
    node: Node<'t>,
    params: &[Param],
) -> Option<(String, Vec<&'static str>)> {
    let chain = body::children(node)
        .into_iter()
        .find(|c| c.kind() == "constructor_initializer");
    let arguments: Vec<Node<'t>> = chain
        .and_then(|c| {
            body::children(c)
                .into_iter()
                .find(|a| a.kind() == "argument_list")
        })
        .map(|list| {
            body::children(list)
                .into_iter()
                .filter_map(|a| a.named_child(0))
                .collect()
        })
        .unwrap_or_default();
    let statements = node
        .child_by_field_name("body")
        .map(body::children)
        .unwrap_or_default();
    if chain.is_some_and(chains_this) {
        return if statements.is_empty() {
            chained(file, owner, member, node, params, &arguments)
        } else {
            None
        };
    }
    // The body may keep the status it is given, and nothing else.
    let mut set = Vec::new();
    let mut passed: Option<&Param> = None;
    for statement in statements {
        let assignment =
            (statement.kind() == "expression_statement").then(|| statement.named_child(0))??;
        if assignment.kind() != "assignment_expression" || operator(file, assignment) != "=" {
            return None;
        }
        let left = body::text(file, assignment.child_by_field_name("left")?);
        let property = left.strip_prefix("this.").unwrap_or(left).to_owned();
        let right = body::text(file, assignment.child_by_field_name("right")?);
        let param = params.iter().find(|p| p.source == right)?;
        let kept = file.project.members(&owner.id).iter().any(|m| {
            m.name == property
                && matches!(m.kind, SymbolKind::Property | SymbolKind::Field)
                && (has_status_name(m) || m.type_name.as_deref() == Some("HttpStatusCode"))
        });
        if !kept || passed.replace(param).is_some() {
            return None;
        }
        set.push(property);
    }
    let mut tx = Tx::new(file, owner, node, Ty::Unit);
    for param in params {
        tx.declare(&param.source, param.name.clone(), param.ty.clone(), true);
    }
    let mut status = None;
    let mut message = None;
    for argument in arguments {
        let written = body::text(tx.file, argument).to_owned();
        if let Some(found) = body::status_of(&written) {
            status = Some(format!("StatusCode::{found}"));
        } else {
            match tx.expr(argument, Some(&Ty::Str)) {
                Some((code, Ty::Str)) if message.is_none() => message = Some(code),
                _ => return None,
            }
        }
    }
    if let Some(param) = passed {
        if status.is_some() {
            return None;
        }
        status = Some(match &param.ty {
            _ if param.status => param.name.clone(),
            Ty::Int("i32") => format!(
                "u16::try_from({}).ok().and_then(|s| StatusCode::from_u16(s).ok()).unwrap_or({FALLBACK})",
                param.name
            ),
            _ => return None,
        });
    }
    // A status the caller passes in is not a literal of this constructor.
    let takes_status = member
        .params
        .iter()
        .any(|p| matches!(p.type_name.as_str(), "int" | "HttpStatusCode"));
    if status.is_none() && takes_status {
        return None;
    }
    // The status may come from a base or a property that is not read here.
    if answers_otherwise(tx.file, owner, status.is_some(), &set) {
        return None;
    }
    let mut codes: Vec<&'static str> = tx.codes.into_iter().collect();
    if status.is_some() {
        codes.push("BE-W006");
    }
    let status = status.unwrap_or_else(|| FALLBACK.to_owned());
    let message = message.unwrap_or_else(|| "\"\"".into());
    Some((
        format!("AppError::new({status}, {:?}, {message})", owner.name),
        codes,
    ))
}

/// `: this(..)` of the one other constructor with as many parameters.
fn chained<'t>(
    file: &mut File<'_, 't>,
    owner: &Symbol,
    member: &Symbol,
    node: Node<'t>,
    params: &[Param],
    arguments: &[Node<'t>],
) -> Option<(String, Vec<&'static str>)> {
    // With a primary constructor every other one ends in it.
    if !owner.params.is_empty() {
        return to_primary(file, owner, node, params, arguments);
    }
    let mut found = file.project.members(&owner.id).iter().copied().filter(|m| {
        m.kind == SymbolKind::Constructor && m.id != member.id && m.params.len() == arguments.len()
    });
    let target = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let wanted = params_of(file, owner, target)?;
    let name = file.project.layout.placed(&target.id)?.name.clone();
    let mut tx = Tx::new(file, owner, node, Ty::Unit);
    for param in params {
        tx.declare(&param.source, param.name.clone(), param.ty.clone(), true);
    }
    let status_param = |written: &str| params.iter().find(|p| p.status && p.source == written);
    let mut values = Vec::new();
    for (argument, to) in arguments.iter().zip(&wanted) {
        let written = body::text(tx.file, *argument).to_owned();
        let value = if to.status {
            match status_param(&written) {
                Some(p) => p.name.clone(),
                None if written.starts_with("HttpStatusCode.") => {
                    format!("axum::http::StatusCode::{}", body::status_of(&written)?)
                }
                None => return None,
            }
        } else if let Some(p) = written.strip_prefix("(int)").and_then(status_param)
            && to.ty == Ty::Int("i32")
        {
            format!("i32::from({}.as_u16())", p.name)
        } else {
            match tx.expr(*argument, Some(&to.ty)) {
                Some((code, ty)) if ty == to.ty => code,
                _ => return None,
            }
        };
        values.push(value);
    }
    let mut codes: Vec<&'static str> = tx.codes.into_iter().collect();
    codes.push("BE-W006");
    Some((format!("Self::{name}({})", values.join(", ")), codes))
}

/// Which parameter of the primary constructor is the status and which the
/// value the error handler sends: each is the start value of one property, and
/// the class line does nothing else with them.
fn kept_by_primary(file: &File<'_, '_>, owner: &Symbol) -> Option<(usize, usize)> {
    let [first, second] = owner.params.as_slice() else {
        return None;
    };
    let plain = |base: &String| PLAIN_EXCEPTIONS.contains(&base.as_str());
    if !owner.bases.iter().all(plain) {
        return None;
    }
    let status = is_status(file, owner, &first.type_name);
    let value = file
        .project
        .ty(second.type_name.trim_end_matches('?'), Some(owner))
        == Some(Ty::Json);
    if !status || !value {
        return None;
    }
    let started_with = |name: &str| {
        file.project
            .members(&owner.id)
            .iter()
            .filter(|m| {
                m.kind == SymbolKind::Property
                    && body::start_text(file, m).is_some_and(|v| v == name)
            })
            .count()
    };
    // A property with a status name that is not this one could answer.
    let own = file
        .project
        .members(&owner.id)
        .iter()
        .any(|m| has_status_name(m) && body::start_text(file, m) != Some(first.name.as_str()));
    (started_with(&first.name) == 1 && started_with(&second.name) == 1 && !own).then_some((0, 1))
}

/// `new Dictionary<string, ..> { [key] = value }` of texts, or a text.
fn sent<'t>(tx: &mut Tx<'_, '_, 't>, node: Node<'t>) -> Option<String> {
    if node.kind() != "object_creation_expression" {
        return match tx.expr(node, Some(&Ty::Str)) {
            Some((code, Ty::Str)) => Some(code),
            _ => None,
        };
    }
    let written = body::text(tx.file, node.child_by_field_name("type")?).replace(' ', "");
    let listed = match written.as_str() {
        "Dictionary<string,string>" => false,
        "Dictionary<string,string[]>" => true,
        _ => return None,
    };
    let arguments = node.child_by_field_name("arguments");
    if arguments.is_some_and(|a| !body::children(a).is_empty()) {
        return None;
    }
    let text = |tx: &mut Tx<'_, '_, 't>, node: Node<'t>| match tx.expr(node, Some(&Ty::Str)) {
        Some((code, Ty::Str)) => Some(code),
        _ => None,
    };
    let mut pairs = Vec::new();
    for entry in body::children(node.child_by_field_name("initializer")?) {
        if entry.kind() != "assignment_expression" || operator(tx.file, entry) != "=" {
            return None;
        }
        // `[key]` on the left.
        let left = entry.child_by_field_name("left")?;
        if !body::text(tx.file, left).starts_with('[') || left.named_child_count() != 1 {
            return None;
        }
        let mut key = left.named_child(0)?;
        if key.kind() == "argument" {
            key = key.named_child(0)?;
        }
        let key = text(tx, key)?;
        let right = entry.child_by_field_name("right")?;
        let value = if listed {
            if right.kind() != "collection_expression" {
                return None;
            }
            let mut items = Vec::new();
            for item in body::children(right) {
                let mut item = item;
                while matches!(item.kind(), "collection_element" | "expression_element") {
                    item = item.named_child(0)?;
                }
                items.push(text(tx, item)?);
            }
            format!("vec![{}]", items.join(", "))
        } else {
            text(tx, right)?
        };
        pairs.push(format!("({key}, {value})"));
    }
    Some(format!(
        "std::collections::HashMap::from([{}])",
        pairs.join(", ")
    ))
}

/// `: this(status, value)` of the primary constructor.
fn to_primary<'t>(
    file: &mut File<'_, 't>,
    owner: &Symbol,
    node: Node<'t>,
    params: &[Param],
    arguments: &[Node<'t>],
) -> Option<(String, Vec<&'static str>)> {
    let (status_at, value_at) = kept_by_primary(file, owner)?;
    if arguments.len() != 2 {
        return None;
    }
    // Another constructor of two parameters could be the one C# means.
    if file
        .project
        .members(&owner.id)
        .iter()
        .any(|m| m.kind == SymbolKind::Constructor && m.params.len() == 2)
    {
        return None;
    }
    let mut tx = Tx::new(file, owner, node, Ty::Unit);
    for param in params {
        tx.declare(&param.source, param.name.clone(), param.ty.clone(), true);
    }
    let written = body::text(tx.file, arguments[status_at]).to_owned();
    let status = match params.iter().find(|p| p.status && p.source == written) {
        Some(p) => p.name.clone(),
        None if written.starts_with("HttpStatusCode.") => {
            format!("axum::http::StatusCode::{}", body::status_of(&written)?)
        }
        None => return None,
    };
    let value = sent(&mut tx, arguments[value_at])?;
    let mut codes: Vec<&'static str> = tx.codes.into_iter().collect();
    codes.extend(["BE-W003", "BE-W006"]);
    Some((
        format!(
            "AppError::new({status}, {:?}, \"\").with_value(serde_json::to_value({value}).unwrap_or_default())",
            owner.name
        ),
        codes,
    ))
}
