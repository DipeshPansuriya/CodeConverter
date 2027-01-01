//! Row 2890: the pipeline behaviours that run before a handler.

use conv_core::model::SourceFile;

use super::tests::{Converted, convert};

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.Run();
"#;

const APP: &str = r#"#nullable enable
using Microsoft.AspNetCore.Mvc;
using FluentValidation;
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

const VALIDATOR: &str = r#"#nullable enable
using FluentValidation;
namespace Shop;
public class AskValidator : AbstractValidator<Ask>
{
    public AskValidator() { RuleFor(x => x.Name).NotEmpty(); }
}
"#;

/// A behaviour that validates, under a name of its own.
const CHECK: &str = r#"namespace Shop;
public sealed class Anything<TIn, TOut>(IEnumerable<IValidator<TIn>> all)
    : IPipelineBehavior<TIn, TOut>
    where TIn : notnull, IMessage
{
    private readonly List<IValidator<TIn>> _kept = [.. all];

    public async ValueTask<TOut> Handle(
        TIn asked,
        MessageHandlerDelegate<TIn, TOut> onwards,
        CancellationToken stop
    )
    {
        var ctx = new ValidationContext<TIn>(asked);
        var bad = _kept
            .Select(one => one.Validate(ctx))
            .SelectMany(r => r.Errors)
            .Where(f => f != null)
            .ToList();

        if (bad.Count != 0)
        {
            throw new ValidationException(bad);
        }

        return await onwards(asked, stop);
    }
}
"#;

const SETUP: &str = r#"namespace Shop;
public static class Setup
{
    public static void Add(this IServiceCollection services)
    {
        services.AddMediator(options =>
        {
            options.PipelineBehaviors = [typeof(Anything<,>)];
        });
        services.AddValidatorsFromAssemblyContaining<AskValidator>();
    }
}
"#;

fn run(files: &[(&str, &str)]) -> (Converted, String) {
    let mut all = vec![SourceFile::new("Program.cs", PROGRAM)];
    all.extend(files.iter().map(|(p, t)| SourceFile::new(*p, *t)));
    let converted = convert(&all);
    let text = converted
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    (converted, text)
}

fn open(c: &Converted) -> bool {
    let routes: Vec<_> = c.drafts.iter().flat_map(|(_, d)| &d.routes).collect();
    assert_eq!(routes.len(), 1, "{routes:#?}");
    routes[0].open
}

fn standard<'a>(check: &'a str, setup: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("A.cs", APP),
        ("V.cs", VALIDATOR),
        ("B.cs", check),
        ("S.cs", setup),
    ]
}

fn stops(files: &[(&str, &str)], what: &str) {
    let (c, text) = run(files);
    assert!(!text.contains(".Handle(message)"), "{what}: {text}");
    assert!(!open(&c), "{what}");
}

#[test]
fn a_validation_behaviour_runs_the_validators_before_the_handler() {
    let (c, text) = run(&standard(CHECK, SETUP));
    let at = text.find("conv_validate(&message").expect(&text);
    assert!(at < text.find(".Handle(message)").expect(&text), "{text}");
    assert!(text.contains("AppError::validation(failures)"), "{text}");
    // Every action is walked, and `typeof(Anything<,>)` is not followed: the
    // validators are written and the address stays closed.
    assert!(!open(&c), "{text}");
    let route = c.drafts.iter().flat_map(|(_, d)| &d.routes).next().unwrap();
    assert!(route.why.contains("walk of the code"), "{}", route.why);
}

