//! N10: what may be built and started outside the box.

use std::fs;
use std::path::Path;

use conv_runner::newapp::{cargo, written};

const LOCK: &str = "version = 4\n\n[[package]]\nname = \"planted\"\nversion = \"0.1.0\"\n";

fn put(out: &Path, file: &str, text: &str) {
    let path = out.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn made() -> tempfile::TempDir {
    let out = tempfile::tempdir().unwrap();
    put(out.path(), "Cargo.toml", &written("planted").unwrap());
    put(out.path(), "Cargo.lock", LOCK);
    out
}

#[test]
fn a_project_as_the_converter_writes_it_is_built_outside_its_folder() {
    let out = made();
    let new = cargo(out.path(), "run").unwrap();
    let real = out.path().canonicalize().unwrap();
    let args = new.command.args.join(" ");
    assert_eq!(new.name, "planted");
    assert!(
        args.starts_with("run --locked --offline --target-dir=/"),
        "{args}"
    );
    assert!(args.contains("build.build-dir="), "{args}");
    assert!(!args.contains(&*real.to_string_lossy()), "{args}");
    assert!(!args.contains("--message-format"), "{args}");
}

/// The converter adds the crate of a project's database to its `Cargo.toml`.
#[test]
fn a_project_with_a_database_is_built_too() {
    let out = made();
    let base = written("planted").unwrap();
    let sqlx = "sqlx = { version = \"=0.9.1\", default-features = false, features = [\"runtime-tokio\", \"sqlite\"] }\n";
    let with = base.replacen("\n\n[profile.dev]", &format!("\n{sqlx}\n[profile.dev]"), 1);
    assert_ne!(with, base);
    put(out.path(), "Cargo.toml", &with);
    cargo(out.path(), "build").unwrap();
    // Only as the converter writes it.
    put(out.path(), "Cargo.toml", &with.replace("=0.9.1", "0.9"));
    assert!(cargo(out.path(), "build").is_err());
}

#[test]
fn nothing_the_folder_brought_is_used() {
    let lock_elsewhere = format!("{LOCK}source = \"git+https://made-up.invalid/x\"\n");
    let manifest = format!(
        "{}[build-dependencies]\nmade = {{ path = \"made\" }}\n",
        written("planted").unwrap()
    );
    for (file, text) in [
        ("build.rs", "fn main() {}"),
        (".cargo/config.toml", "[build]\n"),
        ("rust-toolchain.toml", "[toolchain]\n"),
        ("Cargo.toml", manifest.as_str()),
        ("Cargo.lock", lock_elsewhere.as_str()),
    ] {
        let out = made();
        put(out.path(), file, text);
        let why = cargo(out.path(), "build").unwrap_err();
        let first = file.split('/').next().unwrap();
        assert!(
            why.starts_with("not built:") && why.contains(first),
            "{why}"
        );
    }
    let out = made();
    fs::remove_file(out.path().join("Cargo.lock")).unwrap();
    assert!(
        cargo(out.path(), "build")
            .unwrap_err()
            .contains("not checked")
    );
    // A link is not the file the converter wrote.
    let out = made();
    let elsewhere = made();
    fs::remove_file(out.path().join("Cargo.toml")).unwrap();
    std::os::unix::fs::symlink(
        elsewhere.path().join("Cargo.toml"),
        out.path().join("Cargo.toml"),
    )
    .unwrap();
    assert!(
        cargo(out.path(), "build")
            .unwrap_err()
            .contains("Cargo.toml")
    );
}
