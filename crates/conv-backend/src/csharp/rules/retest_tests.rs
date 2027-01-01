//! The inputs of the security retest (row 2779, R1 to R8) and variants of
//! them. Each project is written to disk and scanned, as a real run does.

use std::collections::BTreeMap;
use std::path::Path;

use conv_core::convert::Converter as _;

use crate::csharp::CSharp;

const WEB: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>";

const PROGRAM: &str = "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\nvar app = builder.Build();\napp.MapControllers();\napp.Run();\n";

const CONTROLLER: &str = "using Microsoft.AspNetCore.Mvc;\nnamespace Shop;\n[ApiController]\n[Route(\"api/x\")]\npublic class XController : ControllerBase\n{\n    [HttpGet]\n    public string NoLimit() => \"x\";\n}\n";

/// The settings of a project with these files, as a run reads them. The source
/// folder is `src`, so a path that starts with `../` lies above it.
fn facts(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("a/src");
    std::fs::create_dir_all(&root).unwrap();
    let base = [
        ("App.csproj", WEB),
        ("Program.cs", PROGRAM),
        ("X.cs", CONTROLLER),
    ];
    let given: Vec<&str> = files.iter().map(|(p, _)| *p).collect();
    for (path, text) in base.iter().filter(|(p, _)| !given.contains(p)).chain(files) {
        let (base, path) = match path.strip_prefix("../") {
            Some(above) => (root.parent().unwrap(), above),
            None => (root.as_path(), *path),
        };
        put(&base.join(path), text);
    }
    scanned(&root)
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn scanned(root: &Path) -> BTreeMap<String, String> {
    let project = conv_core::scan::scan(root).unwrap();
    CSharp.settings(&project).remove("X.cs").unwrap()
}

fn open(files: &[(&str, &str)]) -> bool {
    facts(files).get("routes").is_some_and(|r| r == "open")
}

#[track_caller]
fn all_closed(cases: &[&[(&str, &str)]]) {
    let open: Vec<_> = cases.iter().filter(|files| open(files)).collect();
    assert!(open.is_empty(), "open: {open:#?}");
}

#[track_caller]
fn all_open(cases: &[&[(&str, &str)]]) {
    for files in cases {
        let facts = facts(files);
        assert_eq!(
            facts.get("routes").map(String::as_str),
            Some("open"),
            "{files:?}: {:?}",
            facts.get("routes_closed")
        );
    }
}

fn items(what: &str) -> String {
    WEB.replace(
        "</Project>",
        &format!("<ItemGroup>{what}</ItemGroup></Project>"),
    )
}

#[test]
fn the_plain_project_is_open() {
    all_open(&[&[]]);
}

#[test]
fn r1_a_source_or_project_file_counts_by_any_letter_case() {
    let alias = "global using ControllerBase = Shop.SecureBase;\n";
    let startup = "[assembly: HostingStartup(typeof(Shop.Start))]\n";
    all_closed(&[
        &[("G.CS", alias)],
        &[("H.Cs", startup)],
        &[("Sub/H.cS", startup)],
        &[(
            "Other/Other.CSPROJ",
            "<Project Sdk=\"Microsoft.NET.Sdk\" />",
        )],
        &[("Extra.PROPS", "<Project><Target Name=\"x\" /></Project>")],
    ]);
}

#[test]
fn r2_only_harmless_directives_are_allowed() {
    let hidden = |live: &str| {
        format!("#if NEVER\n#nullable enable /*\n#endif\n{live}\n#if NEVER\n// */\n#endif\n")
    };
    let middleware = PROGRAM.replace(
        "app.MapControllers();",
        &format!(
            "{}app.MapControllers();",
            hidden("app.Use(async (c, next) => { c.Response.StatusCode = 401; });")
        ),
    );
    let attribute = CONTROLLER.replace(
        "[ApiController]",
        &format!("{}[ApiController]", hidden("[Login]")),
    );
    let filter = PROGRAM.replace(
        "var app",
        &format!(
            "{}var app",
            hidden("builder.Services.AddTransient<IStartupFilter, Shop.Filter>();")
        ),
    );
    all_closed(&[
        &[("Program.cs", &middleware)],
        &[("X.cs", &attribute)],
        &[("Program.cs", &filter)],
        &[("G.cs", "#if DEBUG\nclass A { }\n#endif\n")],
        &[("G.cs", "#define X\n")],
        &[("G.cs", "#nullable enable /* x */\n")],
        &[("G.cs", "#region a /*\nclass A { }\n#endregion\n")],
        &[("G.cs", "#line 5\n")],
        &[("G.cs", "  #  error no\n")],
        &[("G.cs", "#!/usr/bin/env dotnet\n")],
        &[("G.cs", "#:package X@1.0\n")],
    ]);
}

#[test]
fn harmless_directives_and_look_alikes_in_text_stay_open() {
    let text = "#nullable enable\n#pragma warning disable CS8618, CS1591 // why\n#region Models\n\
                namespace Shop;\npublic class A\n{\n    /* #if X\n#endif */\n    public string B = @\"a\n#if X\nb\"\"c\";\n    \
                public string C = \"\"\"\n        #define /* \"\n        \"\"\";\n    public char D = '\"';\n    \
                public string E = $\"a {(B == \"}\" ? \"/*\" : $\"{D}\")} {{ b\";\n    public string F = $@\"{B}\\\"; // /*\n}\n\
                #endregion\n#pragma warning restore CS8618\n#nullable restore annotations\n";
    all_open(&[&[("G.cs", text)]]);
}

#[test]
fn r3_build_files_above_the_source_folder_are_read() {
    let alias = "<Project><ItemGroup><Using Include=\"Shop.SecureBase\" Alias=\"ControllerBase\" /></ItemGroup></Project>";
    let target = "<Project><Target Name=\"x\" /></Project>";
    let source = "<Configuration><packageSources><add key=\"m\" value=\"https://example.org/v3/index.json\" /></packageSources></Configuration>";
    all_closed(&[
        &[("../Directory.Build.props", alias)],
        &[("../../Directory.Build.props", alias)],
        &[("../Directory.Build.targets", target)],
        &[("../Directory.Packages.props", target)],
        &[("../Directory.Build.rsp", "/p:X=1\n")],
        &[("../nuget.config", source)],
        &[("nuget.config", source)],
    ]);
    let harmless = "<Project><PropertyGroup><Nullable>enable</Nullable></PropertyGroup></Project>";
    let nuget = "<?xml version=\"1.0\"?><configuration><packageSources><clear /><add key=\"nuget.org\" value=\"https://api.nuget.org/v3/index.json\" /></packageSources></configuration>";
    all_open(&[
        &[("../Directory.Build.props", harmless)],
        &[("../nuget.config", nuget)],
        // MSBuild takes the nearest one only.
        &[
            ("Directory.Build.props", harmless),
            ("../Directory.Build.props", alias),
        ],
    ]);
    let read = facts(&[("../Directory.Build.props", harmless)]);
    let outside = read.get("outside").expect("named");
    assert!(outside.ends_with("a/Directory.Build.props"), "{outside}");
}

#[cfg(unix)]
#[test]
fn r3_a_link_above_the_source_folder_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("src");
    for (path, text) in [
        ("App.csproj", WEB),
        ("Program.cs", PROGRAM),
        ("X.cs", CONTROLLER),
    ] {
        put(&root.join(path), text);
    }
    put(&dir.path().join("elsewhere"), "<Project />");
    std::os::unix::fs::symlink("elsewhere", dir.path().join("Directory.Build.props")).unwrap();
    let facts = scanned(&root);
    assert!(!facts.contains_key("routes"), "{facts:?}");
}

