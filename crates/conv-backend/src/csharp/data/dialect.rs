//! Which database the source talks to, and how that database names a column type.

use super::read::{Code, all, string_of, text};
use super::{Column, Entity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Dialect {
    Sqlite,
    Postgres,
    SqlServer,
}

impl Dialect {
    pub fn key(self) -> &'static str {
        match self {
            Dialect::Sqlite => "sqlite",
            Dialect::Postgres => "postgres",
            Dialect::SqlServer => "sqlserver",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dialect::Sqlite => "SQLite",
            Dialect::Postgres => "PostgreSQL",
            Dialect::SqlServer => "SQL Server",
        }
    }

    /// The type EF Core's provider gives the column.
    pub fn store(self, entity: &Entity, column: &Column) -> String {
        if let Some(written) = &column.column_type {
            // Npgsql writes its own name for this alias.
            return match written.strip_prefix("decimal") {
                Some(rest) if self == Dialect::Postgres => format!("numeric{rest}"),
                _ => written.clone(),
            };
        }
        let indexed = entity.key.contains(&column.name)
            || entity
                .foreign
                .iter()
                .any(|f| f.columns.contains(&column.name))
            || entity.unique.iter().any(|u| u.contains(&column.name));
        let cs = column.stored_as.as_deref().unwrap_or(&column.cs);
        let max = column.max_length;
        let pick = |lite: &str, pg: &str, ms: &str| {
            match self {
                Dialect::Sqlite => lite,
                Dialect::Postgres => pg,
                Dialect::SqlServer => ms,
            }
            .to_owned()
        };
        match cs {
            "int" | "uint" => pick("INTEGER", "integer", "int"),
            "long" => pick("INTEGER", "bigint", "bigint"),
            "short" => pick("INTEGER", "smallint", "smallint"),
            "byte" => pick("INTEGER", "smallint", "tinyint"),
            "bool" => pick("INTEGER", "boolean", "bit"),
            "double" => pick("REAL", "double precision", "float"),
            "float" => pick("REAL", "real", "real"),
            "decimal" => {
                let numeric = column.precision.map(|(p, s)| format!("({p},{s})"));
                pick(
                    "TEXT",
                    &format!("numeric{}", numeric.clone().unwrap_or_default()),
                    &format!("decimal{}", numeric.unwrap_or_else(|| "(18,2)".into())),
                )
            }
            "string" => {
                let var = if column.unicode {
                    "nvarchar"
                } else {
                    "varchar"
                };
                let ms = match max {
                    Some(n) => format!("{var}({n})"),
                    None if indexed => {
                        format!("{var}({})", if column.unicode { 450 } else { 900 })
                    }
                    None => format!("{var}(max)"),
                };
                let pg = max.map_or_else(|| "text".into(), |n| format!("character varying({n})"));
                pick("TEXT", &pg, &ms)
            }
            "byte[]" => {
                let ms = match max {
                    Some(n) => format!("varbinary({n})"),
                    None if indexed => "varbinary(900)".into(),
                    None => "varbinary(max)".into(),
                };
                pick("BLOB", "bytea", &ms)
            }
            "DateTime" => pick("TEXT", "timestamp with time zone", "datetime2"),
            "DateTimeOffset" => pick("TEXT", "timestamp with time zone", "datetimeoffset"),
            "DateOnly" => pick("TEXT", "date", "date"),
            "TimeOnly" => pick("TEXT", "time without time zone", "time"),
            "TimeSpan" => pick("TEXT", "interval", "time"),
            "Guid" => pick("TEXT", "uuid", "uniqueidentifier"),
            other => other.to_owned(),
        }
    }
}

const CALLS: [(&str, Dialect); 4] = [
    ("UseSqlite", Dialect::Sqlite),
    ("UseNpgsql", Dialect::Postgres),
    ("UseSqlServer", Dialect::SqlServer),
    ("UseAzureSql", Dialect::SqlServer),
];

/// (chosen, found, the sentence for the report).
pub(super) fn of(code: &Code<'_>) -> (Option<Dialect>, Vec<Dialect>, String) {
    let mut found = Vec::new();
    let mut built = Vec::new();
    let mut defaults = Vec::new();
    let mut other = false;
    for (file, tree) in &code.files {
        for node in all(tree.root_node()) {
            if node.kind() != "invocation_expression" {
                continue;
            }
            let Some(function) = node.child_by_field_name("function") else {
                continue;
            };
            let name = function
                .child_by_field_name("name")
                .map_or("", |n| text(n, &file.text));
            let name = name.split('<').next().unwrap_or(name);
            other |= matches!(name, "UseMySql" | "UseMySQL" | "UseOracle" | "UseCosmos");
            let Some((_, dialect)) = CALLS.iter().find(|c| c.0 == name) else {
                continue;
            };
            built.push(*dialect);
            // `?? "sqlite"` picks the `case "sqlite":` around this call.
            let mut up = node;
            let mut label = None;
            while let Some(parent) = up.parent() {
                if parent.kind() == "switch_section" && label.is_none() {
                    label = all(parent)
                        .iter()
                        .find(|n| n.kind() == "string_literal")
                        .and_then(|n| string_of(*n, &file.text));
                }
                up = parent;
                if up.kind() == "method_declaration" {
                    break;
                }
            }
            if let Some(label) = label
                && text(up, &file.text).contains(&format!("?? \"{label}\""))
            {
                defaults.push(*dialect);
            }
        }
    }
    // Calls in branches this build leaves out are still ones the source can use.
    for (file, _) in &code.files {
        for line in file
            .text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
        {
            found.extend(
                CALLS
                    .iter()
                    .filter(|c| line.contains(&format!(".{}(", c.0)))
                    .map(|c| c.1),
            );
        }
    }
    let built: Vec<Dialect> = {
        let mut built = built;
        built.sort_unstable();
        built.dedup();
        built
    };
    found.sort_unstable();
    found.dedup();
    defaults.sort_unstable();
    defaults.dedup();
    let names: Vec<&str> = found.iter().map(|d| d.name()).collect();
    let chosen = match (built.as_slice(), defaults.as_slice()) {
        _ if other => None,
        ([one], _) => Some(*one),
        (_, [default]) => Some(*default),
        _ => None,
    };
    let note = match chosen {
        _ if found.is_empty() && !other => {
            "Database: no supported provider call in the source.".into()
        }
        Some(d) if found.len() == 1 => format!("Database: {}.", d.name()),
        Some(d) => format!(
            "Database: the source can use {}; {} is its default and is used.",
            names.join(" and "),
            d.name()
        ),
        None if other => "Database: the source calls a provider that is not supported.".into(),
        None => format!(
            "Database: the source can use {} and no default can be told, so none is chosen.",
            names.join(" and ")
        ),
    };
    (chosen, found, note)
}
