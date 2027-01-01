//! Row 2890: a body ASP.NET refuses is refused the same way, or the route is
//! closed.

use conv_core::model::{RouteAccess, SourceFile};

use super::tests::{Converted, convert, convert_project};

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

const APP: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
namespace Shop;
public class Line
{
    public string Code { get; set; } = null!;
    public int Count { get; set; }
}
public class Order
{
    public string Title { get; set; } = null!;
    public string Note { get; set; } = "";
    public string? Extra { get; set; }
    public int Size { get; set; }
    public Line First { get; set; } = default!;
    public List<Line> Lines { get; set; } = null!;
}
[ApiController]
[Route("orders")]
public class OrdersController : ControllerBase
{
    [HttpPost]
    public string Post([FromBody] Order order) => order.Title;
}
"#;

fn run(program: &str, app: &str) -> (RouteAccess, String) {
    let converted: Converted = convert(&[
        SourceFile::new("Program.cs", program),
        SourceFile::new("A.cs", app),
    ]);
    let text = converted
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    let mut routes: Vec<_> = converted
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.clone())
        .collect();
    assert_eq!(routes.len(), 1, "{routes:#?}");
    (routes.remove(0), text)
}

fn closed(program: &str, app: &str, what: &str) {
    let (route, text) = run(program, app);
    assert!(!route.open, "{what}: {text}");
    assert!(!text.contains("body.read("), "{what}: {text}");
}

#[test]
fn what_asp_net_refuses_is_checked_before_the_action() {
    let (route, text) = run(PROGRAM, APP);
    assert!(route.open, "{route:#?}\n{text}");
    let flat: String = text.split_whitespace().collect();
    for part in [
        // Missing and null are refused.
        "member(\"title\",\"Title\",true,true,",
        // `= \"\"`: only null is.
        "member(\"note\",\"Note\",false,true,",
        "member(\"extra\",\"Extra\",false,false,",
        "member(\"size\",\"Size\",false,false,",
        "member(\"first\",\"First\",true,true,crate::conv_runtime::Shape::Object(1)",
        "crate::conv_runtime::Shape::List(&crate::conv_runtime::Shape::Object(1))",
        "member(\"code\",\"Code\",true,true,",
    ] {
        let part: String = part.split_whitespace().collect();
        assert!(flat.contains(&part), "{part}: {text}");
    }
    assert!(!text.contains("AppJson("), "{text}");
    let at = text.find("body.read(").expect(&text);
    assert!(at < text.find("controller.Post(").expect(&text), "{text}");
}

#[test]
fn a_body_that_cannot_be_checked_as_asp_net_checks_it_closes() {
    let cases: &[(&str, &str, &str)] = &[
        // Without it ASP.NET runs the action with the refused body.
        ("[ApiController]\n", "", "no ApiController"),
        (
            "[FromBody] Order order",
            "Order? order",
            "bound from form and query",
        ),
        (
            "[FromBody] Order order",
            "[FromBody] Order? order",
            "optional body",
        ),
        ("#nullable enable\n", "", "nullable not shown"),
        (
            "public class Order\n{",
            "#nullable disable\npublic class Order\n{",
            "off for one type",
        ),
        (
            "public Line First { get; set; } = default!;",
            "public Line First { get; set; } = new();",
            "the object it starts with",
        ),
        (
            "public List<Line> Lines { get; set; } = null!;",
            "public Dictionary<string, Line> Lines { get; set; } = null!;",
            "dictionary of objects",
        ),
        (
            "public int Size { get; set; }",
            "[System.ComponentModel.DataAnnotations.Range(1, 2)]\n    public int Size { get; set; }",
            "an attribute that checks",
        ),
        (
            "public class Line\n{",
            "public class Kept { public string Id { get; set; } = null!; }\npublic class Line : Kept\n{",
            "a base class",
        ),
    ];
    for (from, to, what) in cases {
        assert!(APP.contains(from), "{what}");
        closed(PROGRAM, &APP.replacen(from, to, 1), what);
    }
}

#[test]
fn a_change_to_how_model_state_is_judged_closes() {
    for options in [
        "builder.Services.AddControllers(o => o.SuppressImplicitRequiredAttributeForNonNullableReferenceTypes = true);",
        "builder.Services.AddControllers().ConfigureApiBehaviorOptions(o => o.SuppressModelStateInvalidFilter = true);",
        "builder.Services.AddControllers().ConfigureApiBehaviorOptions(o => o.InvalidModelStateResponseFactory = c => new BadRequestResult());",
        "builder.Services.AddControllers();\nbuilder.Services.Configure<ApiBehaviorOptions>(o => o.SuppressModelStateInvalidFilter = true);",
        "builder.Services.AddControllers();\nbuilder.Services.AddProblemDetails(o => o.CustomizeProblemDetails = c => { });",
    ] {
        let program = PROGRAM.replace("builder.Services.AddControllers();", options);
        closed(&program, APP, options);
    }
}

#[test]
fn an_older_or_unknown_framework_closes() {
    let sources = [
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("A.cs", APP),
    ];
    for target in ["", "<TargetFramework>net7.0</TargetFramework>"] {
        let project = format!(
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup>{target}</PropertyGroup></Project>"
        );
        let converted = convert_project(&sources, &[("App.csproj", &project)]);
        let open = converted
            .drafts
            .iter()
            .flat_map(|(_, d)| &d.routes)
            .any(|r| r.open);
        assert!(!open, "{target}");
    }
}

