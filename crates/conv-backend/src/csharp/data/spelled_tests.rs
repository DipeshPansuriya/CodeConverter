//! Row 2969: what the data and saving rules read is the code, however it is
//! spelled; comments, `@` and the inside of a literal are not code.

use conv_core::model::SourceFile;

use super::read::Code;
use super::{DataModel, build, chains, dialect, save_hook, writes};

fn model_of(files: &[(&str, &str)]) -> DataModel {
    let files: Vec<SourceFile> = files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect();
    let (sources, projects): (Vec<&SourceFile>, Vec<&SourceFile>) =
        files.iter().partition(|f| f.path.ends_with(".cs"));
    super::model(&sources, &projects)
}

const CONTEXT: &str = "public class Db : DbContext { public DbSet<Article> Articles { get; set; } \
    protected override void OnModelCreating(ModelBuilder b) { b.ApplyConfiguration(new Map()); } }";

/// The columns of `Article` and whether it is certain.
fn article(members: &str, configure: &str) -> (Vec<String>, String, bool) {
    let code = format!(
        "{CONTEXT}\npublic class Article {{ public int Id {{ get; set; }} {members} }}\n\
         public class Map : IEntityTypeConfiguration<Article> {{ \
         public void Configure(EntityTypeBuilder<Article> builder) {{ {configure} }} }}"
    );
    let model = model_of(&[("A/M.cs", &code)]);
    let entity = model
        .entities
        .iter()
        .find(|e| e.class == "Article")
        .unwrap();
    let columns = entity.columns.iter().map(|c| c.name.clone()).collect();
    (columns, entity.table.clone(), entity.certain())
}

const SLUG: &str = "public string Slug { get; set; }";

#[test]
fn a_name_is_read_without_its_at_sign() {
    let (columns, table, _) = article("public string @event { get; set; }", "");
    assert_eq!(columns, ["Id", "event"]);
    assert_eq!(table, "Articles");
    let code = format!(
        "{CONTEXT}\n[@Table(\"posts\")] public class @Article {{ public int Id {{ get; set; }} }}\n\
         public class Map : IEntityTypeConfiguration<Article> {{ \
         public void Configure(EntityTypeBuilder<Article> builder) {{ }} }}"
    );
    let model = model_of(&[("A/M.cs", &code)]);
    assert_eq!(model.entities[0].class, "Article");
    assert_eq!(model.entities[0].table, "posts");
}

#[test]
fn a_name_given_in_code_is_that_name_or_a_doubt() {
    let set = |to: &str| format!("builder.Property(x => x.Slug).HasColumnName({to});");
    let (columns, ..) = article(SLUG, &set("nameof(Article.Slug /* was Name */)"));
    assert_eq!(columns, ["Id", "Slug"]);
    let (columns, _, certain) = article(SLUG, &set("@\"a slug\""));
    assert_eq!((columns[1].as_str(), certain), ("a slug", true));
    let (columns, _, certain) = article(SLUG, &set("\"a\\\\b\""));
    assert_eq!((columns[1].as_str(), certain), ("a\\b", true));
    assert!(!article(SLUG, &set("Names.Slug")).2);
    assert!(!article(SLUG, "builder.Property(x => x.Slug).IsRequired(Flags.No);").2);
    let (columns, _, certain) = article(&format!("[Column(/* slug */ @\"a=b\")] {SLUG}"), "");
    assert_eq!((columns[1].as_str(), certain), ("a=b", true));
    assert!(!article(&format!("[Column(Names.Slug)] {SLUG}"), "").2);
}

#[test]
fn a_connection_string_keeps_what_its_literal_says() {
    let code = "class S { void M(IServiceCollection s, IConfiguration configuration) { \
        s.AddDbContext<Db>(o => o.UseSqlServer(configuration[\"Db\"] ?? \"Server=.\\\\SQL  EXPRESS\")); } }";
    let file = SourceFile::new("A/S.cs", code);
    let found = super::address::of(&Code::of(&[&file], &[]), super::Dialect::SqlServer);
    assert_eq!(
        found.unwrap().fallback.as_deref(),
        Some("Server=.\\SQL  EXPRESS")
    );
}

