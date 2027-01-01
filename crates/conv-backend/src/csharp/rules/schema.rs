//! Schema code of Entity Framework. The new project uses the same database and
//! never creates or changes its tables, so this code is "not needed". Each shape
//! here is narrow: what is not surely schema code stays to be converted.

use conv_core::model::{Symbol, SymbolKind};
use tree_sitter::Node;

use super::body;
use super::items::File;
use super::types::{has, is_type, qualified};

const FRAMEWORK: &str = "Microsoft.EntityFrameworkCore";
/// Bases that make a class a migration, a model snapshot or a design-time
/// factory.
const SCHEMA_BASES: &[&str] = &["Migration", "ModelSnapshot", "IDesignTimeDbContextFactory"];
const MIGRATE: &[&str] = &[
    "Migrate",
    "MigrateAsync",
    "EnsureCreated",
    "EnsureCreatedAsync",
];
/// The calls a database initialiser may make beside them: none writes a row.
const HARMLESS: &[&str] = &[
    "Any",
    "CanConnect",
    "CanConnectAsync",
    "CloseConnection",
    "CloseConnectionAsync",
    "CreateCommand",
    "ExecuteScalar",
    "ExecuteScalarAsync",
    "GetAppliedMigrations",
    "GetAppliedMigrationsAsync",
    "GetDbConnection",
    "GetPendingMigrations",
    "GetPendingMigrationsAsync",
    "IsNpgsql",
    "IsSqlServer",
    "IsSqlite",
    "OpenConnection",
    "OpenConnectionAsync",
    "ToInt32",
];

/// Whether the file of `symbol`, or the whole project, imports the framework.
fn imports_framework(file: &File<'_, '_>, symbol: &Symbol) -> bool {
    let own = file.project.path(&symbol.id);
    file.project.files.iter().any(|f| {
        let here = Some(f.path.as_str()) == own;
        f.imports.iter().any(|i| {
            let namespace = match i.strip_prefix("global ") {
                Some(global) => global,
                None if here => i,
                None => return false,
            };
            namespace.starts_with(FRAMEWORK)
        })
    })
}

/// A migration, a snapshot or a design-time factory, by any part of the class.
pub(super) fn schema_type(file: &File<'_, '_>, class: &Symbol) -> bool {
    let project = &file.project;
    project
        .files
        .iter()
        .flat_map(|f| &f.symbols)
        .filter(|s| {
            is_type(s.kind)
                && s.namespace == class.namespace
                && qualified(&s.id) == qualified(&class.id)
                && (s.id == class.id || (has(s, "partial") && has(class, "partial")))
        })
        .any(|part| {
            part.bases.iter().any(|base| {
                let head = base.split('<').next().unwrap_or(base).trim();
                let name = head.rsplit('.').next().unwrap_or(head);
                SCHEMA_BASES.contains(&name)
                    // Not a type of the project with the same name.
                    && !project.declares(name)
                    && (head.starts_with(FRAMEWORK) || imports_framework(file, part))
            })
        })
}

/// A method that only brings the schema up to date: it takes a context, calls
/// a migration and otherwise only reads.
pub(super) fn initialiser(file: &File<'_, '_>, owner: &Symbol, member: &Symbol) -> bool {
    let context = member
        .params
        .iter()
        .any(|p| is_context(file, &p.type_name, owner, 0));
    if member.kind != SymbolKind::Method || !context || !imports_framework(file, member) {
        return false;
    }
    let Some(node) = file.node(member) else {
        return false;
    };
    let mut migrates = false;
    let mut work = vec![node];
    while let Some(node) = work.pop() {
        let allowed = match node.kind() {
            "invocation_expression" => node.child_by_field_name("function").is_some_and(|f| {
                let written = body::text(file, f);
                let (receiver, name) = written.rsplit_once('.').unwrap_or(("", written));
                let name = name.split('<').next().unwrap_or(name).trim();
                let migration =
                    MIGRATE.contains(&name) && receiver.trim_end().ends_with(".Database");
                migrates |= migration;
                migration || HARMLESS.contains(&name)
            }),
            "assignment_expression" => {
                node.child_by_field_name("left")
                    .is_some_and(|l| body::text(file, l).ends_with(".CommandText"))
                    && node
                        .child_by_field_name("right")
                        .is_some_and(|r| only_reads(file, r, 0))
            }
            "object_creation_expression" => node
                .child_by_field_name("type")
                .is_some_and(|t| body::text(file, t).ends_with("Exception")),
            "implicit_object_creation_expression" | "local_function_statement" => false,
            _ => true,
        };
        if !allowed {
            return false;
        }
        work.extend(body::children(node));
    }
    migrates
}

/// A database context, of the framework or of the project.
fn is_context(file: &File<'_, '_>, written: &str, scope: &Symbol, depth: usize) -> bool {
    let head = written.split('<').next().unwrap_or(written).trim();
    match file.project.find(head, Some(scope)) {
        Some(found) => {
            depth < 8
                && found
                    .bases
                    .iter()
                    .any(|b| is_context(file, b, found, depth + 1))
        }
        None => head.ends_with("DbContext") && !file.project.declares(head),
    }
}

/// SQL text that can only read: one `SELECT` literal, or a choice of them.
fn only_reads(file: &File<'_, '_>, node: Node<'_>, depth: usize) -> bool {
    match node.kind() {
        "string_literal" => {
            let written = body::text(file, node);
            written.starts_with("\"SELECT ") && !written.contains(';')
        }
        "conditional_expression" if depth < 8 => {
            ["consequence", "alternative"].iter().all(|side| {
                node.child_by_field_name(side)
                    .is_some_and(|n| only_reads(file, n, depth + 1))
            })
        }
        _ => false,
    }
}
