//! Runs the login module over the recording of ASP.NET Core. A request the old
//! app refused must be refused here (never more lenient); the named cases may
//! be refused here although the old app took them.
#![allow(dead_code)]

mod conv_auth;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use conv_auth::*;
use serde_json::{Value, json};

/// Refused here, taken by ASP.NET. Every other case must be the same.
const STRICTER: &[&str] = &[
    "exp as string",
    "crit header",
    "duplicate claim",
    "duplicate alg",
    "padded signature",
    "standard base64 signature",
    "audience trailing slash",
];

/// Claims left out here: an object or a list inside a list has no certain text.
const FEWER_CLAIMS: &[&str] = &["object claim", "nested array claim"];

const HS256: &[Algorithm] = &[Algorithm::Hs256];

fn options(scheme: &str, key32: &[u8], key64: &[u8]) -> Options {
    let key = match scheme {
        "loose" | "algo" => key64,
        "k16" => &key32[..16],
        "k48" => &key64[..48],
        _ => key32,
    };
    let mut o = Options::new(Key::constant(key.to_vec()));
    o.issuer = Some("me".into());
    o.audience = Some("you".into());
    match scheme {
        "strict" => {
            o.map_inbound = false;
            o.algorithms = Some(HS256);
            o.skew_seconds = 0;
            o.prefix = Some("Token ");
            o.challenge = Challenge::Fixed {
                status: 401,
                content_type: "application/json",
                body: r#"{"errors":{"token":["is missing"]}}"#,
            };
        }
        "loose" => {
            o.issuer = None;
            o.audience = None;
            o.require_expiry = false;
        }
        "algo" => o.algorithms = Some(HS256),
        _ => {}
    }
    o
}

fn requirements(route: &str) -> &'static [Requirement] {
    match route {
        "admin" => &[Requirement::Role(&["admin", "root"])],
        "scope" => &[Requirement::Claim("scope", &["a", "b"])],
        "sub" => &[Requirement::Claim("sub", &[])],
        _ => &[Requirement::Authenticated],
    }
}

