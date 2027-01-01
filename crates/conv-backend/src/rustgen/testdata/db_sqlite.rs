//! Runs the generated `Db` module against a SQLite file.
#![allow(dead_code)]

mod conv_db;
mod conv_runtime {
    #[derive(Clone, Default)]
    pub struct Scope;
}

use chrono::NaiveDate;
use conv_db::{
    Context, Db, DbError, Kind, Model, Parent, Rule, SaveError, Val, connection_string, param,
    required,
};
use rust_decimal::Decimal;

fn text(s: &str) -> Val {
    Val::Text(Some(s.to_owned()))
}

fn settings_error(address: &str) -> impl std::future::Future<Output = String> + '_ {
    async move {
        match Db::open(address).await {
            Err(e) => e.to_string(),
            Ok(_) => panic!("opened"),
        }
    }
}

async fn count(db: &Db, table: &str) -> i64 {
    let mut s = db.session().await.unwrap();
    let rows = s.fetch(&format!("SELECT COUNT(*) FROM {table}"), &[]).await.unwrap();
    rows[0].long(0).unwrap().unwrap()
}

const fn model(table: &'static str, parents: &'static [Parent]) -> Model {
    Model { table, key: &["Id"], parents }
}
static FOLDER: Model = model("Folder", &[]);
static DOC: Model = model("Doc", &[Parent { table: "Folder", rule: Rule::Cascade }]);
static PAGE: Model = model("Page", &[Parent { table: "Doc", rule: Rule::Cascade }]);
static KEPT: Model = model("Page", &[Parent { table: "Doc", rule: Rule::Refused }]);

fn id(n: i32) -> Vec<Val> {
    vec![Val::Int(Some(n))]
}

/// Folder 1, docs 1 and 2, pages 1 (doc 2) and 2 (doc 1), loaded in that order.
fn loaded(context: &Context<()>, page: &'static Model) {
    let mut t = context.tracker();
    t.attach(&FOLDER, id(1), vec![]);
    for doc in [2, 1] {
        t.attach(&DOC, id(doc), vec![id(1)]);
    }
    t.attach(page, id(1), vec![id(2)]);
    t.attach(page, id(2), vec![id(1)]);
}

async fn run(db: &Db, sql: &str) {
    db.session().await.unwrap().execute(sql, &[]).await.unwrap();
}

async fn seed(db: &Db) {
    for sql in [
        "DELETE FROM Folder", "DELETE FROM Log",
        "INSERT INTO Folder VALUES (1)",
        "INSERT INTO Doc VALUES (1, 1)", "INSERT INTO Doc VALUES (2, 1)",
        "INSERT INTO Page VALUES (1, 2)", "INSERT INTO Page VALUES (2, 1)",
    ] {
        run(db, sql).await;
    }
}

async fn log(db: &Db) -> String {
    let mut s = db.session().await.unwrap();
    let rows = s.fetch("SELECT Line FROM Log ORDER BY rowid", &[]).await.unwrap();
    rows.iter().map(|r| r.text(0).unwrap().unwrap()).collect::<Vec<_>>().join(" ")
}

async fn rows(db: &Db) -> i64 {
    count(db, "Folder").await + count(db, "Doc").await + count(db, "Page").await
}

