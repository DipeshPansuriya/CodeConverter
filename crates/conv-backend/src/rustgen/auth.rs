//! The login module of a generated project (rule book 2.17):
//! `templates/conv_auth.rs`. A project gets it only when its login is converted
//! (`KARAN_REVIEWED_LOGIN`).

/// The module as a generated project would get it.
pub(crate) const TEMPLATE: &str = include_str!("templates/conv_auth.rs");

/// Beside it, only for a project whose password hasher is converted.
pub(crate) const PASSWORDS: &str = include_str!("templates/conv_token.rs");

#[cfg(test)]
mod tests {
    use std::process::Command;

    /// Exact versions, the ones approved for generated projects.
    const DEPENDENCIES: &str = r#"base64 = "=0.23.1"
getrandom = "=0.4.4"
hmac = "=0.13.0"
pbkdf2 = { version = "=0.13.0", default-features = false, features = ["hmac"] }
serde = { version = "=1.0.230", features = ["derive"] }
serde_json = "=1.0.157"
sha1 = "=0.11.0"
sha2 = "=0.11.3"
subtle = "=2.6.1"
uuid = { version = "=1.29.3", features = ["v4"] }
"#;

    /// The module against what ASP.NET Core 10 answered and wrote
    /// (`testdata/auth_golden.json`): tokens, headers, bodies, password values.
    #[test]
    #[ignore = "builds a crate with hmac and sha2: needs the crates in the cargo cache"]
    fn login_module_answers_as_aspnet_did() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        std::fs::create_dir(root.join("src")).expect("src");
        let manifest = format!(
            "[package]\nname = \"auth-probe\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
             [dependencies]\n{DEPENDENCIES}\n[workspace]\n"
        );
        std::fs::write(root.join("Cargo.toml"), manifest).expect("manifest");
        std::fs::write(root.join("src/conv_auth.rs"), super::TEMPLATE).expect("module");
        std::fs::write(
            root.join("src/main.rs"),
            include_str!("testdata/auth_probe.rs"),
        )
        .expect("main");
        std::fs::write(
            root.join("golden.json"),
            include_str!("testdata/auth_golden.json"),
        )
        .expect("golden");
        let target = std::env::var_os("CONV_AUTH_TARGET")
            .map_or_else(|| root.join("target"), std::path::PathBuf::from);
        let status = Command::new(env!("CARGO"))
            .args(["run", "--quiet", "--offline"])
            .env("CARGO_TARGET_DIR", target)
            .current_dir(root)
            .status()
            .expect("cargo");
        assert!(
            status.success(),
            "the login module differs from the recording"
        );
    }
}
