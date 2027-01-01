//! The token writer and the password hasher of a known shape (row 2914): a
//! planted app of its own. The key and the passwords are made up. Tokens and
//! hashes were compared with .NET by hand.

use conv_core::model::SourceFile;

use crate::csharp::rules::tests::convert;

const PROGRAM: &str = r#"using App;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddCors();
builder.Services.AddControllers();
builder.Services.AddJwt(builder.Configuration);
builder.Services.AddAuthorization();
builder.Services.AddScoped<ITokens, Tokens>();
builder.Services.AddScoped<ISecrets, PasswordHasher>();
var app = builder.Build();
app.UseCors(x => x.AllowAnyOrigin().AllowAnyHeader().AllowAnyMethod());
app.UseAuthentication();
app.UseAuthorization();
app.MapControllers();
app.Run();
"#;

const LOGIN: &str = r#"using System.Text;
using Microsoft.AspNetCore.Authentication.JwtBearer;
using Microsoft.IdentityModel.Tokens;

namespace App;

public static class Login
{
    public static void AddJwt(this IServiceCollection services, IConfiguration configuration)
    {
        byte[] bytes;
        try
        {
            bytes = Convert.FromBase64String(configuration["Jwt:SigningKey"] ?? "");
        }
        catch (FormatException)
        {
            throw new InvalidOperationException("Jwt:SigningKey must be base64.");
        }
        if (
            bytes.Length < 40
            || bytes.Distinct().Count() < 20
            || Encoding.UTF8.GetString(bytes).Contains("not-a-real-secret", StringComparison.Ordinal)
            || Repeats(bytes)
        )
        {
            throw new InvalidOperationException("Jwt:SigningKey is weak.");
        }
        var signingKey = new SymmetricSecurityKey(bytes);
        var signingCredentials = new SigningCredentials(signingKey, SecurityAlgorithms.HmacSha256);
        var issuer = "issuer";
        var audience = "audience";
        services.Configure<TokenOptions>(options =>
        {
            options.Issuer = issuer;
            options.Audience = audience;
            options.SigningCredentials = signingCredentials;
        });
        var tokenValidationParameters = new TokenValidationParameters
        {
            ValidateIssuerSigningKey = true,
            ValidAlgorithms = [SecurityAlgorithms.HmacSha256],
            RequireSignedTokens = true,
            RequireExpirationTime = true,
            IssuerSigningKey = signingCredentials.Key,
            ValidateIssuer = true,
            ValidIssuer = issuer,
            ValidateAudience = true,
            ValidAudience = audience,
            ValidateLifetime = true,
            ClockSkew = TimeSpan.Zero,
        };
        services
            .AddAuthentication(JwtBearerDefaults.AuthenticationScheme)
            .AddJwtBearer(options =>
            {
                options.TokenValidationParameters = tokenValidationParameters;
                options.MapInboundClaims = false;
                options.Events = new JwtBearerEvents
                {
                    OnMessageReceived = (context) =>
                    {
                        var token = context.HttpContext.Request.Headers.Authorization.ToString();
                        if (token.StartsWith("Token ", StringComparison.OrdinalIgnoreCase))
                        {
                            context.Token = token["Token ".Length..].Trim();
                        }

                        return Task.CompletedTask;
                    },
                };
            });
    }

    private static bool Repeats(byte[] data)
    {
        for (var step = 1; step <= data.Length / 2; step++)
        {
            var same = true;
            for (var at = step; at < data.Length; at++)
            {
                if (data[at] == data[at % step])
                {
                    continue;
                }

                same = false;
                break;
            }

            if (same)
            {
                return true;
            }
        }

        return false;
    }
}
"#;

const CONTROLLER: &str = r#"using Microsoft.AspNetCore.Authorization;
using Microsoft.AspNetCore.Mvc;

namespace App;

