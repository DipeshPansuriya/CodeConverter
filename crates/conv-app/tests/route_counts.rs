//! Row 2998: the counts of routes (answer, stop part way, may stop), pinned
//! on a planted mediator project, on the `mini` fixture, and on RealWorld
//! when `fixtures/cache` has it
//! (`cargo test -p conv-app --test route_counts -- --ignored`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The routes line of a conversion without a model, and how many functions
/// stop or cannot be told.
fn counts(source: &Path) -> (String, String) {
    let out = tempfile::tempdir().unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_codeconverter"))
        .arg("convert")
        .arg(source)
        .arg("--out")
        .arg(out.path().join("new"))
        .arg("--no-llm")
        .env(
            "CARGO_TARGET_DIR",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("output"),
        )
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&run.stdout);
    let line = |part: &str| {
        let found = text.lines().find(|l| l.contains(part));
        found
            .unwrap_or_else(|| panic!("no `{part}` in {text}"))
            .to_owned()
    };
    let stopping = text.lines().find(|l| l.contains("stop at run time"));
    (line("Routes: "), stopping.unwrap_or_default().to_owned())
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

const PROGRAM: &str = "var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();
app.MapControllers();
app.Run();
";

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <Nullable>enable</Nullable>
    <ImplicitUsings>enable</ImplicitUsings>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Mediator.Abstractions" Version="3.0.1" />
    <PackageReference Include="Mediator.SourceGenerator" Version="3.0.1" PrivateAssets="all" />
  </ItemGroup>
</Project>
"#;

/// Two routes through the mediator to a repository. One branch of the second
/// read calls what no rule writes.
const APP: &str = r#"#nullable enable
using Mediator;
using Microsoft.AspNetCore.Mvc;
namespace Shop;
public static class Deep
{
    public static string Value() { switch (2) { default: return "deep"; } }
}
public static class Items
{
    public static string Plain(string name)
    {
        return name;
    }
    public static string Label(string name)
    {
        if (name == "odd")
        {
            return Deep.Value();
        }
        return name;
    }
}
public record Plain(string Name) : IRequest<string>;
public class PlainHandler : IRequestHandler<Plain, string>
{
    public async ValueTask<string> Handle(Plain message, CancellationToken token)
    {
        return Items.Plain(message.Name);
    }
}
public record Label(string Name) : IRequest<string>;
public class LabelHandler : IRequestHandler<Label, string>
{
    public async ValueTask<string> Handle(Label message, CancellationToken token)
    {
        return Items.Label(message.Name);
    }
}
[ApiController]
[Route("items")]
public class ItemsController(IMediator mediator) : ControllerBase
{
    [HttpGet("plain/{name}")]
    public ValueTask<string> Get(string name, CancellationToken token) =>
        mediator.Send(new Plain(name), token);

    [HttpGet("label/{name}")]
    public ValueTask<string> Labelled(string name, CancellationToken token) =>
        mediator.Send(new Label(name), token);
}
"#;

/// The line names "may stop" and "stop part way" only when there are some, so
/// the whole line pins all three.
#[test]
fn the_counts_of_a_planted_mediator_project() {
    let source = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("Program.cs", PROGRAM),
        ("App.cs", APP),
        ("app.csproj", PROJECT),
    ] {
        fs::write(source.path().join(name), text).unwrap();
    }
    let (routes, stopping) = counts(source.path());
    assert_eq!(
        routes,
        "Routes: 1 answers with real code, 1 stops part way on a part not converted, \
         0 waiting (501), 0 closed (501), 0 not there (404), 2 in total."
    );
    // `Deep.Value`, its caller and what sends to it: none "cannot be told".
    assert!(
        stopping.starts_with("3 converted") && !stopping.contains("cannot be told"),
        "{stopping}"
    );
}

#[test]
fn the_counts_of_the_mini_fixture() {
    let (routes, stopping) = counts(&fixture("csharp/mini"));
    assert_eq!(
        routes,
        "Routes: 1 answers with real code, 0 waiting (501), 7 closed (501), 0 not there (404), \
         8 in total."
    );
    assert_eq!(stopping, "");
}

#[test]
#[ignore = "needs fixtures/cache, which is not in the repository"]
fn the_counts_of_realworld() {
    let source = fixture("cache/aspnetcore-realworld-example-app");
    if !source.exists() {
        eprintln!("skipped: no {}", source.display());
        return;
    }
    let (routes, stopping) = counts(&source);
    assert_eq!(
        routes,
        "Routes: 15 answer with real code, 3 may stop (cannot be told), 0 waiting (501), 1 closed \
         (501), 0 not there (404), 19 in total."
    );
    // Row 3025: the password check is converted, so none stops.
    assert_eq!(
        stopping,
        "0 converted or need-review function(s) stop at run time on a part that is not \
         converted: they do not count as working. For 8 more it cannot be told."
    );
}
