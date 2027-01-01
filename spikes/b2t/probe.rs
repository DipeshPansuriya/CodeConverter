//! The Rust side of the cross-check: it is added to a copy of the converted
//! RealWorld project and calls the generated writer and hasher.
use std::io::{BufRead, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::conv_auth::Verified;
use crate::src::Conduit::Infrastructure::Security::IJwtTokenGenerator::IJwtTokenGenerator;
use crate::src::Conduit::Infrastructure::Security::IPasswordHasher::IPasswordHasher;
use crate::src::Conduit::Infrastructure::Security::JwtTokenGenerator::JwtTokenGenerator;
use crate::src::Conduit::Infrastructure::Security::PasswordHasher::PasswordHasher;

async fn answer(command: Value) -> Value {
    let scope = crate::conv_runtime::Scope::default();
    let text = |name: &str| command[name].as_str().unwrap_or_default().to_owned();
    let bytes = |name: &str| STANDARD.decode(text(name)).unwrap_or_default();
    let now = chrono::Utc::now().timestamp_millis();
    let hasher = PasswordHasher::conv_make(&scope).expect("hasher");
    match text("op").as_str() {
        "make" => {
            let writer = JwtTokenGenerator::conv_make(&scope).expect("writer");
            let id = i32::try_from(command["id"].as_i64().unwrap_or(0)).unwrap_or(0);
            match writer.CreateToken(id) {
                Ok(token) => {
                    json!({ "token": token, "before": now, "after": chrono::Utc::now().timestamp_millis() })
                }
                Err(e) => json!({ "error": e.kind }),
            }
        }
        "read" => {
            let at = command["now"].as_i64().unwrap_or(now);
            match crate::conv_routes::conv_probe_read(&text("token"), at) {
                Some(user) => json!({ "ok": true, "claims": user.claims() }),
                None => json!({ "ok": false }),
            }
        }
        "hash" => match hasher.Hash(text("word"), Vec::new()).await {
            Ok(value) => json!({ "hash": STANDARD.encode(value) }),
            Err(e) => json!({ "error": e.kind }),
        },
        "verify" => match hasher.Verify(text("word"), bytes("hash"), bytes("salt")) {
            Ok(Verified::Failed) => json!({ "result": "Failed" }),
            Ok(Verified::Success) => json!({ "result": "Success" }),
            Ok(Verified::Rehash) => json!({ "result": "SuccessRehashNeeded" }),
            Err(e) => json!({ "error": e.kind }),
        },
        _ => json!({ "error": "unknown" }),
    }
}

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let done = answer(serde_json::from_str(&line?)?).await;
        writeln!(out, "{done}")?;
        out.flush()?;
    }
    Ok(())
}
