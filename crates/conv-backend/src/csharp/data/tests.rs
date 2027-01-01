//! The model read from C# against the schema EF Core itself makes from it.

use std::collections::BTreeSet;

use conv_core::model::SourceFile;

use super::{DataModel, Dialect, Generated, OnDelete, model};

fn file(path: &str, text: &str) -> SourceFile {
    SourceFile::new(path, text)
}

fn project_of(files: Vec<SourceFile>) -> conv_core::model::Project {
    conv_core::model::Project {
        root: std::path::PathBuf::new(),
        files,
        skipped: Vec::new(),
    }
}

fn read(code: &str) -> DataModel {
    let project = file(
        "App/App.csproj",
        "<Project><PropertyGroup><Nullable>enable</Nullable></PropertyGroup></Project>",
    );
    let source = file("App/Model.cs", code);
    model(&[&source], &[&project])
}

/// One line per column, key, foreign key and unique index.
fn of_sql(sql: &str, sqlite: bool) -> BTreeSet<String> {
    let clean = |s: &str| s.replace(['[', ']', '"'], "");
    let mut out = BTreeSet::new();
    let mut table = String::new();
    let list = |line: &str| -> String {
        let inner = line.split_once('(').map_or("", |x| x.1);
        clean(inner.split(')').next().unwrap_or_default())
    };
    for line in sql.lines() {
        let line = line.trim().trim_end_matches(',');
        if let Some(rest) = line.strip_prefix("CREATE TABLE ") {
            table = clean(rest.trim_end_matches(['(', ' ']));
        } else if line.starts_with("CREATE UNIQUE INDEX") {
            let on = line.split_once(" ON ").map_or("", |x| x.1);
            let name = clean(on.split(" (").next().unwrap_or_default());
            out.insert(format!("{name} unique ({})", list(on)));
        } else if let Some(rest) = line.strip_prefix("CONSTRAINT ") {
            if rest.contains(" PRIMARY KEY ") {
                out.insert(format!("{table} pk ({})", list(rest)));
            } else if rest.contains(" UNIQUE ") {
                out.insert(format!("{table} unique ({})", list(rest)));
            } else {
                let (from, to) = rest.split_once(" REFERENCES ").expect("a foreign key");
                let principal = clean(to.split(" (").next().unwrap_or_default());
                let how = match to.split_once(" ON DELETE ").map(|x| x.1) {
                    None => "NONE",
                    Some("CASCADE") => "CASCADE",
                    Some("SET NULL") => "SETNULL",
                    Some(_) => "RESTRICT",
                };
                out.insert(format!("{table} fk ({}) {principal} {how}", list(from)));
            }
        } else if line == ")" || line == ");" {
            table.clear();
        } else if !table.is_empty() && !line.is_empty() {
            let (name, rest) = line.split_once(' ').expect("a column");
            let auto = rest.contains("IDENTITY") || rest.contains("AUTOINCREMENT");
            // PostgreSQL writes no NOT NULL on an identity column.
            let null = if rest.contains("NOT NULL") || auto {
                "required"
            } else {
                "null"
            };
            let cut = rest
                .find(" GENERATED")
                .or_else(|| rest.find(" NOT NULL"))
                .or_else(|| rest.find(" NULL"))
                .unwrap_or(rest.len());
            let auto_word = if auto { " auto" } else { "" };
            out.insert(format!(
                "{table} {} {} {null}{auto_word}",
                clean(name),
                &rest[..cut]
            ));
            if sqlite && rest.contains("PRIMARY KEY") {
                out.insert(format!("{table} pk ({})", clean(name)));
            }
        }
    }
    out
}

