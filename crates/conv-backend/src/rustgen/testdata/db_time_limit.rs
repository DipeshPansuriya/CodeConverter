//! Row 3030 (L14): `Command Timeout` of the address on the databases that `sqlx`
//! speaks to: 30 seconds where the address says nothing and 0 for no limit, as
//! Npgsql and Microsoft.Data.Sqlite have it. A stopped statement leaves its
//! connection good for the next request.
#![allow(dead_code)]

mod conv_db;
mod conv_runtime {
    #[derive(Clone, Default)]
    pub struct Scope;
}

use std::time::{Duration, Instant};

use conv_db::{Db, DbResult, Session, Val};

/// A pool where only one connection is free, so the next request gets the
/// connection that the stopped statement ran on.
async fn one(address: &str) -> (Db, Vec<Session>) {
    let db = Db::open(address).await.unwrap();
    let mut held = Vec::new();
    for _ in 0..9 {
        held.push(db.session().await.unwrap());
    }
    (db, held)
}

async fn open(db: &Db, inside: bool) -> Session {
    if inside {
        db.begin(false).await.unwrap()
    } else {
        db.session().await.unwrap()
    }
}

async fn run(db: &Db, sql: &str) {
    let mut s = db.session().await.unwrap();
    s.execute(sql, &[])
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn number(db: &Db, sql: &str, values: &[Val]) -> i64 {
    let next = tokio::time::timeout(Duration::from_secs(3), async {
        let mut s = db.session().await?;
        s.fetch(sql, values).await
    });
    let rows: DbResult<_> = next.await.unwrap_or_else(|_| panic!("unanswered: {sql}"));
    rows.unwrap_or_else(|e| panic!("{sql}: {e}"))[0]
        .long(0)
        .unwrap()
        .unwrap()
}

async fn stopped(db: &Db, inside: bool, sql: &str) {
    let mut s = open(db, inside).await;
    let start = Instant::now();
    let failed = if sql.starts_with("SELECT") {
        s.fetch(sql, &[]).await.err()
    } else {
        s.execute(sql, &[]).await.err()
    };
    let took = start.elapsed();
    assert!(failed.is_some(), "not stopped: {sql}");
    assert!(
        took >= Duration::from_millis(900) && took < Duration::from_secs(3),
        "stopped after {took:?}, not after 1 s: {sql}"
    );
}

/// `sql` waits for the lock of `admin` for 7 seconds, which is let go then.
async fn waits(admin: &Db, address: &str, lock: &str, sql: &str) {
    let mut holder = admin.begin(true).await.unwrap();
    holder.execute(lock, &[]).await.unwrap();
    let db = Db::open(address).await.unwrap();
    let release = async {
        tokio::time::sleep(Duration::from_secs(7)).await;
        holder.commit().await.unwrap();
    };
    let write = async {
        let mut s = db.session().await.unwrap();
        s.execute(sql, &[]).await
    };
    let (done, ()) = tokio::join!(write, release);
    done.unwrap_or_else(|e| panic!("{address}: {e}"));
}

#[tokio::main]
async fn main() {
    let address = std::env::var("CONV_TEST_DB").unwrap();
    let postgres = address.contains("Host=");
    let admin = Db::open(&address).await.unwrap();
    run(&admin, "DROP TABLE IF EXISTS a").await;
    run(&admin, "CREATE TABLE a (id int PRIMARY KEY, v int)").await;
    run(&admin, "INSERT INTO a VALUES (1, 5)").await;
    let write = "UPDATE a SET v = v + 1";
    let value = "SELECT CAST(v AS bigint) FROM a";
    let lock = if postgres {
        "LOCK TABLE a IN ACCESS EXCLUSIVE MODE"
    } else {
        "UPDATE a SET v = v"
    };

    // A short limit, under both names that .NET has for SQLite.
    let names: &[&str] = if postgres {
        &["Command Timeout"]
    } else {
        &["Command Timeout", "Default Timeout"]
    };
    for name in names {
        let (db, _held) = one(&format!("{address};{name}=1")).await;
        let mut cases = vec![(lock, write)];
        if postgres {
            cases.push((lock, "SELECT v FROM a"));
            cases.push(("", "SELECT pg_sleep(8)::text"));
            cases.push(("", "UPDATE a SET v = 8 WHERE pg_sleep(8)::text = ''"));
            // Stopped when rows have been sent already.
            cases.push((
                "",
                "SELECT CASE WHEN g < 5000 THEN repeat('x', 1000) ELSE pg_sleep(8)::text END \
                 FROM generate_series(1, 5000) g",
            ));
        }
        for (lock, sql) in cases {
            for inside in [false, true] {
                let mut holder = admin.begin(true).await.unwrap();
                if !lock.is_empty() {
                    holder.execute(lock, &[]).await.unwrap();
                }
                stopped(&db, inside, sql).await;
                holder.rollback().await.unwrap();
                let echo = "SELECT CAST($1 AS bigint)";
                assert_eq!(number(&db, echo, &[Val::Long(Some(42))]).await, 42);
                assert_eq!(number(&db, value, &[]).await, 5, "written: {sql}");
                if postgres {
                    let left = "SELECT count(*) FROM pg_stat_activity WHERE datname = \
                                current_database() AND pid <> pg_backend_pid() \
                                AND (state = 'active' OR state LIKE 'idle in%')";
                    assert_eq!(number(&admin, left, &[]).await, 0, "left over: {sql}");
                }
                println!("ok   {name}=1, in a transaction: {inside}: {sql}");
            }
        }
        // The write lock that a serializable transaction asks for.
        if !postgres {
            let mut holder = admin.begin(true).await.unwrap();
            holder.execute(lock, &[]).await.unwrap();
            let start = Instant::now();
            assert!(db.begin(true).await.is_err());
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "{:?}",
                start.elapsed()
            );
            holder.rollback().await.unwrap();
            assert_eq!(number(&db, value, &[]).await, 5);
        }
    }

    // Nothing said is 30 seconds, and 0 is no limit: 7 seconds pass in both.
    for said in ["", ";Command Timeout=0"] {
        let address = format!("{address}{said}");
        waits(&admin, &address, lock, write).await;
        if postgres {
            let db = Db::open(&address).await.unwrap();
            let mut s = db.session().await.unwrap();
            let rows = s.fetch("SHOW statement_timeout", &[]).await.unwrap();
            let limit = rows[0].text(0).unwrap().unwrap();
            assert_eq!(limit, if said.is_empty() { "30s" } else { "0" });
        }
        println!("ok   waits 7 s for a lock with `{said}`");
    }
    assert!(
        Db::open(&format!("{address};Command Timeout=soon"))
            .await
            .is_err()
    );
}
