//! When an address counts as proven (PLAN-V2 3.4). "The same" is not enough:
//! two apps that both turn every request down are the same and show nothing.
//! Pure: what was seen goes in, a yes or the reason for a no comes out.

use serde_json::Value;

use crate::tokens;

/// One request whose answers were the same, as the old app answered it.
pub(crate) struct Asked<'a> {
    pub who: &'a str,
    pub status: u16,
    /// The answer holds more than empty lists and texts.
    pub content: bool,
}

/// What a comparison without any difference saw of one address.
pub(crate) struct Seen<'a> {
    /// The method changes data: not GET or HEAD, and not a sign-in.
    pub write: bool,
    /// The path names a row.
    pub of_a_row: bool,
    /// The graph or an answer of the old app shows a check of who calls.
    pub guarded: bool,
    pub asked: &'a [Asked<'a>],
    /// The requests changed rows, the same on both sides.
    pub wrote: bool,
    /// A password hash was stored and signing in with it was not seen: why.
    pub hashed: Option<String>,
    /// Whether the old app took a token that the new one wrote; `None` where
    /// the new one wrote none.
    pub token: Option<bool>,
    /// What the requests showed one by one, where the old app lets a second
    /// user write too ([`crate::users`]); `None` where that was not looked at.
    pub any_user: Option<Result<(), String>>,
    /// Whether tokens with one thing wrong could be made, else why not.
    pub bad_tokens: Result<(), String>,
}

pub(crate) fn turned_down(status: u16) -> bool {
    matches!(status, 401 | 403)
}

/// Whether an answer says something: not only empty lists, texts and zeros.
pub(crate) fn content(body: &[u8]) -> bool {
    fn says(value: &Value) -> bool {
        match value {
            Value::Null => false,
            Value::Bool(yes) => *yes,
            Value::Number(n) => n.as_f64() != Some(0.0),
            Value::String(s) => !s.is_empty(),
            Value::Array(all) => all.iter().any(says),
            Value::Object(all) => all.values().any(says),
        }
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(value) => says(&value),
        Err(_) => !body.is_empty(),
    }
}

