//! O1: "Before we start". Reads files only.

use std::fs;
use std::path::{Path, PathBuf};

use conv_runner::preflight::{Installed, look};

fn installed() -> Installed {
    Installed {
        sdks: vec!["10.0.404".into()],
        node: true,
    }
}

fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cache")
        .join(name)
}

#[test]
fn realworld_lists_exactly_its_needs() {
    let needs = look(&sample("aspnetcore-realworld-example-app"), &installed()).unwrap();
    assert_eq!(needs.apps, ["src/Conduit/Conduit.csproj (web, net10.0)"]);
    assert_eq!(
        needs.sdk,
        [".NET SDK 10.0.403 or newer (global.json): installed 10.0.404"]
    );
    assert_eq!(needs.stores, ["nuget.org (public, nothing to set up)"]);
    assert_eq!(needs.databases, ["SQL Server", "SQLite"]);
    assert!(needs.services.is_empty(), "{:?}", needs.services);
    assert_eq!(needs.settings, ["Jwt:SigningKey"]);
    assert!(needs.template.is_empty());
    assert_eq!(needs.missing, Vec::<String>::new());
    let asks = needs.questions(false);
    assert_eq!(asks.len(), 2, "{asks:?}");
    assert!(asks[0].contains("test copy"));
    assert!(asks[1].starts_with("May we build and run your old app"));
    assert!(asks[1].ends_with("No (the default)"));
    assert!(needs.questions(true)[1].contains("Yes (--run-old-app)"));
}

#[test]
fn a_private_store_and_an_outside_service_are_asked_for_and_no_value_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "App/App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <!-- <PackageReference Include="Stripe.net" /> -->
    <PackageReference Include="SendGrid" Version="9.0.0" />
    <PackageReference Include="Acme.Internal" Version="1.0.0" />
  </ItemGroup>
</Project>"#,
    );
    write(
        d,
        "NuGet.config",
        r#"<configuration><packageSources><clear />
  <add key="nuget.org" value="https://api.nuget.org/v3/index.json" />
  <add key="acme" value="https://bob:made-up-pw@pkgs.acme.invalid/v3/index.json?sv=made-up-sig" />
</packageSources>
<packageSourceCredentials><acme><add key="ClearTextPassword" value="made-up-secret" /></acme></packageSourceCredentials>
</configuration>"#,
    );
    write(
        d,
        "App/appsettings.json",
        r#"{
  // comments are allowed here
  "Mail": { "ApiKey": "", "From": "a@b.invalid" },
  "ConnectionStrings": { "Main": "Server=x;Password=made-up-secret" }
}"#,
    );
    write(
        d,
        "App/Program.cs",
        r#"var a = builder.Configuration["Mail:ApiKey"];
var b = builder.Configuration.GetConnectionString("Main");
var c = builder.Configuration["Queue:Url"];
var d = builder.Configuration["Theme"] ?? "dark";
var e = Environment.GetEnvironmentVariable("ACME_TOKEN");
// var f = builder.Configuration["Commented:Out"];"#,
    );
    let needs = look(d, &installed()).unwrap();
    assert_eq!(needs.settings, ["ACME_TOKEN", "Mail:ApiKey", "Queue:Url"]);
    assert_eq!(needs.services, ["e-mail: SendGrid"]);
    assert_eq!(
        needs.stores,
        [
            "nuget.org (public, nothing to set up)",
            "acme (private): https://pkgs.acme.invalid/v3/index.json"
        ]
    );
    let asks = needs.questions(false);
    assert!(
        asks.iter()
            .any(|q| q.contains("private package store acme cannot be used yet"))
    );
    assert!(
        !asks.iter().any(|q| q.contains("unless you say yes")),
        "{asks:?}"
    );
    assert!(
        asks.iter()
            .any(|q| q.contains("Test keys for e-mail: SendGrid"))
    );
    let all = needs.lines(false).join("\n");
    assert!(!all.contains("made-up"), "{all}");
}

#[test]
fn an_sdk_that_is_not_installed_is_said_plainly() {
    let needs = look(&sample("eShopOnWeb"), &installed()).unwrap();
    assert!(
        needs.missing.iter().any(|m| m.contains(".NET SDK 11.0.100")
            && m.contains("installed: 10.0.404")
            && m.contains("cannot be built")),
        "{:?}",
        needs.missing
    );
}

#[test]
fn a_template_project_shows_its_default_choices() {
    let needs = look(&sample("CleanArchitecture"), &installed()).unwrap();
    for choice in [
        "Framework = net10.0",
        "ClientFramework = Angular",
        "Database = sqlite",
    ] {
        assert!(
            needs.template.contains(&choice.to_string()),
            "{:?}",
            needs.template
        );
    }
}

#[test]
fn sdk_roll_forward() {
    use conv_runner::preflight::sdk_ok;
    for (want, roll, have, ok) in [
        ("10.0.403", "latestFeature", "10.0.404", true),
        ("10.0.403", "latestFeature", "10.0.402", false),
        ("10.0.100", "patch", "10.0.404", false),
        ("10.0.400", "latestPatch", "10.0.404", true),
        ("10.0.100", "latestMinor", "10.0.404", true),
        ("11.0.100", "latestFeature", "10.0.404", false),
        ("9.0.100", "latestMajor", "10.0.404", true),
        ("10.0.403", "disable", "10.0.404", false),
    ] {
        assert_eq!(sdk_ok(want, roll, have), ok, "{want} {roll} {have}");
    }
}

#[cfg(unix)]
#[test]
fn links_and_pipes_are_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(out.path(), "s.json", r#"{"Outside:Key": ""}"#);
    std::os::unix::fs::symlink(
        out.path().join("s.json"),
        dir.path().join("appsettings.json"),
    )
    .unwrap();
    std::os::unix::fs::symlink(out.path(), dir.path().join("linked")).unwrap();
    let made = std::process::Command::new("/usr/bin/mkfifo")
        .arg(dir.path().join("Program.cs"))
        .status()
        .unwrap();
    assert!(made.success());
    let needs = look(dir.path(), &installed()).unwrap();
    assert!(needs.settings.is_empty(), "{:?}", needs.settings);
}
