//! The running app (PLAN-V2 3.4), shown: the old app in the locked box, the
//! converted one in front of it in the same box, on a test database. Every
//! address is asked through the front and of the old app directly, each from
//! the same start, and the answers are compared as [`super::compare`] does.

use std::io;
use std::os::unix::fs::PermissionsExt as _;

use conv_core::stamp;

use super::*;

/// The use of the front waits for its security review; the generated
/// `conv_front.rs` holds the same switch.
pub const KARAN_REVIEWED_FRONT: bool = false;

/// Said by every way to use the front until then.
pub const NOT_REVIEWED: &str = "the front to the old app is switched off until its security \
                                review; until then routes that are not converted answer 501";

/// Below the copy of the source of the box.
const FOLDER: &str = "conv-front";

/// The new app that stands before the old one.
pub(super) struct Beside {
    program: Vec<u8>,
    /// Below [`FOLDER`]: the report, the list and what the list is of.
    with: Vec<stamp::File>,
}

impl Beside {
    /// Puts the new app into the box and says how the shell is to start both:
    /// the old app as it was, and the front beside it.
    pub(super) fn place(
        &self,
        boxed: &LockedBox,
        old: Port,
        front: Port,
        env: &mut Vec<(String, String)>,
    ) -> Result<Vec<String>, String> {
        let folder = boxed.source_dir().join(FOLDER);
        let program = folder.join("app");
        let report = folder.join(".converter/report.json");
        let put = || -> io::Result<()> {
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir(&folder)?;
            for (name, content) in &self.with {
                let file = folder.join(name);
                if let Some(parent) = file.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(file, content)?;
            }
            fs::write(&program, &self.program)?;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o700))
        };
        put().map_err(|e| format!("the new app cannot be put into the box: {e}"))?;
        env.extend(
            [
                ("ADDR", format!("127.0.0.1:{}", front.number())),
                ("CONV_OLD_APP", format!("http://127.0.0.1:{}", old.number())),
                ("CONV_FRONT_REPORT", report.display().to_string()),
                ("CONV_FRONT_SAYS", "1".into()),
                (
                    "CONV_FRONT_SOURCE",
                    folder.join("source").display().to_string(),
                ),
            ]
            .map(|(name, value)| (name.to_string(), value)),
        );
        let program = program.to_str().ok_or("not a path")?.to_string();
        // `$0` is the front; the rest is how the old app is started.
        Ok(vec!["-c".into(), "\"$@\" & exec \"$0\"".into(), program])
    }
}