fn of_model(found: &DataModel, dialect: Dialect) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let full = |schema: &Option<String>, table: &str| match schema {
        Some(s) if dialect != Dialect::Sqlite => format!("{s}.{table}"),
        _ => table.to_owned(),
    };
    for e in found.entities.iter().filter(|e| e.certain()) {
        let table = full(&e.schema, &e.table);
        for c in &e.columns {
            let null = if c.nullable { "null" } else { "required" };
            let auto = if c.generated == Generated::Identity {
                " auto"
            } else {
                ""
            };
            out.insert(format!(
                "{table} {} {} {null}{auto}",
                c.name,
                dialect.store(e, c)
            ));
        }
        out.insert(format!("{table} pk ({})", e.key.join(", ")));
        for f in &e.foreign {
            let principal = found
                .entities
                .iter()
                .find(|p| p.class == f.principal)
                .map_or_else(String::new, |p| full(&p.schema, &p.table));
            let how = match f.on_delete {
                OnDelete::None => "NONE",
                OnDelete::Cascade => "CASCADE",
                OnDelete::Restrict => "RESTRICT",
                OnDelete::SetNull => "SETNULL",
            };
            out.insert(format!(
                "{table} fk ({}) {principal} {how}",
                f.columns.join(", ")
            ));
        }
        for u in &e.unique {
            out.insert(format!("{table} unique ({})", u.join(", ")));
        }
    }
    out
}

fn same(found: &BTreeSet<String>, ef: &BTreeSet<String>) {
    let missing: Vec<&String> = ef.difference(found).collect();
    let extra: Vec<&String> = found.difference(ef).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "EF has, the model has not: {missing:#?}\nthe model has, EF has not: {extra:#?}"
    );
}

#[test]
fn the_planted_model_matches_ef_on_three_databases() {
    let found = read(include_str!("testdata/Planted.cs"));
    let doubted: Vec<_> = found
        .entities
        .iter()
        .filter(|e| !e.certain())
        .map(|e| (&e.class, &e.uncertain))
        .collect();
    assert!(doubted.is_empty(), "{doubted:#?}");
    for (dialect, sql) in [
        (Dialect::Sqlite, include_str!("testdata/schema-sqlite.sql")),
        (
            Dialect::Postgres,
            include_str!("testdata/schema-postgres.sql"),
        ),
        (
            Dialect::SqlServer,
            include_str!("testdata/schema-sqlserver.sql"),
        ),
    ] {
        same(
            &of_model(&found, dialect),
            &of_sql(sql, dialect == Dialect::Sqlite),
        );
    }
}

/// The trial's copy of the RealWorld model. `Samples` is set under a condition
/// on the provider, which the reader must not guess.
#[test]
fn the_realworld_model_matches_the_trial_schema() {
    let found = read(include_str!("../../../../../spikes/b2s/ef/Model.cs"));
    let doubted: Vec<&str> = found
        .entities
        .iter()
        .filter(|e| !e.certain())
        .map(|e| e.class.as_str())
        .collect();
    assert_eq!(doubted, ["Sample"], "{}", found.describe());
    let ef: BTreeSet<String> = of_sql(
        include_str!("../../../../../spikes/b2s/evidence/schema-sqlserver.sql"),
        false,
    )
    .into_iter()
    .filter(|line| !line.starts_with("Samples "))
    .collect();
    same(&of_model(&found, Dialect::SqlServer), &ef);
}

const HEAD: &str = "class C : DbContext { public DbSet<A> As { get; set; } ";

fn doubt_of(code: &str) -> String {
    let found = read(code);
    let a = found.entities.iter().find(|e| e.class == "A").expect("A");
    assert!(!a.certain(), "{}", found.describe());
    a.uncertain.join("; ")
}

#[test]
fn what_is_not_understood_is_not_certain_and_says_why() {
    let class = "public class A { public int Id { get; set; } public string Name { get; set; } }";
    let with = |body: &str| {
        format!(
            "{HEAD} protected override void OnModelCreating(ModelBuilder m) {{ {body} }} }} {class}"
        )
    };
    for (body, word) in [
        (
            "m.Entity<A>().Property(x => x.Name).HasDefaultValue(\"x\");",
            "HasDefaultValue",
        ),
        (
            "m.Entity<A>().Property(x => x.Name).HasConversion(v => v.Trim(), v => v);",
            "converter",
        ),
        ("m.Entity<A>(b => b.ToView(\"v\"));", "ToView"),
        (
            "foreach (var t in m.Model.GetEntityTypes()) { }",
            "not a plain call",
        ),
        ("m.UseIdentityAlwaysColumns();", "UseIdentityAlwaysColumns"),
    ] {
        assert!(doubt_of(&with(body)).contains(word), "{body}");
    }
    let keyless = format!("{HEAD} }} public class A {{ public string Name {{ get; set; }} }}");
    assert!(doubt_of(&keyless).contains("no key"));
    let odd = format!(
        "{HEAD} }} public class A {{ public int Id {{ get; set; }} public Money Price {{ get; set; }} }}"
    );
    assert!(doubt_of(&odd).contains("Money"));
    let based = format!("{HEAD} }} public class A : Elsewhere {{ public int Id {{ get; set; }} }}");
    assert!(doubt_of(&based).contains("Elsewhere"));
}

