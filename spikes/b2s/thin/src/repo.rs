//! The queries. `q(a, b)`: `a` is for SQLite and PostgreSQL, `b` for SQL Server; a generated
//! project would hold one of the two. The shapes follow the SQL EF makes (`evidence/`).
use crate::db::{Db, Row, Session, Val};
use b2s_common::*;
use chrono::{NaiveDateTime, TimeZone, Utc};

pub struct Thin(pub Db);

const ARTICLE: &str = r#"a."ArticleId", a."Slug", a."Title", a."Description", a."Body", a."AuthorPersonId", a."CreatedAt", a."UpdatedAt""#;
const ARTICLE_MS: &str = "a.[ArticleId], a.[Slug], a.[Title], a.[Description], a.[Body], a.[AuthorPersonId], a.[CreatedAt], a.[UpdatedAt]";
const PERSON: &str = r#"p."PersonId", p."Username", p."Email", p."Bio", p."Image", p."Hash", p."Salt""#;
const PERSON_MS: &str = "p.[PersonId], p.[Username], p.[Email], p.[Bio], p.[Image], p.[Hash], p.[Salt]";
const SAMPLE: &str = r#""SampleId", "Code", "Amount", "Extra", "Legacy", "Precise", "Zoned", "Ref", "Active", "Kind", "LongText", "Title", "Note""#;
const SAMPLE_MS: &str = "[SampleId], [Code], [Amount], [Extra], [Legacy], [Precise], [Zoned], [Ref], [Active], [Kind], [LongText], [Title], [Note]";

fn article(r: &Row, o: usize) -> Article {
    Article { id: r.int(o), slug: r.text(o + 1), title: r.text(o + 2), description: r.opt_text(o + 3), body: r.text(o + 4), author_id: r.opt_int(o + 5), created: r.utc(o + 6), updated: r.utc(o + 7) }
}
fn person(r: &Row, o: usize) -> Person {
    Person { id: r.int(o), username: r.text(o + 1), email: r.text(o + 2), bio: r.opt_text(o + 3), image: r.opt_text(o + 4), hash: r.blob(o + 5), salt: r.blob(o + 6) }
}

/// A string used inside LIKE: its wildcards are literal characters in C#.
fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

impl Thin {
    fn ms(&self) -> bool { self.0.engine() == Engine::SqlServer }
    fn q<'a>(&self, sql: &'a str, mssql: &'a str) -> &'a str { if self.ms() { mssql } else { sql } }
    /// The n-th parameter, counted from 1.
    fn p(&self, n: usize) -> String { if self.ms() { format!("@P{n}") } else { format!("${n}") } }
    fn name(&self, n: &str) -> String { if self.ms() { format!("[{n}]") } else { format!("\"{n}\"") } }
    /// A column that is `timestamp with time zone` in PostgreSQL.
    fn utc(&self, d: NaiveDateTime) -> Val { Val::Utc(Utc.from_utc_datetime(&d)) }

    async fn one_long(&self, s: &mut Session, sql: &str, vals: &[Val]) -> R<i64> {
        Ok(s.fetch(sql, vals).await?[0].long(0))
    }

    /// The optional filters of List.cs, as one WHERE clause; values are only ever parameters.
    fn filtered(&self, f: Filter<'_>, vals: &mut Vec<Val>) -> String {
        let n = |x: &str| self.name(x);
        let mut wheres = Vec::new();
        if let Some(tag) = f.tag {
            vals.push(tag.into());
            wheres.push(format!("EXISTS (SELECT 1 FROM {t} t WHERE t.{a} = a.{a} AND t.{id} = {p})", t = n("ArticleTags"), a = n("ArticleId"), id = n("TagId"), p = self.p(vals.len())));
        }
        if let Some(author) = f.author {
            vals.push(author.into());
            wheres.push(format!("p.{pid} IS NOT NULL AND p.{u} = {p}", pid = n("PersonId"), u = n("Username"), p = self.p(vals.len())));
        }
        if let Some(fav) = f.favorited {
            vals.push(fav.into());
            wheres.push(format!("EXISTS (SELECT 1 FROM {af} f JOIN {ps} q ON f.{pid} = q.{pid} WHERE f.{a} = a.{a} AND q.{u} = {p})", af = n("ArticleFavorites"), ps = n("Persons"), pid = n("PersonId"), a = n("ArticleId"), u = n("Username"), p = self.p(vals.len())));
        }
        let mut sql = format!("FROM {} a LEFT JOIN {} p ON a.{} = p.{}", n("Articles"), n("Persons"), n("AuthorPersonId"), n("PersonId"));
        if !wheres.is_empty() {
            sql = format!("{sql} WHERE {}", wheres.join(" AND "));
        }
        sql
    }

