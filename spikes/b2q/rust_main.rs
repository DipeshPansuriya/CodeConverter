// Calls the converted actions directly (the routes are closed), one scope each.
use crate::Model::Item;
use crate::Reads::ReadsController;
use crate::conv_runtime::{AppResult, Scope};

fn one(x: &Item) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        x.Id,
        x.Name,
        x.Note.clone().unwrap_or_else(|| "<null>".to_owned()),
        x.Stock,
        u8::from(x.Hidden),
        x.Big,
        x.Created.format("%Y-%m-%d %H:%M:%S%.6f")
    )
}
fn maybe(x: Option<Item>) -> String {
    x.as_ref().map_or_else(|| "<none>".to_owned(), one)
}
fn many<T: ToString>(list: Vec<T>) -> String {
    list.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}
fn optional(list: Vec<Option<String>>) -> String {
    many(list.into_iter().map(|x| x.unwrap_or_else(|| "<null>".to_owned())).collect())
}
fn say(label: String, result: AppResult<String>) {
    match result {
        Ok(result) => println!("{label}: {result}"),
        Err(e) => {
            let text = format!("{e:?}");
            let kind = if text.contains("InvalidOperationException") {
                "InvalidOperationException".to_owned()
            } else if text.contains("DbException") {
                // A database error on both sides: PostgreSQL takes no NUL in text.
                "DbError".to_owned()
            } else {
                text
            };
            println!("{label}: {kind}");
        }
    }
}

fn who(w: Option<&crate::Model::Writer>) -> String {
    w.map_or_else(
        || "-".to_owned(),
        |w| {
            let secret: String = w.Secret.iter().map(|b| format!("{b:02X}")).collect();
            format!("{}:{}:{secret}", w.WriterId, w.Name.clone().unwrap_or_else(|| "<null>".to_owned()))
        },
    )
}
fn remarks(list: &[crate::Model::Remark]) -> String {
    list.iter()
        .map(|r| format!("{} {} {}", r.RemarkId, r.Body.clone().unwrap_or_else(|| "<null>".to_owned()), who(r.Author.as_ref())))
        .collect::<Vec<_>>()
        .join(";")
}
fn graph(p: &crate::Model::Post) -> String {
    format!(
        "{} {} {} [{}] [{}]",
        p.PostId,
        p.Slug,
        who(p.Writer.as_ref()),
        remarks(&p.Remarks),
        p.Tags.iter().map(|t| t.TagId.clone()).collect::<Vec<_>>().join(",")
    )
}

macro_rules! call {
    ($label:expr, |$c:ident| $body:expr) => {{
        let $c = ReadsController::conv_new(&Scope::default()).expect("controller");
        let result: AppResult<String> = async { Ok($body) }.await;
        say($label.to_string(), result);
    }};
}

