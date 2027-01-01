//! Row 2905: the injected `DbContext` and read queries in converted bodies.

use conv_core::model::SourceFile;

use crate::csharp::rules::tests::{codes_of, convert};

const MODEL: &str = r#"#nullable enable
using Microsoft.EntityFrameworkCore;
namespace Shop;
public class Item
{
    public int Id { get; set; }
    public string Name { get; set; } = "";
    public string? Note { get; set; }
    public int Stock { get; set; }
    public bool Hidden { get; set; }
}
public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Item> Items => Set<Item>();
}
"#;

const PROGRAM: &str = r#"using Microsoft.EntityFrameworkCore;
using Shop;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddDbContext<ShopContext>(o => o.UseSqlite(builder.Configuration.GetConnectionString("Shop") ?? "Data Source=shop.db"));
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

/// The whole output for a controller with these members.
fn run(members: &str) -> String {
    let app = format!(
        r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;
namespace Shop;
[Route("items")]
public class ItemsController(ShopContext context) : ControllerBase
{{
{members}
}}
"#
    );
    let converted = convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("Model.cs", MODEL),
        SourceFile::new("Items.cs", app.as_str()),
    ]);
    converted
        .files
        .iter()
        .filter(|(path, _)| path.ends_with("Items.rs"))
        .map(|(_, f)| f.render().text)
        .collect()
}

fn action(body: &str, returns: &str) -> String {
    run(&format!(
        "    [HttpGet]\n    public async Task<{returns}> Get(int least, string? note)\n    {{\n        {body}\n    }}"
    ))
}

#[test]
fn the_context_of_the_request_is_made_for_the_scope() {
    let text = run("    [HttpGet]\n    public int Get() => 1;");
    assert!(
        text.contains(
            "scope.get(|| Ok(crate::conv_db::Context::<ShopContext>::new(&[\"ConnectionStrings:Shop\"], Some(\"Data Source=shop.db\"))))?"
        ),
        "{text}"
    );
    assert!(!text.contains("BE-X003"), "{text}");
}

