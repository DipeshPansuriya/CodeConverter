//! `Cargo.toml`, module files and the other fixed files (rule book section 6).
//! PLAN.md step 6.

use conv_core::model::{Diagnostic, Outcome, OutputFile, Plan};

use super::data::{self, DATABASE};
use super::endpoints::router_file;
use super::entry::{entry_functions, entry_types};
use super::front;
use super::layout::{Layout, MAIN};

/// The line before [`MAIN_FN`] that holds the port.
pub(crate) const PORT_LINE: &str = "const CONV_PORT: u16 = ";

/// The fixed end of `main.rs`.
pub(crate) const MAIN_FN: &str = r#"#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();
    let addr = std::env::var("ADDR").unwrap_or_else(|_| format!("127.0.0.1:{CONV_PORT}"));
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    let local = listener.local_addr()?;
    println!("Listening on http://{local}. 127.0.0.1 is this computer only; ADDR sets another address.");
    let router = conv_front::front(conv_routes::router(), local)?;
    axum::serve(listener, router).await?;
    Ok(())
}
"#;
pub(crate) const RUNTIME: &str = concat!(
    include_str!("templates/conv_runtime.rs"),
    include_str!("templates/conv_json.rs")
);

/// Package names cargo refuses, and those that clash with a dependency.
const RESERVED: &[&str] = &[
    "abstract",
    "alloc",
    "as",
    "async",
    "await",
    "axum",
    "bb8",
    "bb8-tiberius",
    "become",
    "box",
    "break",
    "build",
    "chrono",
    "const",
    "continue",
    "core",
    "crate",
    "deps",
    "do",
    "dyn",
    "else",
    "enum",
    "examples",
    "extern",
    "false",
    "final",
    "fn",
    "for",
    "gen",
    "http-body-util",
    "hyper",
    "hyper-util",
    "if",
    "impl",
    "in",
    "incremental",
    "let",
    "loop",
    "macro",
    "match",
    "mod",
    "move",
    "mut",
    "override",
    "priv",
    "proc-macro",
    "proc_macro",
    "pub",
    "ref",
    "return",
    "rust_decimal",
    "self",
    "serde",
    "serde_json",
    "sqlx",
    "static",
    "std",
    "struct",
    "super",
    "test",
    "tiberius",
    "tokio",
    "tokio-util",
    "tracing",
    "tracing-subscriber",
    "trait",
    "true",
    "try",
    "type",
    "typeof",
    "unsafe",
    "unsized",
    "use",
    "uuid",
    "virtual",
    "where",
    "while",
    "yield",
];

pub(crate) fn package_name(wanted: &str) -> String {
    let name: String = wanted
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if !name.chars().any(|c| c.is_ascii_alphanumeric()) {
        "app".into()
    } else if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        format!("app-{name}")
    } else if RESERVED.contains(&name.as_str()) {
        format!("{name}-app")
    } else {
        name
    }
}

pub(crate) fn cargo_toml(name: &str, database: &str) -> String {
    format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
publish = false
autobins = false        # a source folder "Bin" must not become extra binaries

[[bin]]
name = "{name}"
path = "src/main.rs"

[dependencies]
axum = "=0.8.9"
tokio = {{ version = "=1.55.0", features = ["macros", "rt-multi-thread", "net", "time", "io-util", "sync"] }}
serde = {{ version = "=1.0.230", features = ["derive"] }}
serde_json = "=1.0.157"
tracing = "=0.1.45"
tracing-subscriber = "=0.3.24"
chrono = {{ version = "=0.4.46", features = ["serde"] }}
uuid = {{ version = "=1.29.3", features = ["v4", "serde"] }}
rust_decimal = {{ version = "=1.43.0", features = ["serde-float", "serde-arbitrary-precision"] }}
{front}{database}
[profile.dev]
overflow-checks = false
[profile.release]
overflow-checks = false

[workspace]
"#,
        front = front::DEPENDENCIES
    )
}

