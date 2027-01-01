//! Tokens an app is to turn down: the made-up user's own token with one thing
//! wrong. They are signed with the test key that both apps were given, so that
//! the one wrong thing is what turns them down.

use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha384, Sha512};

pub(crate) const EXPIRED: &str = "an expired token";
pub(crate) const ISSUER: &str = "a wrong issuer";
pub(crate) const AUDIENCE: &str = "a wrong audience";
pub(crate) const OTHER_KEY: &str = "another key";
pub(crate) const PROBES: [&str; 4] = [EXPIRED, ISSUER, AUDIENCE, OTHER_KEY];

const SET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut all = [0u8; 3];
        all[..chunk.len()].copy_from_slice(chunk);
        let n = u32::from_be_bytes([0, all[0], all[1], all[2]]);
        for i in 0..=chunk.len() {
            out.push(char::from(SET[(n >> (18 - 6 * i)) as usize & 63]));
        }
    }
    out
}

/// base64 and base64url, with or without padding.
fn decode(text: &str) -> Option<Vec<u8>> {
    let (mut held, mut bits, mut out) = (0u32, 0, Vec::new());
    for c in text.trim_end_matches('=').bytes() {
        let c = match c {
            b'+' => b'-',
            b'/' => b'_',
            c => c,
        };
        held = (held << 6) | SET.iter().position(|s| *s == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// RFC 2104 over SHA-2.
fn hmac(algorithm: &str, key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    fn of<H: Digest>(block: usize, key: &[u8], data: &[u8]) -> Vec<u8> {
        let mut key = match key.len() > block {
            true => H::digest(key).to_vec(),
            false => key.to_vec(),
        };
        key.resize(block, 0);
        let pad = |with: u8| key.iter().map(|b| b ^ with).collect::<Vec<u8>>();
        let mut inner = H::new();
        inner.update(pad(0x36));
        inner.update(data);
        let mut outer = H::new();
        outer.update(pad(0x5c));
        outer.update(inner.finalize());
        outer.finalize().to_vec()
    }
    match algorithm {
        "HS256" => Some(of::<Sha256>(64, key, data)),
        "HS384" => Some(of::<Sha384>(128, key, data)),
        "HS512" => Some(of::<Sha512>(128, key, data)),
        _ => None,
    }
}

/// A claim of the token of a login line, in seconds.
fn moment(line: &str, name: &str) -> Option<u64> {
    let body = line.rsplit_once(' ')?.1.split('.').nth(1)?;
    serde_json::from_slice::<Value>(&decode(body)?).ok()?[name].as_u64()
}

/// How many seconds a login is good for from when it was made, as its token
/// says; `None` where it cannot be read.
pub(crate) fn life(line: &str, now: u64) -> Option<u64> {
    let end = moment(line, "exp")?;
    let made = moment(line, "iat").or_else(|| moment(line, "nbf"));
    Some(end.saturating_sub(made.unwrap_or(now)))
}

/// Whether the token of a login says that it has ended.
pub(crate) fn ran_out(line: &str, now: u64) -> bool {
    moment(line, "exp").is_some_and(|end| end <= now)
}

/// The login `line` (`Authorization: <word> <token>`) four times, each with one
/// thing wrong, by the name of [`PROBES`]; or why they cannot be made. `key` is
/// the test key as the apps were given it.
pub(crate) fn bad(line: &str, key: &str) -> Result<Vec<(&'static str, String)>, String> {
    let no_token = || "the login is no token that states who made it and until when".to_owned();
    let (before, token) = line.rsplit_once(' ').ok_or_else(no_token)?;
    let parts: Vec<&str> = token.split('.').collect();
    let [head, body, signature] = parts[..] else {
        return Err(no_token());
    };
    let read = |part: &str| serde_json::from_slice::<Value>(&decode(part)?).ok();
    let (Some(header), Some(Value::Object(claims))) = (read(head), read(body)) else {
        return Err(no_token());
    };
    let algorithm = header["alg"].as_str().unwrap_or_default();
    let signed = format!("{head}.{body}");
    // An app takes the text of its key as it is, or as base64.
    let key = [Some(key.as_bytes().to_vec()), decode(key)]
        .into_iter()
        .flatten()
        .find(|key| {
            hmac(algorithm, key, signed.as_bytes()).is_some_and(|h| encode(&h) == signature)
        })
        .ok_or_else(|| {
            "the token is not signed with the test key (a key written into the source, or \
             another way of signing)"
                .to_owned()
        })?;
    let made = |who: &'static str| {
        let mut claims = claims.clone();
        let mut key = key.clone();
        match who {
            // A fixed time, so that an app says the same about it in every run.
            EXPIRED => {
                claims.insert("nbf".into(), json!(999_990_000));
                claims.insert("iat".into(), json!(999_990_000));
                claims.insert("exp".into(), json!(1_000_000_000));
            }
            ISSUER => {
                claims.insert("iss".into(), json!("made-up-other-issuer"));
            }
            AUDIENCE => {
                claims.insert("aud".into(), json!("made-up-other-audience"));
            }
            _ => key.iter_mut().for_each(|b| *b ^= 0x5a),
        }
        let signed = format!(
            "{head}.{}",
            encode(Value::Object(claims).to_string().as_bytes())
        );
        let signature = hmac(algorithm, &key, signed.as_bytes()).map(|h| encode(&h));
        let signature = signature.unwrap_or_default();
        (who, format!("{before} {signed}.{signature}"))
    };
    Ok(PROBES.into_iter().map(made).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn login(key: &[u8]) -> String {
        let head = encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let body = encode(br#"{"sub":"a","iss":"made","aud":"made","exp":4000000000,"nbf":1}"#);
        let signature = encode(&hmac("HS256", key, format!("{head}.{body}").as_bytes()).unwrap());
        format!("Authorization: Token {head}.{body}.{signature}")
    }

    /// RFC 4231, case 2.
    #[test]
    fn hmac_is_the_one_of_the_standard() {
        let found = hmac("HS256", b"Jefe", b"what do ya want for nothing?").unwrap();
        let hex: String = found.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    /// The apps may take the key as text or as base64.
    #[test]
    fn each_bad_token_has_one_thing_wrong_and_is_otherwise_the_apps_own() {
        for key in [KEY.as_bytes().to_vec(), decode(KEY).unwrap()] {
            let line = login(&key);
            let made = bad(&line, KEY).unwrap();
            let who: Vec<&str> = made.iter().map(|(who, _)| *who).collect();
            assert_eq!(who, PROBES);
            for (who, other) in made {
                let token = other.strip_prefix("Authorization: Token ").unwrap();
                let (signed, signature) = token.rsplit_once('.').unwrap();
                let claims: Value =
                    serde_json::from_slice(&decode(signed.split('.').nth(1).unwrap()).unwrap())
                        .unwrap();
                let right = encode(&hmac("HS256", &key, signed.as_bytes()).unwrap());
                assert_eq!(right == signature, who != OTHER_KEY, "{who}");
                assert_eq!(claims["exp"] == 1_000_000_000, who == EXPIRED, "{who}");
                assert_eq!(claims["iss"] != "made", who == ISSUER, "{who}");
                assert_eq!(claims["aud"] != "made", who == AUDIENCE, "{who}");
            }
        }
    }

    #[test]
    fn a_login_tells_how_long_it_is_good() {
        let token =
            |claims: &str| format!("Authorization: Bearer a.{}.c", encode(claims.as_bytes()));
        let line = token(r#"{"iat":100,"exp":400}"#);
        assert_eq!(life(&line, 9999), Some(300));
        assert_eq!(life(&token(r#"{"exp":400}"#), 100), Some(300));
        assert!(!ran_out(&line, 399) && ran_out(&line, 400));
        for unread in [token("{}"), "Cookie: a=b".to_owned()] {
            assert_eq!(life(&unread, 100), None);
            assert!(!ran_out(&unread, u64::MAX));
        }
    }

    #[test]
    fn a_login_that_cannot_be_remade_says_why() {
        assert!(bad("Cookie: a=b", KEY).unwrap_err().contains("no token"));
        assert!(
            bad("Authorization: Bearer opaque", KEY)
                .unwrap_err()
                .contains("no token")
        );
        let own = login(b"a key that the source holds itself, not the test key");
        assert!(bad(&own, KEY).unwrap_err().contains("test key"));
    }
}
