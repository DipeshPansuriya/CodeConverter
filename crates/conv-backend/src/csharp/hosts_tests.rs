use conv_core::convert::Converter;
use conv_core::model::{Draft, Options, Project, RouteAccess, SourceFile};

use super::Split;
use crate::csharp::CSharp;
use crate::csharp::route_convert_tests::outcome_of;

const WEB: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <ItemGroup>\n    \
    <ProjectReference Include=\"..\\Shared\\Shared.csproj\" />\n  </ItemGroup>\n</Project>";
const LIBRARY: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>";

fn project(files: &[(&str, &str)]) -> Project {
    Project {
        root: "/x".into(),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    }
}

fn split(files: &[(&str, &str)]) -> Option<Split> {
    let project = project(files);
    let found = CSharp.detect(&project)?;
    super::split(&project, &found)
}

fn controller(name: &str, actions: usize) -> String {
    let actions: String = (0..actions)
        .map(|n| format!("    [HttpGet(\"{n}\")] public int Read{n}() => {n};\n"))
        .collect();
    format!(
        "using Microsoft.AspNetCore.Mvc;\n[ApiController]\n[Route(\"api/{name}\")]\n\
         public class {name}Controller : ControllerBase\n{{\n{actions}}}\n"
    )
}

const PROGRAM: &str = "var builder = WebApplication.CreateBuilder(args);\n\
    builder.Services.AddControllers();\n\
    var app = builder.Build();\n\
    app.MapControllers();\n\
    app.Run();\n";

/// `Admin` sorts before `Api`: the one that is chosen is not the first.
fn two() -> Vec<(&'static str, String)> {
    vec![
        ("src/Admin/Admin.csproj", WEB.into()),
        ("src/Admin/Program.cs", PROGRAM.into()),
        ("src/Admin/UsersController.cs", controller("Users", 1)),
        ("src/Api/Api.csproj", WEB.into()),
        ("src/Api/Program.cs", PROGRAM.into()),
        ("src/Api/NotesController.cs", controller("Notes", 2)),
        ("src/Shared/Shared.csproj", LIBRARY.into()),
        ("src/Shared/PingController.cs", controller("Ping", 1)),
    ]
}

