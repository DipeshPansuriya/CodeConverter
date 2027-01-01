//! `StatusCode(..)` of a controller.

use conv_core::model::SourceFile;

use super::tests::convert;

const PROGRAM: &str = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";

/// The converted action.
fn action(answer: &str) -> String {
    let controller = format!(
        "using Microsoft.AspNetCore.Mvc;\nusing Microsoft.AspNetCore.Http;\nnamespace App;\n\n\
         public record Made(int Id);\n\n[ApiController]\n[Route(\"api\")]\n\
         public class AController : ControllerBase\n{{\n    [HttpGet] public IActionResult Get() => {answer};\n}}\n"
    );
    let converted = convert(&[
        SourceFile::new("AController.cs", &controller),
        SourceFile::new("Program.cs", PROGRAM),
    ]);
    let text = converted
        .files
        .values()
        .map(|f| f.render().text)
        .find(|t| t.contains("fn Get("))
        .unwrap();
    let from = &text[text.find("fn Get(").unwrap()..];
    from[..from.find("\n    }\n").unwrap()].to_owned()
}

#[test]
fn a_status_written_as_a_number_or_a_constant_is_answered() {
    for (answer, written) in [
        (
            "StatusCode(StatusCodes.Status201Created, new Made(1))",
            "crate::conv_runtime::json(StatusCode::CREATED, &",
        ),
        (
            "StatusCode(202, new Made(1))",
            "crate::conv_runtime::json(StatusCode::ACCEPTED, &",
        ),
        ("StatusCode(201)", "into_response(StatusCode::CREATED)"),
        (
            "StatusCode(StatusCodes.Status404NotFound)",
            "crate::conv_runtime::problem(StatusCode::NOT_FOUND)",
        ),
    ] {
        let found = action(answer);
        assert!(found.contains(written), "{answer}: {found}");
    }
}

#[test]
fn any_other_status_stays_a_hole() {
    for answer in [
        "StatusCode(Pick(), new Made(1))",
        "StatusCode(299, new Made(1))",
        "StatusCode(204, new Made(1))",
        "StatusCode(201, \"text\")",
    ] {
        let found = action(answer);
        assert!(!found.contains("StatusCode::"), "{answer}: {found}");
    }
}