#[test]
fn an_accessor_is_told_by_its_keyword() {
    let (columns, ..) = article("public string Extra { [Obsolete(\"set\")] get; }", "");
    let (plain, ..) = article("public string Extra { get; }", "");
    assert_eq!(columns, plain);
}

#[test]
fn what_stands_in_a_comment_excuses_no_statement() {
    assert!(
        !article(
            SLUG,
            "Helper.Rename(builder /* .SetPropertyAccessMode( */);"
        )
        .2
    );
    assert!(!article(SLUG, "Helper.Rename(builder, \".SetPropertyAccessMode(\");").2);
    assert!(
        !article(
            SLUG,
            "var x = Helper.Rename(builder /* .Metadata.FindNavigation( */);"
        )
        .2
    );
    let kept = "var n = builder.Metadata.FindNavigation(nameof(Article.Tags)); \
        n.SetPropertyAccessMode(PropertyAccessMode.Field);";
    assert!(article(SLUG, kept).2);
}

#[test]
fn a_directive_is_a_line_of_code() {
    let named = |name: &str| format!("builder.Property(x => x.Slug).HasColumnName(\"{name}\");\n");
    let inside = format!("/*\n#if NEVER\n*/\n{}/*\n#endif\n*/\n", named("kept"));
    assert_eq!(article(SLUG, &inside).0, ["Id", "kept"]);
    let spelled = format!(
        "\n#if!NEVER\n{}#else\n{}#endif\n",
        named("built"),
        named("left")
    );
    assert_eq!(article(SLUG, &spelled).0, ["Id", "built"]);
    let spaced = format!("\n# if(NEVER)\n{}#endif\n", named("left"));
    assert_eq!(article(SLUG, &spaced).0, ["Id", "Slug"]);
}

#[test]
fn a_symbol_in_an_xml_comment_is_not_defined() {
    let code = format!(
        "{CONTEXT}\npublic class Article {{ public int Id {{ get; set; }} {SLUG} }}\n\
         public class Map : IEntityTypeConfiguration<Article> {{ \
         public void Configure(EntityTypeBuilder<Article> builder) {{\n#if OLD\n\
         builder.ToTable(\"old\");\n#endif\n }} }}"
    );
    let project = "<Project><!-- <DefineConstants>OLD</DefineConstants> --></Project>";
    let model = model_of(&[("A/M.cs", &code), ("A/A.csproj", project)]);
    assert_eq!(model.entities[0].table, "Articles");
}

#[test]
fn an_extension_is_read_by_its_this_modifier() {
    let extension = |head: &str, by: &str| {
        format!(
            "public static class X{by} {{ public static IQueryable<Article> Sorted({head} \
             IQueryable<Article> q) => q.OrderBy(x => x.{by}); }}"
        )
    };
    let names = |code: &str| -> Vec<String> {
        let file = SourceFile::new("A/X.cs", code);
        let chains = chains::of(&Code::of(&[&file], &[]));
        chains.into_iter().map(|c| c.name).collect()
    };
    assert_eq!(names(&extension("this\t", "Id")), ["Sorted"]);
    assert_eq!(names(&extension("/* a */ this", "Id")), ["Sorted"]);
    // Two of one name: neither is picked.
    let two = extension("this", "Id") + &extension("this\n", "Slug");
    assert_eq!(names(&two), Vec::<String>::new());
    let two = extension("this", "Id") + &extension("this", "Slug").replace("Sorted", "@Sorted");
    assert_eq!(names(&two), Vec::<String>::new());
}

/// What the writes of `Article` are refused or distrusted for.
fn saved(extra: &str) -> (Option<String>, Option<String>) {
    let text = format!("public class Article {{ public int Id {{ get; set; }} }}\n{extra}");
    let db = "public partial class Db : DbContext { public DbSet<Article> Articles { get; set; } }";
    let files = [
        SourceFile::new("A/Db.cs", db),
        SourceFile::new("A/M.cs", text),
    ];
    let sources: Vec<&SourceFile> = files.iter().collect();
    let code = Code::of(&sources, &[]);
    let model = DataModel {
        entities: build::entities(&code),
        dialect: dialect::of(&code).0,
        found: Vec::new(),
        dialect_note: String::new(),
    };
    let found = writes::of(&model, &code, &sources);
    let one = found.iter().find(|w| w.class == "Article").unwrap();
    (one.refused.clone(), one.unknown.clone())
}

