// Calls the converted actions of the layered project directly, one scope each.
use crate::Model::{Category, Product, Review};
use crate::Reads::{CategoriesController, FacesController, LayersController};
use crate::conv_runtime::{AppResult, Scope};

fn bare(p: &Product) -> String {
    format!(
        "{}|{}|{}|{}|{:.4}|{}",
        p.Id,
        p.Name,
        p.Note.clone().unwrap_or_else(|| "<null>".to_owned()),
        p.Stock,
        p.Price,
        p.CategoryId
    )
}
fn told(r: &Review) -> String {
    format!("{}:{}:{}:{}", r.Id, r.ProductId, r.Stars, r.Text.clone().unwrap_or_else(|| "<null>".to_owned()))
}
fn all<T>(list: &[T], one: impl Fn(&T) -> String) -> String {
    list.iter().map(one).collect::<Vec<_>>().join(";")
}
fn whole(p: Option<Product>) -> String {
    p.map_or_else(
        || "<none>".to_owned(),
        |p| {
            let category = p.Category.as_ref().map_or_else(|| "-".to_owned(), |c| format!("{}:{}", c.Id, c.Name));
            format!("{} {category} [{}]", bare(&p), all(&p.Reviews, told))
        },
    )
}
fn say(label: String, result: AppResult<String>) {
    match result {
        Ok(result) => println!("{label}: {result}"),
        Err(e) => println!("{label}: {e:?}"),
    }
}

macro_rules! shelf {
    ($label:expr, |$c:ident| $body:expr) => {{
        let $c = CategoriesController::conv_new(&Scope::default()).expect("controller");
        let result: AppResult<String> = async { Ok($body) }.await;
        say($label.to_string(), result);
    }};
}
fn kind(c: Option<Category>) -> String {
    c.map_or_else(|| "<none>".to_owned(), |c| format!("{}:{}", c.Id, c.Name))
}

macro_rules! call {
    ($label:expr, |$c:ident| $body:expr) => {{
        let $c = LayersController::conv_new(&Scope::default()).expect("controller");
        let result: AppResult<String> = async { Ok($body) }.await;
        say($label.to_string(), result);
    }};
}

macro_rules! face {
    ($label:expr, |$c:ident| $body:expr) => {{
        let $c = FacesController::conv_new(&Scope::default()).expect("controller");
        let result: AppResult<String> = async { Ok($body) }.await;
        say($label.to_string(), result);
    }};
}

#[tokio::main]
async fn main() {
    for id in [1, 2, 4, 99] {
        call!(format!("product {id}"), |c| whole(c.Product(id).await?));
    }
    for id in [1, 2, 3, 9] {
        call!(format!("inCategory {id}"), |c| all(&c.InCategory(id).await?, bare));
    }
    for (s, t) in [(0, 3), (2, 4), (7, 5), (20, 1), (0, 0)] {
        call!(format!("page {s} {t}"), |c| all(&c.Page(s, t).await?, bare));
    }
    for n in [Some("a"), None, Some(""), Some("B"), Some("b"), Some("it's")] {
        let shown = n.unwrap_or("<null>");
        call!(format!("lines {shown}"), |c| all(&c.Lines(n.map(str::to_owned)).await?, |x| format!("{}|{}|{:.4}", x.Id, x.Name, x.Price)));
    }
    for n in ["apple", "APPLE", "éclair", "none"] {
        call!(format!("has {n}"), |c| c.Has(n.to_owned()).await?.to_string());
    }
    for n in [0, 5, 15, 100] {
        call!(format!("stocked {n}"), |c| c.Stocked(n).await?.to_string());
    }
    for id in [1, 2, 3, 4, 99] {
        call!(format!("full {id}"), |c| whole(c.Full(id).await?));
    }
    for id in [-1, 1, 4, 99] {
        call!(format!("keyed {id}"), |c| whole(c.Keyed(id).await?));
    }
    call!("stars", |c| all(&c.Stars().await?, told));
    for n in [1, 5, 9] {
        call!(format!("starCount {n}"), |c| c.StarCount(n).await?.to_string());
    }
    for n in [-1, 0, 5, 100] {
        call!(format!("cheap {n}"), |c| c.Cheap(n).await?.iter().map(ToString::to_string).collect::<Vec<_>>().join(","));
    }
    face!("names", |c| c.Names().await?.join(","));
    for n in ["tools", "TOOLS", "empty", "none"] {
        face!(format!("byName {n}"), |c| c.ByName(n.to_owned()).await?.map_or_else(|| "<none>".to_owned(), |x| format!("{}:{}", x.Id, x.Name)));
    }
    for n in [0, 3, 5, 6] {
        face!(format!("given {n}"), |c| all(&c.Given(n).await?, told));
    }
    shelf!("category names", |c| c.CategoryNames().await?.join(","));
    for n in ["tools", "TOOLS", "none"] {
        shelf!(format!("category {n}"), |c| kind(c.Category(n.to_owned()).await?));
    }
    shelf!("categories", |c| all(&c.Categories().await?, |x| format!("{}:{}", x.Id, x.Name)));
    shelf!("review count", |c| c.ReviewCount().await?.to_string());
    for id in [-1, 1, 3, 9] {
        shelf!(format!("by id {id}"), |c| kind(c.ById(id).await?));
    }
    shelf!("product count", |c| c.ProductCount().await?.to_string());
    for n in [0, 3, 6] {
        shelf!(format!("best {n}"), |c| all(&c.Best(n).await?, told));
    }
    shelf!("every review", |c| all(&c.EveryReview().await?, told));
    for id in [-1, 1, 3, 9] {
        shelf!(format!("found {id}"), |c| kind(c.Found(id).await?));
    }
    for (n, t) in [(0, None), (3, Some("r9")), (5, Some("")), (6, None)] {
        let shown = t.unwrap_or("<null>");
        shelf!(format!("matching {n} {shown}"), |c| all(&c.Matching(n, t.map(str::to_owned)).await?, told));
    }
    for n in ["tools", "TOOLS", "none"] {
        shelf!(format!("named {n}"), |c| kind(c.Named(n.to_owned()).await?));
        shelf!(format!("anyNamed {n}"), |c| c.AnyNamed(n.to_owned()).await?.to_string());
    }
    for n in [1, 5, 9] {
        shelf!(format!("countStars {n}"), |c| c.CountStars(n).await?.to_string());
    }
}
