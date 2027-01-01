// The converted handler of `GET /tags`, called directly (the route is closed).
use crate::conv_runtime::net_json;
use crate::src::Conduit::Features::Articles::Details as details;
use crate::src::Conduit::Features::Articles::List as articles;
use crate::src::Conduit::Features::Comments::List as comments;
use crate::src::Conduit::Features::Profiles::Details as profiles;
use crate::src::Conduit::Features::Tags::List::{Query, QueryHandler};

#[tokio::main]
async fn main() {
    let handler = QueryHandler::conv_make(&crate::conv_runtime::Scope::default()).expect("handler");
    let envelope = handler.Handle(Query {}).await.expect("read");
    println!("tags: {}", envelope.Tags.join(","));
    for slug in ["one", "bare", "none"] {
        let handler = comments::QueryHandler::conv_make(&crate::conv_runtime::Scope::default()).expect("handler");
        match handler.Handle(comments::Query { Slug: slug.to_owned() }).await {
            Ok(envelope) => {
                let rows: Vec<String> = envelope
                    .Comments
                    .iter()
                    .map(|c| {
                        let author = c.Author.as_ref().map_or_else(
                            || "-".to_owned(),
                            |a| {
                                let show = |v: &Option<String>| v.clone().unwrap_or_else(|| "<null>".to_owned());
                                format!("{}|{}|{}", show(&a.Username), show(&a.Bio), show(&a.Image))
                            },
                        );
                        format!("{}|{}|{}|{author}", c.CommentId, c.Body.clone().unwrap_or_else(|| "<null>".to_owned()), c.CreatedAt.format("%Y-%m-%d %H:%M:%S%.6f"))
                    })
                    .collect();
                println!("comments {slug}: {}", rows.join(";"));
            }
            Err(e) => {
                let text = format!("{e:?}");
                println!("comments {slug}: {}", if text.contains("404") { "404".to_owned() } else { text });
            }
        }
    }
    // `GET /profiles/{username}`, as JSON text. `B2Q_CLAIM` stands in for the
    // login rules (run.sh puts it into the copy of `signed_in_claim`).
    for current in [None, Some("user:1"), Some("user:2"), Some("user:99")] {
        for username in ["amit", "Zoë", "none"] {
            // SAFETY: nothing else of this program touches the environment meanwhile.
            unsafe {
                match current {
                    Some(claim) => std::env::set_var("B2Q_CLAIM", claim),
                    None => std::env::remove_var("B2Q_CLAIM"),
                }
            }
            let handler = profiles::QueryHandler::conv_make(&crate::conv_runtime::Scope::default()).expect("handler");
            let shown = current.map_or("nobody", |c| c.trim_start_matches("user:"));
            match handler.Handle(profiles::Query { Username: username.to_owned() }).await {
                Ok(envelope) => println!("profile {username} as {shown}: {}", json(&envelope)),
                Err(e) => {
                    let text = format!("{e:?}");
                    println!("profile {username} as {shown}: {}", if text.contains("404") { "404".to_owned() } else { text });
                }
            }
        }
    }
    // `GET /articles/{slug}`.
    for (current, shown) in signed() {
        for slug in ["one", "bare", "tags", "tie1", "orphan", "none"] {
            sign_in(current);
            let handler = details::QueryHandler::conv_make(&crate::conv_runtime::Scope::default()).expect("handler");
            match handler.Handle(details::Query { Slug: slug.to_owned() }).await {
                Ok(envelope) => println!("article {slug} as {shown}: {}", json(&envelope)),
                Err(e) => println!("article {slug} as {shown}: {}", refused(e)),
            }
        }
    }
    // `GET /articles` and `/articles/feed`, then the same with no article left.
    lists("").await;
    empty().await;
    lists("empty ").await;
    // The 404 body, through the converted error handler.
    sign_in(None);
    let handler = details::QueryHandler::conv_make(&crate::conv_runtime::Scope::default()).expect("handler");
    let error = handler.Handle(details::Query { Slug: "none".to_owned() }).await.err().expect("404");
    let answer = axum::response::IntoResponse::into_response(error);
    let answer = crate::conv_routes::conv_on_error(answer).await;
    let status = answer.status().as_u16();
    let body = axum::body::to_bytes(answer.into_body(), 4096).await.expect("body");
    println!("body none: {status} {}", String::from_utf8_lossy(&body));
}

