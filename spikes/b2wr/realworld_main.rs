// RealWorld's own converted delete and favourite handlers, called as a signed-in request
// would call them: `main <case>`. The head (kind, say) is rust_main.rs.
use crate::conv_db::SIGNED_IN;
use crate::src::Conduit::Features::{
    Articles::Delete as article, Comments::Delete as comment, Favorites::Add as favorite,
    Favorites::Delete as unfavorite,
};

async fn article_delete(slug: &str) -> AppResult<String> {
    let mut handler = (*article::QueryHandler::conv_make(&Scope::default())?).clone();
    let command = article::Command {
        Slug: slug.to_owned(),
    };
    handler.Handle(command).await.map(|()| "done".to_owned())
}

async fn comment_delete(slug: &str, id: i32) -> AppResult<String> {
    let mut handler = (*comment::QueryHandler::conv_make(&Scope::default())?).clone();
    let command = comment::Command {
        Slug: slug.to_owned(),
        Id: id,
    };
    handler.Handle(command).await.map(|()| "done".to_owned())
}

async fn favorite_add(slug: &str) -> AppResult<String> {
    let handler = (*favorite::QueryHandler::conv_make(&Scope::default())?).clone();
    let command = favorite::Command {
        Slug: slug.to_owned(),
    };
    handler.Handle(command).await.map(|_| "done".to_owned())
}

async fn favorite_delete(slug: &str) -> AppResult<String> {
    let mut handler = (*unfavorite::QueryHandler::conv_make(&Scope::default())?).clone();
    let command = unfavorite::Command {
        Slug: slug.to_owned(),
    };
    handler.Handle(command).await.map(|_| "done".to_owned())
}

#[tokio::main]
async fn main() {
    let case = std::env::args().nth(1).unwrap_or_default();
    // (slug, comment id, signed-in person) as the case of the same name in app/Writes.cs.
    let (slug, id, person) = match case.as_str() {
        "ArticleDelete" | "ArticleDeleteTwice" => ("one", None, 1),
        "ArticleDeleteNotOwner" => ("one", None, 2),
        "ArticleDeleteMissing" => ("none", None, 1),
        "ArticleDeleteHalfFailed" => ("locked", None, 1),
        "CommentDelete" | "CommentDeleteTwice" => ("one", Some(1), 2),
        "CommentDeleteNotOwner" => ("one", Some(1), 1),
        "CommentDeleteMissing" => ("one", Some(99), 2),
        "CommentDeleteNoArticle" => ("none", Some(1), 2),
        // The b2wr cases whose writes these two handlers make.
        "FavoriteHandler" => ("two", None, 2),
        "FavoriteRemove" => ("one", None, 2),
        other => panic!("no case {other}"),
    };
    let claims = vec![("sub".to_owned(), format!("user:{person}"))];
    SIGNED_IN
        .scope(claims, async move {
            let (adds, removes) = (case == "FavoriteHandler", case == "FavoriteRemove");
            let call = || async move {
                if adds {
                    return favorite_add(slug).await;
                }
                if removes {
                    return favorite_delete(slug).await;
                }
                match id {
                    Some(id) => comment_delete(slug, id).await,
                    None => article_delete(slug).await,
                }
            };
            if case.ends_with("Twice") {
                if let Err(e) = call().await {
                    return say(Err(e));
                }
            }
            say(call().await);
        })
        .await;
}
