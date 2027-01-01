//! The reading of `[Authorize]`, `[AllowAnonymous]`, roles, simple policies
//! and the fallback policy, against what ASP.NET Core 10 answered for every
//! combination (`auth_golden.json`).

use serde_json::Value;

use super::{Need, Policies, needs, order, policies};

const SCHEMES: &[&str] = &["\"Bearer\"", "JwtBearerDefaults.AuthenticationScheme"];

/// The status a caller with these claims gets, as `conv_auth::authorize` does.
fn status(needs: &[Need], claims: Option<&[(String, String)]>) -> u64 {
    if needs.is_empty() {
        return 200;
    }
    let Some(claims) = claims else {
        return 401;
    };
    let has = |kind: &str, values: &[String]| {
        claims
            .iter()
            .any(|(t, v)| t == kind && (values.is_empty() || values.contains(v)))
    };
    let all = needs.iter().all(|need| match need {
        Need::Authenticated => true,
        Need::Role(roles) => has("role", roles),
        Need::Claim(kind, values) => has(kind, values),
    });
    if all { 200 } else { 403 }
}

fn strings(value: &Value) -> Vec<&str> {
    let list = value.as_array().expect("list");
    list.iter().map(|v| v.as_str().expect("text")).collect()
}

#[test]
fn every_combination_answers_as_aspnet_did() {
    let golden: Value = serde_json::from_str(include_str!("auth_golden.json")).expect("json");
    let read: Vec<Policies> = golden["sets"]["setup"]
        .as_array()
        .expect("set-up")
        .iter()
        .map(|text| policies(text.as_str().expect("text")).expect("policies"))
        .collect();
    let mut checked = 0;
    for run in golden["runs"].as_array().expect("runs") {
        let class = strings(&golden["sets"]["classes"][run["c"].as_u64().expect("c") as usize]);
        let action = strings(&golden["sets"]["actions"][run["a"].as_u64().expect("a") as usize]);
        let set = &read[usize::from(run["fallback"].as_bool().expect("fallback"))];
        let found = needs(&class, &action, set, SCHEMES).expect("known attributes");
        for (caller, claims) in golden["callers"].as_object().expect("callers") {
            let claims: Option<Vec<(String, String)>> =
                serde_json::from_value(claims.clone()).expect("claims");
            assert_eq!(
                status(&found, claims.as_deref()),
                run["statuses"][caller].as_u64().expect("status"),
                "{class:?} {action:?} {caller} -> {found:?}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 560);
}

#[test]
fn what_is_not_known_closes() {
    let none = Policies::default();
    for attribute in [
        "Authorize(Policy = \"Unknown\")",
        "Authorize(Roles = Roles.Admin)",
        "Authorize(Roles = \"\")",
        "Authorize(Roles = \"a\\u002Cb\")",
        "Authorize(AuthenticationSchemes = \"Cookies\")",
        "Authorize(Something = \"x\")",
        "Authorize(\"a\", \"b\")",
        "AdminOnly",
    ] {
        assert!(
            needs(&[], &[attribute], &none, SCHEMES).is_err(),
            "{attribute}"
        );
        assert!(
            needs(&[attribute], &["AllowAnonymous"], &none, SCHEMES).is_err(),
            "{attribute}"
        );
    }
    let same = needs(
        &[],
        &["Authorize(AuthenticationSchemes = \"Bearer\")"],
        &none,
        SCHEMES,
    );
    assert_eq!(same, Ok(vec![Need::Authenticated]));
    let set_up = |body: &str| format!("builder.Services.AddAuthorization(o => {{ {body} }});");
    for body in [
        "o.DefaultPolicy = new AuthorizationPolicyBuilder().RequireRole(\"a\").Build();",
        "o.InvokeHandlersAfterFailure = false;",
        "o.AddPolicy(\"P\", p => p.RequireAssertion(c => true));",
        "o.AddPolicy(\"P\", p => p.Requirements.Add(new Old()));",
        "o.AddPolicy(\"P\", p => p.RequireRole(Roles.Admin));",
        "o.AddPolicy(\"P\", p => p.RequireRole());",
        "o.AddPolicy(\"P\", p => q.RequireRole(\"a\"));",
        "o.AddPolicy(\"P\", p => p);",
        "o.AddPolicy(\"P\", p => p.RequireRole(\"a\")); o.AddPolicy(\"p\", p => p.RequireRole(\"b\"));",
        "o.FallbackPolicy = null;",
        "if (x) { o.AddPolicy(\"P\", p => p.RequireRole(\"a\")); }",
    ] {
        assert!(policies(&set_up(body)).is_err(), "{body}");
    }
    assert!(policies("builder.Services.AddAuthorization();").is_ok());
    assert!(policies("builder.Services.AddAuthorizationBuilder();").is_err());
    assert!(policies("builder.Services.AddAuthorization(Setup.Policies);").is_err());
}

#[test]
fn authentication_stands_before_authorization() {
    assert!(order(&["UseRouting", "UseAuthentication", "UseAuthorization"]).is_ok());
    for calls in [
        &["UseAuthorization", "UseAuthentication"][..],
        &["UseAuthorization"],
        &["UseAuthentication"],
        &[],
        &["UseAuthentication", "UseAuthentication", "UseAuthorization"],
    ] {
        assert!(order(calls).is_err(), "{calls:?}");
    }
}
