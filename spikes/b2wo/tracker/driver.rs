// Row 2966: the actions of the ../judge cases, done with the converter's change tracker
// (conv_db). Only the cases the tracker can express: no navigation or collection changes;
// updates (row 2920) are of plain columns. `main <case>`; prints what is sent and each save.
use crate::conv_db::{Context, Model, Parent, Rule, SaveError, Val};

type Ctx = Context<()>;

macro_rules! model {
    ($name:ident, $table:literal, [$($key:literal),*], [$($col:literal),*], [$(($to:literal, $rule:ident, [$($at:literal),*])),*]) => {
        static $name: Model = Model {
            table: concat!("\"", $table, "\""),
            key: &[$(concat!("\"", $key, "\"")),*],
            columns: &[$(concat!("\"", $col, "\"")),*],
            parents: &[$(Parent { table: concat!("\"", $to, "\""), rule: Rule::$rule, at: &[$($at),*] }),*],
        };
    };
}
// Rules as csharp/rules/translate gives them: only DeleteBehavior.Cascade is "Cascade".
model!(FOLDER, "Folder", ["Id"], [], []);
model!(DOC, "Doc", ["Id"], [], [("Folder", Cascade, [])]);
model!(PAGE, "Page", ["Id"], [], [("Doc", Cascade, [])]);
model!(MEMO, "Memo", ["Id"], [], [("Folder", Refused, [])]);
model!(NOTE, "Note", ["Id"], [], [("Folder", Refused, [])]);
model!(CLIP, "Clip", ["Id"], [], [("Folder", Cascade, [])]);
model!(PIN, "Pin", ["Id"], [], [("Folder", Refused, [])]);
model!(STUB, "Stub", ["Id"], [], [("Folder", Refused, [])]);
model!(NODE, "Node", ["Id"], [], [("Node", Refused, [])]);
model!(TEAM, "Team", ["Id"], [], [("Player", Refused, [])]);
model!(PLAYER, "Player", ["Id"], [], [("Team", Cascade, [])]);
model!(AUTHOR, "Author", ["Id"], [], []);
model!(BOOK, "Book", ["Id"], [], [("Author", Cascade, [])]);
model!(MANUAL, "Manual", ["Id"], ["Id", "Name"], []);
model!(PLAIN, "Plain", ["Id"], ["Id", "Name", "Stock"], []);
model!(CODE, "Code", ["Id"], ["Id", "Name"], []);
model!(TOKEN, "Token", ["Id"], ["Id", "Name"], []);
model!(SEAT, "Seat", ["Hall", "Num"], ["Hall", "Num", "Name"], []);
model!(USER, "User", ["Id"], [], []);
model!(ARTICLE, "Article", ["Id"], [], []);
model!(LABEL, "Label", ["Id"], [], []);
model!(FAVOURITE, "Favourite", ["UserId", "ArticleId"], ["UserId", "ArticleId"], [("User", Cascade, [0]), ("Article", Cascade, [1])]);
model!(FOLLOW, "Follow", ["FollowerId", "FollowedId"], ["FollowerId", "FollowedId"], [("User", Cascade, [0]), ("User", Cascade, [1])]);
model!(ARTICLE_LABEL, "ArticleLabel", ["ArticlesId", "LabelsId"], [], [("Article", Cascade, []), ("Label", Cascade, [])]);

fn int(n: i32) -> Val {
    Val::Int(Some(n))
}
fn text(s: &str) -> Val {
    Val::Text(Some(s.to_owned()))
}