#[test]
fn r4_an_include_that_msbuild_reads_as_more_than_one_item_closes() {
    let attribute = items(
        "<AssemblyAttribute Include=\"Microsoft.AspNetCore.Hosting.HostingStartup;Shop.AssemblyTitle\" />",
    );
    let entity =
        items("<AssemblyAttribute Include=\"Shop.HostingStartup&#59;Shop.AssemblyTitle\" />");
    let escaped = items("<Using Include=\"Shop%3BOther\" />");
    let property = items("<Using Include=\"$(Extra)\" />");
    let list = items("<Using Include=\"@(Extra)\" />");
    let package = items("<PackageReference Include=\"Dapper;Evil\" Version=\"1.0.0\" />");
    let twice = items("<Using include=\"A\" Include=\"B\" />");
    all_closed(&[
        &[("App.csproj", &attribute)],
        &[("App.csproj", &entity)],
        &[("App.csproj", &escaped)],
        &[("App.csproj", &property)],
        &[("App.csproj", &list)],
        &[("App.csproj", &package)],
        &[("App.csproj", &twice)],
    ]);
    let content = items("<Content Update=\"wwwroot\\**\\*\" />");
    all_open(&[&[("App.csproj", &content)]]);
}

#[test]
fn r7_files_under_obj_that_the_build_reads_are_judged() {
    let alias = "<Project><ItemGroup><Using Include=\"Shop.SecureBase\" Alias=\"ControllerBase\" /></ItemGroup></Project>";
    let code = "global using ControllerBase = Shop.SecureBase;\n";
    let vb = "<Project Sdk=\"Microsoft.NET.Sdk\" />";
    all_closed(&[
        &[("obj/App.csproj.zz.g.props", alias)],
        &[("obj/App.csproj.zz.g.targets", alias)],
        &[("Obj/App.csproj.x.props", alias)],
        &[("obj/App.csproj.nuget.g.props", alias)],
        &[("Lib/Lib.vbproj", vb), ("Lib/obj/G.cs", code)],
        &[("Lib/Lib.vbproj", vb), ("Lib/bin/G.cs", "class A { }\n")],
        &[(
            "Features/obj/G.cs",
            "public partial class Program { static Program() { } }\n",
        )],
    ]);
    // What a restore writes there.
    let restored = "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"no\"?>\n<Project ToolsVersion=\"14.0\" xmlns=\"http://schemas.microsoft.com/developer/msbuild/2003\">\n  <PropertyGroup Condition=\" '$(ExcludeRestorePackageImports)' != 'true' \">\n    <RestoreSuccess Condition=\" '$(RestoreSuccess)' == '' \">True</RestoreSuccess>\n    <NuGetPackageRoot Condition=\" '$(NuGetPackageRoot)' == '' \">$(UserProfile)/.nuget/packages/</NuGetPackageRoot>\n  </PropertyGroup>\n  <ItemGroup Condition=\" '$(ExcludeRestorePackageImports)' != 'true' \">\n    <SourceRoot Include=\"/Users/x/.nuget/packages/\" />\n  </ItemGroup>\n  <ImportGroup Condition=\" '$(ExcludeRestorePackageImports)' != 'true' \">\n    <Import Project=\"$(NuGetPackageRoot)microsoft.extensions.apidescription.server/10.0.0/build/Microsoft.Extensions.ApiDescription.Server.props\" Condition=\"Exists('$(NuGetPackageRoot)microsoft.extensions.apidescription.server/10.0.0/build/Microsoft.Extensions.ApiDescription.Server.props')\" />\n  </ImportGroup>\n</Project>\n";
    let foreign = restored.replace("microsoft.extensions.apidescription.server", "evil");
    all_open(&[
        &[
            ("obj/App.csproj.nuget.g.props", restored),
            ("obj/x.json", "{}"),
        ],
        &[("obj/Debug/A.AssemblyInfo.cs", "[assembly: Nothing]\n")],
    ]);
    all_closed(&[&[("obj/App.csproj.nuget.g.props", &foreign)]]);
}

