//! The reading of `AddJwtBearer`: the shapes that are known, and each thing
//! that must close. All keys are made up.

use super::{Challenge, Encoding, Jwt, Key, Text, bearer};

const RECEIVED: &str = r#"
    OnMessageReceived = (c) =>
    {
        var raw = c.HttpContext.Request.Headers.Authorization.ToString();
        if (raw.StartsWith("Token ", StringComparison.OrdinalIgnoreCase))
        {
            c.Token = raw["Token ".Length..].Trim();
        }
        return Task.CompletedTask;
    },"#;

const CHALLENGE: &str = r#"
    OnChallenge = context =>
    {
        context.HandleResponse();
        context.Response.StatusCode = StatusCodes.Status401Unauthorized;
        context.Response.ContentType = "application/json";
        return context.Response.WriteAsync("""{"e":1}""");
    },"#;

fn plain() -> String {
    r#"{
        var key = new SymmetricSecurityKey(Encoding.UTF8.GetBytes(builder.Configuration["Jwt:Key"]!));
        builder.Services.AddAuthentication(JwtBearerDefaults.AuthenticationScheme).AddJwtBearer(o =>
        {
            o.TokenValidationParameters = new TokenValidationParameters
            {
                ValidateIssuerSigningKey = true,
                IssuerSigningKey = key,
                ValidIssuer = builder.Configuration["Jwt:Issuer"],
                ValidAudience = "shop",
            };
        });
    }"#
    .to_owned()
}

fn read(code: &str) -> Result<Jwt, String> {
    bearer(code, &[code])
}

#[test]
fn the_defaults_of_aspnet_hold_for_what_is_not_written() {
    let found = read(&plain()).expect("read");
    assert_eq!(found.key.encoding, Encoding::Utf8);
    assert_eq!(found.key.from, Key::Setting("Jwt:Key".into()));
    assert_eq!(found.issuer, Some(Text::Setting("Jwt:Issuer".into())));
    assert_eq!(found.audience, Some(Text::Fixed("shop".into())));
    assert_eq!(found.algorithms, None);
    assert!(found.require_expiry && found.validate_lifetime && found.map_inbound);
    assert_eq!(found.skew_seconds, 300);
    assert_eq!((found.name_claim, found.role_claim), (None, None));
    assert_eq!(found.prefix, None);
    assert_eq!(found.challenge, Challenge::Bearer { details: true });
}

#[test]
fn members_events_and_locals_are_read() {
    let code = format!(
        r#"{{
        services.AddOptions();
        var signing = new SymmetricSecurityKey(Convert.FromBase64String("bWFkZS11cA=="));
        var issuer = "me";
        var rules = new TokenValidationParameters
        {{
            IssuerSigningKey = signing,
            ValidAlgorithms = [SecurityAlgorithms.HmacSha256, "HS512"],
            RequireSignedTokens = true,
            RequireExpirationTime = false,
            ValidateIssuer = true,
            ValidIssuer = issuer,
            ValidateAudience = false,
            ValidateLifetime = false,
            ClockSkew = TimeSpan.Zero,
            NameClaimType = "name",
            RoleClaimType = ClaimTypes.Role,
        }};
        services.AddAuthentication().AddJwtBearer(options =>
        {{
            options.TokenValidationParameters = rules;
            options.MapInboundClaims = false;
            options.IncludeErrorDetails = false;
            options.Events = new JwtBearerEvents {{ {RECEIVED} {CHALLENGE} }};
        }});
    }}"#
    );
    let found = read(&code).expect("read");
    assert_eq!(found.key.from, Key::Written { line: 3 });
    assert_eq!(found.key.encoding, Encoding::Base64);
    assert_eq!(found.issuer, Some(Text::Fixed("me".into())));
    assert_eq!(found.audience, None);
    assert_eq!(found.algorithms, Some(vec!["Hs256", "Hs512"]));
    assert!(!found.require_expiry && !found.validate_lifetime && !found.map_inbound);
    assert_eq!(found.skew_seconds, 0);
    assert_eq!(found.name_claim, Some("name".into()));
    assert!(found.role_claim.expect("role").ends_with("/role"));
    assert_eq!(found.prefix, Some("Token ".into()));
    assert_eq!(
        found.challenge,
        Challenge::Fixed {
            status: 401,
            content_type: "application/json".into(),
            body: "{\"e\":1}".into()
        }
    );
    // The key is not in what a log would show.
    assert!(!format!("{:?}", read(&code)).contains("bWFkZS11cA"));
}