fn borrowed<'a>(files: &'a [(&'static str, String)]) -> Vec<(&'a str, &'a str)> {
    files.iter().map(|(p, t)| (*p, t.as_str())).collect()
}

#[test]
fn two_programs_are_found_and_the_one_with_more_api_routes_is_chosen() {
    let files = two();
    let found = split(&borrowed(&files)).expect("two programs");
    assert_eq!(found.main, "src/Api/Api.csproj");
    assert_eq!(found.program, "src/Api/Program.cs");
    assert_eq!(found.others, ["src/Admin/Admin.csproj"]);
    let seen: Vec<&str> = found.view.files.iter().map(|f| f.path.as_str()).collect();
    assert!(
        !seen.iter().any(|p| p.starts_with("src/Admin/")),
        "{seen:?}"
    );
    assert!(seen.contains(&"src/Shared/PingController.cs"), "{seen:?}");
    let why = |path: &str| found.elsewhere.get(path).map_or("", String::as_str);
    assert!(why("src/Admin/Program.cs").contains("belongs to the program"));
    assert!(why("src/Shared/PingController.cs").contains("use it"));
    assert!(!found.elsewhere.contains_key("src/Api/NotesController.cs"));
}

#[test]
fn a_job_host_is_a_program_too_and_a_tool_or_aspire_host_is_not() {
    let mut files = two();
    files.retain(|(p, _)| !p.starts_with("src/Admin/"));
    files.push((
        "src/Jobs/Jobs.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk.Worker\">\n</Project>".into(),
    ));
    files.push((
        "src/Jobs/Program.cs",
        "Host.CreateDefaultBuilder(args).Build().Run();".into(),
    ));
    files.push((
        "src/AppHost/AppHost.csproj",
        "<Project Sdk=\"Aspire.AppHost.Sdk/9.0.0\"><OutputType>Exe</OutputType></Project>".into(),
    ));
    files.push(("src/AppHost/Program.cs", "var a = 1;".into()));
    let found = split(&borrowed(&files)).expect("a web app and a job host");
    assert_eq!(found.main, "src/Api/Api.csproj");
    assert_eq!(found.others, ["src/Jobs/Jobs.csproj"]);
}

#[test]
fn one_program_or_two_alike_are_not_split() {
    let mut one = two();
    one.retain(|(p, _)| !p.starts_with("src/Admin/"));
    assert!(split(&borrowed(&one)).is_none());
    let mut alike = two();
    alike[2].1 = controller("Users", 2);
    assert!(split(&borrowed(&alike)).is_none());
}

#[test]
fn source_that_may_travel_without_a_reference_is_not_split() {
    let with = |path: &'static str, text: &str| {
        let mut files = two();
        files.retain(|(p, _)| *p != path);
        files.push((path, text.into()));
        split(&borrowed(&files)).is_some()
    };
    assert!(with("src/Readme.cs", "class Note {}"));
    // `Remove` and `Update` bring no source in, and a hosting start-up class
    // is of an assembly that is referenced anyway.
    let kept = WEB.replace(
        "<ItemGroup>",
        "<ItemGroup><Compile Remove=\"old/**\" /><Compile Update=\"A.cs\">\
         <DependentUpon>B.cs</DependentUpon></Compile>",
    );
    assert!(with("src/Api/Api.csproj", &kept));
    assert!(with(
        "src/Api/Start.cs",
        "[assembly: HostingStartup(typeof(S))]"
    ));
    let later = WEB.replace(
        "<ItemGroup>",
        "<ItemGroup><Compile Remove=\"a\" /><Compile Condition=\"x\"\n Include=\"..\\G.cs\" />",
    );
    assert!(!with("src/Api/Api.csproj", &later));
    let linked = WEB.replace(
        "<ItemGroup>",
        "<ItemGroup><Compile Include=\"..\\Admin\\Guard.cs\" />",
    );
    assert!(!with("src/Api/Api.csproj", &linked));
    let quoted = WEB.replace(
        "</ItemGroup>",
        "<ProjectReference Include='x.csproj' /></ItemGroup>",
    );
    assert!(!with("src/Api/Api.csproj", &quoted));
    let gone = WEB.replace("Shared.csproj", "Gone.csproj");
    assert!(!with("src/Api/Api.csproj", &gone));
    assert!(!with(
        "Directory.Build.props",
        "<Project><ItemGroup><ProjectReference Include=\"x\" /></ItemGroup></Project>"
    ));
    assert!(!with("src/Api/Inner/Inner.csproj", LIBRARY));
    assert!(!with(
        "src/Api/Load.cs",
        "class L { object a = Assembly.LoadFrom(\"x.dll\"); }"
    ));
}

const CHOSEN: &str = "src/Api/Program.cs";

fn converted_of(files: &[(&str, &str)], of: &str) -> Draft {
    outcome_of(files, of).0.value
}

