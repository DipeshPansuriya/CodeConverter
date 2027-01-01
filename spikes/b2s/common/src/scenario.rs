//! The same ten steps, in the same order, as `ef/Program.cs` (`Run`).
use crate::*;
use chrono::{NaiveDate, TimeDelta};

fn t0() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 1, 2).unwrap().and_hms_micro_opt(3, 4, 5, 123_456).unwrap()
}
fn at(minutes: i64) -> NaiveDateTime { t0() + TimeDelta::minutes(minutes) }

pub async fn run<Q: Repo>(r: &Q) -> R<Vec<String>> {
    let engine = r.engine();
    let pg = engine == Engine::Postgres;
    let zoned = |m: i64| -> DateTime<FixedOffset> {
        let offset = FixedOffset::east_opt(if pg { 0 } else { 19_800 }).unwrap();
        at(m).and_local_timezone(offset).unwrap()
    };
    let mut out: Vec<String> = Vec::new();
    let mut current;
    macro_rules! line { ($($a:tt)*) => { out.push(format!("{current}|{}", format!($($a)*))) } }
    macro_rules! step { ($n:expr) => { current = $n; } }

    let sample_text = |s: &Sample| format!(
        "sample {};{};{};{};{};{};{};{};{};{};{};{};{}",
        s.id, s.code, s.amount, s.extra.map_or("NULL".into(), |d| d.to_string()), fmt_date(s.legacy, false),
        fmt_date(s.precise, pg), fmt_offset(s.zoned), s.guid, if s.active { "True" } else { "False" }, s.kind,
        short(&s.long_text), s.title, s.note.clone().unwrap_or("NULL".into()));
    let cs = |b: bool| if b { "True" } else { "False" };

    step!("q01 lookup by key");
    {
        let s = &mut r.session().await?;
        let a = r.article_by_slug(s, "post-2").await?.expect("post-2");
        line!("article {};{};{};{};{};{};{}", a.id, a.slug, a.title, a.description.clone().unwrap_or("NULL".into()), short(&a.body), fmt_date(a.created, true), fmt_date(a.updated, true));
        let none = r.person(s, 999).await?.is_none();
        line!("missing {}", cs(none));
        for id in [1, 2, 4] {
            let v = r.sample(s, id).await?.expect("sample");
            line!("{}", sample_text(&v));
        }
    }

    step!("q02 list filter order page");
    {
        let s = &mut r.session().await?;
        let f = |tag, author, favorited| Filter { tag, author, favorited };
        for (filter, offset, limit) in [
            (f(None, None, None), 1, 3),
            (f(Some("rust"), None, None), 0, 20),
            (f(None, Some("alice"), Some("carol")), 0, 1),
            (f(None, Some("ALICE"), None), 0, 20),
        ] {
            let n = r.count_filtered(s, filter).await?;
            line!("count {n}");
            for mut a in r.page(s, filter, 3, offset, limit).await? {
                a.tags.sort();
                line!("{};{};{};{};tags={};favs={};fav={};by={};follow={}", a.slug, a.title, a.description.unwrap_or("NULL".into()), fmt_date(a.created, true), a.tags.join(","), a.favorites, cs(a.favorited), a.username.unwrap_or_default(), cs(a.followed));
            }
        }
        for (code, amount) in r.samples_over(s, Decimal::new(200, 2)).await? {
            line!("amount {code} {amount}");
        }
    }

    step!("q03 two level include");
    {
        let s = &mut r.session().await?;
        let (_, comments) = r.with_comments(s, "post-1").await?.expect("post-1");
        for (c, p) in comments {
            line!("comment {};{};{};{};{}", c.id, c.body, fmt_date(c.created, true), p.username, p.bio.unwrap_or("NULL".into()));
        }
        let all = r.all_data(s, "post-1").await?.expect("post-1");
        line!("author {};favorites {};tags {};body {}", all.author.map(|p| p.username).unwrap_or_default(), all.favorites.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","), all.tags.join(","), all.article.body.chars().count());
    }

    step!("q04 count");
    {
        let s = &mut r.session().await?;
        let n = r.count_feed(s, 3).await?;
        line!("feed {n}");
        let n = r.count(s, "Articles").await?;
        line!("all {n}");
        let (a, b) = (r.article_exists(s, "post-1").await?, r.article_exists(s, "nope").await?);
        line!("exists {} {}", cs(a), cs(b));
    }

    step!("q05 insert returning id");
    {
        let mut v = Sample {
            id: 0, code: "NEW".into(), amount: Decimal::new(1005, 3), extra: Some(Decimal::new(12345, 1)),
            legacy: at(20), precise: at(21), zoned: zoned(22), guid: Uuid::from_u128(0xffeeddcc_bbaa_9988_7766_554433221100),
            active: true, kind: 2, long_text: "é".repeat(20_000), title: "Здравствуйте, مرحبا".into(), note: None,
        };
        let s = &mut r.session().await?;
        v.id = r.insert_sample(s, &v).await?;
        line!("sample id {}", v.id);
        let back = r.sample(s, v.id).await?.expect("new sample");
        line!("read back {}", sample_text(&back));
        let author = r.person(s, 1).await?.expect("person 1");
        assert!(r.tag_exists(s, "rust").await?);
        let mut tx = r.begin(false).await?;
        let a = Article { id: 0, slug: "post-new".into(), title: "New".into(), description: Some("n".into()), body: "b".into(), author_id: Some(author.id), created: at(30), updated: at(30) };
        let id = r.insert_article(&mut tx, &a).await?;
        r.insert_tag(&mut tx, "नया").await?;
        r.insert_article_tag(&mut tx, id, "rust").await?;
        r.insert_article_tag(&mut tx, id, "नया").await?;
        r.commit(tx).await?;
        line!("article id {id}");
    }

    step!("q06 update changed columns");
    {
        let s = &mut r.session().await?;
        let old = r.person(s, 2).await?.expect("person 2");
        {
            let other = &mut r.session().await?;
            let o = r.person(other, 2).await?.expect("person 2");
            let mut n = o.clone();
            n.image = Some("changed-elsewhere".into());
            r.update_person(other, &o, &n).await?;
        }
        let mut new = old.clone();
        new.bio = Some("edited".into());
        let rows = r.update_person(s, &old, &new).await?;
        line!("rows {rows}");
        let rows = r.update_person(s, &new, &new).await?;
        line!("rows with no change {rows}");
        let old = r.sample(s, 3).await?.expect("sample 3");
        let mut new = old.clone();
        new.amount = Decimal::new(7770, 2);
        new.note = None;
        new.active = !new.active;
        let rows = r.update_sample(s, &old, &new).await?;
        line!("rows {rows}");
    }

    step!("q07 delete with children");
    {
        let s = &mut r.session().await?;
        let a = r.article_by_slug(s, "post-1").await?.expect("post-1");
        let rows = r.delete_article(s, a.id).await?;
        line!("rows {rows}");
        let (c, t, f) = (r.count(s, "Comments").await?, r.count(s, "ArticleTags").await?, r.count(s, "ArticleFavorites").await?);
        line!("left comments {c} tags {t} favorites {f}");
    }

    let person = |username: &str, email: &str| Person { id: 0, username: username.into(), email: email.into(), bio: None, image: None, hash: vec![], salt: vec![] };
    let comment = |article_id, author_id, body: &str, m| Comment { id: 0, body: body.into(), author_id, article_id, created: at(m), updated: at(m) };
    let article = |slug: &str| Article { id: 0, slug: slug.into(), title: String::new(), description: None, body: String::new(), author_id: None, created: at(1), updated: at(1) };
    let error = |e: DbError| match e {
        DbError::Unique(f) => format!("unique {}", f.unwrap_or("unnamed")),
        DbError::Other(_) => "other error".into(),
    };

    step!("q08 transaction rollback");
    {
        let mut tx = r.begin(true).await?;
        r.insert_person(&mut tx, &person("rolled", "rolled@example.invalid")).await?;
        let n = r.count(&mut tx, "Persons").await?;
        line!("inside {n}");
        r.rollback(tx).await?;
        let s = &mut r.session().await?;
        let n = r.count(s, "Persons").await?;
        line!("after rollback {n}");
        let mut tx = r.begin(false).await?;
        let a = r.article_by_slug(&mut tx, "post-2").await?.expect("post-2");
        r.insert_comment(&mut tx, &comment(a.id, 1, "kept", 40)).await?;
        r.commit(tx).await?;
        let n = r.count(s, "Comments").await?;
        line!("after commit {n}");
        // the second write fails; the transaction is dropped without commit, so the first must not stay
        {
            let mut tx = r.begin(false).await?;
            r.insert_tag(&mut tx, "half").await?;
            match r.insert_person(&mut tx, &person("alice", "other@example.invalid")).await {
                Ok(_) => line!("saved"),
                Err(e) => line!("{}", error(e)),
            }
        }
        let stayed = r.tag_exists(&mut r.session().await?, "half").await?;
        line!("half tag stayed {}", cs(stayed));
    }

    step!("q09 unique violation");
    {
        let s = &mut r.session().await?;
        macro_rules! attempt { ($label:expr, $call:expr) => {
            match $call.await { Ok(_) => line!("{} saved", $label), Err(e) => line!("{} {}", $label, error(e)) }
        } }
        attempt!("username", r.insert_person(s, &person("carol", "z1@example.invalid")));
        attempt!("email", r.insert_person(s, &person("zed", "carol@example.invalid")));
        attempt!("slug", r.insert_article(s, &article("post-2")));
        attempt!("composite key", r.insert_favorite(s, 2, 3));
        attempt!("foreign key", r.insert_favorite(s, 9999, 3));
        attempt!("not null", r.insert_comment(s, &comment(2, 9999, "", 1)));
    }

    step!("q10 null and case");
    {
        let s = &mut r.session().await?;
        for (label, q) in [
            ("eq exact", Names::Eq("Bob".into())),
            ("eq other case", Names::Eq("bob".into())),
            ("tolower", Names::LowerEq("bob".into())),
            ("bio null", Names::BioIs(None)),
            ("bio equals null variable", Names::BioIs(None)),
            ("bio not x", Names::BioNot("x".into())),
            ("contains case", Names::Contains("AR".into())),
            ("contains wildcard", Names::Contains("_%".into())),
            ("starts with", Names::StartsWith("B".into())),
            ("non latin", Names::BioContains("दुनिया".into())),
            ("in list", Names::In(vec!["alice".into(), "Bob".into(), "nobody".into()])),
            ("order by bio", Names::OrderBio),
            ("order by name", Names::OrderName),
        ] {
            let v = r.names(s, q).await?;
            line!("{label}: {}", v.join(","));
        }
        let t = r.tag_ids(s).await?;
        line!("tags {}", t.join(","));
    }
    Ok(out)
}