#[test]
fn what_is_not_known_closes() {
    let base = plain();
    let cases: &[(&str, &str)] = &[
        // a member
        (
            "ValidAudience = \"shop\",",
            "ValidAudience = \"shop\", LifetimeValidator = V,",
        ),
        (
            "ValidAudience = \"shop\",",
            "ValidAudience = \"shop\", ValidAudiences = a,",
        ),
        (
            "ValidAudience = \"shop\",",
            "ValidAudience = \"shop\", ValidAudience = \"two\",",
        ),
        (
            "ValidAudience = \"shop\",",
            "ValidAudience = \"shop\", RequireSignedTokens = false,",
        ),
        // the issuer is checked and none is given
        ("ValidIssuer = builder.Configuration[\"Jwt:Issuer\"],", ""),
        ("IssuerSigningKey = key,", ""),
        ("IssuerSigningKey = key,", "IssuerSigningKey = Keys.Make(),"),
        // options and events
        (
            "o.TokenValidationParameters",
            "o.Authority = \"https://x\"; o.TokenValidationParameters",
        ),
        (
            "o.TokenValidationParameters",
            "o.Events = new JwtBearerEvents { OnTokenValidated = c => Task.CompletedTask }; o.TokenValidationParameters",
        ),
        (
            "o.TokenValidationParameters",
            "o.Events = new MyEvents(); o.TokenValidationParameters",
        ),
        // schemes
        (".AddJwtBearer(o =>", ".AddJwtBearer(\"Other\", o =>"),
        (".AddJwtBearer(o =>", ".AddCookie().AddJwtBearer(o =>"),
        (
            "AddAuthentication(JwtBearerDefaults.AuthenticationScheme)",
            "AddAuthentication(\"Other\")",
        ),
        (
            "AddAuthentication(JwtBearerDefaults.AuthenticationScheme)",
            "AddAuthentication(x => x.DefaultScheme = \"a\")",
        ),
        // checks of the app around the key, and later changes
        (
            "builder.Services.AddAuthentication",
            "if (Weak(key)) { throw new Exception(); } builder.Services.AddAuthentication",
        ),
        (
            "builder.Services.AddAuthentication",
            "key = Other(); builder.Services.AddAuthentication",
        ),
        (
            "builder.Services.AddAuthentication",
            "Change(key); builder.Services.AddAuthentication",
        ),
    ];
    for (from, to) in cases {
        assert!(base.contains(from), "{from}");
        let code = base.replacen(from, to, 1);
        assert!(read(&code).is_err(), "{to}");
    }
}

#[test]
fn a_second_registration_anywhere_closes() {
    let code = plain();
    for other in [
        "services.AddAuthentication();",
        "x.AddJwtBearer(\"B\", o => { });",
        "services.PostConfigure<JwtBearerOptions>(o => { });",
        "class T : IClaimsTransformation { }",
        "class H : IAuthorizationHandler { }",
        "JwtSecurityTokenHandler.DefaultInboundClaimTypeMap.Clear();",
    ] {
        assert!(bearer(&code, &[&code, other]).is_err(), "{other}");
    }
}