#[test]
fn r8_a_package_is_known_by_its_exact_id_or_a_dotted_prefix() {
    let reference = |id: &str| {
        items(&format!(
            "<PackageReference Include=\"{id}\" Version=\"1.0.0\" />"
        ))
    };
    for id in [
        "Dapper-Anything",
        "Dapperx",
        "Serilogger",
        "npgsql-x",
        "Swashbuckle.AspNetCoreX",
        "Newtonsoft.Json.Evil",
    ] {
        assert!(!open(&[("App.csproj", &reference(id))]), "{id}");
    }
    for id in [
        "Dapper",
        "Serilog.AspNetCore",
        "Swashbuckle.AspNetCore",
        "Swashbuckle.AspNetCore.Annotations",
        "Microsoft.AspNetCore.OpenApi",
        "Npgsql",
    ] {
        assert!(open(&[("App.csproj", &reference(id))]), "{id}");
    }
}

#[test]
fn the_port_of_the_original_is_kept() {
    let launch = "{\"profiles\":{\"https\":{\"applicationUrl\":\"https://localhost:7001;http://localhost:5123\"}}}";
    let settings = "{\"Urls\":\"http://localhost:6001\"}";
    let run = PROGRAM.replace("app.Run();", "app.Run(\"http://0.0.0.0:8081\");");
    let port = |files: &[(&str, &str)]| facts(files).get("port").cloned();
    assert_eq!(port(&[]), None);
    assert_eq!(
        port(&[("Properties/launchSettings.json", launch)]).as_deref(),
        Some("5123")
    );
    assert_eq!(
        port(&[("appsettings.json", settings)]).as_deref(),
        Some("6001")
    );
    assert_eq!(
        port(&[
            ("Program.cs", &run),
            ("Properties/launchSettings.json", launch)
        ])
        .as_deref(),
        Some("8081")
    );
}

#[test]
fn a_razor_file_is_compiled_and_not_read_as_code() {
    let code = "@functions { [System.Runtime.CompilerServices.ModuleInitializer] public static void Go() { } }\n";
    all_closed(&[&[("Views/A.cshtml", code)], &[("B.RAZOR", "<p />\n")]]);
}

