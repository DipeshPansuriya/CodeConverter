//! A request sent to its handler (`mediator.Send`): one method on `Sender` for
//! each request type, written beside the handler. That method is the only way
//! to the handler, so the pipeline behaviours of the project belong in it, in
//! the order they are registered, before the call (`behaviours.rs`). A project
//! with any other behaviour gets methods that stop: a handler is never called
//! past a behaviour.

use conv_core::model::{Symbol, SymbolId, SymbolKind};

use super::body;
use super::items::File;
use super::types::{Project, Ty, has, is_type};
use crate::csharp::data::Dialect;

/// The setting that says why requests cannot be sent.
pub(in crate::csharp) const BEHAVIOURS: &str = "behaviours";

/// Names that put code between a sender and a handler, in the libraries known.
pub(super) const BETWEEN: &[&str] = &[
    "IPipelineBehavior",
    "IStreamPipelineBehavior",
    "PipelineBehaviors",
    "AddBehavior",
    "AddOpenBehavior",
    "AddStreamBehavior",
    "AddOpenStreamBehavior",
    "PreProcessor",
    "PostProcessor",
    "IRequestExceptionHandler",
    "IRequestExceptionAction",
    "MessageExceptionHandler",
    // A handler or a sender put in place of the plain one.
    "<IRequestHandler<",
    "typeof(IRequestHandler",
    "<IMediator",
    "<ISender",
    "typeof(IMediator",
    "typeof(ISender",
    "MediatorImplementationType",
    "Decorate",
];

pub(super) fn blocked<'f>(file: &'f File<'_, '_>) -> Option<&'f str> {
    file.index.settings.get(BEHAVIOURS).map(String::as_str)
}

pub(super) struct Dispatch<'a> {
    /// The method on `Sender`.
    pub(super) method: String,
    pub(super) response: Ty,
    handler: &'a Symbol,
}

/// The one handler of the request. None, or two, is not guessed at.
pub(super) fn of<'a>(project: &Project<'a>, request: &SymbolId) -> Option<Dispatch<'a>> {
    let mut found = None;
    for class in project.files.iter().flat_map(|f| &f.symbols) {
        if !is_type(class.kind) || class.kind == SymbolKind::Interface {
            continue;
        }
        for base in &class.bases {
            let Some((asked, response)) = handled(base) else {
                continue;
            };
            if project.ty(asked, Some(class)) != Some(Ty::Class(request.clone())) {
                continue;
            }
            let response = match response {
                None => Ty::Unit,
                Some(written) => project.ty(written, Some(class))?,
            };
            if found.replace((class, response)).is_some() {
                return None;
            }
        }
    }
    let (handler, response) = found?;
    let path = project.layout.type_path(request)?;
    let name: String = path
        .trim_start_matches("crate::")
        .replace("::", "_")
        .replace("r#", "");
    Some(Dispatch {
        method: format!("send_{name}"),
        response,
        handler,
    })
}

/// `IRequestHandler<Request, Response>` or `IRequestHandler<Request>`.
fn handled(base: &str) -> Option<(&str, Option<&str>)> {
    let inner = base
        .trim()
        .strip_prefix("IRequestHandler<")?
        .strip_suffix('>')?;
    let mut depth = 0usize;
    for (at, c) in inner.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                return Some((inner[..at].trim(), Some(inner[at + 1..].trim())));
            }
            _ => {}
        }
    }
    Some((inner.trim(), None))
}

/// The methods on `Sender` for the requests this class handles.
pub(super) fn methods<'a>(file: &mut File<'a, '_>, class: &'a Symbol) -> String {
    let mut out = String::new();
    let asked: Vec<SymbolId> = class
        .bases
        .iter()
        .filter_map(|base| handled(base))
        .filter_map(|(asked, _)| match file.project.ty(asked, Some(class))? {
            Ty::Class(id) => Some(id),
            _ => None,
        })
        .collect();
    for request in asked {
        let Some(found) = of(&file.project, &request) else {
            continue;
        };
        if found.handler.id != class.id {
            continue;
        }
        let message = file.project.rust(&Ty::Class(request.clone()), &file.uses);
        let response = match &found.response {
            Ty::Unit => "()".to_owned(),
            other => file.project.rust(other, &file.uses),
        };
        let body = match call(file, class, &request, &found.response) {
            Ok(call) => call,
            Err((code, why)) => {
                let note = format!("{}: a request is not sent to it: {why}", class.name);
                file.note(code, note, class);
                format!("let _ = message;\n        Err(AppError::not_converted({code:?}))")
            }
        };
        out.push_str(&format!(
            "impl crate::conv_runtime::Sender {{\n    #[allow(non_snake_case)]\n    pub async fn {}(&self, message: {message}) -> AppResult<{response}> {{\n        {body}\n    }}\n}}\n",
            found.method
        ));
    }
    out
}