#[test]
fn a_behaviour_that_also_checks_access_stops_every_send() {
    for extra in [
        "if (!_user.IsAdmin) throw new UnauthorizedAccessException();\n        var ctx",
        "Access.Check(asked);\n        var ctx",
    ] {
        let check = CHECK.replacen("var ctx", extra, 1);
        stops(&standard(&check, SETUP), extra);
    }
    let other = CHECK.replace(
        ".Where(f => f != null)",
        ".Where(f => f != null && Access.Allowed(f))",
    );
    stops(&standard(&other, SETUP), "a filtered failure");
    let longer = CHECK.replace(
        "return await onwards(asked, stop);",
        "Access.Check(asked);\n        return await onwards(asked, stop);",
    );
    stops(&standard(&longer, SETUP), "after the check");
    let asks = CHECK.replace(
        "(IEnumerable<IValidator<TIn>> all)",
        "(IEnumerable<IValidator<TIn>> all, IUser user)",
    );
    stops(&standard(&asks, SETUP), "a second service");
    let some = CHECK.replace("notnull, IMessage", "notnull, ICommand");
    stops(&standard(&some, SETUP), "only for some requests");
    let based = CHECK.replace(
        ": IPipelineBehavior<TIn, TOut>",
        ": Guarded, IPipelineBehavior<TIn, TOut>",
    );
    stops(&standard(&based, SETUP), "a base class");
}

#[test]
fn a_second_behaviour_registered_elsewhere_stops_every_send() {
    let later = "public static class More { public static void Add(IServiceCollection services) { services.AddTransient(typeof(IPipelineBehavior<,>), typeof(Guard<,>)); } }\n";
    let mut files = standard(CHECK, SETUP);
    files.push(("Z.cs", later));
    stops(&files, "an unknown second behaviour");
    // Even a second one of the known shape: the order across files is not known.
    let second = CHECK.replace("Anything", "Again");
    let later = later.replace("Guard", "Again");
    let mut files = standard(CHECK, SETUP);
    files.push(("Y.cs", &second));
    files.push(("Z.cs", &later));
    stops(&files, "two places");
}

#[test]
fn validators_that_are_not_known_for_certain_stop_the_send() {
    let two = "namespace Shop;\npublic class Other : AbstractValidator<Ask> { public Other() { RuleFor(x => x.Name).NotEmpty(); } }\n";
    let base = "namespace Shop;\npublic abstract class Base<T> : AbstractValidator<T> { }\n";
    let odd = "namespace Shop;\npublic class Odd : Packaged<Ask> { public Odd() { RuleFor(x => x.Name).NotEmpty(); } }\n";
    let own = "namespace Shop;\npublic static class More { public static void Add(IServiceCollection s) { s.AddScoped<IValidator<Ask>, AskValidator>(); } }\n";
    for extra in [two, base, odd, own] {
        let mut files = standard(CHECK, SETUP);
        files.push(("Z.cs", extra));
        stops(&files, extra);
    }
    let unwritten = VALIDATOR.replace("NotEmpty()", "Must(Allowed)");
    let mut files = standard(CHECK, SETUP);
    files[1] = ("V.cs", &unwritten);
    stops(&files, "a rule that is not written");
    let filtered = SETUP.replace("<AskValidator>()", "<AskValidator>(filter: f => false)");
    stops(&standard(CHECK, &filtered), "a filtered registration");
}

#[test]
fn each_behaviour_of_a_stopped_send_is_named_for_what_it_is() {
    let second = "namespace Shop;\npublic class Store : DbContext { }\npublic class Unit<T, R>(Store store) : IPipelineBehavior<T, R> { }\n";
    let setup = SETUP.replace(
        "typeof(Anything<,>)",
        "typeof(Anything<,>), typeof(Unit<,>)",
    );
    let mut files = standard(CHECK, &setup);
    files.push(("U.cs", second));
    stops(&files, "a behaviour on the database");
    let (c, _) = run(&files);
    let around = c.drafts.iter().flat_map(|(_, d)| &d.routes).next();
    let around = &around.expect("a route").around;
    let why = |name: &str| {
        let step = around
            .iter()
            .find(|s| s.name.starts_with(name))
            .expect(name);
        step.why.clone()
    };
    assert!(why("Anything").contains("validators"), "{around:#?}");
    assert!(why("Unit").contains("data layer"), "{around:#?}");
}