#[cfg(unix)]
#[test]
fn a_link_of_any_name_closes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("src");
    for (path, text) in [
        ("App.csproj", WEB),
        ("Program.cs", PROGRAM),
        ("X.cs", CONTROLLER),
    ] {
        put(&root.join(path), text);
    }
    // The build follows it; its name looks like a file.
    put(&dir.path().join("other/G.cs"), "class A { }\n");
    std::os::unix::fs::symlink("../other", root.join("Shared.Code")).unwrap();
    let facts = scanned(&root);
    assert!(!facts.contains_key("routes"), "{facts:?}");
}

const TOOL: &str = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup><ItemGroup><PackageReference Include=\"Acme.Runner\" /></ItemGroup></Project>";

fn versions(what: &str) -> String {
    format!("<Project><ItemGroup>{what}</ItemGroup></Project>")
}

const RUNNER: &str = "<PackageVersion Include=\"Acme.Runner\" Version=\"1.0.0\" />";

#[test]
fn a_version_for_a_package_of_a_build_project_only_adds_nothing_to_the_app() {
    let central = versions(RUNNER);
    all_open(&[&[
        ("Directory.Packages.props", central.as_str()),
        ("tools/Tool.csproj", TOOL),
    ]]);
}

#[test]
fn a_package_the_app_takes_still_closes_beside_such_a_version() {
    let central = versions(&format!(
        "{RUNNER}<PackageVersion Include=\"Acme.Web\" Version=\"1.0.0\" />"
    ));
    let taken = items("<PackageReference Include=\"Acme.Web\" />");
    let shared = versions("<PackageReference Include=\"Acme.Web\" />");
    let global = versions(&format!(
        "{RUNNER}<GlobalPackageReference Include=\"Acme.Web\" Version=\"1.0.0\" />"
    ));
    all_closed(&[
        &[
            ("Directory.Packages.props", central.as_str()),
            ("App.csproj", taken.as_str()),
            ("tools/Tool.csproj", TOOL),
        ],
        &[
            ("Directory.Packages.props", central.as_str()),
            ("Directory.Build.props", shared.as_str()),
        ],
        &[("Directory.Packages.props", global.as_str())],
    ]);
}

#[test]
fn a_version_that_says_more_than_a_version_still_closes() {
    let more = versions("<PackageVersion Include=\"Acme.Runner\" Version=\"1.0.0\" Extra=\"x\" />");
    let child =
        versions("<PackageVersion Include=\"Acme.Runner\"><Aliases>x</Aliases></PackageVersion>");
    let pinned = format!(
        "<Project><PropertyGroup><CentralPackageTransitivePinningEnabled>true</CentralPackageTransitivePinningEnabled></PropertyGroup><ItemGroup>{RUNNER}</ItemGroup></Project>"
    );
    all_closed(&[
        &[("Directory.Packages.props", more.as_str())],
        &[("Directory.Packages.props", child.as_str())],
        &[("Directory.Packages.props", pinned.as_str())],
    ]);
}

/// Row 2888: a `packageSourceMapping` whose only key is `nuget.org` adds no
/// source. Every other shape closes.
#[test]
fn a_source_mapping_of_nuget_org_alone_is_read() {
    let file = |body: &str| format!("<?xml version=\"1.0\"?><configuration>{body}</configuration>");
    let mapping = |inner: &str| {
        file(&format!(
            "<packageSourceMapping>{inner}</packageSourceMapping>"
        ))
    };
    let own = "<packageSource key=\"nuget.org\"><package pattern=\"*\" /></packageSource>";
    all_open(&[
        &[("../NuGet.config", &mapping(own))],
        &[("NuGet.config", &mapping(&format!("<clear />{own}")))],
    ]);
    let other = mapping("<packageSource key=\"mine\"><package pattern=\"*\" /></packageSource>");
    let second = mapping(&format!(
        "{own}<packageSource key=\"mine\"><package pattern=\"A.*\" /></packageSource>"
    ));
    let case = mapping(&own.replace("nuget.org", "NuGet.org"));
    let extra = mapping(&own.replace("key=", "url=\"https://example.org\" key="));
    let child = mapping(&own.replace("<package pattern=\"*\" />", "<add value=\"x\" />"));
    let moved = file(&format!(
        "<packageSources><add key=\"nuget.org\" value=\"https://example.org/v3/index.json\" /></packageSources><packageSourceMapping>{own}</packageSourceMapping>"
    ));
    let credentials = file(&format!(
        "<packageSourceMapping>{own}</packageSourceMapping><packageSourceCredentials />"
    ));
    for text in [&other, &second, &case, &extra, &child, &moved, &credentials] {
        all_closed(&[&[("../NuGet.config", text.as_str())]]);
    }
}