async fn tracker(db: &Db) {
    for sql in [
        "CREATE TABLE Log (Line TEXT)",
        "CREATE TABLE Folder (Id INTEGER PRIMARY KEY)",
        "CREATE TABLE Doc (Id INTEGER PRIMARY KEY, F INTEGER REFERENCES Folder ON DELETE CASCADE)",
        "CREATE TABLE Page (Id INTEGER PRIMARY KEY, D INTEGER REFERENCES Doc ON DELETE CASCADE)",
        "CREATE TRIGGER f AFTER DELETE ON Folder BEGIN INSERT INTO Log VALUES ('f' || OLD.Id); END",
        "CREATE TRIGGER d AFTER DELETE ON Doc BEGIN INSERT INTO Log VALUES ('d' || OLD.Id); END",
        "CREATE TRIGGER p AFTER DELETE ON Page BEGIN INSERT INTO Log VALUES ('p' || OLD.Id); END",
    ] {
        run(db, sql).await;
    }
    let new = || Context::<()>::new(&["ConnectionStrings:Main"], None);

    // The loaded rows go with their principal, dependents first, then by key.
    seed(db).await;
    let c = new();
    loaded(&c, &PAGE);
    c.tracker().remove(&FOLDER, &id(1));
    assert_eq!(c.save().await, Ok(5));
    assert_eq!(log(db).await, "p1 p2 d1 d2 f1");
    assert_eq!(c.save().await, Ok(0), "accepted: nothing left to write");

    // A key is tracked once, and a LEFT JOIN without a row is not tracked.
    seed(db).await;
    let c = new();
    for _ in 0..2 {
        c.tracker().attach(&PAGE, id(1), vec![id(2)]);
    }
    c.tracker().attach(&PAGE, vec![Val::Int(None)], vec![id(2)]);
    c.tracker().remove(&PAGE, &id(1));
    assert_eq!(c.save().await, Ok(1));
    assert_eq!(rows(db).await, 4);

    // A rule that is not copied from EF: nothing is written.
    seed(db).await;
    let c = new();
    loaded(&c, &KEPT);
    c.tracker().remove(&DOC, &id(1));
    assert_eq!(c.save().await, Err(SaveError::Update));
    assert_eq!((rows(db).await, log(db).await), (5, String::new()));

    // Removing what is not tracked writes nothing.
    let c = new();
    c.tracker().remove(&DOC, &id(1));
    assert_eq!(c.save().await, Err(SaveError::Update));

    // A row that is gone: the whole save is rolled back.
    let c = new();
    loaded(&c, &PAGE);
    run(db, "DELETE FROM Page WHERE Id = 2").await;
    run(db, "DELETE FROM Log").await;
    c.tracker().remove(&FOLDER, &id(1));
    assert_eq!(c.save().await, Err(SaveError::Concurrency));
    assert_eq!((rows(db).await, log(db).await), (4, String::new()));

    // An error half way: nothing stays, and the same save works later.
    seed(db).await;
    run(db, "CREATE TRIGGER stop BEFORE DELETE ON Doc WHEN OLD.Id = 2 BEGIN SELECT RAISE(ABORT, 'no'); END").await;
    let c = new();
    loaded(&c, &PAGE);
    c.tracker().remove(&FOLDER, &id(1));
    assert_eq!(c.save().await, Err(SaveError::Update));
    assert_eq!((rows(db).await, log(db).await), (5, String::new()));
    // Inside a transaction of the caller only the save is taken back.
    c.begin(false).await.unwrap();
    c.execute("INSERT INTO Log VALUES ('before')", &[]).await.unwrap();
    assert_eq!(c.save().await, Err(SaveError::Update));
    c.commit().await.unwrap();
    assert_eq!((rows(db).await, log(db).await), (5, "before".to_owned()));
    run(db, "DROP TRIGGER stop").await;
    run(db, "DELETE FROM Log").await;
    assert_eq!(c.save().await, Ok(5));
    assert_eq!(rows(db).await, 0);
}

static BOX: Model = model("Box", &[]);
static CAN: Model = model("Can", &[]);
static TAG: Model = model("Tag", &[]);

/// The order rules of spikes/b2wo that removes reach: `chg-deletes-by-key`,
/// `ins-three-unrelated` (table name), and string keys, which are refused.
async fn order(db: &Db) {
    run(db, "CREATE TABLE Box (Id INTEGER PRIMARY KEY)").await;
    run(db, "CREATE TABLE Can (Id INTEGER PRIMARY KEY)").await;
    run(db, "CREATE TRIGGER x AFTER DELETE ON Box BEGIN INSERT INTO Log VALUES ('b' || OLD.Id); END").await;
    run(db, "CREATE TRIGGER y AFTER DELETE ON Can BEGIN INSERT INTO Log VALUES ('c' || OLD.Id); END").await;
    for n in 1..=2 {
        run(db, &format!("INSERT INTO Box VALUES ({n})")).await;
        run(db, &format!("INSERT INTO Can VALUES ({n})")).await;
    }
    run(db, "DELETE FROM Log").await;
    let c = Context::<()>::new(&["ConnectionStrings:Main"], None);
    for (model, n) in [(&CAN, 2), (&BOX, 2), (&CAN, 1), (&BOX, 1)] {
        c.tracker().attach(model, id(n), vec![]);
        c.tracker().remove(model, &id(n));
    }
    assert_eq!(c.save().await, Ok(4));
    assert_eq!(log(db).await, "b1 b2 c1 c2");
    let c = Context::<()>::new(&["ConnectionStrings:Main"], None);
    for key in ["a", "B"] {
        c.tracker().attach(&TAG, vec![text(key)], vec![]);
        c.tracker().remove(&TAG, &[text(key)]);
    }
    assert_eq!(c.save().await, Err(SaveError::Update));
}