fn main() {
    let golden: Value =
        serde_json::from_str(&std::fs::read_to_string("golden.json").expect("golden"))
            .expect("json");
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let bytes = |v: &Value| STANDARD.decode(text(v)).expect("base64");
    let (key32, key64) = (bytes(&golden["key32"]), bytes(&golden["key64"]));
    let now = golden["now_ms"].as_i64().expect("now");
    let (mut same, mut stricter, mut wrong) = (0, 0, 0);
    for case in golden["cases"].as_array().expect("cases") {
        let name = text(&case["name"]);
        let path = text(&case["path"]);
        let (scheme, route) = path[1..].split_once('/').expect("path");
        let headers: Vec<String> = case["headers"]
            .as_array()
            .expect("headers")
            .iter()
            .map(text)
            .collect();
        let headers: Vec<&[u8]> = headers.iter().map(|h| h.as_bytes()).collect();
        let o = options(scheme, &key32, &key64);
        let got = authorize(&o, requirements(route), &headers, now);
        let status = case["status"].as_u64().expect("status") as u16;
        let ok = match &got {
            Ok(user) => {
                let theirs: Value = if status == 200 {
                    serde_json::from_str(&text(&case["body"])).expect("body")
                } else {
                    Value::Null
                };
                let claims: Vec<Value> = user.claims().iter().map(|(t, v)| json!([t, v])).collect();
                status == 200
                    && theirs["name"] == json!(user.name())
                    && (theirs["claims"] == json!(claims)
                        || FEWER_CLAIMS.contains(&name.as_str())
                            && claims.iter().all(|c| {
                                theirs["claims"].as_array().is_some_and(|a| a.contains(c))
                            }))
            }
            Err(answer) => {
                answer.status == status
                    && answer.www_authenticate.as_deref() == case["www"].as_str()
                    && answer.content_type == case["type"].as_str()
                    && answer.body == text(&case["body"])
            }
        };
        if ok {
            same += 1;
        } else if got.is_err() && status == 200 && STRICTER.contains(&name.as_str()) {
            stricter += 1;
        } else {
            wrong += 1;
            println!(
                "DIFFERS {name} ({path}): {got:?} against {status} {}",
                case["www"]
            );
        }
    }

    // Password values written by ASP.NET Core Identity.
    let identity = Identity {
        iterations: 210_000,
    };
    let mut hashes = 0;
    for h in golden["hashes"].as_array().expect("hashes") {
        let (password, hash) = (text(&h["password"]), text(&h["hash"]));
        let expected = match text(&h["rehash210"]).as_str() {
            "Success" => Verified::Success,
            _ => Verified::Rehash,
        };
        let got = identity.verify(&hash, &password);
        let other = identity.verify(&hash, &format!("{password}x"));
        if got == expected && other == Verified::Failed {
            hashes += 1;
        } else {
            wrong += 1;
            println!("DIFFERS hash of {password:?}: {got:?}, wrong password {other:?}");
        }
    }
    for h in golden["bad"].as_array().expect("bad") {
        let got = identity.verify(&text(&h["hash"]), &text(&h["password"]));
        let expected = match text(&h["result"]).as_str() {
            "Failed" => Verified::Failed,
            "Success" => Verified::Success,
            _ => Verified::Rehash,
        };
        if got == expected {
            hashes += 1;
        } else {
            wrong += 1;
            println!("DIFFERS broken {}: {got:?}", h["name"]);
        }
    }

    // The claim map is the framework's own.
    let map = golden["claim_map"].as_object().expect("map");
    for (short, long) in map {
        if Some(inbound(short)) != long.as_str() {
            wrong += 1;
            println!("DIFFERS claim map {short}");
        }
    }

    // What the module writes is read by itself, and saved for ASP.NET.
    let key = Key::constant(key32.clone());
    let at = now / 1000;
    let payload = [
        ("v", json!("2")),
        ("sub", json!("user:9")),
        ("role", json!("admin")),
        ("role", json!("b")),
        ("iat", json!(at)),
        ("nbf", json!(at)),
        ("exp", json!(at + 3600)),
        ("iss", json!("me")),
        ("aud", json!("you")),
    ];
    let token = write_token(Algorithm::Hs256, &key, None, &payload).expect("token");
    let written = text(&golden["written"]);
    let shape = |t: &str| {
        let part: Vec<&str> = t.split('.').collect();
        let decode = |p: &str| {
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(p)
                .expect("part");
            String::from_utf8(raw).expect("text")
        };
        (decode(part[0]), decode(part[1]))
    };
    // Same header and payload text, except for the two clocks.
    let digits = |s: String| {
        s.chars()
            .filter(|c| !c.is_ascii_digit())
            .collect::<String>()
    };
    let (ours, theirs) = (shape(&token), shape(&written));
    if ours.0 != theirs.0 || digits(ours.1.clone()) != digits(theirs.1.clone()) {
        wrong += 1;
        println!("DIFFERS written token: {ours:?} against {theirs:?}");
    }
    let mut o = options("plain", &key32, &key64);
    o.map_inbound = false;
    if authorize(
        &o,
        &[Requirement::Authenticated],
        &[format!("Bearer {token}").as_bytes()],
        now,
    )
    .is_err()
    {
        wrong += 1;
        println!("DIFFERS own token refused");
    }
    // A key too short, missing or not base64 stops the start; its value is not told.
    for value in [None, Some(""), Some("c2hvcnQ="), Some("not base64!")] {
        match Key::from_setting("Jwt:SigningKey", value, Encoding::Base64) {
            Err(why)
                if why.contains("Jwt:SigningKey")
                    && !why.contains("c2hv")
                    && !why.contains("not base64!") => {}
            other => {
                wrong += 1;
                println!("DIFFERS key {value:?}: {other:?}");
            }
        }
    }
    let good_key =
        Key::from_setting("K", Some(&STANDARD.encode(&key32)), Encoding::Base64).expect("key");
    assert!(
        !format!("{good_key:?}").contains('7'),
        "a key must not be shown"
    );

    let created = identity.hash("secret-Pa55");
    if identity.verify(&created, "secret-Pa55") != Verified::Success
        || created == identity.hash("secret-Pa55")
    {
        wrong += 1;
        println!("DIFFERS created hash");
    }
    // A hasher of the source: HMAC-SHA512 over password and salt, key in the code.
    let salt: Vec<u8> = (0..16).collect();
    let stored = STANDARD.decode("jAyrLRDGq1VRTdFxE9FIq2RMMOhC0d7futR8LzdGLiC+zo0Ro/ilhX4WRHZsf5EvCAanKZ/Re9FG3zO6qGe6NQ==").expect("base64");
    let check = |key: &[u8], password: &str, stored: &[u8]| {
        salted_hmac_sha512(key, password, &salt, stored)
    };
    if !check(b"made-up-key", "old-Pa55", &stored)
        || check(b"made-up-key", "old-Pa56", &stored)
        || check(b"other-key", "old-Pa55", &stored)
        || check(b"made-up-key", "old-Pa55", &stored[..63])
        || check(b"made-up-key", "old-Pa55", &[])
    {
        wrong += 1;
        println!("DIFFERS salted hmac");
    }
    if let Some(file) = std::env::var_os("AUTH_OUT") {
        let out = json!({
            "tokens": [token, write_token(Algorithm::Hs256, &key, Some("k1"), &payload).expect("token")],
            "hashes": [
                {"password": "secret-Pa55", "hash": created},
                {"password": "pässwörd ☃", "hash": identity.hash("pässwörd ☃")},
                {"password": "", "hash": identity.hash("")},
            ],
        });
        std::fs::write(file, out.to_string()).expect("out");
    }
    println!("cases same {same}, stricter {stricter}; password values {hashes}; different {wrong}");
    std::process::exit(i32::from(wrong != 0));
}