/// One address, asked both ways.
#[derive(Debug)]
pub struct Line {
    pub method: String,
    pub path: String,
    /// `rust` or `old`, as the front said; `?` where it did not.
    pub side: String,
    /// Who asked, the status of the old app asked directly, and through the front.
    pub statuses: Vec<(String, u16, u16)>,
    pub differences: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Shown {
    pub lines: Vec<Line>,
    pub notes: Vec<String>,
}

impl Shown {
    pub fn words(&self) -> Vec<String> {
        let mut out = vec!["Through the front, against the old app asked directly:".to_string()];
        for line in &self.lines {
            let statuses: Vec<String> = line
                .statuses
                .iter()
                .map(|(who, old, front)| format!("{who} {old}/{front}"))
                .collect();
            out.push(format!(
                "  {} {}: {}, {} ({})",
                judge::plain(&line.method),
                judge::plain(&line.path),
                if line.side == "rust" {
                    "Rust"
                } else {
                    "old app"
                },
                if line.differences.is_empty() {
                    "same"
                } else {
                    "different"
                },
                statuses.join(", ")
            ));
            for difference in line.differences.iter().take(4) {
                out.push(format!("    {}", judge::plain(difference)));
            }
        }
        let rust = self.lines.iter().filter(|l| l.side == "rust").count();
        let same = self
            .lines
            .iter()
            .filter(|l| l.differences.is_empty())
            .count();
        out.push(format!(
            "{} addresses asked: {rust} answered by Rust, {} by the old app; {same} the same as \
             the old app, {} different.",
            self.lines.len(),
            self.lines.len() - rust,
            self.lines.len() - same
        ));
        out.extend(
            self.notes
                .iter()
                .map(|n| format!("Note: {}", judge::plain(n))),
        );
        out
    }
}

/// What one run showed: an answer for each request, what was written to the
/// databases, and how a token of an answer was taken afterwards.
struct Round {
    replies: Vec<Option<Reply>>,
    passed_on: Vec<String>,
}

/// One request of the run.
struct Sent {
    route: usize,
    who: &'static str,
    by: As,
    body: Option<String>,
}

fn requests_of(planned: &[Planned], users: usize) -> Vec<Sent> {
    let mut all = Vec::new();
    // What reads first, what deletes last, so that there is something to read.
    let rank = |p: &Planned| match p.method.as_str() {
        "GET" => 0,
        "DELETE" => 2,
        _ => 1,
    };
    // Of the deletes, a row of a row before the row it belongs to.
    let deep = |p: &Planned| std::cmp::Reverse(p.path.matches('{').count());
    let mut order: Vec<usize> = (0..planned.len()).collect();
    order.sort_by_key(|i| (rank(&planned[*i]), deep(&planned[*i])));
    for route in order {
        let planned = &planned[route];
        let body = match &planned.body {
            Body::Json(value) => Some(
                if requests::is_one_of(planned, &["register", "signup", "users"]) {
                    requests::as_user(&planned.body, "made-up-new").to_string()
                } else if requests::is_one_of(planned, &["login", "signin"]) {
                    requests::as_user(&planned.body, "made-up-user-a").to_string()
                } else {
                    value.to_string()
                },
            ),
            _ => None,
        };
        let mut ask = |who, by| {
            all.push(Sent {
                route,
                who,
                by,
                body: body.clone(),
            });
        };
        ask("no login", As::Nobody);
        if users > 0 {
            ask("a changed login", As::Changed);
            ask("a user", As::User(0));
        }
    }
    all
}

/// The token in an answer of the new app, sent with a request that the old app
/// answers behind a login: taken as written, and turned down when changed.
fn passed_on(
    at: &Talk<'_>,
    sign: &SignIn,
    planned: &[Planned],
    replies: &[(String, &Reply)],
) -> Vec<String> {
    let token = replies
        .iter()
        .filter(|(_, r)| r.headers.get("x-conv-side").is_some_and(|s| s == "rust"))
        .find_map(|(_, r)| token_in(&serde_json::from_slice(&r.body).ok()?, 0));
    let Some(token) = token else {
        return vec!["no answer of Rust holds a token, so that direction was not seen".into()];
    };
    // A route behind a login that Rust does not answer: found by asking it.
    for p in planned.iter().filter(|p| p.guarded && p.method == "PUT") {
        let body = match &p.body {
            Body::Json(value) => Some(value.to_string()),
            _ => None,
        };
        let (line, _) = sign.written(at, &token);
        let ask = |login: &str| at.send(&p.method, &p.sent, Some(login), body.as_deref());
        let (Some(taken), Some(refused)) = (ask(&line), ask(&tampered(&line))) else {
            continue;
        };
        let side = taken
            .headers
            .get("x-conv-side")
            .cloned()
            .unwrap_or_default();
        return vec![format!(
            "a token written by a Rust answer, sent to {} {} ({side} side): {}; the same token \
             changed: {}",
            p.method, p.path, taken.status, refused.status
        )];
    }
    vec!["no address behind a login to send a token of Rust to".into()]
}

fn round(
    run: &mut Run<'_>,
    app: &App,
    found: &Found,
    planned: &[Planned],
    sent: &[Sent],
) -> Result<(Round, Rows, Places), String> {
    let connections = app.needs.files();
    let ((mut told, users), rows, mut places) = session(
        run,
        app,
        |at| {
            let users = found.sign.users(at).0;
            let changed = users.first().map(|u| tampered(u));
            let replies: Vec<Option<Reply>> = sent
                .iter()
                .map(|s| {
                    let route = &planned[s.route];
                    let login = match s.by {
                        As::User(n) => Some(users.get(n).map_or(WRONG, String::as_str)),
                        As::Changed => Some(changed.as_deref().unwrap_or(WRONG)),
                        _ => None,
                    };
                    at.send(&route.method, &route.sent, login, s.body.as_deref())
                })
                .collect();
            let passed = match app.front {
                Some(_) => {
                    let named: Vec<(String, &Reply)> = sent
                        .iter()
                        .zip(&replies)
                        .filter(|(s, _)| matches!(s.by, As::User(_)))
                        .filter_map(|(s, r)| Some((planned[s.route].path.clone(), r.as_ref()?)))
                        .collect();
                    passed_on(at, &found.sign, planned, &named)
                }
                None => Vec::new(),
            };
            (
                Round {
                    replies,
                    passed_on: passed,
                },
                users,
            )
        },
        |run, boxed| read_rows(run, boxed, connections),
    )?;
    let changed = users.first().map(|first| tampered(first));
    let logins: Vec<String> = users.iter().cloned().chain(changed).collect();
    places.extend(secrets(&logins).map(|s| (s, judge::LOGIN)));
    if users.len() < found.users {
        told.passed_on
            .push("a made-up user could not sign in again".into());
    }
    Ok((told, rows, places))
}

/// The converted app and what it is asked.
pub struct New<'a> {
    pub routes: &'a [Route],
    /// Built with the switch of its front on.
    pub program: &'a Path,
    /// The converted project, with its report and, once compared, the list of
    /// what is proven.
    pub out: &'a Path,
}