#[test]
fn an_ordered_list_is_read_with_one_statement() {
    let text = action(
        "return await context.Items.OrderBy(x => x.Id).AsNoTracking().ToListAsync();",
        "List<Item>",
    );
    assert!(
        text.contains(r#"SELECT \"i\".\"Id\", \"i\".\"Name\", \"i\".\"Note\", \"i\".\"Stock\", \"i\".\"Hidden\" FROM \"Items\" AS \"i\" ORDER BY \"i\".\"Id\""#),
        "{text}"
    );
    assert!(text.contains("Note: conv_row.text(2)?"), "{text}");
}

#[test]
fn values_are_bound_and_a_null_value_is_asked_with_is_null() {
    let text = action(
        "return await context.Items.Where(x => x.Stock > least && x.Note == note && !x.Hidden).CountAsync();",
        "int",
    );
    assert!(text.contains("Val::Int(Some(least))"), "{text}");
    assert!(text.contains("IS NULL"), "{text}");
    assert!(!text.contains("unimplemented"), "{text}");
}

/// Row 3039: the old code sends this statement unordered too, and the note
/// says which rows stand on the page is the database's choice.
#[test]
fn paging_without_an_order_is_sent_as_written_and_told() {
    let body = "var list = await context.Items.Take(least).ToListAsync(); return list.Count;";
    let text = action(body, "int");
    assert!(text.contains(r#"FROM \"Items\" AS \"i\" LIMIT "#), "{text}");
    assert!(!text.contains("ORDER BY"), "{text}");
    assert!(!text.contains("unimplemented"), "{text}");
    let app = format!(
        "#nullable enable\nusing Microsoft.AspNetCore.Mvc;\nusing Microsoft.EntityFrameworkCore;\nnamespace Shop;\n[Route(\"items\")]\npublic class ItemsController(ShopContext context) : ControllerBase\n{{\n    [HttpGet]\n    public async Task<int> Get(int least)\n    {{\n        {body}\n    }}\n}}\n"
    );
    let converted = convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("Model.cs", MODEL),
        SourceFile::new("Items.cs", app.as_str()),
    ]);
    let codes = codes_of(&converted, "ItemsController.Get");
    assert!(codes.iter().any(|c| c == "BE-W024"), "{codes:?}");
    assert!(
        !codes.iter().any(|c| c == "HOLE" || c == "STUB"),
        "{codes:?}"
    );
}

#[test]
fn what_is_not_known_leaves_the_body_a_hole() {
    for body in [
        // Client evaluation or an unknown operator.
        "return await context.Items.Where(x => x.Name.Trim() == note).CountAsync();",
        "return await context.Items.Distinct().CountAsync();",
        // `!(a > b)` differs from SQL with nulls.
        "return await context.Items.Where(x => !(x.Stock > least)).CountAsync();",
        // A later tracked query would get the tracked object.
        "var a = await context.Items.ToListAsync(); var b = await context.Items.ToListAsync(); return b.Count;",
        // A name that is not the token could be a condition.
        "return await context.Items.CountAsync(least);",
        // Saving is not written.
        "await context.SaveChangesAsync(); return 1;",
    ] {
        let text = action(body, "int");
        assert!(text.contains("unimplemented!"), "{body}: {text}");
        assert!(!text.contains(".fetch("), "{body}: {text}");
    }
}

#[test]
fn a_list_from_a_query_is_mapped_in_memory() {
    let text = action(
        "var found = await context.Items.OrderBy(x => x.Id).AsNoTracking().ToListAsync();\n        return found?.Select(x => x.Note ?? string.Empty).ToList() ?? new List<string>();",
        "List<string>",
    );
    assert!(text.contains(".map(|x| -> AppResult<_>"), "{text}");
    assert!(!text.contains("unimplemented"), "{text}");
}

#[test]
fn the_token_handed_in_is_left_out() {
    let text = run(
        "    [HttpGet]\n    public async Task<int> Get(CancellationToken stop) => await context.Items.CountAsync(stop);",
    );
    assert!(text.contains("SELECT COUNT(*)"), "{text}");
}

const RELATED: &str = r#"#nullable enable
using System.Text.Json.Serialization;
using Microsoft.EntityFrameworkCore;
namespace Shop;
public class Shelf
{
    public int ShelfId { get; set; }
    public string? Label { get; set; }
    [JsonIgnore]
    public List<Box> Boxes { get; set; } = new();
}
public class Box
{
    public int BoxId { get; set; }
    public int ShelfId { get; set; }
    public Shelf? Shelf { get; set; }
}
public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Shelf> Shelves => Set<Shelf>();
    public DbSet<Box> Boxes => Set<Box>();
}
"#;

fn related(body: &str, returns: &str) -> String {
    let app = format!(
        "#nullable enable\nusing Microsoft.AspNetCore.Mvc;\nusing Microsoft.EntityFrameworkCore;\nnamespace Shop;\n[Route(\"shelves\")]\npublic class ShelvesController(ShopContext context) : ControllerBase\n{{\n    [HttpGet]\n    public async Task<{returns}> Get(int id)\n    {{\n        {body}\n    }}\n}}\n"
    );
    let converted = convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("Model.cs", RELATED),
        SourceFile::new("Shelves.cs", app.as_str()),
    ]);
    converted
        .files
        .iter()
        .filter(|(path, _)| path.ends_with("Shelves.rs"))
        .map(|(_, f)| f.render().text)
        .collect()
}

#[test]
fn a_value_checked_for_null_is_then_read_and_not_before() {
    let found =
        "var found = await context.Items.AsNoTracking().FirstOrDefaultAsync(x => x.Id == least);";
    let checked = action(
        &format!(
            "{found}\n        if (found == null) {{ return string.Empty; }}\n        return found.Name;"
        ),
        "string",
    );
    assert!(!checked.contains("unimplemented"), "{checked}");
    for body in [
        format!("{found}\n        return found.Name;"),
        format!(
            "{found}\n        if (found != null) {{ return string.Empty; }}\n        return found.Name;"
        ),
        format!("{found}\n        if (found == null) {{ least = 1; }}\n        return found.Name;"),
    ] {
        let text = action(&body, "string");
        assert!(text.contains("unimplemented!"), "{body}: {text}");
    }
}

