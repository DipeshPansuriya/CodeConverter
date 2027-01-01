//! Account handlers (row 3025): each shape with the switch on, and its planted
//! wrong neighbour that stays refused.

use crate::csharp::rules::accounts::with_accounts;
use crate::csharp::rules::tests::{convert_project, one, part_of};

const MANIFEST: &str = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup><ItemGroup><PackageReference Include=\"Microsoft.EntityFrameworkCore.Sqlite\" Version=\"10.0.0\" /></ItemGroup></Project>";

const APP: &str = r#"
using Microsoft.EntityFrameworkCore;
public class Member
{
    public int Id { get; set; }
    public string? Nick { get; set; }
    public byte[] Mark { get; set; } = [];
}
public class Db : DbContext
{
    public Db(DbContextOptions<Db> options) : base(options) { }
    public DbSet<Member> Members => Set<Member>();
}
public class Asked
{
    private string? _nick;
    private string? _other;
    public string? Nick { get => _nick; set { _nick = value; } }
    public string? Other { get => _other ?? "x"; set { _other = value; } }
}
public class Caller
{
    private readonly Db _db;
    public Caller(Db db) { _db = db; }
"#;

/// `Caller.Go` of this body, with the switch as said.
fn written(on: bool, method: &str) -> String {
    with_accounts(on, || on_database(&["Sqlite"], method))
}

/// `Caller.Go` of this body, on the databases the start-up names.
fn on_database(providers: &[&str], method: &str) -> String {
    let start: String = providers
        .iter()
        .map(|p| {
            let call = if *p == "PostgreSQL" { "Npgsql" } else { p };
            format!("b.Services.AddDbContext<Db>(o => o.Use{call}(b.Configuration.GetConnectionString(\"Db\"))); ")
        })
        .collect();
    let packages: String = providers
        .iter()
        .map(|p| {
            let package = match *p {
                "PostgreSQL" => "Npgsql.EntityFrameworkCore.PostgreSQL".to_owned(),
                other => format!("Microsoft.EntityFrameworkCore.{other}"),
            };
            format!("<PackageReference Include=\"{package}\" Version=\"10.0.0\" />")
        })
        .collect();
    let source = format!(
        "{APP}{method}\n    private static void Touch(Member m) {{ m.Nick = null; }}\n}}\npublic static class Start {{ public static void Add(WebApplicationBuilder b) {{ {start}b.Services.AddScoped<Caller>(); }} }}\n"
    );
    let manifest = format!(
        "{}<ItemGroup>{packages}</ItemGroup></Project>",
        MANIFEST.split("<ItemGroup>").next().unwrap_or_default()
    );
    let done = convert_project(&one(&source), &[("App.csproj", &manifest)]);
    part_of(&done, "A.cs", "Caller.Go")
}

/// Row 3025: shipped open for SQLite and PostgreSQL only.
#[test]
fn accounts_open_per_database() {
    let method = "public bool Go(Asked a) { return a.Nick == null; }";
    for providers in [&["Sqlite"], &["PostgreSQL"]] {
        let text = on_database(providers, method);
        assert!(
            !text.contains("BE-X") && text.contains("._nick"),
            "{providers:?} {text}"
        );
    }
    // SQL Server is not judged; the last two name no certain database.
    for providers in [&["SqlServer"][..], &["SqlServer", "PostgreSQL"], &[]] {
        let text = on_database(providers, method);
        assert!(text.contains("BE-X"), "{providers:?} {text}");
    }
}

#[test]
fn a_closed_database_is_said_plainly() {
    use crate::csharp::data::Dialect;
    use crate::csharp::rules::accounts::closed_for;
    assert_eq!(closed_for(Some(Dialect::Sqlite)), None);
    assert_eq!(closed_for(Some(Dialect::Postgres)), None);
    let said = closed_for(Some(Dialect::SqlServer)).unwrap_or_default();
    assert!(said.ends_with("this project uses SQL Server"), "{said}");
    let said = closed_for(None).unwrap_or_default();
    assert!(said.ends_with("is not certain"), "{said}");
}

/// Converted with the switch on, and only then.
#[track_caller]
fn opens(method: &str, holds: &str) {
    let on = written(true, method);
    assert!(!on.contains("BE-X") && on.contains(holds), "{on}");
    let off = written(false, method);
    assert!(off.contains("BE-X"), "{off}");
}

#[track_caller]
fn refused(method: &str) {
    let text = written(true, method);
    assert!(text.contains("BE-X"), "{text}");
}

#[test]
fn a_property_that_only_returns_its_field_is_read() {
    opens(
        "public bool Go(Asked a) { return a.Nick == null; }",
        "._nick",
    );
    refused("public bool Go(Asked a) { return a.Other == null; }");
}

#[test]
fn a_value_or_a_throw() {
    opens(
        "public string Go(Asked a) { return a.Nick ?? throw new InvalidOperationException(); }",
        "None => return Err(",
    );
}

#[test]
fn two_texts_that_may_be_null_are_compared() {
    opens(
        "public bool Go(Asked a, Asked b) { return a.Nick != b.Nick; }",
        " != ",
    );
}

#[test]
fn a_new_row_is_added_with_add_async_and_bytes_are_empty() {
    opens(
        "public async Task<int> Go() { var m = new Member { Nick = \"a\", Mark = [] }; await _db.Members.AddAsync(m); await _db.SaveChangesAsync(); return m.Id; }",
        "RETURNING",
    );
}

#[test]
fn a_save_in_the_one_branch_of_the_body() {
    let read =
        "public async Task<int> Go() { var m = await _db.Members.FirstAsync(x => x.Id == 1);";
    opens(
        &format!(
            "{read} if (m.Nick == null) {{ m.Mark = []; await _db.SaveChangesAsync(); }} return m.Id; }}"
        ),
        "UPDATE",
    );
    // A change after the branch would be lost, a later use of the context may
    // save or see something else, and `else` is another way through.
    refused(&format!(
        "{read} if (m.Nick == null) {{ m.Mark = []; await _db.SaveChangesAsync(); }} m.Nick = \"late\"; return m.Id; }}"
    ));
    refused(&format!(
        "{read} if (m.Nick == null) {{ m.Mark = []; await _db.SaveChangesAsync(); }} await _db.SaveChangesAsync(); return m.Id; }}"
    ));
    refused(&format!(
        "{read} if (m.Nick == null) {{ m.Mark = []; await _db.SaveChangesAsync(); }} else {{ m.Nick = \"b\"; }} return m.Id; }}"
    ));
}

#[test]
fn a_throw_before_the_save_ends_the_request_unless_it_can_be_caught() {
    let read = "public async Task<int> Go() { var m = await _db.Members.FirstAsync(x => x.Id == 1); m.Mark = [];";
    let check = "if (m.Nick == null) { throw new InvalidOperationException(); }";
    opens(
        &format!("{read} {check} await _db.SaveChangesAsync(); return m.Id; }}"),
        "UPDATE",
    );
    refused(&format!(
        "{read} try {{ {check} }} catch (InvalidOperationException) {{ }} await _db.SaveChangesAsync(); return m.Id; }}"
    ));
    refused(&format!(
        "{read} if (m.Nick == null) {{ return 0; }} await _db.SaveChangesAsync(); return m.Id; }}"
    ));
}

#[test]
fn a_tracked_row_handed_to_a_helper_that_is_no_mapper_stays_refused() {
    refused(
        "public async Task<int> Go() { var m = await _db.Members.FirstAsync(x => x.Id == 1); Touch(m); await _db.SaveChangesAsync(); return m.Id; }",
    );
}
