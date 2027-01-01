//! Step B0: what every NuGet package of the project becomes. A package that
//! is not in the table is listed as having no equivalent; nothing is guessed.

use std::collections::{BTreeMap, BTreeSet};

use conv_core::model::{PackageFate, PackageUse, Project};

use super::analyze::manifest::{attribute, tags};
use PackageFate::{Crate, NoEquivalent, NotNeeded, OwnCode};

/// (name, or a prefix ending in `*`; fate; what stands in; licence; effect).
type Row = (
    &'static str,
    PackageFate,
    &'static str,
    &'static str,
    &'static str,
);

const MIT: &str = "MIT";
const DUAL: &str = "MIT OR Apache-2.0";

const WAIT: &str = "not in the new project yet; code that uses it stays a stub";
const GUARD: &str = "routes stay closed where it decides who gets in";
const TEST: &str = "tests are not converted";
const BUILD: &str = "used while building the old app only";

#[rustfmt::skip]
const TABLE: &[Row] = &[
    // Own code.
    ("MediatR*", OwnCode, "request dispatch", "", "pipeline behaviours are not converted yet; routes on them stay closed"),
    ("Mediator.Abstractions", OwnCode, "request dispatch", "", "pipeline behaviours are not converted yet; routes on them stay closed"),
    ("Mediator.SourceGenerator", NotNeeded, "", "", "generates C# dispatch code"),
    ("FluentValidation*", OwnCode, "validators", "", "validators are not written yet; they stay stubs"),
    ("Ardalis.GuardClauses", OwnCode, "argument checks", "", "not written yet; code that uses it stays a stub"),
    ("Ardalis.Result", OwnCode, "result type", "", "not written yet; code that uses it stays a stub"),
    ("Ardalis.Specification*", OwnCode, "queries (data layer)", "", "data layer is not converted yet"),
    ("NimblePros.SharedKernel", OwnCode, "base types and domain events", "", "not written yet; code that uses it stays a stub"),
    ("AutoMapper*", OwnCode, "member maps", "", "not written yet; code that uses it stays a stub"),
    ("Riok.Mapperly", OwnCode, "member maps", "", "not written yet; code that uses it stays a stub"),
    ("Microsoft.AspNetCore.OpenApi", OwnCode, "API document from the routes", "", "not written yet"),
    ("Swashbuckle.AspNetCore*", OwnCode, "API document from the routes", "", "not written yet"),
    ("Scalar.AspNetCore", OwnCode, "API document page", "", "not written yet"),
    ("Microsoft.Extensions.Diagnostics.HealthChecks*", OwnCode, "health route", "", "not written yet"),
    // Crates.
    ("Serilog*", Crate, "tracing, tracing-subscriber", MIT, "log settings and sinks are not carried over"),
    ("Microsoft.Extensions.Logging*", Crate, "tracing, tracing-subscriber", MIT, "log settings are not carried over"),
    ("Microsoft.EntityFrameworkCore.SqlServer", Crate, "tiberius", "MIT OR Apache-2.0", WAIT),
    ("Aspire.Microsoft.EntityFrameworkCore.SqlServer", Crate, "tiberius", "MIT OR Apache-2.0", WAIT),
    ("Microsoft.EntityFrameworkCore.Sqlite", Crate, "sqlx", DUAL, WAIT),
    ("Npgsql.EntityFrameworkCore.PostgreSQL", Crate, "sqlx", DUAL, WAIT),
    ("Aspire.Npgsql.EntityFrameworkCore.PostgreSQL", Crate, "sqlx", DUAL, WAIT),
    ("SQLitePCLRaw.*", Crate, "sqlx", DUAL, WAIT),
    ("Microsoft.EntityFrameworkCore", Crate, "sqlx, tiberius", DUAL, WAIT),
    ("Microsoft.EntityFrameworkCore.InMemory", NoEquivalent, "", "", "an in-memory database has no crate here; a real database is needed"),
    ("Microsoft.AspNetCore.Authentication.JwtBearer", Crate, "jsonwebtoken", MIT, "not in the new project yet; routes that need a sign-in stay closed"),
    ("System.IdentityModel.Tokens.Jwt", Crate, "jsonwebtoken", MIT, "not in the new project yet; routes that need a sign-in stay closed"),
    ("Microsoft.Extensions.Http.Resilience", NoEquivalent, "", "", "retries and time limits of outgoing calls are not carried over"),
    // Sign-in that is not converted.
    ("Microsoft.AspNetCore.Identity.*", NoEquivalent, "", "", "sign-in stays in the old app; its routes stay closed"),
    ("Microsoft.Extensions.Identity.*", NoEquivalent, "", "", "sign-in stays in the old app; its routes stay closed"),
    ("AspNetCore.Security.OAuth.*", NoEquivalent, "", "", GUARD),
    ("Azure.Identity", NoEquivalent, "", "", "Azure sign-in is not converted"),
    ("Azure.Extensions.AspNetCore.Configuration.Secrets", NoEquivalent, "", "", "vault reading is not converted; the same keys are read from the environment"),
    // Telemetry and hosting.
    ("OpenTelemetry.*", NoEquivalent, "", "", "telemetry is not carried over"),
    ("NimblePros.Metronome", NoEquivalent, "", "", "telemetry is not carried over"),
    ("Microsoft.Extensions.ServiceDiscovery*", NoEquivalent, "", "", "services are found by the address in the settings only"),
    ("Aspire.Seq", NoEquivalent, "", "", "logs are not sent to Seq"),
    ("Aspire.Hosting*", NotNeeded, "", "", "starts the old app on a developer machine"),
    ("Microsoft.Extensions.Hosting*", NotNeeded, "", "", "the new program starts with tokio"),
    // Front end of its own.
    ("Microsoft.AspNetCore.Components.*", NoEquivalent, "", "", "Blazor pages are not converted"),
    ("Blazored.*", NoEquivalent, "", "", "Blazor pages are not converted"),
    ("FastEndpoints*", NoEquivalent, "", "", "its endpoints are not read as routes"),
    // Build tools.
    ("Bullseye", NotNeeded, "", "", BUILD),
    ("SimpleExec", NotNeeded, "", "", BUILD),
    ("Glob", NotNeeded, "", "", BUILD),
    ("BuildBundlerMinifier", NotNeeded, "", "", BUILD),
    ("Microsoft.Web.LibraryManager.Build", NotNeeded, "", "", BUILD),
    ("Microsoft.Extensions.ApiDescription.Server", NotNeeded, "", "", BUILD),
    ("Microsoft.EntityFrameworkCore.Design", NotNeeded, "", "", BUILD),
    ("Microsoft.EntityFrameworkCore.Tools", NotNeeded, "", "", BUILD),
    ("Microsoft.VisualStudio.*", NotNeeded, "", "", BUILD),
    ("Microsoft.AspNetCore.Diagnostics.EntityFrameworkCore", NotNeeded, "", "", "developer error pages"),
    // Tests.
    ("Microsoft.NET.Test.Sdk", NotNeeded, "", "", TEST),
    ("Microsoft.AspNetCore.Mvc.Testing", NotNeeded, "", "", TEST),
    ("Microsoft.Playwright*", NotNeeded, "", "", TEST),
    ("xunit*", NotNeeded, "", "", TEST),
    ("NUnit*", NotNeeded, "", "", TEST),
    ("nunit*", NotNeeded, "", "", TEST),
    ("MSTest.*", NotNeeded, "", "", TEST),
    ("coverlet.*", NotNeeded, "", "", TEST),
    ("Moq", NotNeeded, "", "", TEST),
    ("NSubstitute*", NotNeeded, "", "", TEST),
    ("Shouldly", NotNeeded, "", "", TEST),
    ("Respawn", NotNeeded, "", "", TEST),
    ("Reqnroll*", NotNeeded, "", "", TEST),
    ("Testcontainers*", NotNeeded, "", "", TEST),
];