#[test]
fn a_global_filter_is_kept_as_written() {
    let found = read(&format!(
        "{HEAD} protected override void OnModelCreating(ModelBuilder m) {{ \
         m.Entity<A>().HasQueryFilter(a => !a.Gone); }} }} \
         public class A {{ public int Id {{ get; set; }} public bool Gone {{ get; set; }} }}"
    ));
    assert_eq!(found.entities[0].filters, ["a => !a.Gone"]);
}

#[test]
fn the_dialect_comes_from_the_source_and_its_default() {
    let one = read("class S { void A(B o) { o.UseNpgsql(x); } }");
    assert_eq!(one.dialect, Some(Dialect::Postgres));
    let both = "class S { void A(B o) { var p = c[\"P\"] ?? \"sqlite\"; switch (p) { \
        case \"sqlite\": o.UseSqlite(x); break; case \"sqlserver\": o.UseSqlServer(x); break; } } }";
    let both = read(both);
    assert_eq!(both.dialect, Some(Dialect::Sqlite));
    assert_eq!(both.found, [Dialect::Sqlite, Dialect::SqlServer]);
    assert!(
        both.dialect_note.contains("default"),
        "{}",
        both.dialect_note
    );
    let unclear = read("class S { void A(B o) { if (x) o.UseSqlite(a); else o.UseNpgsql(b); } }");
    assert_eq!(unclear.dialect, None);
    assert_eq!(read("class S { }").dialect, None);
}

/// The generated project gets the module only with a certain database.
#[test]
fn a_project_gets_the_database_only_where_it_is_certain() {
    use conv_core::convert::Converter;
    use conv_core::model::Options;

    let scaffold = |provider: &str| {
        let project = project_of(vec![
            file(
                "App.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk.Web\"></Project>",
            ),
            file(
                "Program.cs",
                &format!(
                    "var app = WebApplication.CreateBuilder(args); o.{provider}(x); app.Build().Run();"
                ),
            ),
            file(
                "Db.cs",
                "class C : DbContext { public DbSet<A> As { get; set; } } public class A { public int Id { get; set; } }",
            ),
        ]);
        let settings = crate::csharp::CSharp.settings(&project);
        let indexed: Vec<_> = project
            .files
            .iter()
            .map(|f| {
                let mut index = crate::csharp::CSharp.index(f).value;
                index.settings = settings.get(&f.path).cloned().unwrap_or_default();
                index
            })
            .collect();
        let plan = crate::csharp::CSharp
            .plan(
                &indexed,
                &Options {
                    name: "app".into(),
                    llm: false,
                },
            )
            .value;
        let files = crate::csharp::CSharp.scaffold(&plan).value;
        let text = |path: &str| {
            files
                .iter()
                .find(|f| f.path == path)
                .map(|f| f.parts.iter().map(|p| p.text.as_str()).collect::<String>())
        };
        (
            text("Cargo.toml").expect("manifest"),
            text("src/conv_db.rs"),
            text("src/main.rs").expect("main"),
        )
    };
    let (manifest, module, main) = scaffold("UseSqlite");
    // The writer's own safety check takes the fixed module and nothing else.
    let text = module.clone().expect("module");
    let written = |text: String| {
        crate::csharp::CSharp.vet(&[conv_core::model::OutputFile::text("src/conv_db.rs", text)])
    };
    assert_eq!(written(text.clone()), Ok(()));
    assert!(written(format!("{text}#[no_mangle]\nfn x() {{}}\n")).is_err());
    assert!(manifest.contains("sqlx"), "{manifest}");
    assert!(module.expect("module").contains("EF_DECIMAL"));
    assert!(main.contains("mod conv_db;"));
    let (manifest, module, main) = scaffold("UseNothing");
    assert!(
        !manifest.contains("sqlx") && !manifest.contains("tiberius"),
        "{manifest}"
    );
    assert!(module.is_none() && !main.contains("conv_db"));
}

