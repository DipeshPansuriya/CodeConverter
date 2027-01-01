//! What the router of the new app does for the set-up that was read (row 2921):
//! it stops at start for a database provider it was not built for, and answers
//! 501 to a request with `Authorization` when the source has login.

use conv_core::model::{OutputFile, Part};

use super::Setup;

const LAYER: &str = "        .layer(axum::middleware::from_fn(crate::conv_runtime::catch_panic))\n";

const NO_LOGIN: &str = r#"
// Login is not converted: a request that carries a token is not answered.
async fn conv_no_login(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if request.headers().contains_key(axum::http::header::AUTHORIZATION) {
        return crate::conv_runtime::problem(axum::http::StatusCode::NOT_IMPLEMENTED);
    }
    next.run(request).await
}
"#;

// Who calls is checked in front of each handler; `needs` is what `[Authorize]`
// asks, empty for a route that is open to everybody.
const GUARD: &str = r#"
async fn conv_guard(
    needs: &'static [crate::conv_auth::Requirement],
    get_only: bool,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    // The handler answers 405 to HEAD, as ASP.NET does before any check.
    if get_only && request.method() == axum::http::Method::HEAD {
        return next.run(request).await;
    }
    let headers: Vec<&[u8]> = request
        .headers()
        .get_all(axum::http::header::AUTHORIZATION)
        .iter()
        .map(|v| v.as_bytes())
        .collect();
    let now = chrono::Utc::now().timestamp_millis();
    let options = conv_login_options();
EVENT    let user = if needs.is_empty() {
        crate::conv_auth::identify(options, &headers, now)
    } else {
        match crate::conv_auth::authorize(options, needs, &headers, now) {
            Ok(user) => Some(user),
            Err(answer) => return conv_refuse(answer),
        }
    };
PASS
}

fn conv_refuse(answer: crate::conv_auth::Answer) -> axum::response::Response {
    use axum::response::IntoResponse;
    let status = axum::http::StatusCode::from_u16(answer.status)
        .unwrap_or(axum::http::StatusCode::UNAUTHORIZED);
    let mut response = (status, axum::body::Body::from(answer.body)).into_response();
    let headers = response.headers_mut();
    headers.remove(axum::http::header::CONTENT_TYPE);
    if let Some(kind) = answer.content_type {
        headers.insert(axum::http::header::CONTENT_TYPE, axum::http::HeaderValue::from_static(kind));
    }
    if let Some(value) = answer.www_authenticate
        && let Ok(value) = axum::http::HeaderValue::from_str(&value)
    {
        headers.insert(axum::http::header::WWW_AUTHENTICATE, value);
    }
    response
}
"#;

// `OnTokenValidated` runs after a token passed and before anything is asked of
// the user: a user it refuses is nobody, and a route that asks something
// challenges, whatever roles the token names.
const EVENT: &str = r#"    if let Some(user) = crate::conv_auth::identify(options, &headers, now) {
        match conv_token_validated(&user).await {
            Ok(true) => {}
            Ok(false) if needs.is_empty() => return next.run(request).await,
            Ok(false) => return conv_refuse(crate::conv_auth::rejected(options)),
            Err(error) => return axum::response::IntoResponse::into_response(error),
        }
    }
"#;

/// `false` when something is needed and could not be written.
pub(in super::super) fn wrap(router: &mut OutputFile, setup: &Setup) -> bool {
    if setup.database.is_none() && !setup.login_read() {
        return true;
    }
    let mut checks = String::new();
    let mut functions = String::new();
    if let Some(database) = &setup.database {
        let keys: Vec<String> = database.keys.iter().map(|k| format!("{k:?}")).collect();
        let mut read = String::from("value");
        if database.trim {
            read.push_str(".trim()");
        }
        if database.lower {
            read.push_str(".to_ascii_lowercase()");
        }
        functions.push_str(&format!(
            "\n// The source picks its database by configuration; this program has one.\nfn conv_check_database() {{\n    let why = match crate::conv_db::address(&[{}], Some({:?})) {{\n        Ok(value) if {read} == {:?} => return,\n        Ok(_) => String::from({:?}),\n        Err(why) => why.to_string(),\n    }};\n    crate::conv_runtime::refuse_start(&why);\n}}\n",
            keys.join(", "),
            database.fallback,
            database.label,
            format!(
                "the configured database provider is not the one this program was built for ({})",
                database.label.escape_default()
            ),
        ));
        checks.push_str("conv_check_database(); ");
    }
    if let Some(options) = &setup.jwt {
        functions.push_str(options);
        let pass = match setup.jwt_database {
            true => {
                "    let claims = user.map(|u| u.claims().to_vec()).unwrap_or_default();\n    crate::conv_db::SIGNED_IN.scope(claims, next.run(request)).await\n"
            }
            false => "    next.run(request).await\n",
        };
        let event = match options.contains("async fn conv_token_validated(") {
            true => EVENT,
            false => "",
        };
        functions.push_str(&GUARD.replace("EVENT", event).replace("PASS\n", pass));
        checks.push_str("conv_login_options(); ");
    }
    let layer = match setup.login_read() {
        true => {
            if setup.jwt.is_none() {
                functions.push_str(NO_LOGIN);
            }
            // ASP.NET also takes login options from `Authentication:` settings.
            functions.push_str(
                "\n// Settings that would change login in ASP.NET are not followed.\nfn conv_check_login() {\n    if crate::conv_runtime::environment_sets(\"Authentication\") {\n        crate::conv_runtime::refuse_start(\"`Authentication__` settings are not supported\");\n    }\n}\n",
            );
            checks.push_str("conv_check_login(); ");
            match setup.jwt {
                None => "axum::middleware::from_fn(conv_no_login)",
                Some(_) => {
                    "axum::middleware::map_response(|r: axum::response::Response| async move { r })"
                }
            }
        }
        false => "axum::middleware::map_response(|r: axum::response::Response| async move { r })",
    };
    let around = format!("{LAYER}        .layer({{ {checks}{layer} }})\n");
    let mut wrapped = false;
    for part in &mut router.parts {
        if part.text.contains(LAYER) {
            part.text = part.text.replace(LAYER, &around);
            wrapped = true;
        }
    }
    if wrapped {
        router.parts.push(Part::fixed(functions));
    }
    wrapped
}