#[test]
fn what_changes_a_save_is_found_however_it_is_spelled() {
    assert_eq!(saved(""), (None, None));
    for spelled in [
        "class A { void M(Db db) { db.SavingChanges+= On; } }",
        "class A { void M(Db db) { db.@SavedChanges\n+= On; } }",
        "class A { void M(Db db) { db.ChangeTracker.Auto\u{200b}DetectChangesEnabled = false; } }",
    ] {
        assert!(saved(spelled).0.is_some(), "{spelled}");
    }
    for spelled in [
        "class A { public override bool/* */Equals(object o) => true; }",
        "class A { public override System.Boolean Equals(object o) => true; }",
        "class A { public override Int32 @GetHashCode() => 1; }",
        "public partial class Db { public override EntityEntry /* SaveChangesAsync( */ Add(object e) => null; }",
        "public partial class /* */ Db { public override EntityEntry Add(object e) => null; }",
        "public partial class @Db { public override ChangeTracker ChangeTracker => null; }",
        "class S { void M(IServiceCollection s) { s.AddDbContext<Db>(o => { o.UseSqlite(c /* ) */); o.UseSnakeCaseNamingConvention(); }); } }",
        "class S { void M(IServiceCollection s) { s.AddDbContext<Db>(o => { o.UseSqlite(\")\"); o.UseSnakeCaseNamingConvention(); }); } }",
    ] {
        assert!(saved(spelled).1.is_some(), "{spelled}");
    }
    let elsewhere = "class S { void M(S s) { s.AddDbContext<Db>(o => o.UseSqlite(\"(\")); \
        s.Configure(o => o.AddInterceptors(x)); } \
        void N(S s) { s.AddDbContext<Other>(o => o.UseSqlite(c /* ( */)); s.Add(o => o.AddInterceptors(x)); } }";
    assert!(saved(elsewhere).0.is_some());
}

fn hook(prefix: &str, field: &str, before: &str) -> Option<save_hook::Conflict> {
    let context = format!(
        r#"public class Db : DbContext {{
    private static readonly string[] Unique = ["{field}"];
    public override async Task<int> SaveChangesAsync(CancellationToken cancellationToken = default)
    {{
        try {{ return await base.SaveChangesAsync(cancellationToken); }}
        catch (DbUpdateException exception) when (exception.InnerException is
            SqliteException {{ SqliteExtendedErrorCode: 2067 or 1555 }} or SqlException {{ Number: 2601 or 2627 }})
        {{
            var detail = exception.InnerException.Message;
            var field = Unique.FirstOrDefault(name =>
                detail.Contains($"{prefix}{{name}}", StringComparison.Ordinal));
            if (field == null) {{ throw; }}
            throw new Taken(HttpStatusCode.Conflict, field.ToLowerInvariant(), Errors.InUse);
        }}
    }}
}}"#
    );
    let errors = format!(
        "{before}public static class Errors {{ public const string InUse = \"in  use\"; }}"
    );
    let files = [
        SourceFile::new("A/Db.cs", context),
        SourceFile::new("A/E.cs", errors),
    ];
    let sources: Vec<&SourceFile> = files.iter().collect();
    save_hook::of("Db", &sources)
}

#[test]
fn the_save_override_keeps_its_literals_exactly() {
    let found = hook("Articles.", "slug", "").unwrap();
    assert_eq!(found.prefixes, ["Articles."]);
    assert_eq!(found.fields, ["slug"]);
    assert_eq!(found.message, "in  use");
    assert_eq!(hook("Arti cles.", "slug", ""), None);
    assert_eq!(hook("Articles.", "sl ug", ""), None);
    let commented = "// const string InUse = \"old\";\n";
    assert_eq!(
        hook("Articles.", "slug", commented).unwrap().message,
        "in  use"
    );
}