/// The reason why the address is not proven, if it is not.
pub(crate) fn refused(seen: &Seen<'_>) -> Option<String> {
    let status = |who: &str| seen.asked.iter().find(|a| a.who == who).map(|a| a.status);
    let good = |a: &Asked<'_>| a.status / 100 == 2 && (a.content || (seen.write && seen.wrote));
    if !seen.asked.iter().any(good) {
        let all: Vec<String> = seen.asked.iter().map(|a| a.status.to_string()).collect();
        return Some(format!(
            "no answered request with real content was seen (the old app answered {})",
            all.join(", ")
        ));
    }
    if seen.guarded
        && !["no login", "a changed login"]
            .iter()
            .all(|who| status(who).is_some_and(turned_down))
    {
        return Some(
            "the refusals were not seen: a request without a login and one with a changed \
             login have both to be turned down"
                .into(),
        );
    }
    if seen.guarded {
        if let Err(why) = &seen.bad_tokens {
            return Some(format!(
                "an expired token, a wrong issuer, a wrong audience and another key could not be \
                 tried: {why}"
            ));
        }
        if let Some(who) = tokens::PROBES
            .iter()
            .find(|who| !status(who).is_some_and(turned_down))
        {
            return Some(format!("the old app did not turn down {who}"));
        }
    }
    if seen.write && !seen.wrote {
        return Some("it was not seen to change a row, so what it writes was not compared".into());
    }
    if seen.write && seen.of_a_row && seen.guarded {
        let owner = status("a user").is_some_and(|s| s / 100 == 2);
        let other = status("another user");
        // What the old app lets any user do needs no refusal, but each request
        // has to have written the same rows, for the one who made it.
        let accepted = owner && other.is_some_and(|s| s / 100 == 2);
        match &seen.any_user {
            Some(Err(why)) if accepted => return Some(why.clone()),
            Some(Ok(())) if accepted => {}
            _ if !(owner && other.is_some_and(|s| turned_down(s) || s == 404)) => {
                let other = other.map_or_else(|| "nothing".into(), |s| s.to_string());
                return Some(format!(
                    "a second user was not turned down on the first user's row (the old app \
                 answered {other}), so that check was not seen"
                ));
            }
            _ => {}
        }
    }
    if let Some(why) = &seen.hashed {
        return Some(why.clone());
    }
    if seen.token == Some(false) {
        return Some("that the old app takes the token the new app wrote was not seen".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(who: &str, status: u16, content: bool) -> Asked<'_> {
        Asked {
            who,
            status,
            content,
        }
    }

    /// As [`super::refused`], with every bad token turned down too.
    fn refused(seen: &Seen<'_>) -> Option<String> {
        let mut all: Vec<Asked<'_>> = seen.asked.iter().map(|a| Asked { ..*a }).collect();
        all.extend(tokens::PROBES.map(|who| asked(who, 401, false)));
        super::refused(&Seen {
            asked: &all,
            any_user: seen.any_user.clone(),
            bad_tokens: seen.bad_tokens.clone(),
            hashed: seen.hashed.clone(),
            ..*seen
        })
    }

    fn said(write: bool, of_a_row: bool, asked: &[Asked<'_>], wrote: bool) -> Option<String> {
        refused(&Seen {
            write,
            of_a_row,
            guarded: true,
            asked,
            wrote,
            hashed: None,
            token: None,
            any_user: None,
            bad_tokens: Ok(()),
        })
    }

    #[test]
    fn made_up_ids_that_are_not_found_prove_nothing() {
        let same = [
            asked("no login", 404, true),
            asked("a user", 404, true),
            asked("a changed login", 404, true),
        ];
        let why = refused(&Seen {
            write: false,
            of_a_row: true,
            guarded: false,
            asked: &same,
            wrote: false,
            hashed: None,
            token: None,
            any_user: None,
            bad_tokens: Ok(()),
        });
        assert!(why.unwrap().contains("real content"));
        assert!(!content(br#"{"tags":[],"count":0,"next":null}"#));
        assert!(content(br#"{"tags":["a"]}"#));
    }

    #[test]
    fn a_login_route_needs_the_answer_and_both_refusals() {
        let mut all = vec![
            asked("no login", 401, false),
            asked("a changed login", 401, false),
            asked("a user", 200, true),
        ];
        assert_eq!(said(false, false, &all, false), None);
        all[1].status = 200;
        assert!(
            said(false, false, &all, false)
                .unwrap()
                .contains("refusals")
        );
        all.remove(1);
        assert!(
            said(false, false, &all, false)
                .unwrap()
                .contains("refusals")
        );
    }

    #[test]
    fn a_write_needs_changed_rows_and_a_second_user_turned_down() {
        let mut all = vec![
            asked("no login", 401, false),
            asked("a changed login", 401, false),
            asked("another user", 403, true),
            asked("a user", 204, false),
        ];
        assert_eq!(said(true, true, &all, true), None);
        assert!(said(true, true, &all, false).is_some());
        all[2].status = 204;
        assert!(
            said(true, true, &all, true)
                .unwrap()
                .contains("second user")
        );
        // A route that names no row has no row of another user.
        assert_eq!(said(true, false, &all, true), None);
    }

    #[test]
    fn what_any_user_may_do_is_proven_only_with_its_rows_seen() {
        let asked = |other| {
            [
                asked("no login", 401, false),
                asked("a changed login", 401, false),
                asked("another user", other, true),
                asked("a user", 200, true),
            ]
        };
        let said = |other, any_user| {
            refused(&Seen {
                write: true,
                of_a_row: true,
                guarded: true,
                asked: &asked(other),
                wrote: true,
                hashed: None,
                token: None,
                any_user,
                bad_tokens: Ok(()),
            })
        };
        assert_eq!(said(200, Some(Ok(()))), None);
        assert!(said(200, None).unwrap().contains("second user"));
        let why = said(200, Some(Err("names the first user".into())));
        assert_eq!(why.unwrap(), "names the first user");
        // Neither a refusal nor the yes of the old app: as before.
        assert!(said(422, Some(Ok(()))).unwrap().contains("second user"));
        assert_eq!(said(403, None), None);
    }

    #[test]
    fn a_stored_hash_and_a_token_not_taken_are_not_proven() {
        let all = [asked("no login", 200, true), asked("a user", 200, true)];
        let seen = |hashed, token| {
            refused(&Seen {
                write: false,
                of_a_row: false,
                guarded: false,
                asked: &all,
                wrote: false,
                hashed,
                token,
                any_user: None,
                bad_tokens: Ok(()),
            })
        };
        assert_eq!(seen(None, Some(true)), None);
        assert!(
            seen(Some("it stores a password hash".into()), None)
                .unwrap()
                .contains("password hash")
        );
        assert!(seen(None, Some(false)).unwrap().contains("token"));
    }

    #[test]
    fn a_guarded_address_needs_every_bad_token_turned_down() {
        let mut seen = vec![
            asked("no login", 401, false),
            asked("a changed login", 401, false),
            asked("a user", 200, true),
        ];
        let said = |asked: &[Asked<'_>], bad_tokens| {
            super::refused(&Seen {
                write: false,
                of_a_row: false,
                guarded: true,
                asked,
                wrote: false,
                hashed: None,
                token: None,
                any_user: None,
                bad_tokens,
            })
        };
        let why = said(&seen, Ok(())).unwrap();
        assert!(why.contains("did not turn down an expired token"), "{why}");
        for who in tokens::PROBES {
            seen.push(asked(who, 401, false));
        }
        assert_eq!(said(&seen, Ok(())), None);
        seen.last_mut().unwrap().status = 200;
        assert!(said(&seen, Ok(())).unwrap().contains("another key"));
        let why = said(&seen, Err("no token".into())).unwrap();
        assert!(why.contains("could not be tried: no token"), "{why}");
    }
}