/// The first exact name, else the longest prefix.
fn row(name: &str) -> Option<&'static Row> {
    let name = name.to_ascii_lowercase();
    TABLE
        .iter()
        .find(|r| r.0.to_ascii_lowercase() == name)
        .or_else(|| {
            TABLE
                .iter()
                .filter(|r| {
                    r.0.strip_suffix('*')
                        .is_some_and(|p| name.starts_with(&p.to_ascii_lowercase()))
                })
                .max_by_key(|r| r.0.len())
        })
}

/// Every package a project file or shared build file takes, once each.
pub(super) fn used(project: &Project) -> Vec<PackageUse> {
    let built = |path: &str| !path.split('/').any(|p| p == "bin" || p == "obj");
    let mut central = BTreeMap::new();
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for file in project.files.iter().filter(|f| built(&f.path)) {
        for tag in tags(&file.text, "PackageVersion") {
            if let (Some(name), Some(version)) =
                (attribute(tag, "Include"), attribute(tag, "Version"))
            {
                central.insert(name.to_ascii_lowercase(), version.to_owned());
            }
        }
        let lower = file.path.to_ascii_lowercase();
        if !(lower.ends_with(".csproj") || lower.ends_with(".props") || lower.ends_with(".targets"))
        {
            continue;
        }
        for element in ["PackageReference", "GlobalPackageReference"] {
            for tag in tags(&file.text, element) {
                let Some(name) = attribute(tag, "Include") else {
                    continue;
                };
                let versions = found.entry(name.to_owned()).or_default();
                if let Some(version) = attribute(tag, "Version") {
                    versions.insert(version.to_owned());
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(name, mut versions)| {
            if versions.is_empty() {
                versions.extend(central.get(&name.to_ascii_lowercase()).cloned());
            }
            let (fate, target, licence, effect) = row(&name).map_or(
                (
                    NoEquivalent,
                    "",
                    "",
                    "this tool has no mapping for it; code that uses it stays a stub",
                ),
                |r| (r.1, r.2, r.3, r.4),
            );
            PackageUse {
                version: versions.into_iter().collect::<Vec<_>>().join(", "),
                name,
                fate,
                target: target.to_owned(),
                licence: licence.to_owned(),
                effect: effect.to_owned(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use conv_core::model::SourceFile;

    use super::*;

    fn project(files: &[(&str, &str)]) -> Project {
        Project {
            root: Default::default(),
            files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
            skipped: Vec::new(),
        }
    }

    #[test]
    fn each_package_is_listed_once_with_its_fate() {
        let found = used(&project(&[
            (
                "Directory.Packages.props",
                r#"<Project><ItemGroup><PackageVersion Include="MediatR" Version="12.1.0" /></ItemGroup></Project>"#,
            ),
            (
                "A/A.csproj",
                r#"<Project><ItemGroup><PackageReference Include="MediatR" /><PackageReference Include="Serilog.Sinks.Console" Version="5.0.0" /></ItemGroup></Project>"#,
            ),
            (
                "B/B.csproj",
                r#"<Project><ItemGroup><PackageReference Include="MediatR" /><PackageReference Include="Acme.Secret.Sauce" Version="1.0" /></ItemGroup></Project>"#,
            ),
        ]));
        let names: Vec<&str> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["Acme.Secret.Sauce", "MediatR", "Serilog.Sinks.Console"]
        );
        assert_eq!(found[0].fate, NoEquivalent);
        assert_eq!(
            (found[1].fate, found[1].version.as_str()),
            (OwnCode, "12.1.0")
        );
        assert_eq!((found[2].fate, found[2].licence.as_str()), (Crate, "MIT"));
    }

    #[test]
    fn every_crate_in_the_table_has_a_licence() {
        for (name, fate, target, licence, effect) in TABLE {
            assert!(!effect.is_empty(), "{name}");
            if *fate == Crate {
                assert!(!target.is_empty() && !licence.is_empty(), "{name}");
            }
        }
    }
}