    async fn update(&self, s: &mut Session, table: &str, key: &str, id: i32, changed: Vec<(&str, Val)>) -> R<u64> {
        if changed.is_empty() {
            return Ok(0);
        }
        let sets: Vec<String> = changed.iter().enumerate().map(|(i, (c, _))| format!("{} = {}", self.name(c), self.p(i + 1))).collect();
        let sql = format!("UPDATE {} SET {} WHERE {} = {}", self.name(table), sets.join(", "), self.name(key), self.p(changed.len() + 1));
        let mut vals: Vec<Val> = changed.into_iter().map(|(_, v)| v).collect();
        vals.push(id.into());
        s.execute(&sql, &vals).await
    }

    async fn returning_id(&self, s: &mut Session, table: &str, key: &str, columns: &[&str], vals: &[Val]) -> R<i32> {
        let cols: Vec<String> = columns.iter().map(|c| self.name(c)).collect();
        let marks: Vec<String> = (1..=columns.len()).map(|i| self.p(i)).collect();
        let (t, k, cols, marks) = (self.name(table), self.name(key), cols.join(", "), marks.join(", "));
        let sql = if self.ms() {
            format!("INSERT INTO {t} ({cols}) OUTPUT INSERTED.{k} VALUES ({marks})")
        } else {
            format!("INSERT INTO {t} ({cols}) VALUES ({marks}) RETURNING {k}")
        };
        Ok(s.fetch(&sql, vals).await?[0].int(0))
    }
}

impl Repo for Thin {
    type S = Session;
    fn engine(&self) -> Engine { self.0.engine() }
    async fn session(&self) -> R<Session> { self.0.session().await }
    async fn begin(&self, serializable: bool) -> R<Session> { self.0.begin(serializable).await }
    async fn commit(&self, s: Session) -> R<()> { s.commit().await }
    async fn rollback(&self, s: Session) -> R<()> { s.rollback().await }

