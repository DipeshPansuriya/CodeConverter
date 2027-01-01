//! Runs the generated `Db` module against a PostgreSQL server of the test.
#![allow(dead_code)]

mod conv_db;
mod conv_runtime {
    #[derive(Clone, Default)]
    pub struct Scope;
}

use chrono::{DateTime, NaiveDate, Utc};
use conv_db::{Db, DbError, Kind, Val, connection_string, param};
use rust_decimal::Decimal;

fn text(s: &str) -> Val {
    Val::Text(Some(s.to_owned()))
}

async fn count(db: &Db) -> i64 {
    let mut s = db.session().await.unwrap();
    let rows = s.fetch("SELECT COUNT(*) FROM \"Persons\"", &[]).await.unwrap();
    rows[0].long(0).unwrap().unwrap()
}

#[tokio::main]
async fn main() {
    let address = std::env::var("CONV_TEST_PG").unwrap();
    let password = address.split("Password=").nth(1).and_then(|p| p.split(';').next()).unwrap().to_owned();
    // An address from the environment wins over the settings file.
    assert_eq!(connection_string("Probe", None).ok(), std::env::var("ConnectionStrings__Probe").ok());
    let Err(wrong) = Db::open(&address.replace(&password, "not-the-password")).await else {
        panic!("opened with a wrong password")
    };
    assert!(!wrong.to_string().contains("not-the-password") && !wrong.to_string().contains("127.0.0.1"), "{wrong}");
    let Err(part) = Db::open(&format!("{address};Kerberos=x")).await else { panic!("opened") };
    assert!(part.to_string().contains("'kerberos'") && !part.to_string().contains(&password), "{part}");

    let db = Db::open(&address).await.unwrap();
    let mut s = db.session().await.unwrap();
    for ddl in [
        "DROP TABLE IF EXISTS \"Persons\"",
        "CREATE TABLE \"Persons\" (\"Id\" serial PRIMARY KEY, \"Email\" text, \"Born\" timestamp with time zone, \"Paid\" numeric(18,2), \"Ref\" uuid, \"Name\" text NOT NULL)",
        "CREATE UNIQUE INDEX \"IX_Persons_Email\" ON \"Persons\" (\"Email\")",
    ] {
        s.execute(ddl, &[]).await.unwrap();
    }
    drop(s);

    let insert = format!(
        "INSERT INTO \"Persons\" (\"Email\", \"Born\", \"Paid\", \"Ref\", \"Name\") VALUES ({}, {}, {}, {}, {})",
        param(1, Kind::Plain),
        param(2, Kind::Plain),
        param(3, Kind::Plain),
        param(4, Kind::Plain),
        param(5, Kind::Plain),
    );
    let born: DateTime<Utc> = NaiveDate::from_ymd_opt(2001, 2, 3).unwrap().and_hms_opt(4, 5, 6).unwrap().and_utc();
    let guid = uuid::Uuid::from_u128(0xabcdef);
    let row = |email: &str, paid: i64| {
        vec![
            text(email),
            Val::Utc(Some(born)),
            Val::Dec(Some(Decimal::new(paid, 2))),
            Val::Guid(Some(guid)),
            text("n"),
        ]
    };

    let mut s = db.begin(false).await.unwrap();
    s.execute(&insert, &row("dropped@x", 1)).await.unwrap();
    drop(s);
    assert_eq!(count(&db).await, 0);
    let mut s = db.begin(true).await.unwrap();
    s.execute(&insert, &row("back@x", 1)).await.unwrap();
    s.rollback().await.unwrap();
    assert_eq!(count(&db).await, 0);
    let mut s = db.begin(true).await.unwrap();
    s.execute(&insert, &row("a@x", 1000)).await.unwrap();
    s.execute(&insert, &row("b@x", 200)).await.unwrap();
    s.commit().await.unwrap();
    assert_eq!(count(&db).await, 2);

    let mut s = db.session().await.unwrap();
    let again = s.execute(&insert, &row("a@x", 1)).await.unwrap_err();
    assert!(again.unique_on("Persons", &["Email"]), "{again:?}");
    assert!(!again.unique_on("Persons", &["Name"]));
    let mut nameless = row("c@x", 1);
    nameless[4] = Val::Text(None);
    let other = s.execute(&insert, &nameless).await.unwrap_err();
    assert!(matches!(other, DbError::Other(_)), "{other:?}");
    assert!(!other.to_string().contains("c@x"));

    let rows = s.fetch("SELECT \"Born\", \"Paid\", \"Ref\", \"Id\" FROM \"Persons\" ORDER BY \"Paid\"", &[]).await.unwrap();
    assert_eq!(rows[0].decimal(1).unwrap(), Some(Decimal::new(200, 2)));
    assert_eq!(rows[1].decimal(1).unwrap(), Some(Decimal::new(1000, 2)));
    assert_eq!(rows[0].utc(0).unwrap(), Some(born));
    assert_eq!(rows[0].guid(2).unwrap(), Some(guid));
    assert!(rows[0].int(3).unwrap().is_some());
    assert!(rows[0].int(0).is_err());
    s.execute("DROP TABLE \"Persons\"", &[]).await.unwrap();
    println!("PostgreSQL: all checks passed");
}