#[test]
fn a_constant_of_another_class_is_read_only_when_it_can_be_seen() {
    let with = |access: &str| {
        run(&format!(
            "    [HttpGet]\n    public string Get() => Words.Missing;\n}}\npublic static class Words\n{{\n    {access} const string Missing = \"not found\";"
        ))
    };
    let public = with("public");
    assert!(public.contains("Words::"), "{public}");
    assert!(!public.contains("unimplemented"), "{public}");
    let hidden = with("private");
    assert!(hidden.contains("unimplemented!"), "{hidden}");
}

#[test]
fn what_ef_would_fill_besides_the_include_refuses_the_body() {
    // The way back is left out of JSON and nothing reads it.
    let plain = related(
        "return await context.Shelves.Include(x => x.Boxes).OrderBy(x => x.ShelfId).AsNoTracking().ToListAsync();",
        "List<Shelf>",
    );
    assert!(plain.contains("LEFT JOIN"), "{plain}");
    // The body reads the way back, which EF sets and the rows do not.
    let back = related(
        "var all = await context.Shelves.Include(x => x.Boxes).AsNoTracking().ToListAsync();\n        return all.Select(x => x.Boxes.Select(y => y.Shelf).ToList()).ToList().Count;",
        "int",
    );
    assert!(back.contains("unimplemented!"), "{back}");
    // A tracked query links the rows of an earlier tracked one.
    let twice = related(
        "var boxes = await context.Boxes.ToListAsync();\n        var shelves = await context.Shelves.Include(x => x.Boxes).ToListAsync();\n        return shelves.Count;",
        "int",
    );
    assert!(twice.contains("unimplemented!"), "{twice}");
}

const ACCESSOR: &str = r#"#nullable enable
using System.Globalization;
using Microsoft.AspNetCore.Http;
namespace Shop;
public interface IWho { int? Id(); }
public class Who(IHttpContextAccessor http) : IWho
{
    public int? Id()
    {
        var name = http.HttpContext?.User.FindFirst("uid")?.Value;
        return name is not null
            && name.StartsWith("p-", System.StringComparison.Ordinal)
            && int.TryParse(name[2..], NumberStyles.None, CultureInfo.InvariantCulture, out var n)
            && n > 0
            ? n
            : null;
    }
}
"#;

fn who(source: &str, lifetime: &str) -> String {
    let program = PROGRAM.replace(
        "builder.Services.AddControllers();",
        &format!("builder.Services.AddControllers();\nbuilder.Services.{lifetime}<IWho, Who>();"),
    );
    let converted = convert(&[
        SourceFile::new("Program.cs", program.as_str()),
        SourceFile::new("Model.cs", MODEL),
        SourceFile::new("Who.cs", source),
    ]);
    converted
        .files
        .iter()
        .filter(|(path, _)| path.ends_with("Who.rs"))
        .map(|(_, f)| f.render().text)
        .collect()
}

#[test]
fn the_current_user_is_read_from_the_request_only_in_the_exact_shape() {
    let text = who(ACCESSOR, "AddScoped");
    assert!(text.contains("claim(\"uid\")"), "{text}");
    assert!(text.contains("strip_prefix(\"p-\")"), "{text}");
    assert!(!text.contains("unimplemented!"), "{text}");
    for (from, to) in [
        ("n > 0", "n >= 0"),
        ("name[2..]", "name[1..]"),
        ("Ordinal)", "OrdinalIgnoreCase)"),
        ("NumberStyles.None", "NumberStyles.Any"),
        ("? n\n", "? n + 1\n"),
    ] {
        let text = who(&ACCESSOR.replace(from, to), "AddScoped");
        assert!(!text.contains("claim("), "{to}: {text}");
    }
    let text = who(ACCESSOR, "AddSingleton");
    assert!(!text.contains("Caller::of"), "{text}");
}