    async fn article_by_slug(&self, s: &mut Session, slug: &str) -> R<Option<Article>> {
        let sql = if self.ms() {
            format!("SELECT TOP(1) {ARTICLE_MS} FROM [Articles] a WHERE a.[Slug] = @P1")
        } else {
            format!(r#"SELECT {ARTICLE} FROM "Articles" a WHERE a."Slug" = $1 LIMIT 1"#)
        };
        Ok(s.fetch(&sql, &[slug.into()]).await?.first().map(|r| article(r, 0)))
    }

    async fn person(&self, s: &mut Session, id: i32) -> R<Option<Person>> {
        let sql = if self.ms() {
            format!("SELECT TOP(1) {PERSON_MS} FROM [Persons] p WHERE p.[PersonId] = @P1")
        } else {
            format!(r#"SELECT {PERSON} FROM "Persons" p WHERE p."PersonId" = $1 LIMIT 1"#)
        };
        Ok(s.fetch(&sql, &[id.into()]).await?.first().map(|r| person(r, 0)))
    }

    async fn sample(&self, s: &mut Session, id: i32) -> R<Option<Sample>> {
        let sql = if self.ms() {
            format!("SELECT {SAMPLE_MS} FROM [Samples] WHERE [SampleId] = @P1")
        } else {
            format!(r#"SELECT {SAMPLE} FROM "Samples" WHERE "SampleId" = $1"#)
        };
        Ok(s.fetch(&sql, &[id.into()]).await?.first().map(|r| Sample {
            id: r.int(0), code: r.text(1), amount: r.opt_dec(2).expect("not null"), extra: r.opt_dec(3),
            legacy: r.naive(4),
            // datetime2: `timestamp with time zone` in PostgreSQL
            precise: r.utc(5),
            zoned: r.offset(6), guid: r.guid(7), active: r.bool(8), kind: r.int(9), long_text: r.text(10), title: r.text(11), note: r.opt_text(12),
        }))
    }

    async fn count_filtered(&self, s: &mut Session, f: Filter<'_>) -> R<i64> {
        let mut vals = Vec::new();
        let from = self.filtered(f, &mut vals);
        let count = self.q("count(*)", "COUNT(*)");
        self.one_long(s, &format!("SELECT {count} {from}"), &vals).await
    }

    async fn page(&self, s: &mut Session, f: Filter<'_>, me: i32, offset: i64, limit: i64) -> R<Vec<Summary>> {
        let n = |x: &str| self.name(x);
        let mut vals = Vec::new();
        let from = self.filtered(f, &mut vals);
        vals.push(me.into());
        let me_p = self.p(vals.len());
        vals.push(offset.into());
        let offset_p = self.p(vals.len());
        vals.push(limit.into());
        let limit_p = self.p(vals.len());
        let (aid, pid, created) = (n("ArticleId"), n("PersonId"), n("CreatedAt"));
        let exists = |inner: String| if self.ms() { format!("CAST(CASE WHEN EXISTS ({inner}) THEN 1 ELSE 0 END AS bit)") } else { format!("EXISTS ({inner})") };
        let favorited = exists(format!("SELECT 1 FROM {t} x WHERE x.{aid} = a.{aid} AND x.{pid} = {me_p}", t = n("ArticleFavorites")));
        let followed = exists(format!("SELECT 1 FROM {t} y WHERE y.{o} = {me_p} AND y.{tg} = p.{pid}", t = n("FollowedPeople"), o = n("ObserverId"), tg = n("TargetId")));
        let paging = if self.ms() {
            format!("OFFSET {offset_p} ROWS FETCH NEXT {limit_p} ROWS ONLY")
        } else {
            format!("LIMIT {limit_p} OFFSET {offset_p}")
        };
        let inner = format!(
            "SELECT a.{aid}, a.{slug}, a.{title}, a.{desc}, a.{created}, (SELECT count(*) FROM {fav} c WHERE c.{aid} = a.{aid}) AS favorites, {favorited} AS favorited, p.{user}, {followed} AS followed {from} ORDER BY a.{created} DESC, a.{aid} DESC {paging}",
            slug = n("Slug"), title = n("Title"), desc = n("Description"), fav = n("ArticleFavorites"), user = n("Username"),
        );
        let sql = format!(
            "SELECT s.*, t.{tag} FROM ({inner}) s LEFT JOIN {tags} t ON s.{aid} = t.{aid} ORDER BY s.{created} DESC, s.{aid} DESC, t.{tag}",
            tag = n("TagId"), tags = n("ArticleTags"),
        );
        let mut out: Vec<Summary> = Vec::new();
        let mut last = None;
        for r in s.fetch(&sql, &vals).await? {
            if last != Some(r.int(0)) {
                last = Some(r.int(0));
                out.push(Summary { slug: r.text(1), title: r.text(2), description: r.opt_text(3), created: r.utc(4), favorites: r.long(5), favorited: r.bool(6), username: r.opt_text(7), followed: r.bool(8), tags: Vec::new() });
            }
            if let (Some(t), Some(last)) = (r.opt_text(9), out.last_mut()) {
                last.tags.push(t);
            }
        }
        Ok(out)
    }

    async fn samples_over(&self, s: &mut Session, min: Decimal) -> R<Vec<(String, Decimal)>> {
        let sql = match self.engine() {
            Engine::Sqlite => r#"SELECT "Code", "Amount" FROM "Samples" WHERE "Amount" COLLATE EF_DECIMAL > $1 ORDER BY "Amount" COLLATE EF_DECIMAL DESC"#,
            Engine::Postgres => r#"SELECT "Code", "Amount" FROM "Samples" WHERE "Amount" > $1 ORDER BY "Amount" DESC"#,
            Engine::SqlServer => "SELECT [Code], [Amount] FROM [Samples] WHERE [Amount] > @P1 ORDER BY [Amount] DESC",
        };
        Ok(s.fetch(sql, &[Val::Dec(Some(min))]).await?.iter().map(|r| (r.text(0), r.opt_dec(1).expect("not null"))).collect())
    }

    async fn with_comments(&self, s: &mut Session, slug: &str) -> R<Option<(Article, Vec<(Comment, Person)>)>> {
        let sql = if self.ms() {
            format!("SELECT {ARTICLE_MS}, c.[CommentId], c.[Body], c.[AuthorId], c.[ArticleId], c.[CreatedAt], c.[UpdatedAt], {PERSON_MS} FROM (SELECT TOP(1) * FROM [Articles] WHERE [Slug] = @P1) a LEFT JOIN ([Comments] c JOIN [Persons] p ON c.[AuthorId] = p.[PersonId]) ON a.[ArticleId] = c.[ArticleId] ORDER BY a.[ArticleId], c.[CommentId]")
        } else {
            format!(r#"SELECT {ARTICLE}, c."CommentId", c."Body", c."AuthorId", c."ArticleId", c."CreatedAt", c."UpdatedAt", {PERSON} FROM (SELECT * FROM "Articles" WHERE "Slug" = $1 LIMIT 1) a LEFT JOIN ("Comments" c JOIN "Persons" p ON c."AuthorId" = p."PersonId") ON a."ArticleId" = c."ArticleId" ORDER BY a."ArticleId", c."CommentId""#)
        };
        let rows = s.fetch(&sql, &[slug.into()]).await?;
        Ok(rows.first().map(|first| {
            let comments = rows.iter().filter(|r| r.opt_int(8).is_some()).map(|r| {
                (Comment { id: r.int(8), body: r.text(9), author_id: r.int(10), article_id: r.int(11), created: r.utc(12), updated: r.utc(13) }, person(r, 14))
            }).collect();
            (article(first, 0), comments)
        }))
    }

    /// `GetAllData`: one query per collection (the same rows as EF's one joined query).
    async fn all_data(&self, s: &mut Session, slug: &str) -> R<Option<AllData>> {
        let Some(article) = self.article_by_slug(s, slug).await? else { return Ok(None) };
        let author = match article.author_id { Some(id) => self.person(s, id).await?, None => None };
        let favorites = s.fetch(self.q(r#"SELECT "PersonId" FROM "ArticleFavorites" WHERE "ArticleId" = $1 ORDER BY "PersonId""#, "SELECT [PersonId] FROM [ArticleFavorites] WHERE [ArticleId] = @P1 ORDER BY [PersonId]"), &[article.id.into()]).await?.iter().map(|r| r.int(0)).collect();
        let tags = s.fetch(self.q(r#"SELECT "TagId" FROM "ArticleTags" WHERE "ArticleId" = $1 ORDER BY "TagId""#, "SELECT [TagId] FROM [ArticleTags] WHERE [ArticleId] = @P1 ORDER BY [TagId]"), &[article.id.into()]).await?.iter().map(|r| r.text(0)).collect();
        Ok(Some(AllData { article, author, favorites, tags }))
    }

    async fn count_feed(&self, s: &mut Session, me: i32) -> R<i64> {
        let sql = self.q(
            r#"SELECT count(*) FROM "Articles" a JOIN "Persons" p ON a."AuthorPersonId" = p."PersonId" WHERE EXISTS (SELECT 1 FROM "FollowedPeople" f WHERE f."ObserverId" = $1 AND f."TargetId" = p."PersonId")"#,
            "SELECT COUNT(*) FROM [Articles] a JOIN [Persons] p ON a.[AuthorPersonId] = p.[PersonId] WHERE EXISTS (SELECT 1 FROM [FollowedPeople] f WHERE f.[ObserverId] = @P1 AND f.[TargetId] = p.[PersonId])",
        );
        self.one_long(s, sql, &[me.into()]).await
    }

    async fn article_exists(&self, s: &mut Session, slug: &str) -> R<bool> {
        let sql = self.q(r#"SELECT EXISTS (SELECT 1 FROM "Articles" WHERE "Slug" = $1)"#, "SELECT CAST(CASE WHEN EXISTS (SELECT 1 FROM [Articles] WHERE [Slug] = @P1) THEN 1 ELSE 0 END AS bit)");
        Ok(s.fetch(sql, &[slug.into()]).await?[0].bool(0))
    }

    async fn count(&self, s: &mut Session, table: &'static str) -> R<i64> {
        self.one_long(s, &format!("SELECT count(*) FROM {}", self.name(table)), &[]).await
    }

    async fn tag_exists(&self, s: &mut Session, id: &str) -> R<bool> {
        let sql = self.q(r#"SELECT "TagId" FROM "Tags" WHERE "TagId" = $1"#, "SELECT [TagId] FROM [Tags] WHERE [TagId] = @P1");
        Ok(!s.fetch(sql, &[id.into()]).await?.is_empty())
    }

    async fn tag_ids(&self, s: &mut Session) -> R<Vec<String>> {
        let sql = self.q(r#"SELECT "TagId" FROM "Tags" ORDER BY "TagId""#, "SELECT [TagId] FROM [Tags] ORDER BY [TagId]");
        Ok(s.fetch(sql, &[]).await?.iter().map(|r| r.text(0)).collect())
    }

    async fn insert_sample(&self, s: &mut Session, v: &Sample) -> R<i32> {
        self.returning_id(s, "Samples", "SampleId",
            &["Code", "Amount", "Extra", "Legacy", "Precise", "Zoned", "Ref", "Active", "Kind", "LongText", "Title", "Note"],
            &[(&v.code).into(), Val::Dec(Some(v.amount)), Val::Dec(v.extra), Val::Naive(v.legacy), self.utc(v.precise), Val::Offset(v.zoned), Val::Guid(v.guid), v.active.into(), v.kind.into(), (&v.long_text).into(), (&v.title).into(), v.note.clone().into()],
        ).await
    }

    async fn insert_person(&self, s: &mut Session, v: &Person) -> R<i32> {
        self.returning_id(s, "Persons", "PersonId", &["Username", "Email", "Bio", "Image", "Hash", "Salt"],
            &[(&v.username).into(), (&v.email).into(), v.bio.clone().into(), v.image.clone().into(), Val::Blob(v.hash.clone()), Val::Blob(v.salt.clone())]).await
    }

    async fn insert_article(&self, s: &mut Session, v: &Article) -> R<i32> {
        self.returning_id(s, "Articles", "ArticleId", &["Slug", "Title", "Description", "Body", "AuthorPersonId", "CreatedAt", "UpdatedAt"],
            &[(&v.slug).into(), (&v.title).into(), v.description.clone().into(), (&v.body).into(), Val::Int(v.author_id), self.utc(v.created), self.utc(v.updated)]).await
    }

    async fn insert_comment(&self, s: &mut Session, v: &Comment) -> R<i32> {
        self.returning_id(s, "Comments", "CommentId", &["Body", "AuthorId", "ArticleId", "CreatedAt", "UpdatedAt"],
            &[(&v.body).into(), v.author_id.into(), v.article_id.into(), self.utc(v.created), self.utc(v.updated)]).await
    }

    async fn insert_tag(&self, s: &mut Session, id: &str) -> R<()> {
        let sql = self.q(r#"INSERT INTO "Tags" ("TagId") VALUES ($1)"#, "INSERT INTO [Tags] ([TagId]) VALUES (@P1)");
        s.execute(sql, &[id.into()]).await.map(drop)
    }

    async fn insert_article_tag(&self, s: &mut Session, article: i32, tag: &str) -> R<()> {
        let sql = self.q(r#"INSERT INTO "ArticleTags" ("ArticleId", "TagId") VALUES ($1, $2)"#, "INSERT INTO [ArticleTags] ([ArticleId], [TagId]) VALUES (@P1, @P2)");
        s.execute(sql, &[article.into(), tag.into()]).await.map(drop)
    }

    async fn insert_favorite(&self, s: &mut Session, article: i32, person: i32) -> R<()> {
        let sql = self.q(r#"INSERT INTO "ArticleFavorites" ("ArticleId", "PersonId") VALUES ($1, $2)"#, "INSERT INTO [ArticleFavorites] ([ArticleId], [PersonId]) VALUES (@P1, @P2)");
        s.execute(sql, &[article.into(), person.into()]).await.map(drop)
    }

    async fn update_person(&self, s: &mut Session, old: &Person, new: &Person) -> R<u64> {
        let mut c: Vec<(&str, Val)> = Vec::new();
        if old.username != new.username { c.push(("Username", (&new.username).into())); }
        if old.email != new.email { c.push(("Email", (&new.email).into())); }
        if old.bio != new.bio { c.push(("Bio", new.bio.clone().into())); }
        if old.image != new.image { c.push(("Image", new.image.clone().into())); }
        if old.hash != new.hash { c.push(("Hash", Val::Blob(new.hash.clone()))); }
        if old.salt != new.salt { c.push(("Salt", Val::Blob(new.salt.clone()))); }
        self.update(s, "Persons", "PersonId", old.id, c).await
    }

    async fn update_sample(&self, s: &mut Session, old: &Sample, new: &Sample) -> R<u64> {
        let mut c: Vec<(&str, Val)> = Vec::new();
        if old.active != new.active { c.push(("Active", new.active.into())); }
        if old.amount != new.amount { c.push(("Amount", Val::Dec(Some(new.amount)))); }
        if old.note != new.note { c.push(("Note", new.note.clone().into())); }
        self.update(s, "Samples", "SampleId", old.id, c).await
    }

    async fn delete_article(&self, s: &mut Session, id: i32) -> R<u64> {
        let sql = self.q(r#"DELETE FROM "Articles" WHERE "ArticleId" = $1"#, "DELETE FROM [Articles] WHERE [ArticleId] = @P1");
        s.execute(sql, &[id.into()]).await
    }

    async fn names(&self, s: &mut Session, q: Names) -> R<Vec<String>> {
        let engine = self.engine();
        let (user, bio, id) = (self.name("Username"), self.name("Bio"), self.name("PersonId"));
        let p1 = self.p(1);
        let mut vals: Vec<Val> = Vec::new();
        // "contains" of C#: ordinal. SQLite instr is, SQL Server LIKE follows the column collation.
        let mut contains = |col: &str, text: String| match engine {
            Engine::Sqlite => { vals.push(Val::Text(Some(text))); format!("instr({col}, $1) > 0") }
            Engine::Postgres => { vals.push(Val::Text(Some(format!("%{}%", like_escape(&text))))); format!("{col} LIKE $1") }
            Engine::SqlServer => { vals.push(Val::Text(Some(format!("%{}%", like_escape(&text).replace('[', "\\["))))); format!("{col} LIKE @P1 ESCAPE N'\\'") }
        };
        let mut order = id.clone();
        let filter = match q {
            Names::Eq(v) => { let f = format!("{user} = {p1}"); vals.push(Val::Text(Some(v))); f }
            Names::LowerEq(v) => { let f = format!("lower({user}) = {p1}"); vals.push(Val::Text(Some(v))); f }
            Names::BioIs(None) => format!("{bio} IS NULL"),
            Names::BioIs(Some(v)) => { let f = format!("{bio} = {p1}"); vals.push(Val::Text(Some(v))); f }
            // C# `!=` keeps the nulls
            Names::BioNot(v) => { let f = format!("{bio} <> {p1} OR {bio} IS NULL"); vals.push(Val::Text(Some(v))); f }
            Names::Contains(v) => contains(&user, v),
            Names::BioContains(v) => contains(&bio, v),
            Names::StartsWith(v) => {
                let escaped = like_escape(&v);
                let escape = if engine == Engine::Postgres { "" } else { " ESCAPE '\\'" };
                vals.push(Val::Text(Some(format!("{escaped}%"))));
                format!("{user} LIKE {p1}{escape}")
            }
            Names::In(list) => {
                // `IN ()` is not SQL; EF's Contains on an empty list is simply false.
                if list.is_empty() {
                    "1 = 0".into()
                } else if engine == Engine::Postgres {
                    vals.push(Val::List(list));
                    format!("{user} = ANY($1)")
                } else {
                    let marks: Vec<String> = (1..=list.len()).map(|i| self.p(i)).collect();
                    vals.extend(list.iter().map(Val::from));
                    format!("{user} IN ({})", marks.join(", "))
                }
            }
            Names::OrderBio => { order = format!("{bio}, {id}"); "1 = 1".into() }
            Names::OrderName => { order = user.clone(); "1 = 1".into() }
        };
        let sql = format!("SELECT {user} FROM {} WHERE {filter} ORDER BY {order}", self.name("Persons"));
        Ok(s.fetch(&sql, &vals).await?.iter().map(|r| r.text(0)).collect())
    }
}
