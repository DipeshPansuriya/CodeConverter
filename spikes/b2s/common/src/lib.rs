//! What both ways share: the row types, the ten queries as one scenario, and the same text
//! output as the EF judge. Only the data access (the `Repo` implementations) differs.
use chrono::{DateTime, FixedOffset, NaiveDateTime, Timelike};
pub use rust_decimal::Decimal;
pub use uuid::Uuid;

mod scenario;
pub use scenario::run;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine { Sqlite, Postgres, SqlServer }

impl Engine {
    pub fn parse(s: &str) -> Engine {
        match s {
            "sqlite" => Engine::Sqlite,
            "postgres" => Engine::Postgres,
            "sqlserver" => Engine::SqlServer,
            _ => panic!("unknown engine {s}"),
        }
    }
    /// The address comes from the environment of the run and is never printed.
    pub fn address(self) -> String {
        let name = match self {
            Engine::Sqlite => "B2S_SQLITE",
            Engine::Postgres => "B2S_PG_URL",
            Engine::SqlServer => "B2S_MSSQL_ADO",
        };
        std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
    }
}

#[derive(Clone)]
pub struct Article { pub id: i32, pub slug: String, pub title: String, pub description: Option<String>, pub body: String, pub author_id: Option<i32>, pub created: NaiveDateTime, pub updated: NaiveDateTime }
#[derive(Clone)]
pub struct Person { pub id: i32, pub username: String, pub email: String, pub bio: Option<String>, pub image: Option<String>, pub hash: Vec<u8>, pub salt: Vec<u8> }
#[derive(Clone)]
pub struct Comment { pub id: i32, pub body: String, pub author_id: i32, pub article_id: i32, pub created: NaiveDateTime, pub updated: NaiveDateTime }
#[derive(Clone)]
pub struct Sample { pub id: i32, pub code: String, pub amount: Decimal, pub extra: Option<Decimal>, pub legacy: NaiveDateTime, pub precise: NaiveDateTime, pub zoned: DateTime<FixedOffset>, pub guid: Uuid, pub active: bool, pub kind: i32, pub long_text: String, pub title: String, pub note: Option<String> }
pub struct Summary { pub slug: String, pub title: String, pub description: Option<String>, pub created: NaiveDateTime, pub tags: Vec<String>, pub favorites: i64, pub favorited: bool, pub username: Option<String>, pub followed: bool }
pub struct AllData { pub article: Article, pub author: Option<Person>, pub favorites: Vec<i32>, pub tags: Vec<String> }

#[derive(Default, Clone, Copy)]
pub struct Filter<'a> { pub tag: Option<&'a str>, pub author: Option<&'a str>, pub favorited: Option<&'a str> }

pub enum Names { Eq(String), LowerEq(String), BioIs(Option<String>), BioNot(String), Contains(String), BioContains(String), StartsWith(String), In(Vec<String>), OrderBio, OrderName }

#[derive(Debug)]
pub enum DbError { Unique(Option<&'static str>), Other(String) }
pub type R<T> = Result<T, DbError>;

/// The sample's rule (ConduitContext.SaveChangesAsync) on the driver's message or constraint name.
pub fn unique_field(detail: &str) -> Option<&'static str> {
    [("Username", "username"), ("Email", "email"), ("Slug", "slug")]
        .into_iter()
        .find(|(n, _)| ["Persons.", "Articles.", "IX_Persons_", "IX_Articles_"].iter().any(|p| detail.contains(&format!("{p}{n}"))))
        .map(|(_, f)| f)
}

#[allow(async_fn_in_trait)]
pub trait Repo {
    type S;
    fn engine(&self) -> Engine;
    async fn session(&self) -> R<Self::S>;
    async fn begin(&self, serializable: bool) -> R<Self::S>;
    async fn commit(&self, s: Self::S) -> R<()>;
    async fn rollback(&self, s: Self::S) -> R<()>;

    async fn article_by_slug(&self, s: &mut Self::S, slug: &str) -> R<Option<Article>>;
    async fn person(&self, s: &mut Self::S, id: i32) -> R<Option<Person>>;
    async fn sample(&self, s: &mut Self::S, id: i32) -> R<Option<Sample>>;
    async fn count_filtered(&self, s: &mut Self::S, f: Filter<'_>) -> R<i64>;
    async fn page(&self, s: &mut Self::S, f: Filter<'_>, me: i32, offset: i64, limit: i64) -> R<Vec<Summary>>;
    async fn samples_over(&self, s: &mut Self::S, min: Decimal) -> R<Vec<(String, Decimal)>>;
    async fn with_comments(&self, s: &mut Self::S, slug: &str) -> R<Option<(Article, Vec<(Comment, Person)>)>>;
    async fn all_data(&self, s: &mut Self::S, slug: &str) -> R<Option<AllData>>;
    async fn count_feed(&self, s: &mut Self::S, me: i32) -> R<i64>;
    async fn article_exists(&self, s: &mut Self::S, slug: &str) -> R<bool>;
    async fn count(&self, s: &mut Self::S, table: &'static str) -> R<i64>;
    async fn tag_exists(&self, s: &mut Self::S, id: &str) -> R<bool>;
    async fn tag_ids(&self, s: &mut Self::S) -> R<Vec<String>>;

    async fn insert_sample(&self, s: &mut Self::S, v: &Sample) -> R<i32>;
    async fn insert_person(&self, s: &mut Self::S, v: &Person) -> R<i32>;
    async fn insert_article(&self, s: &mut Self::S, v: &Article) -> R<i32>;
    async fn insert_comment(&self, s: &mut Self::S, v: &Comment) -> R<i32>;
    async fn insert_tag(&self, s: &mut Self::S, id: &str) -> R<()>;
    async fn insert_article_tag(&self, s: &mut Self::S, article: i32, tag: &str) -> R<()>;
    async fn insert_favorite(&self, s: &mut Self::S, article: i32, person: i32) -> R<()>;

    /// Writes only the columns that differ between `old` and `new`; 0 when nothing differs.
    async fn update_person(&self, s: &mut Self::S, old: &Person, new: &Person) -> R<u64>;
    async fn update_sample(&self, s: &mut Self::S, old: &Sample, new: &Sample) -> R<u64>;
    async fn delete_article(&self, s: &mut Self::S, id: i32) -> R<u64>;
    async fn names(&self, s: &mut Self::S, q: Names) -> R<Vec<String>>;
}

// The judge's formats.
pub fn fmt_date(d: NaiveDateTime, utc: bool) -> String {
    format!("{}.{:07}{}", d.format("%Y-%m-%dT%H:%M:%S"), d.nanosecond() / 100, if utc { "Z" } else { "" })
}
pub fn fmt_offset(d: DateTime<FixedOffset>) -> String {
    format!("{}{}", fmt_date(d.naive_local(), false), d.format("%:z"))
}
pub fn short(s: &str) -> String {
    let n = s.chars().count();
    if n <= 120 { return s.to_string(); }
    let head: String = s.chars().take(40).collect();
    let tail: String = s.chars().skip(n - 20).collect();
    format!("{head}...({n} chars)...{tail}")
}
