//! The `Db` module of a project with a database (row 2901), and its crates.
//! `templates/conv_db.rs` holds all three databases; lines between `//@name`
//! and `//@end` are kept for that database only.

/// The setting that names the database; present only where one is certain.
pub(crate) const DATABASE: &str = "database";

/// Where the module goes.
pub(crate) const FILE: &str = "src/conv_db.rs";
const TEMPLATE: &str = concat!(
    include_str!("templates/conv_db.rs"),
    include_str!("templates/conv_db_track.rs"),
    include_str!("templates/conv_db_server.rs")
);

/// The module for one of `sqlite`, `postgres`, `sqlserver`.
pub(crate) fn module(dialect: &str) -> String {
    let mut keep: Vec<bool> = Vec::new();
    let mut out = String::new();
    for line in TEMPLATE.lines() {
        let mark = line.trim_start();
        if mark == "//@end" {
            keep.pop();
        } else if let Some(names) = mark.strip_prefix("//@") {
            keep.push(names.split(' ').any(|n| n == dialect));
        } else if keep.iter().all(|k| *k) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Whether `text` is the fixed module, unchanged, so it needs no check.
pub(crate) fn is_database_module(text: &str) -> bool {
    ["sqlite", "postgres", "sqlserver"]
        .iter()
        .any(|d| module(d) == text)
}

/// The `[dependencies]` lines the module adds, exact versions.
pub(crate) fn dependencies(dialect: &str) -> &'static str {
    match dialect {
        "sqlite" => {
            "sqlx = { version = \"=0.9.1\", default-features = false, features = [\"runtime-tokio\", \"sqlite\"] }\n"
        }
        "postgres" => {
            "sqlx = { version = \"=0.9.1\", default-features = false, features = [\"runtime-tokio\", \"postgres\", \"chrono\", \"uuid\", \"rust_decimal\", \"tls-rustls-ring-native-roots\"] }\n"
        }
        "sqlserver" => concat!(
            "tiberius = { version = \"=0.13.0\", default-features = false, features = [\"tds73\", \"chrono\", \"rust_decimal\", \"rustls\"] }\n",
            "bb8-tiberius = { version = \"=0.17.0\", default-features = false, features = [\"with-tokio\", \"tls\"] }\n",
            "bb8 = \"=0.9.1\"\n",
            "tokio-util = { version = \"=0.7.20\", features = [\"compat\"] }\n",
        ),
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    const DIALECTS: [&str; 3] = ["sqlite", "postgres", "sqlserver"];

    mod server {
        include!("templates/conv_db_server.rs");

        #[test]
        fn a_fetch_of_no_rows_is_told_from_the_others() {
            let sql = "SELECT [a] ORDER BY [a] OFFSET @P1 ROWS FETCH NEXT @P12 ROWS ONLY";
            assert!(takes_nothing(sql, |n| n == 12));
            assert!(!takes_nothing(sql, |n| n == 1));
            assert!(!takes_nothing("SELECT TOP(@P1) [a]", |_| true));
            assert!(!takes_nothing("SELECT [a] OFFSET @P1 ROWS", |_| true));
        }

        #[test]
        fn string_keys_that_ef_takes_for_one_are_told() {
            assert!(one_key_to_ef("abc", "ABC"));
            assert!(one_key_to_ef("abc", "abc "));
            assert!(!one_key_to_ef("abc", "abc"));
            assert!(!one_key_to_ef("abc", "abd"));
        }

        #[test]
        fn a_lost_transaction_is_told_from_one_that_goes_on() {
            assert!(transaction_over(Some(1205), None));
            assert!(transaction_over(None, None));
            assert!(transaction_over(Some(3609), Some(0)));
            assert!(!transaction_over(Some(2627), None));
            assert!(!transaction_over(Some(2627), Some(1)));
        }
    }

    #[test]
    fn each_database_gets_a_module_that_parses_and_never_changes_tables() {
        for dialect in DIALECTS {
            let text = module(dialect);
            assert!(!text.contains("//@"), "{dialect}");
            syn::parse_file(&text).unwrap_or_else(|e| panic!("{dialect}: {e}"));
            let upper = text.to_uppercase();
            for word in [
                "CREATE TABLE",
                "ALTER TABLE",
                "DROP TABLE",
                "CREATE_IF_MISSING(TRUE)",
                "MIGRATE!",
                "SQLX::MIGRATE",
                ".SORT",
            ] {
                assert!(!upper.contains(word), "{dialect}: {word}");
            }
            assert!(!dependencies(dialect).is_empty());
        }
        assert!(module("sqlite").contains("EF_DECIMAL"));
        assert!(!module("sqlite").contains("tiberius"));
        assert!(!module("sqlserver").contains("sqlx"));
        // EF writes an update and a delete so: a table with a trigger refuses it.
        assert!(module("sqlserver").contains(r#"ONE_ROW: &str = " OUTPUT 1";"#));
        assert!(module("sqlite").contains(r#"ONE_ROW: &str = "";"#));
    }

    /// A small crate around the module, run or only checked by cargo, offline.
    fn crate_for(dialect: &str, main: &str, command: &str) {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        std::fs::create_dir(root.join("src")).expect("src");
        let manifest = format!(
            "[package]\nname = \"db-probe\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
             [dependencies]\n{}tokio = {{ version = \"=1.55.0\", features = [\"macros\", \"rt-multi-thread\", \"net\"] }}\n\
             serde_json = \"1\"\nchrono = \"0.4\"\nuuid = \"1\"\nrust_decimal = \"=1.43.0\"\n\n[workspace]\n",
            dependencies(dialect)
        );
        std::fs::write(root.join("Cargo.toml"), manifest).expect("manifest");
        // The trial's lock file: versions that are in the local cache.
        std::fs::write(
            root.join("Cargo.lock"),
            include_str!("../../../../spikes/b2s/Cargo.lock"),
        )
        .expect("lock");
        std::fs::write(root.join(FILE), module(dialect)).expect("module");
        std::fs::write(root.join("src/main.rs"), main).expect("main");
        let target = std::env::var_os("CONV_DB_TARGET")
            .map_or_else(|| root.join("target"), std::path::PathBuf::from);
        let status = Command::new(env!("CARGO"))
            .arg(command)
            .args(["--quiet", "--offline"])
            .env("CARGO_TARGET_DIR", target)
            .current_dir(root)
            .status()
            .expect("cargo");
        assert!(status.success(), "{dialect}: cargo {command} failed");
    }

    #[test]
    #[ignore = "builds a crate with sqlx: needs the crates in the cargo cache"]
    fn db_module_on_sqlite() {
        crate_for("sqlite", include_str!("testdata/db_sqlite.rs"), "run");
    }

    #[test]
    #[ignore = "needs a PostgreSQL server: CONV_TEST_PG holds a .NET connection string"]
    fn db_module_on_postgresql() {
        assert!(std::env::var_os("CONV_TEST_PG").is_some(), "CONV_TEST_PG");
        crate_for("postgres", include_str!("testdata/db_postgres.rs"), "run");
    }

    #[test]
    #[ignore = "needs a SQL Server: spikes/b2sql/probe.sh"]
    fn db_module_on_sqlserver() {
        assert!(
            std::env::var_os("ConnectionStrings__Probe").is_some(),
            "ConnectionStrings__Probe"
        );
        crate_for("sqlserver", include_str!("testdata/db_sqlserver.rs"), "run");
    }

    /// Row 3024 (M3): a caller that hangs up. `CONV_TEST_DB` is the .NET
    /// connection string of a throwaway database of that kind.
    #[test]
    #[ignore = "needs a throwaway database: CONV_TEST_DB"]
    fn db_hang_up_on_sqlite() {
        hang_up("sqlite");
    }

    #[test]
    #[ignore = "needs a throwaway PostgreSQL: CONV_TEST_DB"]
    fn db_hang_up_on_postgresql() {
        hang_up("postgres");
    }

    fn hang_up(dialect: &str) {
        assert!(std::env::var_os("CONV_TEST_DB").is_some(), "CONV_TEST_DB");
        crate_for(dialect, include_str!("testdata/db_hangup.rs"), "run");
    }

    /// Row 3030 (L14): `Command Timeout` of the address stops a statement.
    #[test]
    #[ignore = "needs a throwaway database: CONV_TEST_DB"]
    fn db_time_limit_on_sqlite() {
        time_limit("sqlite");
    }

    #[test]
    #[ignore = "needs a throwaway PostgreSQL: CONV_TEST_DB"]
    fn db_time_limit_on_postgresql() {
        time_limit("postgres");
    }

    fn time_limit(dialect: &str) {
        assert!(std::env::var_os("CONV_TEST_DB").is_some(), "CONV_TEST_DB");
        crate_for(dialect, include_str!("testdata/db_time_limit.rs"), "run");
    }

    /// The same module where there is no server.
    #[test]
    #[ignore = "builds a crate with tiberius: needs the crates in the cargo cache"]
    fn db_module_compiles_for_sqlserver() {
        crate_for(
            "sqlserver",
            "#![allow(dead_code)]\nmod conv_db;\nmod conv_runtime {\n    #[derive(Clone, Default)]\n    pub struct Scope;\n}\nfn main() {}\n",
            "check",
        );
    }
}