#[tokio::main]
async fn main() {
    call!("names", |c| many(c.Names().await?));
    call!("all", |c| c.All().await?.iter().map(one).collect::<Vec<_>>().join(";"));
    for n in [Some("a"), None, Some(""), Some("B"), Some("b"), Some("it's")] {
        let shown = n.unwrap_or("<null>");
        let n = n.map(str::to_owned);
        call!(format!("byNote {shown}"), |c| c.ByNote(n.clone()).await?.to_string());
        call!(format!("notNote {shown}"), |c| many(c.NotNote(n.clone()).await?));
    }
    call!("range", |c| many(c.Range(0, 10).await?));
    for (s, t) in [(0, 3), (2, 4), (9, 5), (20, 1), (0, 0)] {
        call!(format!("page {s} {t}"), |c| many(c.Page(s, t).await?));
    }
    call!("from", |c| many(c.From(7).await?));
    for n in ["apple", "APPLE", "éclair", "none"] {
        call!(format!("has {n}"), |c| c.Has(n.to_owned()).await?.to_string());
        call!(format!("named {n}"), |c| maybe(c.Named(n.to_owned()).await?));
    }
    for s in [99, 5, 1234] {
        call!(format!("withStock {s}"), |c| maybe(c.WithStock(s).await?));
        call!(format!("only {s}"), |c| one(&c.Only(s).await?));
    }
    call!("byDate", |c| many(c.ByDate().await?));
    call!("shown", |c| c.Shown().await?.to_string());
    call!("labels", |c| many(c.Labels().await?));
    call!("byBig", |c| many(c.ByBig(5_000_000_000).await?));
    call!("notes", |c| optional(c.Notes().await?));
    call!("notesSorted", |c| optional(c.NotesSorted().await?));
    for slug in ["one", "two", "bare", "none"] {
        let found = |p: Option<crate::Model::Post>| p.as_ref().map_or_else(|| "<none>".to_owned(), graph);
        call!(format!("thread {slug}"), |c| found(c.Thread(slug.to_owned()).await?));
        call!(format!("whole {slug}"), |c| found(c.Whole(slug.to_owned()).await?));
        call!(format!("chained {slug}"), |c| found(c.Chained(slug.to_owned()).await?));
    }
    call!("every", |c| c.Every().await?.iter().map(graph).collect::<Vec<_>>().join(" / "));
    for slug in ["one", "two", "bare", "none"] {
        call!(format!("remarks {slug}"), |c| remarks(&c.RemarksOf(slug.to_owned()).await?));
    }
    for (s, t) in [(0, 1), (1, 5), (3, 1)] {
        call!(format!("paged {s} {t}"), |c| c.Paged(s, t).await?.iter().map(graph).collect::<Vec<_>>().join(" / "));
    }
    for (s, t) in [(0, 2), (2, 5), (3, 1)] {
        // Tags sorted: see the judge.
        call!(format!("chainedPaged {s} {t}"), |c| c.ChainedPaged(s, t).await?.into_iter().map(|mut p| { p.Tags.sort_by(|a, b| a.TagId.cmp(&b.TagId)); graph(&p) }).collect::<Vec<_>>().join(" / "));
    }
    let owned = |list: &[&str]| list.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
    let long = |last: &str| (0..30000).map(|i| format!("n{i}")).chain([last.to_owned()]).collect::<Vec<_>>();
    let mut texts: Vec<Vec<String>> = [&[][..], &["a"], &["a", "a", "b"], &["B"], &[""], &["it's"], &["a\"b\\c"], &["A", "nothing"], &["a\0b"]].iter().map(|x| owned(x)).collect();
    texts.push(long("a"));
    for (i, list) in texts.iter().enumerate() {
        call!(format!("byNotes {i}"), |c| many(c.ByNotes(list.clone()).await?));
        call!(format!("byNotesAsIs {i}"), |c| many(c.ByNotesAsIs(list.clone()).await?));
    }
    let mut labels: Vec<Vec<String>> = [&[][..], &["rust"], &["RUST"], &["Rust", "rust", "rust"], &["हिन्दी", "a-b"], &["ab\0"], &["ab "]].iter().map(|x| owned(x)).collect();
    labels.push(long("dotnet"));
    for (i, list) in labels.iter().enumerate() {
        call!(format!("byLabels {i}"), |c| many(c.ByLabels(list.clone()).await?));
    }
    let ids: [Vec<i32>; 5] = [vec![], vec![1], vec![3, 3, 1], vec![-1, 0, i32::MAX], (0..30000).collect()];
    for (i, list) in ids.iter().enumerate() {
        call!(format!("byIds {i}"), |c| many(c.ByIds(list.clone(), 5).await?));
    }
    let bigs: [Vec<i64>; 4] = [vec![], vec![-1], vec![5_000_000_000], vec![-1, 5_000_000_000, -1]];
    for (i, list) in bigs.iter().enumerate() {
        call!(format!("byBigs {i}"), |c| c.ByBigs(list.clone()).await?.to_string());
    }
    let id = |x: &str| uuid::Uuid::parse_str(x).expect("an id");
    let codes = [vec![], vec![id("0f8fad5b-d9cb-469f-a165-70867728950e")], vec![uuid::Uuid::nil(), id("7C9E6679-7425-40DE-944B-E07FC1F90AE7"), uuid::Uuid::nil()], vec![id("11111111-1111-1111-1111-111111111111")]];
    for (i, list) in codes.iter().enumerate() {
        call!(format!("byCodes {i}"), |c| many(c.ByCodes(list.clone()).await?));
    }
}
