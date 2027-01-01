//! Row 2879: a request sent to its handler through the sender.

use conv_core::model::SourceFile;

use super::tests::{Converted, convert};

const PROGRAM: &str = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";

const APP: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
namespace Shop;
public record Answer(string Name);
public record Ask(string Name) : IRequest<Answer>;
public class AskHandler : IRequestHandler<Ask, Answer>
{
    public ValueTask<Answer> Handle(Ask message, CancellationToken token)
    {
        return new ValueTask<Answer>(new Answer(message.Name));
    }
}
[Route("asks")]
public class AsksController(IMediator mediator) : ControllerBase
{
    [HttpGet("{name}")]
    public ValueTask<Answer> Get(string name, CancellationToken token) =>
        mediator.Send(new Ask(name), token);
}
"#;

fn run(extra: &[(&str, &str)], app: &str) -> (Converted, String) {
    let mut files = vec![
        SourceFile::new("Program.cs", PROGRAM),
        SourceFile::new("A.cs", app),
    ];
    files.extend(extra.iter().map(|(p, t)| SourceFile::new(*p, *t)));
    let converted = convert(&files);
    let text = converted
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    (converted, text)
}

fn open(converted: &Converted) -> Vec<bool> {
    converted
        .drafts
        .iter()
        .flat_map(|(_, d)| d.routes.iter().map(|r| r.open))
        .collect()
}

#[test]
fn a_send_is_a_call_of_the_method_of_its_request() {
    let (c, text) = run(&[], APP);
    assert!(text.contains("self.mediator.send_A_Ask("), "{text}");
    assert!(text.contains("impl crate::conv_runtime::Sender"), "{text}");
    assert!(
        text.contains("pub mediator: crate::conv_runtime::Sender"),
        "{text}"
    );
    assert!(text.contains(".Handle(message).await"), "{text}");
    assert_eq!(open(&c), [true], "{text}");
}

#[test]
fn a_behaviour_that_is_not_converted_stops_the_send_and_closes_the_route() {
    let behaviour = "public class Check<T, R> : IPipelineBehavior<T, R> { }\n";
    let (c, text) = run(&[("B.cs", behaviour)], APP);
    assert!(text.contains("self.mediator.send_A_Ask("), "{text}");
    assert!(!text.contains(".Handle(message)"), "{text}");
    assert!(text.contains("not_converted(\"BE-X010\")"), "{text}");
    assert_eq!(open(&c), [false], "{text}");
}

#[test]
fn a_registered_behaviour_of_a_library_counts_too() {
    let registration = "public static class Setup { public static void Add(IServiceCollection services) { services.AddMediatR(c => c.AddOpenBehavior(typeof(Other<,>))); } }\n";
    let (c, text) = run(&[("B.cs", registration)], APP);
    assert!(!text.contains(".Handle(message)"), "{text}");
    assert_eq!(open(&c), [false], "{text}");
}

#[test]
fn a_handler_that_needs_services_is_not_made_up() {
    let app = APP.replace(
        "public class AskHandler :",
        "public class AskHandler(Store store) :",
    );
    let (_, text) = run(&[], &app);
    assert!(!text.contains(".Handle(message)"), "{text}");
    assert!(text.contains("not_converted(\"BE-X003\")"), "{text}");
}

#[test]
fn two_handlers_of_one_request_leave_the_send_unwritten() {
    let other = "public class Second : IRequestHandler<Shop.Ask, Answer> { }\n";
    let (_, text) = run(&[("B.cs", other)], APP);
    assert!(!text.contains("send_A_Ask"), "{text}");
}

#[test]
fn a_wrapped_handler_or_an_own_sender_counts_as_code_between() {
    for registration in [
        "services.AddTransient(typeof(IRequestHandler<,>), typeof(Logged<,>));",
        "services.AddScoped<IRequestHandler<Ask, Answer>, Checked>();",
        "services.AddScoped<ISender, Checking>();",
        "services.Decorate<IMediator, Checking>();",
    ] {
        let setup = format!(
            "public static class Setup {{ public static void Add(IServiceCollection services) {{ {registration} }} }}\n"
        );
        let (c, text) = run(&[("B.cs", &setup)], APP);
        assert!(!text.contains(".Handle(message)"), "{registration}");
        assert_eq!(open(&c), [false], "{registration}");
    }
}