const MAPPING: &str = r#"#nullable enable
using Riok.Mapperly.Abstractions;
namespace Shop;
public class Card
{
    public string Name { get; init; } = "";
    public int Stock { get; init; }
    public bool Seen { get; set; }
}
[Mapper]
public partial class Cards
{
    [MapperIgnoreSource(nameof(Item.Id))]
    [MapperIgnoreSource(nameof(Item.Note))]
    [MapperIgnoreSource(nameof(Item.Hidden))]
    [MapperIgnoreTarget(nameof(Card.Seen))]
    public partial Card ToCard(Item item);
}
"#;

fn mapping(source: &str) -> String {
    let program = PROGRAM.replace(
        "builder.Services.AddControllers();",
        "builder.Services.AddControllers();\nbuilder.Services.AddSingleton<Cards>();",
    );
    let converted = convert(&[
        SourceFile::new("Program.cs", program.as_str()),
        SourceFile::new("Model.cs", MODEL),
        SourceFile::new("Cards.cs", source),
    ]);
    converted
        .files
        .iter()
        .filter(|(path, _)| path.ends_with("Cards.rs"))
        .map(|(_, f)| f.render().text)
        .collect()
}

#[test]
fn a_mapper_copies_members_of_one_name_and_type_and_nothing_unknown() {
    let text = mapping(MAPPING);
    assert!(text.contains("Name: item.Name.clone()"), "{text}");
    assert!(text.contains("Stock: item.Stock"), "{text}");
    assert!(text.contains("Seen: false"), "{text}");
    assert!(!text.contains("unimplemented!"), "{text}");
    for (from, to) in [
        ("[Mapper]", "[Mapper(UseDeepCloning = true)]"),
        ("public int Stock", "public long Stock"),
        ("public string Name", "public string Title"),
        ("public string Name", "public string? Name"),
        (
            "[MapperIgnoreTarget(nameof(Card.Seen))]",
            "[MapProperty(nameof(Item.Note), nameof(Card.Name))]",
        ),
        ("    [MapperIgnoreTarget(nameof(Card.Seen))]\n", ""),
        (
            "namespace Shop;",
            "[assembly: MapperDefaults]\nnamespace Shop;",
        ),
    ] {
        let text = mapping(&MAPPING.replace(from, to));
        assert!(text.contains("unimplemented!"), "{to}: {text}");
    }
}