/// The call of the handler, or why it cannot be written.
fn call<'a>(
    file: &File<'a, '_>,
    class: &'a Symbol,
    request: &SymbolId,
    response: &Ty,
) -> Result<String, (&'static str, String)> {
    if let Some(why) = blocked(file) {
        return Err((
            "BE-X010",
            format!("pipeline behaviours are not converted ({why})"),
        ));
    }
    let symbol = file
        .project
        .symbol(request)
        .ok_or_else(|| ("BE-X010", "the request type is not read".to_owned()))?;
    let checks = super::behaviours::checks(file, symbol).map_err(|why| {
        (
            "BE-X010",
            format!("its validation is not converted ({why})"),
        )
    })?;
    super::wiring::construct(file, class)?;
    let unknown = || {
        (
            "BE-X007",
            "its Handle method is not one the rules can call".to_owned(),
        )
    };
    let handle = file
        .project
        .members(&class.id)
        .iter()
        .copied()
        .find(|m| m.kind == SymbolKind::Method && m.name == "Handle")
        .ok_or_else(unknown)?;
    if ["virtual", "override", "abstract", "static"]
        .iter()
        .any(|m| has(handle, m))
    {
        return Err(unknown());
    }
    let sig = body::signature(file, class, handle, false).map_err(|_| unknown())?;
    let by_value = sig.params.len() == 1 && !sig.params[0].2;
    if !sig.is_async || !by_value || sig.ret != *response {
        return Err(unknown());
    }
    let path = file
        .project
        .layout
        .type_path(&class.id)
        .ok_or_else(unknown)?;
    let handler = format!("{path}::conv_make(&self.scope)?");
    let Some(around) = super::behaviours::transaction(file, symbol) else {
        return Ok(format!("{checks}{handler}.{}(message).await", sig.name));
    };
    let context = file
        .project
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .find(|s| s.kind == SymbolKind::Class && s.name == around.context);
    let serializable = file
        .project
        .facts()
        .map(|facts| facts.dialect() == Dialect::Sqlite || around.serializable);
    let (Some(context), Some(serializable)) = (context, serializable) else {
        return Err((
            "BE-X010",
            "the database of its transaction is not converted".to_owned(),
        ));
    };
    // A handler that changes a set it holds takes `&mut self`: it is made for
    // this send alone, so nothing else holds it.
    let members = file.project.members(&class.id).to_vec();
    let changes = body::mutating(file, class, &members).contains(&handle.id);
    if changes && !super::wiring::fresh(&file.project, &class.id) {
        return Err((
            "BE-X007",
            "its handler is shared and changes what it holds".to_owned(),
        ));
    }
    Ok(in_transaction(
        &checks,
        changes,
        &handler,
        &super::wiring::context(file, &context.id),
        serializable,
        &sig.name,
    ))
}

/// The call inside the transaction of the source's behaviour: committed after
/// success, rolled back on every error, which is passed on as it is. A request
/// whose caller goes away drops the context, and with it the transaction.
fn in_transaction(
    checks: &str,
    changes: bool,
    handler: &str,
    context: &str,
    serializable: bool,
    method: &str,
) -> String {
    const FAILED: &str = ".map_err(|_| AppError::internal(\"DbException\"))?";
    let (mutable, own) = match changes {
        true => (
            "mut ",
            "std::sync::Arc::get_mut(&mut conv_handler).ok_or_else(|| AppError::internal(\"InvalidOperationException\"))?",
        ),
        false => ("", "conv_handler"),
    };
    format!(
        "{checks}let {mutable}conv_handler = {handler};\n        let scope = &self.scope;\n        let conv_transaction = {context};\n        conv_transaction.begin({serializable}).await{FAILED};\n        match {own}.{method}(message).await {{\n            Ok(result) => {{\n                conv_transaction.commit().await{FAILED};\n                Ok(result)\n            }}\n            Err(error) => {{\n                let _ = conv_transaction.rollback().await;\n                Err(error)\n            }}\n        }}"
    )
}