#[test]
fn a_handler_with_a_base_of_its_own_is_not_made_new() {
    let app = APP.replace(
        "public class AskHandler : IRequestHandler",
        "public class Counting { private int seen; }\npublic class AskHandler : Counting, IRequestHandler",
    );
    let (_, text) = run(&[], &app);
    assert!(!text.contains(".Handle(message)"), "{text}");
}

/// Row 2983: `Delete.Command` in `Shop.Favorites` is that namespace's own,
/// whatever a `using` also brings: C# looks there first.
#[test]
fn a_name_of_the_namespace_around_comes_before_a_using() {
    let request = |space: &str| {
        format!(
            "#nullable enable\nnamespace Shop.{space};\npublic class Delete\n{{\n    \
             public record Command(string Name) : IRequest<Answer>;\n    \
             public class Handler : IRequestHandler<Command, Answer>\n    {{\n        \
             public ValueTask<Answer> Handle(Command message, CancellationToken token)\n        \
             {{\n            return new ValueTask<Answer>(new Answer(message.Name));\n        \
             }}\n    }}\n}}\n"
        )
    };
    let controller = "#nullable enable\nusing Microsoft.AspNetCore.Mvc;\nusing Shop.Articles;\n\
        namespace Shop.Favorites;\n[Route(\"favorites\")]\n\
        public class FavoritesController(IMediator mediator) : ControllerBase\n{\n    \
        [HttpDelete(\"{name}\")]\n    \
        public ValueTask<Answer> Remove(string name, CancellationToken token) =>\n        \
        mediator.Send(new Delete.Command(name), token);\n}\n";
    let answer = "#nullable enable\nnamespace Shop;\npublic record Answer(string Name);\n";
    let (favorites, articles) = (request("Favorites"), request("Articles"));
    let files = [
        ("B.cs", answer),
        ("F.cs", favorites.as_str()),
        ("R.cs", articles.as_str()),
        ("C.cs", controller),
    ];
    let (c, text) = run(&files, "");
    assert!(
        text.contains("self.mediator.send_F_Delete_Command("),
        "{text}"
    );
    let unsure = c.diagnostics.iter().any(|d| d.message.contains("could be"));
    assert!(!unsure, "{:?}", c.diagnostics);
    assert_eq!(open(&c), [true], "{:?}\n{text}", c.diagnostics);

    // Neither namespace is around this one: two usings stay a choice.
    let outside = controller
        .replace(
            "using Shop.Articles;",
            "using Shop.Articles;\nusing Shop.Favorites;",
        )
        .replace("namespace Shop.Favorites;", "namespace Shop.Web;");
    let files = [files[0], files[1], files[2], ("C.cs", outside.as_str())];
    let (c, text) = run(&files, "");
    let sent = "self.mediator.send_F_Delete_Command(";
    assert!(!text.contains(sent), "{text}");
    let unsure = c.diagnostics.iter().any(|d| d.message.contains("could be"));
    assert!(unsure, "{:?}", c.diagnostics);
}

/// Row 2983: a request runs to its end although its caller is gone, unless
/// its route is marked as giving the token to every step.
#[test]
fn the_task_of_a_request_ends_only_with_a_marked_caller() {
    let runtime = include_str!("../../rustgen/templates/conv_runtime.rs");
    let part = |start: &str| {
        let at = runtime.find(start).unwrap();
        &runtime[at..at + runtime[at..].find("\n}\n").unwrap()]
    };
    let catch = part("pub async fn catch_panic");
    assert!(catch.contains("tokio::spawn("), "{catch}");
    let drop = part("impl Drop for Caller");
    let asked = drop.find(".load(").unwrap();
    assert!(asked < drop.find(".abort()").unwrap(), "{drop}");
}
