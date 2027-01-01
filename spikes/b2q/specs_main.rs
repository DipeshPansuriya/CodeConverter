// Calls the converted actions of the specification project (row 3028).
use crate::Model::{Category, Product, Review};
use crate::Reads::SpecsController;
use crate::Repositories::{EfRepository_Product, IRepository_Product as _};
use crate::conv_runtime::{AppResult, Scope};

fn bare(p: &Product) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}",
        p.Id,
        p.Name,
        p.Note.clone().unwrap_or_else(|| "<null>".to_owned()),
        p.Stock,
        p.CategoryId,
        p.Grade.map_or_else(|| "<null>".to_owned(), |g| g.to_string())
    )
}
fn told(r: &Review) -> String {
    format!("{}:{}:{}", r.Id, r.ProductId, r.Stars)
}
fn all<T>(list: &[T], one: impl Fn(&T) -> String) -> String {
    list.iter().map(one).collect::<Vec<_>>().join(";")
}
fn whole(p: Option<Product>) -> String {
    p.map_or_else(|| "<none>".to_owned(), |p| format!("{} [{}]", bare(&p), all(&p.Reviews, told)))
}
fn kind(c: &Category) -> String {
    format!("{}:{}", c.Id, c.Name)
}
fn or_none(n: Option<i32>) -> String {
    n.map_or_else(String::new, |n| n.to_string())
}
fn say(label: String, result: AppResult<String>) {
    match result {
        Ok(result) => println!("{label}: {result}"),
        Err(e) => println!("{label}: {e:?}"),
    }
}

macro_rules! call {
    ($label:expr, |$c:ident| $body:expr) => {{
        let $c = SpecsController::conv_new(&Scope::default()).expect("controller");
        let result: AppResult<String> = async { Ok($body) }.await;
        say($label.to_string(), result);
    }};
}

#[tokio::main]
async fn main() {
    for c in [1, 2, 9] {
        call!(format!("in {c}"), |s| all(&s.InCategory(c).await?, bare));
    }
    for (c, m) in [(1, 0), (1, 10), (2, 100)] {
        call!(format!("two {c} {m}"), |s| all(&s.Two(c, m).await?, bare));
    }
    for (c, g) in [(None, None), (Some(1), None), (None, Some(1)), (Some(2), Some(2)), (Some(2), Some(1)), (Some(9), None)] {
        call!(format!("filter {} {}", or_none(c), or_none(g)), |s| all(&s.Filter(c, g).await?, bare));
    }
    for (skip, take, c) in [(0, 0, None), (0, 3, None), (2, 2, Some(1)), (3, 0, Some(2)), (20, 5, None)] {
        call!(format!("paged {skip} {take} {}", or_none(c)), |s| all(&s.Page(skip, take, c).await?, bare));
        call!(format!("pagedCount {skip} {take} {}", or_none(c)), |s| s.PagedCount(skip, take, c).await?.to_string());
    }
    // The controller hands a list on, which is not converted: the method itself.
    for (a, b) in [(1, 3), (8, 8), (0, 99)] {
        let repository = EfRepository_Product::conv_make(&Scope::default()).expect("repository");
        let result = repository.Sq6(vec![a, b]).await.map(|l| all(&l, bare));
        say(format!("ids {a} {b}"), result);
    }
    for n in ["apple", "APPLE", "éclair", "none"] {
        call!(format!("name {n}"), |s| s.Named(n.to_owned()).await?.to_string());
        call!(format!("one {n}"), |s| s.One(n.to_owned()).await?.map_or_else(|| "<none>".to_owned(), |p| bare(&p)));
        call!(format!("fullByName {n}"), |s| whole(s.FullByName(n.to_owned()).await?));
    }
    for id in [1, 2, 4, 99] {
        call!(format!("full {id}"), |s| whole(s.Full(id).await?));
    }
    for id in [1, 2, 3, 9] {
        call!(format!("tree {id}"), |s| s.Tree(id).await?.map_or_else(
            || "<none>".to_owned(),
            |mut c| {
                c.Products.sort_by_key(|p| p.Id);
                let products: Vec<String> = c
                    .Products
                    .iter()
                    .map(|p| format!("{} {}", bare(p), p.Maker.as_ref().map_or_else(|| "-".to_owned(), |m| m.Name.clone())))
                    .collect();
                format!("{} [{}]", kind(&c), products.join(" / "))
            }
        ));
        call!(format!("category {id}"), |s| s.ById(id).await?.map_or_else(|| "<none>".to_owned(), |c| kind(&c)));
    }
    for (skip, take) in [(0, 100), (2, 3), (0, 0), (20, 5)] {
        call!(format!("unordered {skip} {take}"), |s| all(&s.Unordered(skip, take).await?, bare));
    }
    call!("look", |s| all(&s.Look().await?, bare));
    call!("every", |s| all(&s.Every().await?, told));
    call!("categories", |s| all(&s.Categories().await?, kind));
    call!("count", |s| s.Count().await?.to_string());
}
