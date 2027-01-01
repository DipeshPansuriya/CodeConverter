// The same lines through the converted types and validators.

fn run<T: serde::de::DeserializeOwned>(body: &str, check: impl Fn(&T, &mut Vec<crate::conv_runtime::ValidationFailure>) -> crate::conv_runtime::AppResult<()>) -> String {
    let Ok(message) = serde_json::from_str::<T>(body) else {
        return "unread".to_string();
    };
    let mut failures = Vec::new();
    if check(&message, &mut failures).is_err() {
        return "null reference".to_string();
    }
    let all: Vec<[String; 2]> = failures.into_iter().map(|f| [f.property_name, f.error_message]).collect();
    serde_json::to_string(&all).unwrap_or_default()
}
macro_rules! judged {
    ($body:expr, $message:ident, $validator:ident) => {
        run::<src_models::$message>($body, |m, f| src_models::$validator::new()?.conv_validate(m, "", f))
    };
}
// The binder of a route (row 2983): the body through `RawBody::read`, with the
// table the converter writes for `Change` (every member nullable).
use crate::conv_runtime::{Shape, member};
const BOUND: crate::conv_runtime::Types = &[
    &[member("article", "Article", false, false, Shape::Object(1))],
    &[
        member("body", "Body", false, false, Shape::Value),
        member("tagList", "TagList", false, false, Shape::List(&Shape::Value)),
        member("title", "Title", false, false, Shape::Value),
        member("bio", "Bio", false, false, Shape::Value),
    ],
];
fn bind(body: &str) -> String {
    use axum::extract::FromRequest;
    let request = axum::http::Request::put("/bind")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()));
    let (Ok(request), Ok(runtime)) = (request, tokio::runtime::Builder::new_current_thread().build())
    else {
        return "no request".to_string();
    };
    let read = runtime.block_on(crate::conv_runtime::RawBody::from_request(request, &()));
    let Ok(Ok(change)) = read.map(|raw| raw.read::<src_models::Change>(BOUND, "change")) else {
        return "unread".to_string();
    };
    match change.Article {
        None => "{}".to_string(),
        Some(a) => serde_json::json!({
            "body": a.Body, "tagList": a._tagList, "title": a._title, "bio": a._bio,
            "tagListSet": a.TagListSet, "titleSet": a.TitleSet,
        })
        .to_string(),
    }
}
fn main() {
    for line in std::io::stdin().lines() {
        let line = line.unwrap_or_default();
        let (name, body) = line.split_once('\t').unwrap_or((&line, ""));
        let said = match name {
            "Register" => judged!(body, Register, RegisterValidator),
            "Names" => judged!(body, Names, NamesValidator),
            "Suffix" => judged!(body, Suffix, SuffixValidator),
            "Pattern" => judged!(body, Pattern, PatternValidator),
            "Basket" => judged!(body, Basket, BasketValidator),
            "Stops" => judged!(body, Stops, StopsValidator),
            "Deep" => judged!(body, Deep, DeepValidator),
            "Change" => judged!(body, Change, ChangeValidator),
            "Bind" => bind(body),
            _ => "no such type".to_string(),
        };
        println!("{said}");
    }
}
