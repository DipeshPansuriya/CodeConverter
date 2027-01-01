//! Hostile sizes end in a message, not in a stack overflow or a run without end.

use conv_core::convert::Converter;
use conv_core::model::{OutputFile, Part, SourceFile};

use super::CSharp;
use super::route_convert_tests::outcome_of;

const PROGRAM: &str = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";
const CSPROJ: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>";
const CONTROLLER: &str = "[ApiController] [Route(\"a\")] public class AController : ControllerBase { [HttpGet] public string Get(int n) { BODY return \"z\"; } }";

fn convert(files: &[(&str, &str)], of: &str) -> (String, bool) {
    let (outcome, _) = outcome_of(files, of);
    let said: Vec<String> = outcome
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    let open = outcome.value.routes.iter().any(|r| r.open);
    (said.join("\n"), open)
}

#[test]
fn types_nested_too_deep_are_left_out_named_and_close_the_routes() {
    let nested: String = (0..200).map(|i| format!("public class C{i} {{ ")).collect();
    let nested = format!("namespace S;\n{nested}{}", "}".repeat(200));
    let controller = CONTROLLER.replace("BODY", "");
    let files = [
        ("App.csproj", CSPROJ),
        ("Program.cs", PROGRAM),
        ("A.cs", controller.as_str()),
        ("N.cs", nested.as_str()),
    ];
    let index = CSharp.index(&SourceFile::new("N.cs", nested.as_str()));
    let said = &index.diagnostics;
    let named = "`C32` is nested more than 32 deep";
    assert!(said.iter().any(|d| d.message.contains(named)), "{said:?}");
    assert!(index.value.symbols.len() <= 32);
    let (_, open) = convert(&files, "Program.cs");
    assert!(!open);
}

#[test]
fn a_function_too_deep_is_a_stub_that_is_named() {
    let arms: String = (1..3000)
        .map(|i| format!("else if (n == {i}) {{ return \"{i}\"; }} "))
        .collect();
    let body = format!("if (n == 0) {{ return \"0\"; }} {arms}");
    let source = CONTROLLER.replace("BODY", &body);
    let (said, _) = convert(&[("A.cs", &source)], "A.cs");
    assert!(
        said.contains("AController.Get: the function is nested"),
        "{said}"
    );
}

#[test]
fn a_type_with_too_many_members_is_left_out_named_and_closes_the_routes() {
    let big = |methods: usize| {
        let body: String = (0..methods)
            .map(|i| format!("public int M{i}(int a) {{ return a; }}\n"))
            .collect();
        format!("namespace S;\npublic class Big\n{{\n{body}}}\npublic class Small {{ }}\n")
    };
    let controller = CONTROLLER.replace("BODY", "");
    for (methods, left_out) in [(2_000, false), (2_001, true)] {
        let source = big(methods);
        let index = CSharp.index(&SourceFile::new("Big.cs", source.as_str()));
        let named = "`Big` has 2001 members and at most 2000";
        let said = &index.diagnostics;
        assert_eq!(said.iter().any(|d| d.message.contains(named)), left_out);
        let symbols = &index.value.symbols;
        assert_eq!(symbols.iter().any(|s| s.name == "Big"), !left_out);
        assert!(symbols.iter().any(|s| s.name == "Small"));
        let files = [
            ("App.csproj", CSPROJ),
            ("Program.cs", PROGRAM),
            ("A.cs", controller.as_str()),
            ("Big.cs", source.as_str()),
        ];
        let (_, open) = convert(&files, "Program.cs");
        assert_eq!(open, !left_out, "{methods}");
    }
}

#[test]
fn the_text_of_a_file_is_read_as_often_for_many_members_as_for_few() {
    let reads = |methods: usize| {
        let body: String = (0..methods)
            .map(|i| format!("public int M{i}(int a) {{ return a + {i}; }} "))
            .collect();
        let big = format!("namespace S; public class Big {{ {body}}}");
        let files = [("App.csproj", CSPROJ), ("Big.cs", big.as_str())];
        let before = super::lexical::READS.get();
        convert(&files, "Big.cs");
        super::lexical::READS.get() - before
    };
    assert_eq!(reads(3), reads(60));
}

#[test]
fn more_types_than_can_be_built_are_refused_before_a_file_is_written() {
    let file = |count: usize| OutputFile {
        path: "src/T.rs".into(),
        parts: vec![Part::fixed("pub struct T;\n".repeat(count))],
    };
    let refused = CSharp.vet(&[file(5_001)]).unwrap_err();
    assert!(refused.contains("5001 types"), "{refused}");
    assert!(CSharp.vet(&[file(10)]).is_ok());
}