/// The routes of the new app and its router, from `two()` with these files
/// added or put in place.
fn converted(changed: &[(&'static str, String)]) -> (Vec<RouteAccess>, String) {
    let mut files = two();
    files.retain(|(p, _)| !changed.iter().any(|(c, _)| c == p));
    files.extend(changed.iter().cloned());
    let draft = converted_of(&borrowed(&files), CHOSEN);
    let router = draft.files.iter().find(|f| f.path == "src/conv_routes.rs");
    let router = router.expect("the chosen program makes the router");
    (draft.routes, router.render().text)
}

fn open(routes: &[RouteAccess]) -> Vec<&str> {
    routes
        .iter()
        .filter(|r| r.open && !r.verb.is_empty())
        .map(|r| r.path.as_str())
        .collect()
}

fn program(before: &str, after: &str) -> String {
    let mapped = format!("{after}\napp.MapControllers();");
    PROGRAM
        .replace("var app", &format!("{before}\nvar app"))
        .replace("app.MapControllers();", &mapped)
}

const NOTES: [&str; 2] = ["/api/Notes/0", "/api/Notes/1"];
const FALLBACK: &str =
    "builder.Services.AddAuthorization(o => o.FallbackPolicy = o.DefaultPolicy);";

#[test]
fn a_route_does_not_wait_for_the_steps_of_the_other_program() {
    let other = program(
        "builder.Services.AddCors();",
        "app.UseMiddleware<Stamp>();\n\
         app.UseCors(b => b.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod());",
    );
    let (routes, router) = converted(&[("src/Admin/Program.cs", other)]);
    assert_eq!(open(&routes), NOTES, "{routes:#?}");
    assert!(!router.contains("cors_any"), "{router}");
    let why = |path: &str| {
        let route = routes.iter().find(|r| r.path == path).expect("listed");
        assert!(!route.open);
        let all: Vec<&str> = route.around.iter().map(|s| s.why.as_str()).collect();
        all.join("; ")
    };
    assert!(why("/api/Users/0").contains("src/Admin/Admin.csproj"));
    assert!(why("/api/Ping/0").contains("src/Admin/Admin.csproj"));
}

#[test]
fn a_guard_of_the_chosen_program_closes_its_routes() {
    for guarded in [
        program(FALLBACK, ""),
        program("", "app.UseMiddleware<Stamp>();"),
        program("", "app.UseSomething();"),
    ] {
        let (routes, _) = converted(&[(CHOSEN, guarded.clone())]);
        assert_eq!(open(&routes), [""; 0], "{guarded}");
    }
}

#[test]
fn a_guard_of_the_other_program_opens_nothing_of_it() {
    let mapped = "app.MapGet(\"/api/direct\", () => 1);";
    // One more action, or the two programs would be alike.
    let (routes, _) = converted(&[
        ("src/Admin/Program.cs", program(FALLBACK, mapped)),
        ("src/Api/NotesController.cs", controller("Notes", 3)),
    ]);
    let three = ["/api/Notes/0", "/api/Notes/1", "/api/Notes/2"];
    assert_eq!(open(&routes), three, "{routes:#?}");
    assert!(routes.iter().any(|r| r.path == "/api/direct" && !r.open));
}

#[test]
fn an_address_both_programs_have_never_runs_the_other_ones_code() {
    let (routes, router) = converted(&[
        ("src/Admin/UsersController.cs", controller("Notes", 1)),
        ("src/Admin/Program.cs", program(FALLBACK, "")),
    ]);
    let same: Vec<_> = routes.iter().filter(|r| r.path == "/api/Notes/0").collect();
    assert_eq!(same.len(), 2, "{routes:#?}");
    assert!(same.iter().all(|r| !r.open), "{same:#?}");
    let answers = ".route(\"/api/Notes/0\", axum::routing::get(route_conv_conflict))";
    assert!(router.contains(answers), "{router}");
}

#[test]
fn a_library_method_counts_for_the_program_that_calls_it() {
    let library = "using Microsoft.Extensions.DependencyInjection;\n\
        public static class Guarding\n{\n    public static void AddGuard(this IServiceCollection s)\n    \
        {\n        s.AddAuthorization(o => o.FallbackPolicy = o.DefaultPolicy);\n    }\n}\n";
    let guard = ("src/Shared/Guarding.cs", library.to_owned());
    let call = program("builder.Services.AddGuard();", "");
    let (routes, _) = converted(&[guard.clone(), (CHOSEN, call.clone())]);
    assert_eq!(open(&routes), [""; 0], "{routes:#?}");
    let (routes, _) = converted(&[guard, ("src/Admin/Program.cs", call)]);
    assert!(
        open(&routes).iter().all(|p| NOTES.contains(p)),
        "{routes:#?}"
    );
}

#[test]
fn settings_of_one_program_are_not_those_of_the_other() {
    let hosts = |name: &str| format!("{{\"AllowedHosts\": \"{name}\"}}");
    let (routes, router) = converted(&[
        ("src/Api/appsettings.json", hosts("api.test")),
        ("src/Admin/appsettings.json", hosts("admin.test")),
    ]);
    assert_eq!(open(&routes), NOTES, "{routes:#?}");
    assert!(router.contains("api.test"), "{router}");
    assert!(!router.contains("admin.test"), "{router}");
}

#[test]
fn where_the_split_is_not_proven_every_program_counts_as_before() {
    let linked = WEB.replace(
        "<ItemGroup>",
        "<ItemGroup><Compile Include=\"..\\Admin\\Guard.cs\" />",
    );
    let mut files = two();
    files.retain(|(p, _)| *p != "src/Api/Api.csproj");
    files.push(("src/Api/Api.csproj", linked));
    // The router is made where it was made before: the first `Program.cs`.
    let draft = converted_of(&borrowed(&files), "src/Admin/Program.cs");
    assert_eq!(open(&draft.routes), [""; 0], "{:#?}", draft.routes);
}

#[test]
fn the_report_names_the_programs_that_do_not_become_the_app() {
    let files = two();
    let project = project(&borrowed(&files));
    let settings = CSharp.settings(&project);
    let indexes: Vec<_> = project
        .files
        .iter()
        .filter(|f| f.path.ends_with(".cs"))
        .map(|f| {
            let mut index = CSharp.index(f).value;
            index.settings = settings.get(&f.path).cloned().unwrap_or_default();
            index
        })
        .collect();
    let options = Options {
        name: "app".into(),
        llm: false,
    };
    let said = CSharp.plan(&indexes, &options).diagnostics;
    assert!(
        said.iter().any(|d| {
            d.message.contains("the new app is `src/Api/Api.csproj`")
                && d.message.contains("`src/Admin/Admin.csproj`")
        }),
        "{said:#?}"
    );
}

/// An `Admin` that stands in front of `Api`: it has no controller of its own.
fn front(program_text: String) -> Vec<(&'static str, String)> {
    vec![
        ("src/Admin/Program.cs", program_text),
        ("src/Admin/UsersController.cs", "class Empty { }".into()),
    ]
}

/// No route of the chosen program opens, and the reason names the project.
fn behind(changed: &[(&'static str, String)], project: &str) {
    let (routes, _) = converted(changed);
    assert_eq!(open(&routes), [""; 0], "{changed:#?}");
    let notes = routes.iter().find(|r| r.path == "/api/Notes/0");
    let why = &notes.expect("listed").why;
    assert!(why.contains(project), "{why}\n{changed:#?}");
    assert!(why.contains("is not in the new app"), "{why}");
}

const ADMIN: &str = "src/Admin/Admin.csproj";

fn package(name: &str) -> String {
    WEB.replace(
        "</ItemGroup>",
        &format!("<PackageReference Include=\"{name}\" /></ItemGroup>"),
    )
}

#[test]
fn a_reverse_proxy_beside_the_chosen_program_closes_its_routes() {
    for gate in [
        program(
            "builder.Services.AddReverseProxy();",
            "app.MapReverseProxy();",
        ),
        program(
            &format!("builder.Services.AddHttpForwarder();\n{FALLBACK}"),
            "app.MapForwarder(\"/{**rest}\", \"http://inner\");",
        ),
        program("builder.Services.AddOcelot();", "await app.UseOcelot();"),
    ] {
        behind(&front(gate), ADMIN);
    }
    // The package alone: how it is set up may be in a file that is not read.
    for name in ["Ocelot", "Yarp.ReverseProxy", "AspNetCore.Proxy"] {
        behind(&[(ADMIN, package(name))], ADMIN);
    }
}

#[test]
fn a_program_that_sends_requests_on_by_itself_closes_the_routes() {
    let own = program(
        "",
        "app.Run(async c => await new HttpClient().SendAsync(Copy(c.Request)));",
    );
    behind(&front(own), ADMIN);
    // A front end for the browser: its own actions call the inner program.
    let calls = "public class Door(IHttpClientFactory http) { }";
    behind(&[("src/Admin/Door.cs", calls.into())], ADMIN);
    // The forwarding stands in a library that only the front references.
    let gate = "public static class G { static HttpMessageInvoker to; }";
    let front_of = WEB.replace("Shared\\Shared.csproj", "Gate\\Gate.csproj");
    behind(
        &[
            (ADMIN, front_of),
            ("src/Gate/Gate.csproj", LIBRARY.into()),
            ("src/Gate/G.cs", gate.into()),
        ],
        ADMIN,
    );
}

#[test]
fn a_front_of_any_kind_of_program_closes_the_routes() {
    // A web project whose start-up file has another name.
    let web = [
        ("src/Edge/Edge.csproj", WEB.into()),
        ("src/Edge/Edge.cs", "app.MapReverseProxy();".into()),
    ];
    behind(&web, "src/Edge/Edge.csproj");
    // A console program with its own listener.
    let tool = "<Project Sdk=\"Microsoft.NET.Sdk\"><OutputType>Exe</OutputType></Project>";
    let listen = "var l = new HttpListener(); var to = new HttpClient();";
    let console = [
        ("src/Door/Door.csproj", tool.into()),
        ("src/Door/Program.cs", listen.into()),
    ];
    behind(&console, "src/Door/Door.csproj");
    // A gateway of the orchestrator.
    let host = "<Project Sdk=\"Aspire.AppHost.Sdk/9.0.0\"><OutputType>Exe</OutputType></Project>";
    let orchestrator = [
        ("src/AppHost/AppHost.csproj", host.into()),
        ("src/AppHost/Program.cs", "b.AddYarp(\"edge\");".into()),
    ];
    behind(&orchestrator, "src/AppHost/AppHost.csproj");
}

#[test]
fn a_program_that_cannot_forward_leaves_the_routes_open() {
    // A job host that calls out answers no request.
    let worker = [
        (
            "src/Jobs/Jobs.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.Worker\">\n</Project>".into(),
        ),
        (
            "src/Jobs/Program.cs",
            "var to = new HttpClient(); Host.CreateDefaultBuilder(args).Build().Run();".into(),
        ),
    ];
    // A client in the browser sends its own requests only.
    let browser = [
        (
            ADMIN,
            WEB.replace("Shared\\Shared.csproj", "Client\\Client.csproj"),
        ),
        (
            "src/Client/Client.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.BlazorWebAssembly\">\n</Project>".into(),
        ),
        ("src/Client/Call.cs", "class C { HttpClient to; }".into()),
    ];
    // The chosen program may call out itself.
    let calls_out = [("src/Api/Call.cs", "class C { HttpClient to; }".to_owned())];
    for changed in [&worker[..], &browser[..], &calls_out[..]] {
        let (routes, _) = converted(changed);
        let open = open(&routes);
        assert!(NOTES.iter().all(|n| open.contains(n)), "{routes:#?}");
    }
}

#[test]
fn a_host_filter_taken_from_another_folder_is_never_lost() {
    let only = (
        "src/Admin/appsettings.json",
        "{\"AllowedHosts\": \"a.test\"}",
    );
    let api = |item: &str| WEB.replace("</ItemGroup>", &format!("{item}</ItemGroup>"));
    for item in [
        "<Content Include=\"..\\Admin\\appsettings.json\" />",
        "<None Include = '..\\Admin\\appsettings.json' CopyToOutputDirectory=\"Always\" />",
        "<Content Include=\"..\\Admin\\*.json\" />",
        "<Content Include=\"a.txt;..\\Admin\\**\" />",
        "<Content Include=\"$(SolutionDir)src\\Admin\\appsettings.json\" />",
        "<Content Include=\"@(Shared)\" />",
    ] {
        let mut files = two();
        files.retain(|(p, _)| *p != "src/Api/Api.csproj");
        files.push(("src/Api/Api.csproj", api(item)));
        files.push((only.0, only.1.into()));
        assert!(split(&borrowed(&files)).is_none(), "{item}");
        let draft = converted_of(&borrowed(&files), "src/Admin/Program.cs");
        assert_eq!(open(&draft.routes), [""; 0], "{item}");
    }
    // A file from elsewhere that holds no settings changes nothing.
    let mut files = two();
    files.retain(|(p, _)| *p != "src/Api/Api.csproj");
    let readme = "<None Include=\"..\\..\\README.md\" Pack=\"true\" />";
    files.push(("src/Api/Api.csproj", api(readme)));
    assert!(split(&borrowed(&files)).is_some());
}

/// What the report is told of a front that is not in the folder.
fn front_said(files: &[(&str, &str)]) -> Vec<String> {
    let project = project(files);
    let settings = CSharp.settings(&project);
    let indexes: Vec<_> = project
        .files
        .iter()
        .filter(|f| f.path.ends_with(".cs"))
        .map(|f| {
            let mut index = CSharp.index(f).value;
            index.settings = settings.get(&f.path).cloned().unwrap_or_default();
            index
        })
        .collect();
    let options = Options {
        name: "app".into(),
        llm: false,
    };
    let said = CSharp.plan(&indexes, &options).diagnostics;
    said.into_iter()
        .filter_map(|d| {
            d.message
                .strip_prefix(conv_core::model::BEFORE_SHARING)
                .map(str::to_owned)
        })
        .collect()
}

#[test]
fn a_sign_of_a_front_outside_the_folder_is_told_before_sharing() {
    let one = |extra: (&'static str, &'static str)| {
        front_said(&[
            ("Api/Api.csproj", LIBRARY),
            ("Api/Program.cs", PROGRAM),
            extra,
        ])
    };
    for sign in [
        (
            "Api/Proxy.cs",
            "class P { void F() => app.UseForwardedHeaders(); }",
        ),
        ("Api/Who.cs", "class W { string H = \"X-Forwarded-User\"; }"),
        ("Api/appsettings.json", "{\"ReverseProxy\": {}}"),
        (
            "gateway.json",
            "{\"Routes\": [{\"DownstreamPathTemplate\": \"/\"}]}",
        ),
    ] {
        let said = one(sign);
        assert!(
            said.iter().any(|m| m.contains(sign.0)),
            "{sign:?}: {said:?}"
        );
    }
    let none = one(("Api/appsettings.json", "{\"Routes\": [\"a\"]}"));
    assert!(none.is_empty(), "{none:?}");
}

/// The shapes of the security review of row 3019, written again from its
/// one-line descriptions: a guard the split must not lose sight of.
#[test]
fn a_guard_in_a_library_or_added_from_outside_still_closes() {
    let shared = |text: &str| ("src/Shared/Guard.cs", text.to_owned());
    let item = |item: &str| WEB.replace("</ItemGroup>", &format!("{item}</ItemGroup>"));
    let cases: Vec<Vec<(&'static str, String)>> = vec![
        vec![
            shared(
                "public static class G { public static void UseGuard(this WebApplication app) \
                 => app.Use((c, next) => next()); }",
            ),
            (CHOSEN, program("", "app.UseGuard();")),
        ],
        vec![
            shared(
                "public static class G { public static void AddGuard(this IServiceCollection s) \
                 => s.AddControllers(o => o.Filters.Add(new AuthorizeFilter())); }",
            ),
            (CHOSEN, program("builder.Services.AddGuard();", "")),
        ],
        vec![shared(
            "[assembly: HostingStartup(typeof(G))]\npublic class G : IHostingStartup { }",
        )],
        vec![shared(
            "class G { [ModuleInitializer] internal static void Run() { } }",
        )],
        vec![(
            "Directory.Build.props",
            "<Project><ItemGroup><Compile Include=\"Guard.cs\" /></ItemGroup></Project>".into(),
        )],
        vec![(
            "Directory.Build.targets",
            "<Project><ItemGroup><PackageReference Include=\"Acme.Guard\" /></ItemGroup></Project>"
                .into(),
        )],
        vec![(CHOSEN, program("Assembly.Load(\"Guard\");", ""))],
        vec![(
            "src/Api/Api.csproj",
            item("<Reference\n Include=\"Guard\" />"),
        )],
        vec![(
            ADMIN,
            WEB.replace("Shared\\Shared.csproj", "Api\\Api.csproj"),
        )],
    ];
    for changed in cases {
        // With no split the router is made from the first `Program.cs`.
        for from in [CHOSEN, "src/Admin/Program.cs"] {
            let mut files = two();
            files.retain(|(p, _)| !changed.iter().any(|(c, _)| c == p));
            files.extend(changed.iter().cloned());
            let draft = converted_of(&borrowed(&files), from);
            assert_eq!(open(&draft.routes), [""; 0], "{changed:#?}");
        }
    }
    // The controls: the same solution with none of these opens.
    let (routes, _) = converted(&[]);
    assert!(
        NOTES.iter().all(|n| open(&routes).contains(n)),
        "{routes:#?}"
    );
}

/// Row 3024 (L12): ways to send a request on that no list of words names.
#[test]
fn a_second_web_program_that_is_not_wholly_known_closes_the_routes() {
    // A client library, a sidecar, a client made by a tool.
    for name in [
        "Flurl.Http",
        "Dapr.AspNetCore",
        "Contoso.Inner.Client",
        "Microsoft.AspNetCoreX",
    ] {
        behind(&[(ADMIN, package(name))], ADMIN);
    }
    let item = |item: &str| WEB.replace("</ItemGroup>", &format!("{item}</ItemGroup>"));
    for made in [
        "<OpenApiReference Include=\"inner.json\" />",
        "<ServiceReference Include=\"Inner\" />",
        "<Protobuf Include=\"inner.proto\" GrpcServices=\"Client\" />",
        "<PackageReference Version=\"1\" include='Flurl' />",
    ] {
        behind(&[(ADMIN, item(made))], ADMIN);
    }
    // Added to every project from outside its own file.
    let props =
        "<Project><ItemGroup><PackageReference Include=\"Flurl.Http\" /></ItemGroup></Project>";
    behind(
        &[
            ("src/Admin/Program.cs", program("", "")),
            ("Directory.Build.props", props.into()),
        ],
        ADMIN,
    );
    for text in [
        "using System.Net.Sockets; class D { void F() { var s = new Socket(SocketType.Stream, ProtocolType.Tcp); } }",
        "class D { void F() { var c = new System.Net.Sockets.UdpClient(); } }",
        "class D { void F() { System.Diagnostics.Process.Start(\"curl\", \"http://inner\"); } }",
        "class D { void F() { spa.UseProxyToSpaDevelopmentServer(\"http://inner\"); } }",
        "class D { HubConnection to; }",
    ] {
        behind(&front(text.into()), ADMIN);
    }
    // A gateway that is only named like a test, without the Web SDK.
    let tool = "<Project Sdk=\"Microsoft.NET.Sdk\"><OutputType>Exe</OutputType></Project>";
    let listen = "var l = new HttpListener(); var to = new HttpClient();";
    let gateway = [
        ("src/Gate.Test/Gate.Test.csproj", tool.into()),
        ("src/Gate.Test/Program.cs", listen.into()),
    ];
    behind(&gateway, "src/Gate.Test/Gate.Test.csproj");
}

/// Code that is not in the folder is not read: a library file, a project that
/// is not there. Nothing is split then, and the reason still has to be given.
#[test]
fn a_listener_built_from_what_is_not_there_is_not_known() {
    for item in [
        "<ProjectReference Include=\"..\\..\\Outside\\Outside.csproj\" />",
        "<Reference Include=\"Inner\"><HintPath>lib\\Inner.dll</HintPath></Reference>",
    ] {
        let tool = format!(
            "<Project Sdk=\"Microsoft.NET.Sdk\"><OutputType>Exe</OutputType>{item}</Project>"
        );
        let files = project(&[
            (
                "Api/Api.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk.Web\"></Project>",
            ),
            ("Door/Door.csproj", &tool),
            ("Door/Program.cs", "var l = new HttpListener();"),
        ]);
        let why = super::front(&files, None).expect("not known");
        assert!(why.contains("Door/Door.csproj"), "{why}");
    }
}

#[test]
fn a_plain_second_program_leaves_the_routes_open() {
    let item = |item: &str| WEB.replace("</ItemGroup>", &format!("{item}</ItemGroup>"));
    let usual: String = [
        "Microsoft.EntityFrameworkCore.SqlServer",
        "Microsoft.AspNetCore.Authentication.JwtBearer",
        "Microsoft.Extensions.Logging",
        "Swashbuckle.AspNetCore",
        "Serilog.AspNetCore",
        "Npgsql.EntityFrameworkCore.PostgreSQL",
        "FluentValidation",
        "Newtonsoft.Json",
    ]
    .iter()
    .map(|n| format!("<PackageReference Include=\"{n}\" Version=\"1.0.0\" />"))
    .collect();
    let admin = [(ADMIN, item(&usual))];
    // A test project drives its own host, whatever it is named.
    let tests = [
        (
            "tests/Api.Test/Api.Test.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\"><OutputType>Exe</OutputType>\
             <PackageReference Include=\"xunit\" /></Project>"
                .to_owned(),
        ),
        (
            "tests/Api.Test/T.cs",
            "class T { WebApplicationFactory<Program> f; HttpClient c; }".into(),
        ),
    ];
    for changed in [&admin[..], &tests[..]] {
        let (routes, _) = converted(changed);
        let open = open(&routes);
        assert!(
            NOTES.iter().all(|n| open.contains(n)),
            "{changed:#?}\n{routes:#?}"
        );
    }
}