#[tokio::main]
async fn main() {
    let folder = std::env::temp_dir().join(format!("conv-db-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::env::set_current_dir(&folder).unwrap();
    std::fs::write("app.db", "").unwrap();
    std::fs::write(
        "appsettings.json",
        r#"{"connectionStrings":{"Main":"Data Source=app.db"}}"#,
    )
    .unwrap();

    // The address comes from the settings as ASP.NET reads them.
    assert_eq!(connection_string("Main", None).unwrap(), "Data Source=app.db");
    assert_eq!(connection_string("Other", Some("x")).unwrap(), "x");
    assert!(connection_string("Other", None).is_err());
    let said = settings_error("Data Source=app.db;Password=made-up-secret").await;
    assert!(said.contains("'password'") && !said.contains("made-up-secret"), "{said}");
    let said = settings_error("made-up-secret").await;
    assert!(!said.contains("made-up-secret"), "{said}");
    // A database that is not there is not created.
    assert!(Db::open("Data Source=absent.db").await.is_err());
    assert!(!folder.join("absent.db").exists());

    let db = Db::open(&connection_string("Main", None).unwrap()).await.unwrap();
    let mut s = db.session().await.unwrap();
    // The schema of the probe only; the module runs what it is given.
    s.execute(
        "CREATE TABLE Persons (Id INTEGER PRIMARY KEY, Email TEXT, Born TEXT, Paid TEXT, Ref TEXT, Name TEXT NOT NULL)",
        &[],
    )
    .await
    .unwrap();
    s.execute("CREATE UNIQUE INDEX IX_Persons_Email ON Persons (Email)", &[]).await.unwrap();
    drop(s);

    let insert = format!(
        "INSERT INTO Persons (Email, Born, Paid, Ref, Name) VALUES ({}, {}, {}, {}, {})",
        param(1, Kind::Plain),
        param(2, Kind::Plain),
        param(3, Kind::Plain),
        param(4, Kind::Plain),
        param(5, Kind::Plain),
    );
    let born = NaiveDate::from_ymd_opt(2001, 2, 3).unwrap().and_hms_micro_opt(4, 5, 6, 700_000).unwrap();
    let guid = uuid::Uuid::from_u128(0xabcdef);
    let row = |email: &str, paid: i64| {
        vec![
            text(email),
            Val::Date(Some(born)),
            Val::Dec(Some(Decimal::new(paid, 2))),
            Val::Guid(Some(guid)),
            text("n"),
        ]
    };

    // Dropped, rolled back and committed sessions.
    let mut s = db.begin(false).await.unwrap();
    s.execute(&insert, &row("dropped@x", 1)).await.unwrap();
    drop(s);
    assert_eq!(count(&db, "Persons").await, 0);
    let mut s = db.begin(true).await.unwrap();
    s.execute(&insert, &row("back@x", 1)).await.unwrap();
    s.rollback().await.unwrap();
    assert_eq!(count(&db, "Persons").await, 0);
    let mut s = db.begin(true).await.unwrap();
    s.execute(&insert, &row("a@x", 1000)).await.unwrap();
    s.execute(&insert, &row("b@x", 200)).await.unwrap();
    s.commit().await.unwrap();
    assert_eq!(count(&db, "Persons").await, 2);

    let mut s = db.session().await.unwrap();
    let again = s.execute(&insert, &row("a@x", 1)).await.unwrap_err();
    assert!(again.unique_on("Persons", &["Email"]), "{again:?}");
    assert!(!again.unique_on("Persons", &["Name"]));
    let mut nameless = row("c@x", 1);
    nameless[4] = Val::Text(None);
    let other = s.execute(&insert, &nameless).await.unwrap_err();
    assert!(matches!(other, DbError::Other(_)), "{other:?}");
    assert!(!other.to_string().contains("c@x"));

    // EF's text forms are what is stored, and values read back the same.
    let rows = s.fetch("SELECT Born, Paid, Ref FROM Persons ORDER BY Paid COLLATE EF_DECIMAL", &[]).await.unwrap();
    assert_eq!(required(rows[0].text(0).unwrap(), 0).unwrap(), "2001-02-03 04:05:06.7");
    // Ordered as numbers by the database, not as text and not here.
    assert_eq!(rows[0].text(1).unwrap().unwrap(), "2.0");
    assert_eq!(rows[1].text(1).unwrap().unwrap(), "10.0");
    assert_eq!(rows[0].text(2).unwrap().unwrap(), "00000000-0000-0000-0000-000000ABCDEF");
    assert_eq!(rows[0].date(0).unwrap(), Some(born));
    assert_eq!(rows[0].guid(2).unwrap(), Some(guid));
    assert_eq!(rows[1].decimal(1).unwrap(), Some(Decimal::new(10, 0)));
    // A value of another type is an error, not a stop.
    assert!(rows[0].int(0).is_err());
    drop(s);
    tracker(&db).await;
    order(&db).await;
    drop(db);
    std::fs::remove_dir_all(&folder).unwrap();
    println!("SQLite: all checks passed");
}
