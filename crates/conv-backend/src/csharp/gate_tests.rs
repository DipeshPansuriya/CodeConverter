//! Row 2890: which test projects the gate may leave unread.

use conv_core::model::{Project, SourceFile};

use super::gate::tests_apart;

const WEB: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"></Project>";
const TEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><PackageReference Include=\"Microsoft.NET.Test.Sdk\" /><PackageReference Include=\"xunit\" /></ItemGroup><ItemGroup><ProjectReference Include=\"..\\..\\src\\App\\App.csproj\" /></ItemGroup></Project>";

fn left(changed: &[(&str, &str)]) -> Vec<String> {
    let mut files = vec![
        ("src/App/App.csproj", WEB),
        ("src/App/Program.cs", "class P { }"),
        ("tests/App.Tests/App.Tests.csproj", TEST),
        ("tests/App.Tests/A.cs", "using X = System.String;"),
    ];
    for (path, text) in changed {
        files.retain(|(p, _)| p != path);
        files.push((path, text));
    }
    let project = Project {
        root: Default::default(),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    };
    tests_apart(&project).into_keys().collect()
}

#[test]
fn a_test_project_nothing_reaches_is_not_read() {
    assert_eq!(left(&[]), ["tests/App.Tests/A.cs"]);
    let flag = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><IsTestProject>true</IsTestProject></PropertyGroup></Project>";
    assert_eq!(left(&[("tests/App.Tests/App.Tests.csproj", flag)]).len(), 1);
}

#[test]
fn anything_unsure_keeps_the_test_project_in() {
    let web = |body: &str| format!("<Project Sdk=\"Microsoft.NET.Sdk.Web\">{body}</Project>");
    let item = |body: &str| web(&format!("<ItemGroup>{body}</ItemGroup>"));
    let test = "tests/App.Tests/App.Tests.csproj";
    let app = "src/App/App.csproj";
    let cases: Vec<(&str, &str, String)> = vec![
        (
            "referenced by the app",
            app,
            item("<ProjectReference Include=\"..\\..\\tests\\App.Tests\\App.Tests.csproj\" />"),
        ),
        (
            "test folder linked into the app",
            app,
            item("<Compile Include=\"..\\..\\tests\\App.Tests\\A.cs\" />"),
        ),
        (
            "shared targets",
            "Directory.Build.targets",
            "<Project><ItemGroup><Compile Include=\"$(MSBuildThisFileDirectory)tests/**/*.cs\" /></ItemGroup></Project>".into(),
        ),
        (
            "an import",
            app,
            web("<Import Project=\"..\\..\\Shared.props\" />"),
        ),
        (
            "a shared project",
            "src/Shared/Shared.shproj",
            "<Project />".into(),
        ),
        (
            "named by the app",
            app,
            item("<None Include=\"..\\..\\tests\\App.Tests\\data.json\" />"),
        ),
        ("a web project around it", "App.csproj", web("")),
        (
            "a second project beside it",
            "tests/App.Tests/Other.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\" />".into(),
        ),
        (
            "a test library alone",
            test,
            "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><PackageReference Include=\"xunit\" /></ItemGroup></Project>".into(),
        ),
        (
            "a conditional test SDK",
            test,
            "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup Condition=\"'$(T)'=='1'\"><PackageReference Include=\"Microsoft.NET.Test.Sdk\" /></ItemGroup></Project>".into(),
        ),
        (
            "a web test project",
            test,
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><ItemGroup><PackageReference Include=\"Microsoft.NET.Test.Sdk\" /></ItemGroup></Project>".into(),
        ),
        (
            "a target of its own",
            test,
            TEST.replace("</Project>", "<Target Name=\"T\" AfterTargets=\"Build\" /></Project>"),
        ),
        (
            "a property that moves output",
            test,
            TEST.replace("<ItemGroup>", "<PropertyGroup><OutputPath>..\\x</OutputPath></PropertyGroup><ItemGroup>"),
        ),
    ];
    for (what, path, text) in &cases {
        assert_eq!(left(&[(path, text)]), Vec::<String>::new(), "{what}");
    }
}

#[test]
fn a_settings_file_that_is_not_read_closes() {
    let mut project = conv_core::model::Project {
        root: Default::default(),
        files: Vec::new(),
        skipped: Vec::new(),
    };
    project.skipped.push(conv_core::model::Skipped {
        path: "Api/appsettings.Development.json".into(),
        reason: "not UTF-8 text".into(),
    });
    let closed = super::gate::judge(&project).closed.unwrap_or_default();
    assert!(closed.contains("appsettings.Development.json"), "{closed}");
}