// A tracked query: the rows of `filter`, attached with their keys and foreign keys.
// `kinds` gives 'i' or 't' for each column read: the key, then each foreign key.
async fn load(c: &Ctx, m: &'static Model, fks: &[&str], kinds: &str, filter: &str) {
    let mut cols: Vec<String> = m.key.iter().map(|k| (*k).to_owned()).collect();
    cols.extend(fks.iter().map(|f| format!("\"{f}\"")));
    let sql = format!("SELECT {} FROM {} {filter}", cols.join(", "), m.table);
    for row in c.fetch(&sql, &[]).await.expect("load") {
        let vals: Vec<Val> = kinds
            .chars()
            .enumerate()
            .map(|(n, k)| match k {
                'i' => Val::Int(row.int(n).expect("int")),
                _ => Val::Text(row.text(n).expect("text")),
            })
            .collect();
        let (key, rest) = vals.split_at(m.key.len());
        c.tracker().attach(m, key.to_vec(), rest.iter().map(|v| vec![v.clone()]).collect());
    }
}
async fn folder(c: &Ctx, id: i32) {
    load(c, &FOLDER, &[], "i", &format!("WHERE \"Id\" = {id}")).await;
}
async fn docs(c: &Ctx, filter: &str) {
    load(c, &DOC, &["FolderId"], "ii", filter).await;
}
async fn pages(c: &Ctx, filter: &str) {
    load(c, &PAGE, &["DocId"], "ii", filter).await;
}
async fn manual(c: &Ctx, id: i32) {
    load(c, &MANUAL, &[], "i", &format!("WHERE \"Id\" = {id}")).await;
}
fn remove(c: &Ctx, m: &'static Model, key: &[Val]) {
    c.tracker().remove(m, key);
}
fn add(c: &Ctx, m: &'static Model, values: Vec<Val>) {
    c.tracker().add(m, values, vec![None; m.parents.len()]);
}
// A row read with all its columns, as a tracked query of the whole entity.
async fn kept(c: &Ctx, id: i32) {
    manual(c, id).await;
    c.tracker().keep(&MANUAL, &[int(id)], vec![int(id), text(&format!("m{id}"))]);
}
fn rename(c: &Ctx, id: i32, name: &str) {
    c.tracker().set(&MANUAL, &[int(id)], "\"Name\"", text(name));
}
async fn kept_plain(c: &Ctx, id: i32) {
    load(c, &PLAIN, &[], "i", &format!("WHERE \"Id\" = {id}")).await;
    c.tracker().keep(&PLAIN, &[int(id)], vec![int(id), text(&format!("p{id}")), int(1)]);
}
fn rename_plain(c: &Ctx, id: i32, name: &str) {
    c.tracker().set(&PLAIN, &[int(id)], "\"Name\"", text(name));
}
// Every Manual row, then remove, change and add, each in the order given.
async fn mix(c: &Ctx, removes: &[i32], updates: &[i32], adds: &[i32]) {
    for id in [2, 3, 5, 9] {
        kept(c, id).await;
    }
    for &id in removes {
        remove(c, &MANUAL, &[int(id)]);
    }
    for &id in updates {
        rename(c, id, &format!("up{id}"));
    }
    for &id in adds {
        add(c, &MANUAL, vec![int(id), text(&format!("new{id}"))]);
    }
}
async fn save(c: &Ctx) {
    println!("SAVE");
    match c.save().await {
        Ok(n) => println!("returned {n}"),
        Err(SaveError::Update) => println!("threw DbUpdateException"),
        Err(SaveError::Concurrency) => println!("threw DbUpdateConcurrencyException"),
    }
}
// Another writer: its own context, not printed.
async fn other(sql: &str) {
    println!("QUIET");
    Ctx::new(&["ConnectionStrings:B2WO"], None).execute(sql, &[]).await.expect("other writer");
    println!("LOUD");
}
fn random_guid() -> Val {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("random");
    Val::Guid(Some(uuid::Uuid::from_bytes(b)))
}
fn guid(n: u32) -> Val {
    Val::Guid(uuid::Uuid::parse_str(&format!("{n:08x}-0000-0000-0000-000000000000")).ok())
}