[ApiController]
[Route("api/me")]
public class MeController : ControllerBase
{
    [Authorize(Roles = "admin")]
    [HttpGet]
    public string Get() => "me";
}
"#;

const OPTIONS: &str = r#"using System;
using Microsoft.IdentityModel.Tokens;

namespace App;

public class TokenOptions
{
    public const string Schemes = "Bearer";

    public string? Issuer { get; set; }

    public string? Subject { get; set; }

    public string? Audience { get; set; }

    public DateTime NotBefore => DateTime.UtcNow;

    public DateTime IssuedAt => DateTime.UtcNow;

    public TimeSpan ValidFor { get; set; } = TimeSpan.FromMinutes(7);

    public DateTime Expiration => IssuedAt.Add(ValidFor);

    public Func<string> JtiGenerator => () => Guid.NewGuid().ToString();

    public SigningCredentials? SigningCredentials { get; set; }
}
"#;

const TOKENS: &str = r#"using System;
using System.Globalization;
using System.IdentityModel.Tokens.Jwt;
using System.Security.Claims;
using Microsoft.Extensions.Options;

namespace App;

public interface ITokens
{
    public string Make(int who);
}

public class Tokens(IOptions<TokenOptions> set) : ITokens
{
    private readonly TokenOptions _set = set.Value;

    public string Make(int who)
    {
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(who);
        var claims = new[]
        {
            new Claim("version", "5"),
            new Claim(
                JwtRegisteredClaimNames.Sub,
                "id:" + who.ToString(CultureInfo.InvariantCulture)
            ),
            new Claim(JwtRegisteredClaimNames.Jti, _set.JtiGenerator()),
            new Claim(
                JwtRegisteredClaimNames.Iat,
                new DateTimeOffset(_set.IssuedAt).ToUnixTimeSeconds().ToString(),
                ClaimValueTypes.Integer64
            ),
        };
        var jwt = new JwtSecurityToken(
            _set.Issuer,
            _set.Audience,
            claims,
            _set.NotBefore,
            _set.Expiration,
            _set.SigningCredentials
        );

        var encodedJwt = new JwtSecurityTokenHandler().WriteToken(jwt);
        return encodedJwt;
    }
}
"#;

const HASHER: &str = r#"using System.Security.Cryptography;
using System.Text;
using Microsoft.AspNetCore.Identity;
using Microsoft.Extensions.Options;

namespace App;

public interface ISecrets : IDisposable
{
    public Task<byte[]> Make(string word, byte[] spice);
    public PasswordVerificationResult Check(string word, byte[] kept, byte[] spice);
}

public sealed class PasswordHasher : ISecrets
{
    private readonly PasswordHasher<object> core = new(
        Options.Create(new PasswordHasherOptions { IterationCount = 150_000 })
    );

    public Task<byte[]> Make(string word, byte[] spice)
    {
        return Task.FromResult(Convert.FromBase64String(core.HashPassword(this, word)));
    }

    public PasswordVerificationResult Check(string word, byte[] kept, byte[] spice)
    {
        // old rows
        if (kept.Length == 64 && spice.Length == 16)
        {
            var first = Encoding.UTF8.GetBytes(word);
            var all = new byte[first.Length + spice.Length];
            first.CopyTo(all, 0);
            spice.CopyTo(all, first.Length);
            var wanted = HMACSHA512.HashData(Encoding.UTF8.GetBytes("made-up-pepper"), all);
            return CryptographicOperations.FixedTimeEquals(kept, wanted)
                ? PasswordVerificationResult.SuccessRehashNeeded
                : PasswordVerificationResult.Failed;
        }

        return kept.Length == 0
            ? PasswordVerificationResult.Failed
            : core.VerifyHashedPassword(this, Convert.ToBase64String(kept), word);
    }

    public void Dispose() { }
}
"#;

