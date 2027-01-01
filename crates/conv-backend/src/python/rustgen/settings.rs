//! `src/py_settings.rs`: the names read from the environment and the defaults
//! of the code. A value that may be a secret is never written.

use std::collections::BTreeSet;

use crate::python::data::env_prefix;
use crate::python::index::subscripted;
use crate::rustgen::ident;

use super::models::{Models, Ty, one, plain_of};

const SECRET: [&str; 14] = [
    "pass",
    "auth",
    "private",
    "cred",
    "secret",
    "password",
    "passwd",
    "pwd",
    "key",
    "token",
    "credential",
    "dsn",
    "database",
    "salt",
];

pub(super) fn file<'a>(models: &mut Models<'_, 'a>) -> String {
    let index = models.index;
    let mut out = String::from(
        "//! The settings of the project: names from the environment, defaults from the\n\
         //! code. A default that may be a secret is left out. The `.env` file of the\n\
         //! original is not read.\n",
    );
    let mut names = BTreeSet::new();
    for (class, c) in index.classes.iter().enumerate() {
        if !models.is_settings(class) {
            continue;
        }
        let prefix = env_prefix(index, class);
        let mut lineage = index.lineage(class);
        lineage.reverse();
        let mut fields: Vec<(&str, usize, _, _)> = Vec::new();
        for at in lineage {
            let of = &index.classes[at];
            for (name, annotation, value) in &of.fields {
                let Some(annotation) = annotation else {
                    continue;
                };
                if name.starts_with('_') || *name == "model_config" {
                    continue;
                }
                let entry = (*name, of.outer, *annotation, *value);
                match fields.iter_mut().find(|f| f.0 == *name) {
                    Some(kept) => *kept = entry,
                    None => fields.push(entry),
                }
            }
        }
        let name = if index.classes.iter().filter(|o| o.name == c.name).count() > 1 {
            format!("{}{class}", c.name)
        } else {
            c.name.to_owned()
        };
        let (mut declared, mut read) = (String::new(), String::new());
        for (field, scope, annotation, value) in fields {
            let env = format!("{prefix}{field}").to_ascii_uppercase();
            let written = index.source(scope, annotation);
            let ty = models.ty(scope, annotation, &[]).ok();
            let list = subscripted(annotation)
                .is_some_and(|_| matches!(&ty, Some(Ty::List(of)) if **of == Ty::Str));
            let (rust, parse) = match ty.as_ref().map(plain_of) {
                Some(Ty::Int) => ("i64", "v.trim().parse().ok()"),
                Some(Ty::Float) => ("f64", "v.trim().parse().ok()"),
                Some(Ty::Bool) => ("bool", "v.trim().to_lowercase().parse().ok()"),
                _ if list => ("Vec<String>", "serde_json::from_str(&v).ok()"),
                _ => ("String", "Some(v)"),
            };
            let secret = written.contains("Secret")
                || written.contains("Dsn")
                || SECRET
                    .iter()
                    .any(|mark| field.to_ascii_lowercase().contains(mark));
            let default = value.filter(|_| !secret).and_then(|value| {
                let ty = ty.as_ref().map(plain_of)?;
                // An enum is kept as the text of its value.
                if let Ty::Enum(class) = ty {
                    let member = index.source(scope, value).rsplit('.').next()?;
                    let members = &models.found.get(class)?.members;
                    let (_, text) = members.iter().find(|(n, _)| n == member)?;
                    return Some(format!("String::from({text:?})"));
                }
                if let Some(text) = models.literal(scope, value, ty) {
                    return (!text.contains("://")).then_some(text);
                }
                None
            });
            let note = match (&default, value, secret) {
                (_, Some(_), true) => " // secret: the default is not written",
                (None, Some(_), false) => " // its default is not a literal: not written",
                _ => "",
            };
            declared.push_str(&format!(
                "    /// `{env}`: {}\n    pub {}: Option<{rust}>,{note}\n",
                one(written).replace('`', ""),
                ident(field)
            ));
            let or = default.map_or(String::new(), |d| format!(".or_else(|| Some({d}))"));
            read.push_str(&format!(
                "            {}: std::env::var({env:?}).ok().and_then(|v| {parse}){or},\n",
                ident(field)
            ));
            names.insert(env);
        }
        out.push_str(&format!(
            "\n/// {}:{}\npub struct {name} {{\n{declared}}}\n\nimpl {name} {{\n    pub fn from_env() -> Self {{\n        Self {{\n{read}        }}\n    }}\n}}\n",
            index.modules[c.module].file.path, c.line
        ));
    }
    out
}