/// What the front reads: the report, the list, and the code and source that the
/// list is of, so that it can tell for itself that they are those.
fn taken(out: &Path, source: &Path) -> Result<Vec<stamp::File>, String> {
    let read = |name: &str| {
        fs::read(out.join(name))
            .map(|bytes| (name.to_string(), bytes))
            .map_err(|e| format!("{name} cannot be read: {e}"))
    };
    let mut all = vec![read(".converter/report.json")?, read("Cargo.toml")?];
    all.extend(read(".converter/proven.json").ok());
    let below = |folder: &str, files: Option<Vec<stamp::File>>| {
        let files = files.ok_or_else(|| format!("{folder} cannot all be read"))?;
        Ok::<_, String>(
            files
                .into_iter()
                .map(|(name, content)| (format!("{folder}/{name}"), content))
                .collect::<Vec<_>>(),
        )
    };
    all.extend(below("src", stamp::files(&out.join("src"), |_| true))?);
    if let Ok(lock) = fs::read(out.join("Cargo.lock")) {
        all.push(("Cargo.lock".into(), lock));
    }
    all.extend(below("source", stamp::files(source, stamp::source_file))?);
    Ok(all)
}

/// Builds the old app, then asks every address of `routes` directly and through
/// the front.
pub fn show(
    consent: Consent,
    old_source: &Path,
    app: Option<&str>,
    new: &New<'_>,
    cancel: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<Shown, String> {
    let New {
        routes,
        program,
        out,
    } = *new;
    let dotnet = preflight::dotnet_root().ok_or(".NET is not installed")?;
    let mut old = built(consent, old_source, app, cancel, say)?;
    let mut run = Run {
        consent,
        dotnet,
        key: oldapp::test_key().map_err(|e| e.to_string())?,
        seed: Vec::new(),
        cancel,
        left_behind: Vec::new(),
        again: None,
        ran_out: 0,
    };
    say("Asking the old app directly");
    let actions = bodies::actions(old_source);
    let found = seed(&mut run, &old, routes, &actions)?;
    let planned = plan_of(&found, routes, &actions);
    let sent = requests_of(&planned, found.users);
    let start = start(&mut run, &old, Some(&found.sign))?;
    let (direct, direct_rows, direct_places) = round(&mut run, &old, &found, &planned, &sent)?;
    old.front = Some(Beside {
        program: fs::read(program).map_err(|e| format!("the new app cannot be read: {e}"))?,
        with: taken(out, old_source)?,
    });
    say("Asking the same through the front");
    let mut through = round(&mut run, &old, &found, &planned, &sent);
    let mut keys = Vec::new();
    while let Some(name) = through.as_ref().err().and_then(|why| given(&mut old, why)) {
        keys.push(made_up(&name));
        through = round(&mut run, &old, &found, &planned, &sent);
    }
    let (through, front_rows, front_places) = through?;

    let now = now();
    let evened = |round: &Round, rows: &Rows, places: Places| {
        let mut evener = Evener::new(places, now);
        let rows = evener.rows(&start.changes(rows).rows);
        let replies: Vec<Option<Even>> = round
            .replies
            .iter()
            .map(|r| {
                r.as_ref().map(|r| {
                    let mut r = r.clone();
                    r.headers.remove("x-conv-side");
                    evener.reply(&r)
                })
            })
            .collect();
        (replies, rows)
    };
    let (old_replies, old_rows) = evened(&direct, &direct_rows, direct_places);
    let (new_replies, new_rows) = evened(&through, &front_rows, front_places);
    let mut done = Shown {
        notes: keys,
        ..Shown::default()
    };
    for (at, p) in planned.iter().enumerate() {
        let mut line = Line {
            method: p.method.clone(),
            path: p.path.clone(),
            side: "?".into(),
            statuses: Vec::new(),
            differences: Vec::new(),
        };
        for (n, s) in sent.iter().enumerate().filter(|(_, s)| s.route == at) {
            let status = |r: &Option<Reply>| r.as_ref().map_or(0, |r| r.status);
            line.statuses.push((
                s.who.into(),
                status(&direct.replies[n]),
                status(&through.replies[n]),
            ));
            let side = through.replies[n]
                .as_ref()
                .and_then(|r| r.headers.get("x-conv-side"));
            if let Some(side) = side {
                line.side = side.clone();
            }
            let said = judge::replies(old_replies[n].as_ref(), new_replies[n].as_ref());
            line.differences
                .extend(said.iter().map(|d| format!("{}: {d}", s.who)));
        }
        done.lines.push(line);
    }
    let rows = judge::rows(&old_rows, &new_rows);
    done.notes.push(match rows.first() {
        None => "the database holds the same changes after both runs".into(),
        Some(one) => format!("the database differs after the two runs: {one}"),
    });
    done.notes.extend(through.passed_on);
    Ok(done)
}
