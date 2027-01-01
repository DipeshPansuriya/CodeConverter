//! The front to the old app, written into the generated project: its module and
//! the crates it needs. The template is `templates/conv_front.rs`; which side
//! answers an address is decided by `conv_core::front`.

use std::collections::BTreeSet;

/// The module, with the stamps as the tool takes them: one definition.
pub(crate) const TEMPLATE: &str = concat!(
    include_str!("templates/conv_front.rs"),
    "\nmod stamp {\n",
    include_str!("../../../conv-core/src/stamp.rs"),
    "}\n"
);

pub(crate) const FILE: &str = "src/conv_front.rs";

/// One line of the list below the module; `name` is below `src`.
fn built_line(name: &str) -> String {
    format!("    ({name:?}, include_bytes!({name:?})),\n")
}

/// The module of a project whose `src` holds these files: the program then
/// knows what it was built from.
pub(crate) fn module<'a>(files: impl Iterator<Item = &'a str>) -> String {
    let names: BTreeSet<&str> = files
        .filter_map(|path| path.strip_prefix("src/"))
        .filter(|name| name.ends_with(".rs"))
        .chain(["conv_front.rs"])
        .collect();
    let lines: String = names.into_iter().map(built_line).collect();
    format!("{TEMPLATE}{LIST}{lines}];\n")
}

const LIST: &str = "\n/// Written by the tool: the files of `src`.\n\
                    const BUILT_SRC: &[(&str, &[u8])] = &[\n";

/// Whether `text` is the module as this tool writes it, with a list of files
/// of `src` and nothing else.
pub(crate) fn is_module(text: &str) -> bool {
    let list = text
        .strip_prefix(TEMPLATE)
        .and_then(|rest| rest.strip_prefix(LIST))
        .and_then(|rest| rest.strip_suffix("];\n"));
    list.is_some_and(|list| {
        list.split_inclusive('\n').all(|line| {
            let name = line.split('"').nth(1).unwrap_or_default();
            let inside = !name.starts_with('/') && !name.split('/').any(|p| p == "..");
            inside && name.ends_with(".rs") && line == built_line(name)
        })
    })
}

/// What the front needs beside what every project has: the HTTP/1.1 client of
/// `hyper`, which `axum` uses as its server, its adapter for `tokio`, and the
/// reading of a body piece by piece.
pub(crate) const DEPENDENCIES: &str = r#"hyper = { version = "=1.13.1", features = ["client", "http1"] }
hyper-util = { version = "=0.1.22", features = ["tokio"] }
http-body-util = "=0.1.5"
"#;

#[cfg(test)]
mod tests {
    use std::process::Command;

    /// Every rule of the front, against a small old app of the test.
    #[test]
    #[ignore = "builds a crate with axum and hyper: needs the crates in the cargo cache"]
    fn the_front_keeps_its_rules() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        std::fs::create_dir(root.join("src")).expect("src");
        let manifest = format!(
            "[package]\nname = \"front-probe\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
             [dependencies]\naxum = \"=0.8.9\"\nserde_json = \"=1.0.157\"\n\
             tokio = {{ version = \"=1.55.0\", features = [\"macros\", \"rt-multi-thread\", \"net\", \"time\", \"io-util\", \"sync\"] }}\n\
             {}\n[workspace]\n",
            super::DEPENDENCIES
        );
        std::fs::write(root.join("Cargo.toml"), manifest).expect("manifest");
        let module = super::module(["src/main.rs"].into_iter());
        assert!(super::is_module(&module));
        assert!(!super::is_module(&module.replace("main.rs", "../main.rs")));
        assert!(!super::is_module(&format!("{module}fn more() {{}}\n")));
        std::fs::write(root.join("src/conv_front.rs"), module).expect("module");
        std::fs::write(
            root.join("src/main.rs"),
            include_str!("testdata/front_probe.rs"),
        )
        .expect("main");
        let target = std::env::var_os("CONV_FRONT_TARGET")
            .map_or_else(|| root.join("target"), std::path::PathBuf::from);
        let status = Command::new(env!("CARGO"))
            .args(["test", "--quiet", "--offline"])
            .env("CARGO_TARGET_DIR", target)
            .current_dir(root)
            .status()
            .expect("cargo");
        assert!(status.success(), "a rule of the front is broken");
    }
}