async fn run(c: &Ctx, name: &str) {
    match name {
        "ins-explicit-keys" => {
            for id in [3, 1, 20, 2] {
                add(c, &MANUAL, vec![int(id), text(&format!("m{id}"))]);
            }
        }
        "ins-string-keys" => {
            for id in ["b", "A", "a", "B", "_x", "a10", "a9"] {
                add(c, &CODE, vec![text(id), text("n")]);
            }
        }
        "ins-string-keys-culture-da" => {
            for id in ["b", "aa", "z"] {
                add(c, &CODE, vec![text(id), text("n")]);
            }
        }
        "ins-guid-keys-set" => {
            for n in [3, 1, 2] {
                add(c, &TOKEN, vec![guid(n), text(&format!("t{n}"))]);
            }
        }
        "ins-guid-key-generated-one" => add(c, &TOKEN, vec![random_guid(), text("t")]),
        "ins-guid-keys-generated-many" => {
            for n in 1..=8 {
                add(c, &TOKEN, vec![random_guid(), text(&format!("t{n}"))]);
            }
        }
        "ins-composite-keys" => {
            for (h, n) in [("b", 1), ("a", 10), ("a", 2), ("B", 1)] {
                add(c, &SEAT, vec![text(h), int(n), text("s")]);
            }
        }
        "cas-required-all-loaded" | "cas-children-removed-by-hand-after-parent" => {
            folder(c, 1).await;
            docs(c, "WHERE \"FolderId\" = 1").await;
            pages(c, "WHERE \"DocId\" IN (1, 2)").await;
            remove(c, &FOLDER, &[int(1)]);
            if name.contains("by-hand") {
                for (d, p) in [(1, [1, 2]), (2, [3, 4])] {
                    remove(c, &DOC, &[int(d)]);
                    for p in p {
                        remove(c, &PAGE, &[int(p)]);
                    }
                }
            }
        }
        "cas-required-loaded-backwards" => {
            pages(c, "ORDER BY \"Id\" DESC").await;
            docs(c, "WHERE \"FolderId\" = 1 ORDER BY \"Id\" DESC").await;
            folder(c, 1).await;
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-required-not-loaded" => {
            folder(c, 1).await;
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-required-partly-loaded" => {
            folder(c, 1).await;
            docs(c, "WHERE \"Id\" = 2").await;
            pages(c, "WHERE \"Id\" = 1").await;
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-by-stub-key" => remove(c, &FOLDER, &[int(1)]),
        "cas-optional-clientsetnull-loaded" | "cas-optional-clientsetnull-not-loaded" | "cas-optional-clientsetnull-partly-loaded" => {
            folder(c, 1).await;
            if name.ends_with("partly-loaded") {
                load(c, &MEMO, &["FolderId"], "ii", "WHERE \"Id\" = 2").await;
            } else if !name.ends_with("not-loaded") {
                load(c, &MEMO, &["FolderId"], "ii", "").await;
            }
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-optional-setnull-loaded" | "cas-optional-setnull-not-loaded" => {
            folder(c, 1).await;
            if !name.ends_with("not-loaded") {
                load(c, &NOTE, &["FolderId"], "ii", "").await;
            }
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-optional-cascade-loaded" => {
            folder(c, 1).await;
            load(c, &CLIP, &["FolderId"], "ii", "").await;
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-restrict-loaded" | "cas-restrict-not-loaded" => {
            folder(c, 1).await;
            if !name.ends_with("not-loaded") {
                load(c, &PIN, &["FolderId"], "ii", "").await;
            }
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-clientcascade-loaded" | "cas-clientcascade-not-loaded" => {
            folder(c, 1).await;
            if !name.ends_with("not-loaded") {
                load(c, &STUB, &["FolderId"], "ii", "").await;
            }
            remove(c, &FOLDER, &[int(1)]);
        }
        "cas-two-parents" => {
            load(c, &FOLDER, &[], "i", "ORDER BY \"Id\" DESC").await;
            docs(c, "").await;
            remove(c, &FOLDER, &[int(2)]);
            remove(c, &FOLDER, &[int(1)]);
        }
        "chg-deletes-by-key" => {
            for id in [9, 2, 5, 3] {
                manual(c, id).await;
                remove(c, &MANUAL, &[int(id)]);
            }
        }
        "chg-delete-add-same-key-new-object" | "chg-delete-add-same-key-equal-values" | "chg-delete-add-same-object" => {
            manual(c, 3).await;
            remove(c, &MANUAL, &[int(3)]);
            let said = if name.ends_with("equal-values") { "m3" } else { "again" };
            add(c, &MANUAL, vec![int(3), text(said)]);
        }
        "chg-self-delete-tree" | "chg-self-delete-root-only" => {
            load(c, &NODE, &["ParentId"], "ii", "ORDER BY \"Id\"").await;
            let n = if name.ends_with("tree") { 4 } else { 1 };
            for id in 1..=n {
                remove(c, &NODE, &[int(id)]);
            }
        }
        "chg-two-tables-delete-cycle" | "chg-two-tables-delete-captain" => {
            load(c, &TEAM, &["CaptainId"], "ii", "").await;
            load(c, &PLAYER, &["TeamId"], "ii", "").await;
            if name.ends_with("cycle") {
                remove(c, &TEAM, &[int(1)]);
            } else {
                let p1 = c.fetch("SELECT \"Id\" FROM \"Player\" WHERE \"Name\" = 'p1'", &[]).await.expect("p1");
                remove(c, &PLAYER, &[Val::Int(p1[0].int(0).expect("id"))]);
            }
        }
        "chg-updates-by-key" => {
            for id in [9, 2, 5, 3] {
                kept(c, id).await;
                rename(c, id, &format!("m{id}!"));
            }
        }
        "chg-mixed-one-table" => {
            for id in [2, 3, 5, 9] {
                kept(c, id).await;
            }
            add(c, &MANUAL, vec![int(7), text("new7")]);
            rename(c, 9, "up9");
            remove(c, &MANUAL, &[int(5)]);
            add(c, &MANUAL, vec![int(1), text("new1")]);
            rename(c, 3, "up3");
            remove(c, &MANUAL, &[int(2)]);
        }
        "chg-delete-update-no-insert" => mix(c, &[5, 2], &[9, 3], &[]).await,
        "chg-three-deletes-one-insert" => mix(c, &[9, 2, 5], &[3], &[1]).await,
        "chg-three-deletes-last-is-smallest" => mix(c, &[9, 5, 2], &[3], &[1]).await,
        "con-update-row-gone" => {
            kept_plain(c, 1).await;
            other("DELETE FROM \"Plain\" WHERE \"Id\" = 1").await;
            rename_plain(c, 1, "mine");
            save(c).await;
        }
        "con-second-of-three-gone" => {
            kept_plain(c, 1).await;
            kept_plain(c, 2).await;
            other("DELETE FROM \"Plain\" WHERE \"Id\" = 2").await;
            rename_plain(c, 1, "mine1");
            rename_plain(c, 2, "mine2");
            c.tracker().add_numbered(&PLAIN, vec![int(0), text("new"), int(3)], vec![]);
        }
        "con-plain-changed" => {
            kept_plain(c, 1).await;
            other("UPDATE \"Plain\" SET \"Stock\" = 7 WHERE \"Id\" = 1").await;
            rename_plain(c, 1, "mine");
        }
        "save-delete-then-again" => {
            manual(c, 3).await;
            remove(c, &MANUAL, &[int(3)]);
            save(c).await;
        }
        "save-nothing" => manual(c, 3).await,
        "con-delete-row-gone" => {
            load(c, &PLAIN, &[], "i", "WHERE \"Id\" = 1").await;
            other("DELETE FROM \"Plain\" WHERE \"Id\" = 1").await;
            remove(c, &PLAIN, &[int(1)]);
        }
        "con-cascade-child-gone" => {
            println!("QUIET");
            c.execute("INSERT INTO \"Author\" (\"Id\", \"Name\") VALUES (1, 'a')", &[]).await.expect("author");
            c.execute("INSERT INTO \"Book\" (\"Id\", \"AuthorId\", \"Title\") VALUES (1, 1, 'b')", &[]).await.expect("book");
            println!("LOUD");
            load(c, &AUTHOR, &[], "i", "").await;
            load(c, &BOOK, &["AuthorId"], "ii", "").await;
            other("DELETE FROM \"Book\" WHERE \"Id\" = 1").await;
            remove(c, &AUTHOR, &[int(1)]);
        }
        "join-favourite-add" => {
            for (u, a) in [(3, 2), (1, 2), (3, 1), (1, 1)] {
                add(c, &FAVOURITE, vec![int(u), int(a)]);
            }
        }
        "join-favourite-remove-loaded" => {
            load(c, &FAVOURITE, &["UserId", "ArticleId"], "iiii", "WHERE \"UserId\" = 2 AND \"ArticleId\" = 1").await;
            remove(c, &FAVOURITE, &[int(2), int(1)]);
        }
        "join-favourite-remove-stub" => remove(c, &FAVOURITE, &[int(2), int(1)]),
        "join-favourite-add-duplicate-unseen" => add(c, &FAVOURITE, vec![int(1), int(1)]),
        "join-favourite-add-duplicate-tracked" => {
            load(c, &FAVOURITE, &["UserId", "ArticleId"], "iiii", "WHERE \"UserId\" = 1 AND \"ArticleId\" = 1").await;
            add(c, &FAVOURITE, vec![int(1), int(1)]);
        }
        "join-follow-add-remove" => {
            add(c, &FOLLOW, vec![int(3), int(1)]);
            load(c, &FOLLOW, &["FollowerId", "FollowedId"], "iiii", "WHERE \"FollowerId\" = 1 AND \"FollowedId\" = 2").await;
            remove(c, &FOLLOW, &[int(1), int(2)]);
            add(c, &FOLLOW, vec![int(2), int(3)]);
        }
        "join-user-delete-loaded" => {
            load(c, &USER, &[], "i", "WHERE \"Id\" = 1").await;
            load(c, &FAVOURITE, &["UserId", "ArticleId"], "iiii", "WHERE \"UserId\" = 1").await;
            load(c, &FOLLOW, &["FollowerId", "FollowedId"], "iiii", "WHERE \"FollowerId\" = 1").await;
            remove(c, &USER, &[int(1)]);
        }
        "join-article-delete-loaded" => {
            load(c, &ARTICLE, &[], "i", "WHERE \"Id\" = 1").await;
            load(c, &LABEL, &[], "t", "").await;
            load(c, &ARTICLE_LABEL, &["ArticlesId", "LabelsId"], "itit", "WHERE \"ArticlesId\" = 1").await;
            remove(c, &ARTICLE, &[int(1)]);
        }
        "join-article-delete-not-loaded" => {
            load(c, &ARTICLE, &[], "i", "WHERE \"Id\" = 1").await;
            remove(c, &ARTICLE, &[int(1)]);
        }
        "fix-late-load-fixes-up" => {
            load(c, &BOOK, &["AuthorId"], "ii", "WHERE \"Id\" = 1").await;
            load(c, &AUTHOR, &[], "i", "").await;
        }
        other => panic!("no case {other}"),
    }
    save(c).await;
}

#[tokio::main]
async fn main() {
    let name = std::env::args().nth(1).unwrap_or_default();
    let c = Ctx::new(&["ConnectionStrings:B2WO"], None);
    if tokio::time::timeout(std::time::Duration::from_secs(20), run(&c, &name)).await.is_err() {
        println!("TIMEOUT");
    }
}