/// Prints the list for a folder: `CONV_DB_PROJECT=<folder>`.
#[test]
#[ignore = "a report helper: needs CONV_DB_PROJECT"]
fn list_the_database_of_a_folder() {
    let root = std::path::PathBuf::from(std::env::var_os("CONV_DB_PROJECT").expect("a folder"));
    let mut files = Vec::new();
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("readable").flatten() {
            let path = entry.path();
            let name = path.to_string_lossy();
            if path.is_dir() {
                folders.push(path.clone());
            } else if [".cs", ".csproj", ".props"]
                .iter()
                .any(|e| name.ends_with(e))
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                let short = path.strip_prefix(&root).expect("inside");
                files.push(file(&short.to_string_lossy(), &text));
            }
        }
    }
    let project = project_of(files);
    println!("{}", super::of_project(&project).describe());
}

#[test]
fn a_provider_behind_if_is_the_one_the_build_takes() {
    let code = "class S { void A(B o) {\n#if (UsePostgreSQL)\n o.UseNpgsql(x);\n#else\n o.UseSqlite(x);\n#endif\n } }";
    let found = read(code);
    assert_eq!(
        found.dialect,
        Some(Dialect::Sqlite),
        "{}",
        found.dialect_note
    );
    assert_eq!(found.found, [Dialect::Sqlite, Dialect::Postgres]);
}

#[test]
fn of_two_classes_with_one_name_the_context_sees_one() {
    let context = file(
        "a/Db.cs",
        "using Real;\nclass C : DbContext { public DbSet<A> As { get; set; } }",
    );
    let real = file(
        "a/A.cs",
        "namespace Real;\npublic class A { public int Id { get; set; } }",
    );
    let other = file(
        "b/A.cs",
        "namespace Screen;\npublic class A { public string Name { get; set; } }",
    );
    let found = model(&[&context, &real, &other], &[]);
    assert!(found.entities[0].certain(), "{}", found.describe());
}

/// Row 3039: `?.` on the navigation found says nothing of the tables, and two
/// classes of one name are told apart by the context that names them, also
/// where another context comes first.
#[test]
fn configured_by_classes_beside_a_second_class_of_one_name() {
    let model = read(
        "using Microsoft.EntityFrameworkCore;
using Domain;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddDbContext<Shop>(o => o.UseSqlServer(\"x\"));
namespace Domain { public class Order { public int Id { get; set; } public string Buyer { get; set; } = \"\";
    private readonly List<Line> _lines = new(); public IReadOnlyCollection<Line> Lines => _lines.AsReadOnly(); }
  public class Line { public int Id { get; set; } } }
namespace Screen { public class Order { public int Seen { get; set; } } }
public class Accounts : DbContext { }
public class Shop : DbContext
{
    public DbSet<Order> Orders { get; set; }
    protected override void OnModelCreating(ModelBuilder b) => b.ApplyConfigurationsFromAssembly(typeof(Shop).Assembly);
}
public class OrderConfiguration : IEntityTypeConfiguration<Order>
{
    public void Configure(EntityTypeBuilder<Order> builder)
    {
        var navigation = builder.Metadata.FindNavigation(nameof(Order.Lines));
        navigation?.SetPropertyAccessMode(PropertyAccessMode.Field);
        builder.ToTable(\"Buying\");
        builder.Property(o => o.Buyer).IsRequired().HasMaxLength(256);
    }
}
",
    );
    let order = model.entities.iter().find(|e| e.class == "Order").unwrap();
    assert!(order.certain(), "{:?}", order.uncertain);
    assert_eq!(order.table, "Buying");
    assert_eq!(order.columns.len(), 2);
}