#[test]
fn an_event_that_differs_in_one_point_closes() {
    for (event, from, to) in [
        (RECEIVED, "OrdinalIgnoreCase", "Ordinal"),
        (
            RECEIVED,
            "raw[\"Token \".Length..]",
            "raw[\"Token\".Length..]",
        ),
        (RECEIVED, ".Trim()", ""),
        (RECEIVED, "return Task", "Log(raw); return Task"),
        (CHALLENGE, "context.HandleResponse();", ""),
        (CHALLENGE, "Status401Unauthorized", "Status200OK"),
    ] {
        let event = event.replacen(from, to, 1);
        let code = plain().replacen(
            "o.TokenValidationParameters",
            &format!("o.Events = new JwtBearerEvents {{ {event} }}; o.TokenValidationParameters"),
            1,
        );
        assert!(read(&code).is_err(), "{to}");
    }
}

#[test]
fn login_routes_stay_closed_until_the_review() {
    use crate::csharp::rules::tests::convert;
    use conv_core::model::SourceFile;

    let block = plain();
    let program = format!(
        "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddControllers();\n{}\nbuilder.Services.AddAuthorization();\nvar app = builder.Build();\napp.UseAuthentication();\napp.UseAuthorization();\napp.MapControllers();\napp.Run();\n",
        block.trim().trim_start_matches('{').trim_end_matches('}')
    );
    let controller = "namespace P;\n[ApiController]\n[Route(\"api/x\")]\n[Authorize]\npublic class XController : ControllerBase\n{\n    [HttpGet]\n    public string Held() => \"x\";\n}\n";
    let found = convert(&[
        SourceFile::new("Program.cs", program.as_str()),
        SourceFile::new("X.cs", controller),
    ]);
    let routes: Vec<_> = found.drafts.iter().flat_map(|(_, d)| &d.routes).collect();
    assert_eq!(routes.len(), 1);
    assert!(routes.iter().all(|r| !r.open), "a login route opened");
    assert!(read(&block).is_ok());
}

#[test]
fn policies_count_only_where_registered_once_on_the_services() {
    use super::super::registered;

    let one = "var builder = X();\nbuilder.Services.AddAuthorization(o => { o.AddPolicy(\"a\", p => p.RequireRole(\"r\")); });\n";
    assert!(registered(&[one]).is_ok());
    assert!(registered(&["var x = 1;\n"]).is_ok());
    for other in [
        "builder.Services.AddAuthorization();\n",
        "services.Configure<AuthorizationOptions>(o => { });\n",
        "class P : IAuthorizationPolicyProvider { }\n",
    ] {
        assert!(registered(&[one, other]).is_err(), "{other}");
    }
    for moved in [
        one.replace("builder.Services", "other.Services"),
        one.replace("builder.Services", "if (dev) builder.Services"),
        one.replace("builder.Services", "Add(builder.Services"),
    ] {
        assert!(registered(&[&moved]).is_err(), "{moved}");
    }
}

const OPTIONS_CLASS: &str = "public class TokenSettings { public string? Issuer { get; set; } \
    public SigningCredentials? SigningCredentials { get; set; } }";

