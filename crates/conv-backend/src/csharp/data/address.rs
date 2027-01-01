//! Where the old app takes its connection string from: the argument of
//! `UseSqlite`, `UseNpgsql` or `UseSqlServer`. A shape that is not read gives no
//! address, and then no statement is written.

use tree_sitter::Node;

use super::Dialect;
use super::query::Address;
use super::read::{Code, all, string_of, text as node_text};

fn text<'s>(source: &'s str, node: Node<'_>) -> &'s str {
    node_text(node, source)
}

const CHANGES_READS: &[&str] = &[
    "UseLazyLoadingProxies",
    "IMaterializationInterceptor",
    "DbCommandInterceptor",
    "IQueryExpressionInterceptor",
    "DbConnectionInterceptor",
    "ReplaceService",
];

/// How many names are followed to their value.
const DEEPEST: usize = 6;

pub(super) fn of(code: &Code<'_>, dialect: Dialect) -> Result<Address, String> {
    let method = match dialect {
        Dialect::Sqlite => "UseSqlite",
        Dialect::Postgres => "UseNpgsql",
        Dialect::SqlServer => "UseSqlServer",
    };
    for (file, _) in &code.files {
        // Each of these changes what a query reads or returns.
        if let Some(name) = CHANGES_READS.iter().find(|n| file.text.contains(*n)) {
            return Err(format!("`{name}` changes what a query gives"));
        }
    }
    let mut found: Option<Address> = None;
    for (file, tree) in &code.files {
        let source = file.text.as_str();
        for call in all(tree.root_node()) {
            if call.kind() != "invocation_expression" || design_time(source, call) {
                continue;
            }
            let Some(function) = call.child_by_field_name("function") else {
                continue;
            };
            let named = function
                .child_by_field_name("name")
                .is_some_and(|n| text(source, n) == method);
            if !named {
                continue;
            }
            let mut address = Address::default();
            let argument = call
                .child_by_field_name("arguments")
                .and_then(|a| a.named_child(0))
                .and_then(|a| a.named_child(0))
                .ok_or_else(|| format!("`{method}` is called without a connection string"))?;
            read(source, argument, &mut address, 0)
                .ok_or_else(|| format!("the connection string of `{method}` is not read"))?;
            if found.as_ref().is_some_and(|before| *before != address) {
                return Err(format!("`{method}` is given two connection strings"));
            }
            found = Some(address);
        }
    }
    found.ok_or_else(|| format!("no call of `{method}` is seen"))
}

/// Inside a factory that only the `dotnet ef` tool runs.
fn design_time(source: &str, mut node: Node<'_>) -> bool {
    while let Some(parent) = node.parent() {
        if parent.kind() == "class_declaration"
            && parent.children(&mut parent.walk()).any(|c| {
                c.kind() == "base_list" && text(source, c).contains("IDesignTimeDbContextFactory")
            })
        {
            return true;
        }
        node = parent;
    }
    false
}

/// Appends what `node` asks, in its order. `None` for a shape that is not read.
fn read(source: &str, node: Node<'_>, out: &mut Address, depth: usize) -> Option<()> {
    if depth > DEEPEST || out.fallback.is_some() {
        return None;
    }
    let first = |n: Node<'_>| -> Option<String> {
        let argument = n.named_child(0)?.named_child(0)?;
        (argument.kind() == "string_literal")
            .then(|| string_of(argument, source))
            .flatten()
    };
    match node.kind() {
        "string_literal" => {
            out.fallback = Some(string_of(node, source)?);
            Some(())
        }
        "binary_expression" => {
            let operator = node.child_by_field_name("operator")?;
            (text(source, operator) == "??").then_some(())?;
            read(source, node.child_by_field_name("left")?, out, depth + 1)?;
            read(source, node.child_by_field_name("right")?, out, depth + 1)
        }
        "element_access_expression" => {
            let list = node.child_by_field_name("subscript")?;
            let receiver = text(source, node.child_by_field_name("expression")?);
            receiver.ends_with("onfiguration").then_some(())?;
            out.keys.push(first(list)?);
            Some(())
        }
        "invocation_expression" => {
            let function = node.child_by_field_name("function")?;
            let name = text(source, function.child_by_field_name("name")?);
            let key = first(node.child_by_field_name("arguments")?)?;
            match name {
                "GetConnectionString" => out.keys.push(format!("ConnectionStrings:{key}")),
                "GetValue<string>" => out.keys.push(key),
                _ => return None,
            }
            Some(())
        }
        "identifier" => {
            let name = text(source, node);
            let mut scope = node;
            while let Some(parent) = scope.parent() {
                scope = parent;
                if matches!(
                    scope.kind(),
                    "method_declaration" | "local_function_statement" | "compilation_unit"
                ) {
                    break;
                }
            }
            let mut values = all(scope).into_iter().filter(|n| {
                n.kind() == "variable_declarator"
                    && n.child_by_field_name("name")
                        .is_some_and(|c| text(source, c) == name)
            });
            let declared = values.next()?;
            let assigned = all(scope).into_iter().any(|n| {
                n.kind() == "assignment_expression"
                    && n.child_by_field_name("left")
                        .is_some_and(|l| text(source, l) == name)
            });
            (values.next().is_none() && !assigned).then_some(())?;
            let value = declared.named_child(1)?;
            read(source, value, out, depth + 1)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use conv_core::model::SourceFile;

    use super::*;

    fn address(body: &str) -> Result<Address, String> {
        let file = SourceFile::new(
            "Program.cs",
            format!("class P {{ void M(IConfiguration configuration) {{ {body} }} }}"),
        );
        of(&Code::of(&[&file], &[]), Dialect::Sqlite)
    }

    #[test]
    fn the_keys_are_asked_in_the_order_of_the_source() {
        let read = address(
            "var c = configuration.GetConnectionString(\"Main\") ?? configuration[\"Old\"]; \
             o.UseSqlite(c ?? \"Data Source=a.db\");",
        )
        .expect("read");
        assert_eq!(read.keys, ["ConnectionStrings:Main", "Old"]);
        assert_eq!(read.fallback.as_deref(), Some("Data Source=a.db"));
    }

    #[test]
    fn an_address_built_by_code_or_two_addresses_are_not_guessed() {
        assert!(address("o.UseSqlite(Build(configuration));").is_err());
        assert!(address("var c = \"a\"; c = Other(); o.UseSqlite(c);").is_err());
        assert!(address("o.UseSqlite(\"a\"); o.UseSqlite(\"b\");").is_err());
        assert!(address("o.UseNpgsql(\"a\");").is_err());
        assert!(address("o.UseSqlite(\"a\").UseLazyLoadingProxies();").is_err());
    }
}