/// Every file of the new app, joined, with the login of this source.
fn made(files: &[(&str, String)]) -> String {
    let sources: Vec<SourceFile> = files.iter().map(|(p, t)| SourceFile::new(*p, t)).collect();
    let found = convert(&sources);
    found
        .files
        .iter()
        .filter(|(path, _)| {
            !path.starts_with("src/conv_auth") && !path.starts_with("src/conv_runtime")
        })
        .map(|(_, file)| file.render().text)
        .collect()
}

fn app() -> Vec<(&'static str, String)> {
    vec![
        ("Program.cs", PROGRAM.to_owned()),
        ("Login.cs", LOGIN.to_owned()),
        ("MeController.cs", CONTROLLER.to_owned()),
        ("TokenOptions.cs", OPTIONS.to_owned()),
        ("Tokens.cs", TOKENS.to_owned()),
        ("Secrets.cs", HASHER.to_owned()),
    ]
}

fn changed(file: &str, from: &str, to: &str) -> String {
    let mut files = app();
    let found = files.iter_mut().find(|f| f.0 == file).expect("file");
    assert!(found.1.contains(from), "{from}");
    found.1 = found.1.replacen(from, to, 1);
    made(&files)
}

const WRITES: &str = "crate::conv_auth::write_token(";
const CHECKS: &str = "crate::conv_token::verify(150000,";

