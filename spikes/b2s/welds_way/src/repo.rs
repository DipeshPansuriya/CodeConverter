//! The same ten queries through welds' query builder; `where_manual` where the builder has no way.
use crate::conv::*;
use crate::models as m;
use b2s_common::*;
use welds::query::builder::{ManualParam, QueryBuilder};
use welds::{Client, TransactStart, WeldsError};

pub struct Welds {
    engine: Engine,
    client: &'static Db,
}

#[cfg(feature = "sqlite")]
type Db = welds::connections::sqlite::SqliteClient;
#[cfg(feature = "postgres")]
type Db = welds::connections::postgres::PostgresClient;
#[cfg(feature = "mssql")]
type Db = welds::connections::mssql::MssqlClient;

pub enum Session {
    Plain(&'static Db),
    Tx(welds::connections::Transaction<'static>),
}

impl Session {
    fn c(&self) -> &dyn Client {
        match self { Session::Plain(c) => *c, Session::Tx(t) => t }
    }
}

fn conn_error(e: welds::connections::Error) -> DbError {
    match e {
        #[cfg(not(feature = "mssql"))]
        welds::connections::Error::Sqlx(sqlx::Error::Database(d)) if d.is_unique_violation() => DbError::Unique(unique_field(d.constraint().unwrap_or(d.message()))),
        #[cfg(feature = "mssql")]
        welds::connections::Error::Tiberius(t) if matches!(t.code(), Some(2601 | 2627)) => DbError::Unique(unique_field(&t.to_string())),
        other => DbError::Other(other.to_string()),
    }
}
fn err(e: WeldsError) -> DbError {
    match e { WeldsError::Database(c) => conn_error(c), other => DbError::Other(other.to_string()) }
}

fn article(a: &m::Article) -> Article {
    Article { id: a.id, slug: a.slug.clone(), title: a.title.clone(), description: a.description.clone(), body: a.body.clone(), author_id: a.author_id, created: from_utc(&a.created), updated: from_utc(&a.updated) }
}
fn person(p: &m::Person) -> Person {
    Person { id: p.id, username: p.username.clone(), email: p.email.clone(), bio: p.bio.clone(), image: p.image.clone(), hash: p.hash.clone(), salt: p.salt.clone() }
}
fn comment(c: &m::Comment) -> Comment {
    Comment { id: c.id, body: c.body.clone(), author_id: c.author_id, article_id: c.article_id, created: from_utc(&c.created), updated: from_utc(&c.updated) }
}

fn filtered(f: Filter<'_>) -> QueryBuilder<m::Article> {
    let mut q = m::Article::all();
    if let Some(tag) = f.tag {
        q = q.where_relation(|a| a.tags, m::ArticleTag::where_col(|t| t.tag_id.equal(tag.to_string())));
    }
    if let Some(author) = f.author {
        q = q.where_relation(|a| a.author, m::Person::where_col(|p| p.username.equal(author.to_string())));
    }
    if let Some(name) = f.favorited {
        let who = m::Person::where_col(|p| p.username.equal(name.to_string()));
        q = q.where_relation(|a| a.favorites, m::ArticleFavorite::all().where_relation(|x| x.person, who));
    }
    q
}

/// welds wants a client it can borrow for the life of a transaction: the one pool of the program.
impl Welds {
    pub async fn connect(engine: Engine, address: &str) -> R<Welds> {
        #[cfg(feature = "sqlite")]
        let db: Db = {
            use std::str::FromStr;
            // welds::connections::sqlite::connect(url) cannot register EF's collation.
            let options = sqlx::sqlite::SqliteConnectOptions::from_str(&format!("sqlite:{address}"))
                .map_err(|e| DbError::Other(e.to_string()))?
                .foreign_keys(true)
                .collation("EF_DECIMAL", |a, b| Decimal::from_str(a).ok().cmp(&Decimal::from_str(b).ok()));
            sqlx::SqlitePool::connect_with(options).await.map_err(|e| DbError::Other(e.to_string()))?.into()
        };
        #[cfg(feature = "postgres")]
        let db: Db = welds::connections::postgres::connect(address).await.map_err(conn_error)?;
        #[cfg(feature = "mssql")]
        let db: Db = welds::connections::mssql::connect(address).await.map_err(conn_error)?;
        Ok(Welds { engine, client: Box::leak(Box::new(db)) })
    }
}

impl Repo for Welds {
    type S = Session;
    fn engine(&self) -> Engine { self.engine }
    async fn session(&self) -> R<Session> { Ok(Session::Plain(self.client)) }
    /// welds has no isolation level: `serializable` cannot be asked for.
    async fn begin(&self, _serializable: bool) -> R<Session> {
        Ok(Session::Tx(self.client.begin().await.map_err(conn_error)?))
    }
    async fn commit(&self, s: Session) -> R<()> {
        match s { Session::Tx(t) => t.commit().await.map_err(conn_error), Session::Plain(_) => Ok(()) }
    }
    async fn rollback(&self, s: Session) -> R<()> {
        match s { Session::Tx(t) => t.rollback().await.map_err(conn_error), Session::Plain(_) => Ok(()) }
    }

    async fn article_by_slug(&self, s: &mut Session, slug: &str) -> R<Option<Article>> {
        let found = m::Article::where_col(|a| a.slug.equal(slug.to_string())).fetch_one_optional(s.c()).await.map_err(err)?;
        Ok(found.map(|a| article(&a)))
    }
    async fn person(&self, s: &mut Session, id: i32) -> R<Option<Person>> {
        let found = m::Person::where_col(|p| p.id.equal(id)).fetch_one_optional(s.c()).await.map_err(err)?;
        Ok(found.map(|p| person(&p)))
    }
    async fn sample(&self, s: &mut Session, id: i32) -> R<Option<Sample>> {
        let found = m::Sample::where_col(|x| x.id.equal(id)).fetch_one_optional(s.c()).await.map_err(err)?;
        Ok(found.map(|v| Sample {
            id: v.id, code: v.code.clone(), amount: from_dec(&v.amount), extra: v.extra.as_ref().map(from_dec), legacy: from_naive(&v.legacy),
            precise: from_utc(&v.precise), zoned: from_off(&v.zoned), guid: from_guid(&v.guid), active: v.active, kind: v.kind,
            long_text: v.long_text.clone(), title: v.title.clone(), note: v.note.clone(),
        }))
    }

    async fn count_filtered(&self, s: &mut Session, f: Filter<'_>) -> R<i64> {
        Ok(filtered(f).count(s.c()).await.map_err(err)? as i64)
    }

    /// No computed columns: related rows are loaded by include and counted here.
    async fn page(&self, s: &mut Session, f: Filter<'_>, me: i32, offset: i64, limit: i64) -> R<Vec<Summary>> {
        let set = filtered(f)
            .order_by_desc(|a| a.created)
            .order_by_desc(|a| a.id)
            .offset(offset)
            .limit(limit)
            .include(|a| a.author)
            .run(s.c())
            .await
            .map_err(err)?;
        // include() refuses a model with a two-column key (ArticleTags, ArticleFavorites): read them apart.
        // welds writes an empty in_list as `IN ()`, which PostgreSQL refuses: nothing is read then.
        let ids: Vec<i32> = set.iter().map(|a| a.id).collect();
        let (all_tags, all_favorites) = if ids.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            (
                m::ArticleTag::where_col(|x| x.article_id.in_list(&ids)).run(s.c()).await.map_err(err)?,
                m::ArticleFavorite::where_col(|x| x.article_id.in_list(&ids)).run(s.c()).await.map_err(err)?,
            )
        };
        let followed = m::FollowedPeople::where_col(|x| x.observer_id.equal(me)).run(s.c()).await.map_err(err)?;
        let mut out = Vec::new();
        for a in set.iter() {
            let author = a.get_owned(|x| x.author).into_iter().next();
            let favorites: Vec<_> = all_favorites.iter().filter(|x| x.article_id == a.id).collect();
            out.push(Summary {
                slug: a.slug.clone(), title: a.title.clone(), description: a.description.clone(), created: from_utc(&a.created),
                tags: all_tags.iter().filter(|t| t.article_id == a.id).map(|t| t.tag_id.clone()).collect(),
                favorites: favorites.len() as i64,
                favorited: favorites.iter().any(|x| x.person_id == me),
                followed: author.as_ref().is_some_and(|p| followed.iter().any(|x| x.target_id == p.id)),
                username: author.map(|p| p.username.clone()),
            });
        }
        Ok(out)
    }

    async fn samples_over(&self, s: &mut Session, min: Decimal) -> R<Vec<(String, Decimal)>> {
        // SQLite holds decimals as text: the builder's `gt` would compare letters.
        #[cfg(feature = "sqlite")]
        let q = m::Sample::all()
            .where_manual2("$.\"Amount\" COLLATE EF_DECIMAL > ?", ManualParam::new().with(dec(min)))
            .order_manual("\"Amount\" COLLATE EF_DECIMAL DESC");
        #[cfg(not(feature = "sqlite"))]
        // The builder has no greater-than for Decimal.
        let q = m::Sample::all().where_manual2("$.\"Amount\" > ?", ManualParam::new().with(min)).order_by_desc(|x| x.amount);
        let rows = q.run(s.c()).await.map_err(err)?;
        Ok(rows.iter().map(|v| (v.code.clone(), from_dec(&v.amount))).collect())
    }

    /// welds includes one level: two queries for article, comments, authors.
    async fn with_comments(&self, s: &mut Session, slug: &str) -> R<Option<(Article, Vec<(Comment, Person)>)>> {
        let Some(a) = self.article_by_slug(s, slug).await? else { return Ok(None) };
        let set = m::Comment::where_col(|c| c.article_id.equal(a.id))
            .order_by_asc(|c| c.id)
            .include(|c| c.author)
            .run(s.c())
            .await
            .map_err(err)?;
        let comments = set.iter().filter_map(|c| c.get_owned(|x| x.author).into_iter().next().map(|p| (comment(&c), person(&p)))).collect();
        Ok(Some((a, comments)))
    }

    async fn all_data(&self, s: &mut Session, slug: &str) -> R<Option<AllData>> {
        let Some(article) = self.article_by_slug(s, slug).await? else { return Ok(None) };
        let author = match article.author_id { Some(id) => self.person(s, id).await?, None => None };
        let favorites = m::ArticleFavorite::where_col(|x| x.article_id.equal(article.id)).order_by_asc(|x| x.person_id).run(s.c()).await.map_err(err)?;
        let tags = m::ArticleTag::where_col(|x| x.article_id.equal(article.id)).order_by_asc(|x| x.tag_id).run(s.c()).await.map_err(err)?;
        Ok(Some(AllData { author, favorites: favorites.iter().map(|x| x.person_id).collect(), tags: tags.iter().map(|x| x.tag_id.clone()).collect(), article }))
    }

    async fn count_feed(&self, s: &mut Session, me: i32) -> R<i64> {
        // The people I follow, then EXISTS on the relation from the article's author.
        let n = m::Article::all()
            .where_manual2("EXISTS (SELECT 1 FROM \"FollowedPeople\" f WHERE f.\"ObserverId\" = ? AND f.\"TargetId\" = $.\"AuthorPersonId\")", ManualParam::new().with(me))
            .count(s.c())
            .await
            .map_err(err)?;
        Ok(n as i64)
    }
    async fn article_exists(&self, s: &mut Session, slug: &str) -> R<bool> {
        Ok(m::Article::where_col(|a| a.slug.equal(slug.to_string())).count(s.c()).await.map_err(err)? > 0)
    }
    async fn count(&self, s: &mut Session, table: &'static str) -> R<i64> {
        let n = match table {
            "Articles" => m::Article::all().count(s.c()).await,
            "Persons" => m::Person::all().count(s.c()).await,
            "Comments" => m::Comment::all().count(s.c()).await,
            "ArticleTags" => m::ArticleTag::all().count(s.c()).await,
            _ => m::ArticleFavorite::all().count(s.c()).await,
        };
        Ok(n.map_err(err)? as i64)
    }
    async fn tag_exists(&self, s: &mut Session, id: &str) -> R<bool> {
        Ok(m::Tag::where_col(|t| t.id.equal(id.to_string())).count(s.c()).await.map_err(err)? > 0)
    }
    async fn tag_ids(&self, s: &mut Session) -> R<Vec<String>> {
        Ok(m::Tag::all().order_by_asc(|t| t.id).run(s.c()).await.map_err(err)?.iter().map(|t| t.id.clone()).collect())
    }

    async fn insert_sample(&self, s: &mut Session, v: &Sample) -> R<i32> {
        let mut x = m::Sample::new();
        x.code = v.code.clone();
        x.amount = dec(v.amount);
        x.extra = v.extra.map(dec);
        x.legacy = naive(v.legacy);
        x.precise = utc(v.precise);
        x.zoned = off(v.zoned);
        x.guid = guid(v.guid);
        x.active = v.active;
        x.kind = v.kind;
        x.long_text = v.long_text.clone();
        x.title = v.title.clone();
        x.note = v.note.clone();
        x.save(s.c()).await.map_err(err)?;
        Ok(x.id)
    }
    async fn insert_person(&self, s: &mut Session, v: &Person) -> R<i32> {
        let mut x = m::Person::new();
        x.username = v.username.clone();
        x.email = v.email.clone();
        x.bio = v.bio.clone();
        x.image = v.image.clone();
        x.hash = v.hash.clone();
        x.salt = v.salt.clone();
        x.save(s.c()).await.map_err(err)?;
        Ok(x.id)
    }
    async fn insert_article(&self, s: &mut Session, v: &Article) -> R<i32> {
        let mut x = m::Article::new();
        x.slug = v.slug.clone();
        x.title = v.title.clone();
        x.description = v.description.clone();
        x.body = v.body.clone();
        x.author_id = v.author_id;
        x.created = utc(v.created);
        x.updated = utc(v.updated);
        x.save(s.c()).await.map_err(err)?;
        Ok(x.id)
    }
    async fn insert_comment(&self, s: &mut Session, v: &Comment) -> R<i32> {
        let mut x = m::Comment::new();
        x.body = v.body.clone();
        x.author_id = v.author_id;
        x.article_id = v.article_id;
        x.created = utc(v.created);
        x.updated = utc(v.updated);
        x.save(s.c()).await.map_err(err)?;
        Ok(x.id)
    }
    async fn insert_tag(&self, s: &mut Session, id: &str) -> R<()> {
        let mut x = m::Tag::new();
        x.id = id.to_string();
        x.save(s.c()).await.map_err(err)
    }
    async fn insert_article_tag(&self, s: &mut Session, article: i32, tag: &str) -> R<()> {
        let mut x = m::ArticleTag::new();
        x.article_id = article;
        x.tag_id = tag.to_string();
        x.save(s.c()).await.map_err(err)
    }
    async fn insert_favorite(&self, s: &mut Session, article: i32, person: i32) -> R<()> {
        let mut x = m::ArticleFavorite::new();
        x.article_id = article;
        x.person_id = person;
        x.save(s.c()).await.map_err(err)
    }

    /// `save()` writes every column, so the changed ones are named one by one.
    async fn update_person(&self, s: &mut Session, old: &Person, new: &Person) -> R<u64> {
        if std::env::var_os("B2S_WELDS_SAVE").is_some() {
            let mut x = m::Person::where_col(|p| p.id.equal(old.id)).fetch_one(s.c()).await.map_err(err)?;
            // the values the caller loaded earlier, plus its changes
            x.username = new.username.clone();
            x.email = new.email.clone();
            x.bio = new.bio.clone();
            x.image = new.image.clone();
            x.save(s.c()).await.map_err(err)?;
            return Ok(1);
        }
        // UpdateBuilder is not exported: its type can only be inferred, never written.
        let mut u = None;
        macro_rules! set {
            ($field:ident) => {
                if old.$field != new.$field {
                    if u.is_none() {
                        u = Some(m::Person::where_col(|p| p.id.equal(old.id)).set(|p| p.$field, new.$field.clone()));
                    } else {
                        u = u.take().map(|u| u.set(|p| p.$field, new.$field.clone()));
                    }
                }
            };
        }
        set!(username);
        set!(email);
        set!(bio);
        set!(image);
        set!(hash);
        set!(salt);
        match u { Some(u) => u.run(s.c()).await.map_err(err), None => Ok(0) }
    }
    async fn update_sample(&self, s: &mut Session, old: &Sample, new: &Sample) -> R<u64> {
        // UpdateBuilder is not exported: its type can only be inferred, never written.
        let mut u = None;
        macro_rules! set {
            ($field:ident, $value:expr) => {
                if old.$field != new.$field {
                    if u.is_none() {
                        u = Some(m::Sample::where_col(|x| x.id.equal(old.id)).set(|x| x.$field, $value));
                    } else {
                        u = u.take().map(|u| u.set(|x| x.$field, $value));
                    }
                }
            };
        }
        set!(active, new.active);
        set!(amount, dec(new.amount));
        set!(note, new.note.clone());
        match u { Some(u) => u.run(s.c()).await.map_err(err), None => Ok(0) }
    }

    async fn delete_article(&self, s: &mut Session, id: i32) -> R<u64> {
        let Some(mut a) = m::Article::where_col(|a| a.id.equal(id)).fetch_one_optional(s.c()).await.map_err(err)? else { return Ok(0) };
        a.delete(s.c()).await.map_err(err)?;
        Ok(1)
    }

    async fn names(&self, s: &mut Session, q: Names) -> R<Vec<String>> {
        let all = m::Person::all;
        let escape = |v: &str| v.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        let q = match q {
            Names::Eq(v) => all().where_col(|p| p.username.equal(v.clone())),
            Names::LowerEq(v) => all().where_manual2("lower($.\"Username\") = ?", ManualParam::new().with(v)),
            Names::BioIs(v) => all().where_col(|p| p.bio.equal(v.clone())),
            Names::BioNot(v) => all().where_manual2("($.\"Bio\" <> ? OR $.\"Bio\" IS NULL)", ManualParam::new().with(v)),
            #[cfg(feature = "sqlite")]
            Names::Contains(v) => all().where_manual2("instr($.\"Username\", ?) > 0", ManualParam::new().with(v)),
            #[cfg(feature = "sqlite")]
            Names::BioContains(v) => all().where_manual2("instr($.\"Bio\", ?) > 0", ManualParam::new().with(v)),
            #[cfg(not(feature = "sqlite"))]
            Names::Contains(v) => all().where_col(|p| p.username.like(format!("%{}%", escape(&v)))),
            #[cfg(not(feature = "sqlite"))]
            Names::BioContains(v) => all().where_col(|p| p.bio.like(format!("%{}%", escape(&v)))),
            #[cfg(feature = "sqlite")]
            Names::StartsWith(v) => all().where_manual2("$.\"Username\" LIKE ? ESCAPE '\\'", ManualParam::new().with(format!("{}%", escape(&v)))),
            #[cfg(not(feature = "sqlite"))]
            Names::StartsWith(v) => all().where_col(|p| p.username.like(format!("{}%", escape(&v)))),
            Names::In(list) => all().where_col(|p| p.username.in_list(&list)),
            Names::OrderBio => all().order_by_asc(|p| p.bio),
            Names::OrderName => return Ok(all().order_by_asc(|p| p.username).run(s.c()).await.map_err(err)?.iter().map(|p| p.username.clone()).collect()),
        };
        Ok(q.order_by_asc(|p| p.id).run(s.c()).await.map_err(err)?.iter().map(|p| p.username.clone()).collect())
    }
}
