//! The Rust target: names, module tree, scaffold and check results. Shared by
//! the source languages. PLAN.md step 6.

pub(crate) mod auth;
pub(crate) use auth::PASSWORDS as PASSWORDS_MODULE;
pub(crate) use auth::TEMPLATE as LOGIN_MODULE;
pub(crate) use front::is_module as is_front_module;
pub(crate) use front::{FILE as FRONT_FILE, module as front_module};
pub(crate) use scaffold::{cargo_toml, main_rs, package_name};
mod checks;
mod data;
mod endpoints;
mod entry;
mod front;
mod ident;
mod layout;
mod names;
pub(crate) mod reach;
mod routes;
mod scaffold;
mod stub;
#[cfg(test)]
mod tests;

pub use checks::{checks, diagnostics};
pub(crate) use data::{DATABASE, is_database_module};
pub(crate) use data::{
    FILE as DATABASE_FILE, dependencies as database_dependencies, module as database_module,
};
pub use endpoints::router_file;
pub(crate) use endpoints::{CORS, HOSTS, MAPPED, router_with};
pub use ident::{allow_lint, allow_type_lint, ident};
pub(crate) use layout::entry_point;
pub use layout::{Layout, Placed};
pub use names::plan;
pub use routes::{Route, Verb, routes_file};
pub use scaffold::scaffold;
pub(crate) use scaffold::{MAIN_FN, PORT_LINE, RUNTIME};
pub use stub::stub;