/// What `conv_auth.rs` needs beside what every project has.
const LOGIN_DEPENDENCIES: &str = r#"base64 = "=0.23.1"
getrandom = "=0.4.4"
hmac = "=0.13.0"
pbkdf2 = { version = "=0.13.0", default-features = false, features = ["hmac"] }
sha1 = "=0.11.0"
sha2 = "=0.11.3"
subtle = "=2.6.1"
"#;

pub(crate) fn main_rs(modules: &str, port: u16) -> String {
    format!(
        r#"#![allow(dead_code, unused_imports, unused_variables, unused_mut, clippy::new_without_default, clippy::new_ret_no_self)]

mod conv_front;
mod conv_routes;
mod conv_runtime;
{modules}
{PORT_LINE}{port};

{MAIN_FN}"#
    )
}

/// Every file that comes from no source file. `conv_routes.rs` routes the
/// minimal API mappings: the C# rules replace it with `router_file` of their
/// routes. `main.rs` holds the top-level functions of the entry file and
/// `Program_types.rs` its types, both replaced the same way. The files
/// made from sources are written by `convert`.
pub fn scaffold(plan: &Plan) -> Outcome<Vec<OutputFile>> {
    let layout = Layout::new(plan);
    let mut diagnostics = Vec::new();
    let name = package_name(&plan.options.name);
    if name != plan.options.name {
        let message = format!(
            "the project is named {name}: cargo does not take {:?}",
            plan.options.name
        );
        diagnostics.push(Diagnostic::coded("BE-W001", message));
    }
    let router = router_file(plan, &[], Vec::new());
    diagnostics.extend(router.diagnostics);
    // The port of the original, where it is known.
    let port = plan
        .files
        .iter()
        .find_map(|f| f.settings.get("port")?.parse().ok())
        .unwrap_or(5000);
    // The `Db` module and its crates, only for a project with a certain database.
    let database = plan.files.iter().find_map(|f| f.settings.get(DATABASE));
    let mut modules = layout.mod_lines(MAIN);
    if database.is_some() {
        modules = format!("mod conv_db;\n{modules}");
    }
    // Login as in .NET, only for a project whose login is converted.
    let login = plan.files.iter().any(|f| {
        f.settings
            .get("around")
            .and_then(|kept| serde_json::from_str::<serde_json::Value>(kept).ok())
            .is_some_and(|kept| kept["setup"]["jwt"].is_string())
    });
    if login {
        modules = format!("mod conv_auth;\n{modules}");
    }
    let passwords = login
        && plan.files.iter().any(|f| {
            f.settings
                .get("conv_token")
                .and_then(|kept| serde_json::from_str::<serde_json::Value>(kept).ok())
                .is_some_and(|kept| !kept["hasher"].is_null())
        });
    if passwords {
        modules = format!("mod conv_token;\n{modules}");
    }
    let mut dependencies = database.map_or("", |d| data::dependencies(d)).to_owned();
    if login {
        dependencies.push_str(LOGIN_DEPENDENCIES);
    }
    let mut main = OutputFile::text(MAIN, main_rs(&modules, port));
    main.parts.extend(entry_functions(plan, &layout));
    let mut files = vec![
        OutputFile::text("Cargo.toml", cargo_toml(&name, &dependencies)),
        main,
        OutputFile::text("src/conv_runtime.rs", RUNTIME),
        router.value,
    ];
    files.extend(entry_types(plan, &layout));
    if login {
        files.push(OutputFile::text("src/conv_auth.rs", super::auth::TEMPLATE));
    }
    if passwords {
        files.push(OutputFile::text(
            "src/conv_token.rs",
            super::auth::PASSWORDS,
        ));
    }
    if let Some(dialect) = database {
        files.push(OutputFile::text(data::FILE, data::module(dialect)));
    }
    files.extend(
        layout
            .mod_files
            .iter()
            .map(|path| OutputFile::text(path, layout.mod_lines(path))),
    );
    // Every file of `src`: the ones written here and one for each source file.
    let written: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
    let of_sources = layout.files.values().map(|f| f.output_path.as_str());
    let module = front::module(written.iter().map(String::as_str).chain(of_sources));
    // After the manifest, `main.rs` and the runtime.
    files.insert(3, OutputFile::text(front::FILE, module));
    Outcome {
        value: files,
        diagnostics,
    }
}