#[test]
fn a_known_token_writer_is_written() {
    let text = made(&app());
    for part in [
        WRITES,
        "crate::conv_auth::Algorithm::Hs256",
        r#"Key::from_setting("Jwt:SigningKey""#,
        r#"("version", serde_json::Value::from("5"))"#,
        r#"format!("id:{who}")"#,
        "ArgumentOutOfRangeException",
        "chrono::TimeDelta::seconds(420)",
        r#"Issuer: Some("issuer".to_owned())"#,
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
}

#[test]
fn a_known_hasher_is_written_and_its_key_is_not() {
    let text = made(&app());
    for part in [
        CHECKS,
        "crate::conv_token::hash(150000,",
        "mod conv_token;",
        "crate::conv_auth::salted_hmac_sha512(",
        r#"crate::conv_auth::setting("PasswordHasher:LegacyKey")"#,
        "AppResult<crate::conv_auth::Verified>",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    assert!(!text.contains("made-up-pepper"), "{text}");
}

/// Documentation comments are not code (RealWorld's options class has them).
#[test]
fn comments_do_not_change_a_shape() {
    let mut files = app();
    for (file, before) in [
        ("TokenOptions.cs", "    public string? Issuer"),
        ("Tokens.cs", "    public string Make(int who)\n    {"),
        (
            "Secrets.cs",
            "    public Task<byte[]> Make(string word, byte[] spice)\n    {",
        ),
    ] {
        let found = files.iter_mut().find(|f| f.0 == file).expect("file");
        assert!(found.1.contains(before), "{before}");
        let noted = format!("    /// <summary>\n    /// A note.\n    /// </summary>\n{before}");
        found.1 = found.1.replacen(before, &noted, 1);
    }
    let text = made(&files);
    assert!(text.contains(WRITES), "{text}");
    assert!(text.contains(CHECKS), "{text}");
}

/// The source's salt comes from `RandomNumberGenerator`: here it is 16 bytes of
/// system randomness too, not bytes made of uuids.
#[test]
fn the_salt_is_system_randomness() {
    let sources: Vec<SourceFile> = app().iter().map(|(p, t)| SourceFile::new(*p, t)).collect();
    let found = convert(&sources);
    let text = |path: &str| found.files[path].render().text;
    let module = text("src/conv_auth.rs");
    assert!(module.contains("getrandom::fill(&mut salt)"), "{module}");
    assert!(!module.contains("Uuid::new_v4"), "{module}");
    assert!(text("Cargo.toml").contains("getrandom = \"=0.4.4\""));
}

/// "Before you share": where the key of old rows stands and which setting takes
/// it. The value is in neither.
#[test]
fn the_key_that_is_not_copied_is_listed_with_its_line() {
    use conv_core::convert::Converter;

    let file = SourceFile::new("Secrets.cs", HASHER);
    let csharp = crate::csharp::CSharp;
    let index = csharp.index(&file).value;
    let listed = csharp.access_decisions(&file, &index).expect("read");
    let line = 1 + HASHER
        .lines()
        .position(|l| l.contains("made-up-pepper"))
        .expect("line");
    let noted: Vec<&(conv_core::model::SymbolId, String)> = listed
        .iter()
        .filter(|(_, why)| why.contains("PasswordHasher:LegacyKey"))
        .collect();
    let [(symbol, why)] = noted[..] else {
        panic!("{listed:?}");
    };
    assert!(symbol.0.contains("Check"), "{symbol:?}");
    assert!(why.contains(&format!("line {line} ")), "{why}");
    assert!(!why.contains("made-up-pepper"), "{why}");
}

#[test]
fn another_shape_of_writer_is_refused() {
    for (file, from, to) in [
        (
            "Tokens.cs",
            r#"new Claim("version", "5"),"#,
            r#"new Claim("version", "5"), new Claim("role", "admin"),"#,
        ),
        (
            "Tokens.cs",
            r#""id:" + who.ToString(CultureInfo.InvariantCulture)"#,
            r#""id:" + who"#,
        ),
        ("Tokens.cs", "_set.Expiration,", "DateTime.MaxValue,"),
        (
            "Tokens.cs",
            "ArgumentOutOfRangeException.ThrowIfNegativeOrZero(who);",
            "",
        ),
        (
            "TokenOptions.cs",
            "TimeSpan.FromMinutes(7)",
            "TimeSpan.FromDays(7)",
        ),
        (
            "TokenOptions.cs",
            "=> IssuedAt.Add(ValidFor);",
            "=> IssuedAt.AddDays(1);",
        ),
        (
            "Login.cs",
            "SecurityAlgorithms.HmacSha256);",
            "SecurityAlgorithms.HmacSha512);",
        ),
        (
            "Login.cs",
            "options.Audience = audience;",
            r#"options.Audience = audience; options.ValidFor = TimeSpan.FromDays(9);"#,
        ),
        (
            "Login.cs",
            r#"var issuer = "issuer";"#,
            r#"var issuer = configuration["Jwt:Issuer"];"#,
        ),
        (
            "Login.cs",
            r#"var issuer = "issuer";"#,
            r#"var issuer = "issuer"; issuer = "other";"#,
        ),
        (
            "Program.cs",
            "var app = builder.Build();",
            "builder.Services.PostConfigure<TokenOptions>(o => o.Issuer = \"x\");\nvar app = builder.Build();",
        ),
        (
            "Program.cs",
            "var app = builder.Build();",
            "JwtSecurityTokenHandler.DefaultOutboundClaimTypeMap.Clear();\nvar app = builder.Build();",
        ),
    ] {
        let text = changed(file, from, to);
        assert!(!text.contains(WRITES), "{to}\n{text}");
    }
}

#[test]
fn another_shape_of_hasher_is_refused() {
    for (from, to) in [
        ("spice.Length == 16", "spice.Length == 8"),
        (
            "CryptographicOperations.FixedTimeEquals(kept, wanted)",
            "kept.SequenceEqual(wanted)",
        ),
        ("IterationCount = 150_000", "IterationCount = Rounds()"),
    ] {
        let text = changed("Secrets.cs", from, to);
        assert!(!text.contains(CHECKS), "{to}\n{text}");
        assert!(!text.contains("made-up-pepper"), "{text}");
    }
}

#[test]
fn without_a_converted_login_nothing_is_written() {
    let text = changed("Program.cs", "app.UseAuthentication();\n", "");
    assert!(!text.contains("crate::conv_auth::"), "{text}");
}

/// Security review H1: the spaces inside a string literal are part of the value.
#[test]
fn spaces_inside_literals_are_kept() {
    let mut files = app();
    let login = &mut files
        .iter_mut()
        .find(|f| f.0 == "Login.cs")
        .expect("file")
        .1;
    for (from, to) in [
        (
            r#"var issuer = "issuer";"#,
            r#"var issuer = "My Api Issuer";"#,
        ),
        (
            r#"var audience = "audience";"#,
            r#"var audience = "the api users";"#,
        ),
        (
            r#"configuration["Jwt:SigningKey"]"#,
            r#"configuration["Jwt: Signing Key"]"#,
        ),
    ] {
        assert!(login.contains(from), "{from}");
        *login = login.replacen(from, to, 1);
    }
    let text = made(&files);
    for part in [
        r#"Issuer: Some("My Api Issuer".to_owned())"#,
        r#"Audience: Some("the api users".to_owned())"#,
        r#"Key::from_setting("Jwt: Signing Key""#,
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    assert!(
        !text.contains("Jwt:SigningKey\", crate::conv_auth::Encoding"),
        "{text}"
    );
}

/// A literal that is not the plain text it looks like closes.
#[test]
fn another_kind_of_literal_is_refused() {
    for to in [
        r#"var issuer = @"issuer";"#,
        r#"var issuer = """issuer""";"#,
        r#"var issuer = $"issuer";"#,
        "var issuer = \"iss\\u0075er\";",
    ] {
        let text = changed("Login.cs", r#"var issuer = "issuer";"#, to);
        assert!(!text.contains(WRITES), "{to}\n{text}");
    }
}

/// Two words written as one are another program.
#[test]
fn words_run_together_are_refused() {
    for (file, from, to) in [
        (
            "Login.cs",
            "new SymmetricSecurityKey(bytes)",
            "newSymmetricSecurityKey(bytes)",
        ),
        (
            "Login.cs",
            "new SigningCredentials(",
            "newSigningCredentials(",
        ),
        (
            "Login.cs",
            "this IServiceCollection services",
            "thisIServiceCollection services",
        ),
    ] {
        let text = changed(file, from, to);
        assert!(!text.contains(WRITES), "{to}\n{text}");
    }
}

/// Security review H3: whoever else holds the options may change them.
#[test]
fn the_options_used_anywhere_else_refuse_the_writer() {
    for code in [
        "public class Other(IOptions<TokenOptions> set) { public void Go() { set.Value.ValidFor = TimeSpan.FromDays(9); } }",
        "public class Other { public void Go(IOptions<TokenOptions> set) { set.Value.Issuer = \"x\"; } }",
        "public class Other(IOptionsSnapshot<TokenOptions> set) { }",
        "public class Other { private readonly IOptions<TokenOptions> _set; }",
        "public class Other { private TokenOptions _set; }",
        "public class Other { void Go(IServiceProvider p) { p.GetRequiredService<IOptions<TokenOptions>>().Value.ValidFor = default; } }",
        "public class Other : IConfigureOptions<TokenOptions> { }",
        "public class Other { object T = typeof(TokenOptions); }",
        "public class Other { void Go(App.TokenOptions o) { } }",
        "public class Other(IOptions<@TokenOptions> set) { }",
        "public class Other { void Go(IServiceCollection s) { s.PostConfigure<TokenOptions>(o => o.Issuer = \"x\"); } }",
        "public class Other { void Go() { var x = TokenOptions.Other; } }",
    ] {
        let mut files = app();
        files.push(("Other.cs", format!("namespace App;\n{code}\n")));
        let text = made(&files);
        assert!(!text.contains(WRITES), "{code}\n{text}");
    }
    // Its own constant is not the options.
    let mut files = app();
    files.push((
        "Other.cs",
        "namespace App;\npublic class Other { string S = TokenOptions.Schemes; }\n".to_owned(),
    ));
    assert!(made(&files).contains(WRITES));
}

/// A name of the library the project takes, and a writer on a base class.
#[test]
fn a_taken_name_or_a_base_class_refuses_the_writer() {
    for code in [
        "public class @Claim { }",
        "public class @Guid { }",
        "global using @JwtSecurityToken = App.Other;",
        "public struct @DateTimeOffset { }",
    ] {
        let mut files = app();
        files.push(("Other.cs", format!("{code}\n")));
        let text = made(&files);
        assert!(!text.contains(WRITES), "{code}\n{text}");
    }
    let text = changed(
        "Tokens.cs",
        "public interface ITokens\n{\n    public string Make(int who);\n}",
        "public class ITokens\n{\n    protected string JwtRegisteredClaimNames => \"\";\n}",
    );
    assert!(!text.contains(WRITES), "{text}");
}

/// An address that reads and calls the writer, with or without login around it.
fn asks_for_a_token() -> Vec<(&'static str, String)> {
    let mut files = app();
    let found = files
        .iter_mut()
        .find(|f| f.0 == "MeController.cs")
        .expect("file");
    found.1 = r#"using Microsoft.AspNetCore.Mvc;

namespace App;

[ApiController]
[Route("api/me")]
public class MeController(ITokens tokens) : ControllerBase
{
    [HttpGet]
    public string Get() => tokens.Make(7);
}
"#
    .to_owned();
    files
}

/// Why the walk of `GET /api/me` keeps it closed; empty when nothing does.
/// The route itself stays a stub here: a controller that is given the writer is
/// not built.
fn walk(files: &[(&str, String)]) -> String {
    use conv_core::convert::Converter;

    let web = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>";
    let mut sources: Vec<SourceFile> = files.iter().map(|(p, t)| SourceFile::new(*p, t)).collect();
    sources.push(SourceFile::new("App.csproj", web));
    let facts = crate::csharp::CSharp.settings(&conv_core::model::Project {
        root: Default::default(),
        files: sources,
        skipped: Vec::new(),
    });
    let kept = facts
        .values()
        .find_map(|f| f.get(crate::csharp::rules::AROUND))
        .expect("kept");
    let around = super::super::path::read(Some(kept));
    let found: Vec<&String> = around
        .reach
        .iter()
        .filter(|(at, _)| at.starts_with("MeController.cs|MeController|Get|"))
        .map(|(_, why)| why)
        .collect();
    let [why] = found[..] else {
        panic!("{:?}", around.reach);
    };
    why.clone()
}

fn edit(files: &mut [(&'static str, String)], file: &str, from: &str, to: &str) {
    let found = files.iter_mut().find(|f| f.0 == file).expect("file");
    assert!(found.1.contains(from), "{from}");
    found.1 = found.1.replacen(from, to, 1);
}

/// Row 2914, question B: the walk does not read the writer it has read whole.
#[test]
fn the_walk_accepts_the_writer_that_is_written() {
    assert_eq!(walk(&asks_for_a_token()), "");
    // With a byte order mark the declaration is the same one.
    let mut files = asks_for_a_token();
    let tokens = &mut files
        .iter_mut()
        .find(|f| f.0 == "Tokens.cs")
        .expect("file")
        .1;
    *tokens = format!("\u{feff}{tokens}");
    assert_eq!(walk(&files), "");
}

#[test]
fn without_a_converted_login_the_walk_reads_the_writer() {
    let mut files = asks_for_a_token();
    edit(&mut files, "Program.cs", "app.UseAuthentication();\n", "");
    assert_ne!(walk(&files), "");
}

#[test]
fn a_writer_not_read_whole_is_walked() {
    let mut files = asks_for_a_token();
    edit(&mut files, "Tokens.cs", "_set.Expiration,", "DateTime.Now,");
    assert_ne!(walk(&files), "");
}

#[test]
fn the_walk_reads_every_other_declaration() {
    let writes = "{ System.IO.File.WriteAllText(\"a\", \"b\"); return \"\"; }";
    for code in [
        // A subclass with a method of its own.
        format!(
            "namespace App;\npublic class Sub : Tokens {{ public Sub() : base(null) {{ }} public new string Make(int w) {writes} }}\n"
        ),
        // A class of the same name elsewhere.
        format!(
            "namespace Other;\npublic class Tokens : App.ITokens {{ public string Make(int w) {writes} }}\n"
        ),
    ] {
        let mut files = asks_for_a_token();
        files.push(("Other.cs", code.clone()));
        assert_ne!(walk(&files), "", "{code}");
    }
    // The same name in the same file.
    let mut files = asks_for_a_token();
    let tokens = &mut files
        .iter_mut()
        .find(|f| f.0 == "Tokens.cs")
        .expect("file")
        .1;
    tokens.push_str(&format!("public static class Wrap {{ public class Tokens {{ public string Make(int w) {writes} }} }}\n"));
    assert_ne!(walk(&files), "");
    assert!(!made(&files).contains(WRITES));
}

#[test]
fn options_held_elsewhere_or_a_base_class_keep_the_walk() {
    let mut files = asks_for_a_token();
    files.push((
        "Other.cs",
        "namespace App;\npublic class Other(IOptions<TokenOptions> set) { }\n".to_owned(),
    ));
    assert_ne!(walk(&files), "");
    let mut files = asks_for_a_token();
    edit(
        &mut files,
        "Tokens.cs",
        "public interface ITokens\n{\n    public string Make(int who);\n}",
        "public class ITokens\n{\n    public virtual string Make(int who) => \"\";\n}",
    );
    assert_ne!(walk(&files), "");
}

/// Row 3025: a handler calls the hasher and compares what it says.
#[test]
fn a_handler_asks_the_hasher_only_behind_the_account_switch() {
    const GATE: &str = "using Microsoft.AspNetCore.Mvc;\nusing Microsoft.AspNetCore.Identity;\nnamespace App;\npublic record Words(string? Word, byte[] Kept);\n[ApiController]\npublic class Gate(ISecrets secrets) : ControllerBase\n{\n    [HttpPost(\"enter\")]\n    public async Task<bool> Enter([FromBody] Words w)\n    {\n        var said = secrets.Check(w.Word, w.Kept, []);\n        if (said == PasswordVerificationResult.SuccessRehashNeeded)\n        {\n            await secrets.Make(w.Word, []);\n        }\n        return said == PasswordVerificationResult.Failed;\n    }\n}\n";
    let mut files = app();
    files.push(("Gate.cs", GATE.to_owned()));
    // Account handlers are opened per database: the source names one.
    files.push(("Data.cs", "using Microsoft.EntityFrameworkCore;\nnamespace App;\npublic class Row { public int Id { get; set; } }\npublic class Data(DbContextOptions<Data> o) : DbContext(o) { public DbSet<Row> Rows => Set<Row>(); }\npublic static class Kept { public static void Add(WebApplicationBuilder b) { b.Services.AddDbContext<Data>(o => o.UseSqlite(\"Data Source=a.db\")); } }\n".to_owned()));
    let on = crate::csharp::rules::accounts::with_accounts(true, || made(&files));
    for part in [
        "crate::conv_auth::Verified::Rehash",
        "ArgumentNullException",
        "AppError::internal(\"PasswordHasher:LegacyKey is not set\")",
    ] {
        assert!(on.contains(part), "{part}\n{on}");
    }
    // A3: the program does not start without the key of the old rows.
    let asked = "conv_login_setting(\"PasswordHasher:LegacyKey\");";
    assert!(on.contains(asked), "{on}");
    let off = crate::csharp::rules::accounts::with_accounts(false, || made(&files));
    assert!(off.contains("not_converted(\"PasswordHasher:LegacyKey is not set\")"));
    assert!(!off.contains(asked));
    assert!(!off.contains("ArgumentNullException") && !off.contains("Verified::Rehash\n        {"));
}
