// Row 2966: the converted RealWorld handlers, called directly (the transaction
// behaviour is not converted). The head is ../rust_main.rs. A handler that is still a
// stub panics with its BE-X code: that is "refused".
//   main steps <tx|bare> "op,slug,commentId,person ..."
//   main race  <tx|bare> <races.tsv>
use crate::conv_db::SIGNED_IN;
use crate::src::Conduit::Features::{
    Articles::Create as article_new, Articles::Delete as article, Articles::Details as article_get, Articles::Edit as article_edit, Comments::Create as comment_new,
    Comments::Delete as comment, Favorites::Add as favorite, Favorites::Delete as unfavorite,
    Followers::Add as follow, Followers::Delete as unfollow, Profiles::Details as profile,
};
use crate::src::Conduit::Infrastructure::ConduitContext::ConduitContext;

async fn handle(scope: &Scope, op: &str, slug: &str, id: i32) -> AppResult<String> {
    let slug = slug.to_owned();
    let json = |e| serde_json::to_string(&e).map_err(|_| AppError::internal("Serialize"));
    match op {
        "artdel" => {
            let mut h = (*article::QueryHandler::conv_make(scope)?).clone();
            h.Handle(article::Command { Slug: slug }).await.map(|()| "done".to_owned())
        }
        "comdel" => {
            let mut h = (*comment::QueryHandler::conv_make(scope)?).clone();
            h.Handle(comment::Command { Slug: slug, Id: id }).await.map(|()| "done".to_owned())
        }
        "favadd" => {
            let h = (*favorite::QueryHandler::conv_make(scope)?).clone();
            json(h.Handle(favorite::Command { Slug: slug }).await?)
        }
        "favdel" => {
            let mut h = (*unfavorite::QueryHandler::conv_make(scope)?).clone();
            json(h.Handle(unfavorite::Command { Slug: slug }).await?)
        }
        "folad" => {
            let mut h = (*follow::QueryHandler::conv_make(scope)?).clone();
            json2(h.Handle(follow::Command { Username: slug }).await?)
        }
        "foldel" => {
            let mut h = (*unfollow::QueryHandler::conv_make(scope)?).clone();
            json2(h.Handle(unfollow::Command { Username: slug }).await?)
        }
        "prof" => {
            let mut h = (*profile::QueryHandler::conv_make(scope)?).clone();
            json2(h.Handle(profile::Query { Username: slug }).await?)
        }
        "comnew" => {
            let p = payload(&slug);
            let command: comment_new::Command = request_of(serde_json::json!(
                { "slug": p["slug"], "model": { "comment": { "body": p["body"] } } }))?;
            let mut h = (*comment_new::Handler::conv_make(scope)?).clone();
            json2(h.Handle(command).await?)
        }
        "artnew" => {
            let p = payload(&slug);
            let command: article_new::Command = request_of(serde_json::json!({ "article": {
                "title": p["title"], "description": p["description"], "body": p["body"], "tagList": p["tags"] } }))?;
            let mut h = (*article_new::Handler::conv_make(scope)?).clone();
            json2(h.Handle(command).await?)
        }
        "artget" => {
            let h = (*article_get::QueryHandler::conv_make(scope)?).clone();
            json2(h.Handle(article_get::Query { Slug: slug }).await?)
        }
        "artedit" => {
            // Built directly: a tagList that is absent is not the same as [] or null.
            let (slug, name) = slug.split_once(':').unwrap();
            let p = edit_payload(name);
            let text = |k: &str| p.get(k).and_then(|v| v.as_str()).map(str::to_owned);
            let mut data = article_edit::ArticleData {
                _tagList: None, Title: text("title"), Description: text("description"), Body: text("body"), TagListSet: false,
            };
            if let Some(tags) = p.get("tagList") {
                data.set_TagList(request_of(tags.clone())?)?;
            }
            let command = article_edit::Command { Model: article_edit::Model { Article: data }, Slug: slug.to_owned() };
            let mut h = (*article_edit::Handler::conv_make(scope)?).clone();
            json2(h.Handle(command).await?)
        }
        other => panic!("no op {other}"),
    }
}

fn json2<T: serde::Serialize>(value: T) -> AppResult<String> {
    serde_json::to_string(&value).map_err(|_| AppError::internal("Serialize"))
}

// The request types cannot hold every payload (a null tag): not something the handler can do.
fn request_of<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> AppResult<T> {
    serde_json::from_value(value).map_err(|_| AppError::internal("refused: request type cannot hold it"))
}

