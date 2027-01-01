//! Row 3024 (M3) on the databases that `sqlx` speaks to: a caller hangs up
//! while its statement runs or waits. Are later requests answered, and what is
//! left on the server? Every check is printed.
#![allow(dead_code)]

mod conv_db;
mod conv_runtime {
    #[derive(Clone, Default)]
    pub struct Scope;
}

use std::time::Duration;

use conv_db::{Db, Session};

async fn open(db: &Db, inside: bool) -> Session {
    if inside {
        db.begin(false).await.unwrap()
    } else {
        db.session().await.unwrap()
    }
}

async fn run(db: &Db, sql: &str) {
    let mut s = db.session().await.unwrap();
    s.execute(sql, &[]).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn number(db: &Db, sql: &str) -> i64 {
    let mut s = db.session().await.unwrap();
    s.fetch(sql, &[]).await.unwrap()[0].long(0).unwrap().unwrap()
}

#[tokio::main]
async fn main() {
    let address = std::env::var("CONV_TEST_DB").unwrap();
    let postgres = address.contains("Host=");
    let admin = Db::open(&address).await.unwrap();
    run(&admin, "DROP TABLE IF EXISTS a").await;
    run(&admin, "CREATE TABLE a (id int PRIMARY KEY, v int)").await;
    run(&admin, "INSERT INTO a VALUES (1, 5)").await;
    let slow = "SELECT count(*) FROM (WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
                WHERE i < 60000000) SELECT i FROM n) t";
    let cases: &[(&str, &str, &str)] = if postgres {
        const LOCK: &str = "LOCK TABLE a IN ACCESS EXCLUSIVE MODE";
        &[
            ("a write that waits for a lock", "UPDATE a SET v = v + 1", "UPDATE a SET v = 6"),
            ("a read that waits for a lock", LOCK, "SELECT v FROM a"),
            ("a slow read", "", "SELECT pg_sleep(8)::text"),
            ("a slow write", "", "UPDATE a SET v = 8 WHERE pg_sleep(8)::text = ''"),
        ]
    } else {
        &[
            ("a write that waits for a lock", "UPDATE a SET v = v + 1", "UPDATE a SET v = 6"),
            ("a slow read", "", slow),
        ]
    };
    let mut failed = false;
    let db = Db::open(&address).await.unwrap();
    let mut held = Vec::new();
    for _ in 0..9 {
        held.push(db.session().await.unwrap());
    }
    for connections in [1, 10] {
        held.truncate(10 - connections);
        for (what, lock, sql) in cases {
            for inside in [false, true] {
                let mut holder = None;
                if !lock.is_empty() {
                    let mut s = admin.begin(true).await.unwrap();
                    s.execute(lock, &[]).await.unwrap();
                    holder = Some(s);
                }
                let gone = tokio::time::timeout(Duration::from_millis(500), async {
                    let mut s = open(&db, inside).await;
                    if sql.starts_with("SELECT") {
                        s.fetch(sql, &[]).await.map(|_| ())
                    } else {
                        s.execute(sql, &[]).await.map(|_| ())
                    }
                })
                .await;
                let mut unanswered = 0;
                for _ in 0..30 {
                    let next = tokio::time::timeout(Duration::from_secs(1), async {
                        db.session().await?.fetch("SELECT 1", &[]).await.map(|r| r.len())
                    })
                    .await;
                    if !matches!(next, Ok(Ok(1))) {
                        unanswered += 1;
                        if unanswered == 3 {
                            break;
                        }
                    }
                }
                let good = gone.is_err() && unanswered == 0;
                failed |= !good;
                let inside = if inside { ", in a transaction" } else { "" };
                let case = format!("{connections} connection(s), {what}{inside}");
                println!(
                    "{} {case}: later requests are answered: ({}, {unanswered})",
                    if good { "ok  " } else { "FAIL" },
                    gone.is_err()
                );
                if let Some(s) = holder.take() {
                    s.rollback().await.unwrap();
                }
                // What the server still does of it, and what it leaves.
                tokio::time::sleep(Duration::from_secs(10)).await;
                let after = tokio::time::timeout(Duration::from_secs(30), async {
                    db.session().await?.fetch("SELECT 1", &[]).await.map(|r| r.len())
                })
                .await;
                println!("     {case}: once it is over, the pool answers: {}", matches!(after, Ok(Ok(1))));
                if postgres {
                    let open = number(
                        &admin,
                        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
                         AND pid <> pg_backend_pid() AND (state = 'active' OR state LIKE 'idle in%')",
                    )
                    .await;
                    println!("     {case}: running or in a transaction 10 s later: {open}");
                }
                let v = number(&admin, "SELECT CAST(v AS bigint) FROM a").await;
                println!("     {case}: the value 5 is now {v}");
                run(&admin, "UPDATE a SET v = 5").await;
            }
        }
    }
    std::process::exit(i32::from(failed));
}