/// Row 2909: every value serde reads more leniently than System.Text.Json is
/// checked before it.
#[test]
fn a_value_that_serde_reads_otherwise_gets_its_own_check() {
    let app = APP.replace(
        "public int Size { get; set; }",
        "public int Size { get; set; }
    public uint Big { get; set; }
    public double Rate { get; set; }
    public float? Small { get; set; }
    public decimal Price { get; set; }
    public Guid Id { get; set; }
    public DateTime At { get; set; }
    public DateTimeOffset Seen { get; set; }
    public DateOnly Day { get; set; }
    public TimeOnly Hour { get; set; }
    public char Mark { get; set; }
    public List<Guid> Ids { get; set; } = null!;
    public Dictionary<string, int> Count { get; set; } = null!;",
    );
    let (route, text) = run(PROGRAM, &app);
    assert!(route.open, "{route:#?}\n{text}");
    let flat: String = text.split_whitespace().collect();
    const S: &str = "crate::conv_runtime::Shape::";
    for (name, shape) in [
        ("size", "Whole(true)"),
        ("big", "Whole(false)"),
        ("rate", "Real(false)"),
        ("small", "Real(true)"),
        ("price", "Decimal"),
        ("id", "Guid"),
        ("at", "Stamp"),
        ("seen", "Stamp"),
        ("day", "Date"),
        ("hour", "Time"),
        ("mark", "Char"),
        ("ids", "List(&crate::conv_runtime::Shape::Guid)"),
        ("count", "Map(&crate::conv_runtime::Shape::Whole(true))"),
    ] {
        let at = flat.find(&format!("member(\"{name}\",")).expect(name);
        let member = &flat[at..at + flat[at..].find(')').unwrap() + 60];
        assert!(member.contains(&format!("{S}{shape}")), "{name}: {member}");
    }
}

#[test]
fn what_no_check_covers_closes() {
    const BY_NAME: &str = "[System.Text.Json.Serialization.JsonConverter(typeof(System.Text.Json.Serialization.JsonStringEnumConverter))]\n";
    for (member, types, what) in [
        ("public Dictionary<Guid, int> Extra2 { get; set; } = null!;", String::new(), "a key that is not text"),
        ("public Kind Sort { get; set; }", format!("{BY_NAME}public enum Kind {{ [System.Text.Json.Serialization.JsonStringEnumMemberName(\"x\")] One }}\n"), "a renamed member"),
        ("public Kind Sort { get; set; }", "[System.Text.Json.Serialization.JsonConverter(typeof(Mine))]\npublic enum Kind { One }\n".into(), "another converter"),
    ] {
        let app = APP
            .replace("public int Size { get; set; }", member)
            .replace("public class Line\n{", &format!("{types}public class Line\n{{"));
        closed(PROGRAM, &app, what);
    }
}

#[test]
fn an_enum_is_read_by_name_only_where_its_own_attribute_says_so() {
    let app = APP
        .replace("public int Size { get; set; }", "public Plain A { get; set; }\n    public Named B { get; set; }")
        .replace(
            "public class Line\n{",
            "public enum Plain { One }\n[System.Text.Json.Serialization.JsonConverter(typeof(System.Text.Json.Serialization.JsonStringEnumConverter))]\npublic enum Named { Two }\npublic class Line\n{",
        );
    let (route, text) = run(PROGRAM, &app);
    // Every action is walked, and the walk does not follow the converter: the
    // types are written as read and the address stays closed.
    assert!(!route.open, "{route:#?}");
    assert!(
        route.why.contains("JsonStringEnumConverter"),
        "{}",
        route.why
    );
    let flat: String = text.split_whitespace().collect();
    assert!(
        flat.contains("#[serde(into=\"i32\",try_from=\"i32\")]pubenumPlain"),
        "{text}"
    );
    assert!(!flat.contains("try_from=\"i32\")]pubenumNamed"), "{text}");
}

const SETTERS: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
using System.Text.Json.Serialization;
namespace Shop;
public class Data
{
    private string? _title;
    public string? Title
    {
        get => _title;
        set
        {
            _title = value;
            TitleSet = true;
        }
    }
    [JsonIgnore]
    public bool TitleSet { get; private set; }
}
public record Model(Data Article);
[ApiController]
[Route("orders")]
public class OrdersController : ControllerBase
{
    [HttpPut]
    public string Put([FromBody] Model model) => "ok";
}
"#;

/// Row 2983: a body that holds a class reading itself through its setters is
/// bound; such a class is still never written into an answer.
#[test]
fn a_body_with_setters_that_store_and_flag_is_bound() {
    let (route, text) = run(PROGRAM, SETTERS);
    assert!(route.open, "{route:#?}\n{text}");
    assert!(
        text.contains("impl<'de> serde::Deserialize<'de> for Data"),
        "{text}"
    );
    let model = text.split("pub struct Model").next().unwrap_or_default();
    let derive = model.rsplit("#[derive(").next().unwrap_or_default();
    assert!(derive.contains("serde::Deserialize"), "{derive}");
    assert!(!derive.contains("serde::Serialize"), "{derive}");

    for answer in [
        "public Model Put() => new Model(new Data());",
        "public Data Put() => new Data();",
    ] {
        let app = SETTERS.replace(
            "public string Put([FromBody] Model model) => \"ok\";",
            answer,
        );
        closed(PROGRAM, &app, answer);
    }
    // A setter that does more is not read.
    let other = SETTERS.replace("TitleSet = true;", "Count++;");
    closed(PROGRAM, &other, "a setter that counts");
}