fn edit_payload(named: &str) -> serde_json::Value {
    let (name, n) = named.split_once('@').unwrap_or((named, ""));
    let all: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::env::var("RW_PAYLOADS").unwrap()).unwrap()).unwrap();
    serde_json::from_str(&all[name]["article"].to_string().replace("{n}", n)).unwrap()
}

// As the judge's Named: "name@x" puts x for {n}.
fn payload(named: &str) -> serde_json::Value {
    let (name, n) = named.split_once('@').unwrap_or((named, ""));
    let all: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(std::env::var("RW_PAYLOADS").unwrap()).unwrap()).unwrap();
    let fill = |v: &str| v.replace("{n}", n).replace("{long}", &"abcdefghij".repeat(10000));
    let mut p = all[name].clone();
    for (_, v) in p.as_object_mut().unwrap() {
        match v {
            serde_json::Value::String(s) => *s = fill(s),
            serde_json::Value::Array(list) => for item in list {
                if let serde_json::Value::String(s) = item {
                    *s = fill(s);
                }
            },
            _ => {}
        }
    }
    p
}

// A panic of a stub is "refused"; any other panic is a result.
fn panicked(error: tokio::task::JoinError) -> String {
    let said = error.into_panic();
    let text = said.downcast_ref::<&str>().map(|s| (*s).to_owned())
        .or_else(|| said.downcast_ref::<String>().cloned()).unwrap_or_default();
    if text.contains("BE-X") { "refused".to_owned() } else { "panicked".to_owned() }
}

// One request: its own scope, so its own context. With "tx" the handler runs inside the
// transaction the behaviour would open (serializable on SQLite, read committed else).
async fn request(tx: bool, serializable: bool, step: String) -> AppResult<String> {
    let p: Vec<String> = step.split(',').map(str::to_owned).collect();
    let claims = match p[3].as_str() {
        "0" => Vec::new(),
        person => vec![("sub".to_owned(), format!("user:{person}"))],
    };
    SIGNED_IN
        .scope(claims, async move {
            let scope = Scope::default();
            let id: i32 = p[2].parse().unwrap();
            if !tx {
                return handle(&scope, &p[0], &p[1], id).await;
            }
            let context = scope.get(|| {
                Ok(crate::conv_db::Context::<ConduitContext>::new(
                    &["ConnectionStrings:Conduit", "Conduit_ConnectionString"],
                    Some("Data Source=realworld.db"),
                ))
            })?;
            context.begin(serializable).await.map_err(|_| AppError::internal("DbException"))?;
            match handle(&scope, &p[0], &p[1], id).await {
                Ok(v) => {
                    context.commit().await.map_err(|_| AppError::internal("DbException"))?;
                    Ok(v)
                }
                Err(e) => {
                    let _ = context.rollback().await;
                    Err(e)
                }
            }
        })
        .await
}

fn outcome(result: &AppResult<String>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(e) => kind(e),
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let tx = args[2] == "tx";
    let serializable = std::env::var("RW_SERIALIZABLE").is_ok_and(|v| v == "1");
    if args[1] == "steps" {
        for step in args[3].split(' ') {
            let run = tokio::spawn(request(tx, serializable, step.to_owned()));
            match tokio::time::timeout(std::time::Duration::from_secs(20), run).await {
                Ok(Ok(result)) => say(result),
                Ok(Err(e)) => println!("return: -\nerror: {}", panicked(e)),
                Err(_) => println!("return: -\nerror: TIMEOUT"),
            }
        }
        return;
    }
    let mut n = 0;
    for line in std::fs::read_to_string(&args[3]).unwrap().lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let rounds: usize = f[1].parse().unwrap();
        let mut tally = std::collections::BTreeMap::<String, usize>::new();
        for _ in 0..rounds {
            let pair: Vec<_> = f[2]
                .split(' ')
                .map(|s| s.replace("{a}", &format!("k{n}")).replace("{c}", &(n + 1001).to_string()))
                .map(|s| tokio::spawn(request(tx, serializable, s)))
                .collect();
            n += 1;
            let all = async {
                let mut said = Vec::new();
                for run in pair {
                    said.push(run.await.map_or_else(panicked, |r| outcome(&r)));
                }
                said
            };
            let key = match tokio::time::timeout(std::time::Duration::from_secs(30), all).await {
                Ok(mut said) => {
                    said.sort();
                    said.join(" | ")
                }
                Err(_) => "TIMEOUT".to_owned(),
            };
            let hung = key == "TIMEOUT";
            *tally.entry(key).or_default() += 1;
            if hung {
                break;
            }
        }
        for (key, count) in tally {
            println!("{}\t{count}\t{key}", f[0]);
        }
    }
}