/// The key through the credentials object, and an `OnTokenValidated` that asks
/// whether the user is still there.
fn checked() -> String {
    r#"{
        var key = new SymmetricSecurityKey(Encoding.UTF8.GetBytes(builder.Configuration["Jwt:Key"]!));
        var creds = new SigningCredentials(key, SecurityAlgorithms.HmacSha256);
        var issuer = "shop";
        services.Configure<TokenSettings>(o =>
        {
            o.Issuer = issuer;
            o.SigningCredentials = creds;
        });
        services.AddAuthentication(JwtBearerDefaults.AuthenticationScheme).AddJwtBearer(o =>
        {
            o.TokenValidationParameters = new TokenValidationParameters
            {
                IssuerSigningKey = creds.Key,
                ValidIssuer = issuer,
                ValidAudience = "shop",
            };
            o.Events = new JwtBearerEvents
            {
                OnTokenValidated = async ctx =>
                {
                    var who = ctx.Principal?.Identity as ClaimsIdentity;
                    var name = who?.FindFirst("sub");
                    if (
                        name is null
                        || who!.FindAll("sub").Count() != 1
                        || who.FindAll("rev").Count() != 1
                        || who.FindFirst("rev")?.Value != "7"
                        || !name.Value.StartsWith("id:", StringComparison.Ordinal)
                        || !int.TryParse(
                            name.Value[3..],
                            NumberStyles.None,
                            CultureInfo.InvariantCulture,
                            out var number
                        )
                        || number <= 0
                    )
                    {
                        ctx.Fail("bad");
                        return;
                    }
                    var store = ctx.HttpContext.RequestServices.GetRequiredService<ShopContext>();
                    if (
                        !await store.Buyers.AnyAsync(
                            b => b.BuyerId == number,
                            ctx.HttpContext.RequestAborted
                        )
                    )
                    {
                        ctx.Fail("gone");
                        return;
                    }
                },
            };
        });
    }"#
    .to_owned()
}

fn read_checked(code: &str) -> Result<Jwt, String> {
    bearer(code, &[code, OPTIONS_CLASS])
}

#[test]
fn the_key_of_the_credentials_and_the_check_of_the_user_are_read() {
    let found = read_checked(&checked()).expect("read");
    assert_eq!(found.key.from, Key::Setting("Jwt:Key".into()));
    let event = found.validated.expect("the event");
    assert_eq!(
        (
            event.subject.as_str(),
            event.revision.as_str(),
            event.wanted.as_str()
        ),
        ("sub", "rev", "7")
    );
    assert_eq!(
        (
            event.prefix.as_str(),
            event.context.as_str(),
            event.set.as_str(),
            event.key.as_str()
        ),
        ("id:", "ShopContext", "Buyers", "BuyerId")
    );
}

#[test]
fn an_event_or_credentials_that_differ_close() {
    let code = checked();
    let changes = [
        ("|| number <= 0", ""),
        ("name.Value[3..]", "name.Value[2..]"),
        (
            "!= 1\n                        || who.FindAll",
            "!= 2\n                        || who.FindAll",
        ),
        ("b.BuyerId == number", "b.BuyerId != number"),
        ("b.BuyerId == number", "b.BuyerId == number || true"),
        ("!await store", "await store"),
        ("ctx.Fail(\"gone\");", ""),
        ("ctx.Fail(\"gone\");", "ctx.Success();"),
        (
            "who.FindFirst(\"rev\")?.Value",
            "who.FindFirst(\"sub\")?.Value",
        ),
        (
            "return;\n                    }\n                },",
            "return;\n                    }\n                    ctx.Success();\n                },",
        ),
        ("var store =", "Audit(ctx); var store ="),
        ("creds.Key", "other.Key"),
        ("o.Issuer = issuer;", "o.Issuer = Change(creds);"),
        ("var issuer", "creds = Other(); var issuer"),
        (
            "new SigningCredentials(key, SecurityAlgorithms.HmacSha256)",
            "Make(key)",
        ),
    ];
    for (from, to) in changes {
        let changed = code.replacen(from, to, 1);
        assert_ne!(changed, code, "{from}");
        assert!(read_checked(&changed).is_err(), "{to}");
    }
    // The class that holds the credentials for the writer does nothing with them.
    for class in [
        "public class TokenSettings { public SigningCredentials? SigningCredentials { set => Keep(value); } }",
        "public class Else { }",
    ] {
        assert!(bearer(&code, &[&code, class]).is_err(), "{class}");
    }
    for extra in [
        "static class E { public static int Count(this IEnumerable<Claim> c) => 1; }",
        "class ClaimsIdentity { }",
        "class X { void Y(CryptoProviderFactory f) { } }",
    ] {
        assert!(
            bearer(&code, &[&code, OPTIONS_CLASS, extra]).is_err(),
            "{extra}"
        );
    }
}