/// Takes every article and what hangs on it out of the database.
async fn empty() {
    let address = std::env::var("ConnectionStrings__Conduit").expect("address");
    let db = crate::conv_db::Db::open(&address).await.expect("open");
    let mut session = db.session().await.expect("session");
    for table in ["ArticleTags", "ArticleFavorites", "Comments", "Articles"] {
        session.execute(&format!("DELETE FROM \"{table}\""), &[]).await.expect("delete");
    }
}

async fn lists(label: &str) {
    type Case = (&'static str, Option<&'static str>, Option<&'static str>, Option<&'static str>, Option<i32>, Option<i32>);
    let cases: [Case; 21] = [
        ("all", None, None, None, None, None),
        ("tag", Some("a"), None, None, None, None),
        ("tag z", Some("z"), None, None, None, None),
        ("no tag", Some("nothing"), None, None, None, None),
        ("blank", Some("  "), Some(""), Some(" "), None, None),
        ("author", None, Some("amit"), None, None, None),
        ("author 2", None, Some("Zoë"), None, None, None),
        ("no author", None, Some("nobody"), None, None, None),
        ("fan", None, None, Some("amit"), None, None),
        ("fan 2", None, None, Some("Zoë"), None, None),
        ("no fan", None, None, Some("nobody"), None, None),
        ("all three", Some("a"), Some("amit"), Some("Zoë"), None, None),
        ("tag author", Some("mid"), Some("Zoë"), None, None, None),
        ("tag fan", Some("a"), None, Some("amit"), None, None),
        ("author fan", None, Some("Zoë"), Some("Zoë"), None, None),
        ("limit 0", None, None, None, Some(0), None),
        ("limit 2", None, None, None, Some(2), None),
        ("page 2", None, None, None, Some(2), Some(2)),
        ("offset", None, None, None, None, Some(3)),
        ("far", None, None, None, Some(5), Some(1000)),
        ("tag page", Some("a"), None, None, Some(1), Some(1)),
    ];
    for (current, shown) in signed() {
        for feed in [false, true] {
            for (name, tag, author, fan, limit, offset) in cases {
                sign_in(current);
                let handler = articles::QueryHandler::conv_make(&crate::conv_runtime::Scope::default()).expect("handler");
                let owned = |v: Option<&str>| v.map(str::to_owned);
                let query = articles::Query { Tag: owned(tag), Author: owned(author), FavoritedUsername: owned(fan), Limit: limit, Offset: offset, IsFeed: feed };
                let kind = if feed { "feed" } else { "list" };
                match handler.Handle(query).await {
                    Ok(envelope) => println!("{label}{kind} {name} as {shown}: {}", json(&envelope)),
                    Err(e) => {
                        let text = format!("{e:?}");
                        println!("{label}{kind} {name} as {shown}: {}", if text.contains("401") { "401".to_owned() } else { text });
                    }
                }
            }
        }
    }
}

fn json<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(net_json::to_vec(value).expect("json")).expect("text")
}

fn refused(e: crate::conv_runtime::AppError) -> String {
    let text = format!("{e:?}");
    if text.contains("404") { "404".to_owned() } else { text }
}

fn signed() -> [(Option<&'static str>, &'static str); 4] {
    [(None, "nobody"), (Some("user:1"), "1"), (Some("user:2"), "2"), (Some("user:99"), "99")]
}

fn sign_in(claim: Option<&str>) {
    // SAFETY: nothing else of this program touches the environment meanwhile.
    unsafe {
        match claim {
            Some(claim) => std::env::set_var("B2Q_CLAIM", claim),
            None => std::env::remove_var("B2Q_CLAIM"),
        }
    }
}