#[test]
fn an_extension_method_of_known_steps_is_read_in_place() {
    // Only the action: the extension method itself stays a stub.
    let with = |steps: &str, call: &str| {
        let text = related(
            &format!(
                "return await context.Shelves{call}.ToListAsync();\n    }}\n}}\npublic static class Queries\n{{\n    public static IQueryable<Shelf> Full(this DbSet<Shelf> shelves) => shelves{steps};\n    private static void Unused() {{"
            ),
            "List<Shelf>",
        );
        text.split("pub struct Queries")
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    let text = with(
        ".Include(x => x.Boxes).AsNoTracking()",
        ".Full().OrderBy(x => x.ShelfId)",
    );
    assert!(text.contains("LEFT JOIN"), "{text}");
    assert!(!text.contains("unimplemented"), "{text}");
    for (steps, call) in [
        (".Where(x => x.ShelfId > 0)", ".Full()"),
        (".Include(x => x.Boxes.Where(y => y.BoxId > 0))", ".Full()"),
        (".IgnoreQueryFilters()", ".Full()"),
        (".AsNoTracking()", ".AsNoTracking().Full()"),
    ] {
        let text = with(steps, call);
        assert!(text.contains("unimplemented!"), "{steps} {call}: {text}");
    }
}

const MARKED: &str = r#"
public static class Marks
{
    public static void Mark(this IEnumerable<Shelf> shelves, int? wanted)
    {
        foreach (var shelf in shelves)
        {
            shelf.Marked = wanted.HasValue && shelf.Boxes.Any(x => x.BoxId == wanted.Value);
        }
    }
}
"#;

/// The whole output, with computed members and a method that changes a list.
fn marked(action: &str, members: &str) -> String {
    let model = RELATED.replace(
        "    public string? Label { get; set; }\n",
        &format!("    public string? Label {{ get; set; }}\n    public bool Marked {{ get; set; }}\n{members}"),
    );
    let app = format!(
        "#nullable enable\nusing Microsoft.AspNetCore.Mvc;\nusing Microsoft.EntityFrameworkCore;\nnamespace Shop;\n[Route(\"shelves\")]\npublic class ShelvesController(ShopContext context) : ControllerBase\n{{\n    [HttpGet]\n    public async Task<Shelf?> Get(int id, int? wanted)\n    {{\n        {action}\n    }}\n}}\n{MARKED}"
    );
    let converted = convert(&[
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("Model.cs", model.as_str()),
        SourceFile::new("Shelves.cs", app.as_str()),
    ]);
    converted.files.values().map(|f| f.render().text).collect()
}

#[test]
fn a_change_to_a_given_list_reaches_the_object_and_computed_members_are_written() {
    let found = "var shelf = await context.Shelves.Include(x => x.Boxes).AsNoTracking().FirstOrDefaultAsync(x => x.ShelfId == id);\n        if (shelf == null) { return null; }";
    let computed = "    public int Count => Boxes?.Count ?? 0;\n";
    let text = marked(
        &format!("{found}\n        new[] {{ shelf }}.Mark(wanted);\n        return shelf;"),
        computed,
    );
    assert!(text.contains("for shelf in shelves.iter_mut()"), "{text}");
    assert!(text.contains("shelf = conv_list.remove(0);"), "{text}");
    assert!(
        text.contains("serialize_field(&mut conv_out, \"count\""),
        "{text}"
    );
    // A copy made before the call would not change with the object.
    let copied = marked(
        &format!(
            "{found}\n        var other = shelf;\n        new[] {{ shelf }}.Mark(wanted);\n        return other;"
        ),
        computed,
    );
    assert!(!copied.contains("shelf = conv_list.remove(0);"), "{copied}");
}

/// A class that is written as JSON with a getter no rule converts must not be
/// written at all: the written `Serialize` would call a stub and panic.
#[test]
fn a_type_with_a_getter_that_stays_a_stub_is_not_written() {
    let answer = |getter: &str| {
        let converted = convert(&[
            SourceFile::new("Program.cs", PROGRAM),
            SourceFile::new("Model.cs", MODEL),
            SourceFile::new(
                "Reading.cs",
                format!(
                    "#nullable enable\nnamespace Shop;\npublic class Reading\n{{\n    public int Low {{ get; init; }}\n    public int High => {getter};\n}}\n"
                )
                .as_str(),
            ),
            SourceFile::new(
                "Items.cs",
                "#nullable enable\nusing Microsoft.AspNetCore.Mvc;\nnamespace Shop;\n[Route(\"items\")]\npublic class ItemsController : ControllerBase\n{\n    [HttpGet]\n    public IActionResult Get() => Ok(new Reading { Low = 1 });\n}\n",
            ),
        ]);
        converted
            .files
            .values()
            .map(|f| f.render().text)
            .collect::<String>()
    };
    let ready = answer("Low + 32");
    assert!(
        ready.contains("serialize_field(&mut conv_out, \"high\""),
        "{ready}"
    );
    assert!(ready.contains("Reading {"), "{ready}");
    let stubbed = answer("32 + (int)(Low / 0.5556)");
    assert!(
        !stubbed.contains("impl serde::Serialize for Reading"),
        "{stubbed}"
    );
    assert!(!stubbed.contains("Json(Reading"), "{stubbed}");
}
