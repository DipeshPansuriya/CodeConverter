//! Runs the generated `Db` module against a SQL Server of the test (row 3004):
//! what a transaction, a trigger and a slow statement do. Every check is printed.
#![allow(dead_code)]

mod conv_db;
mod conv_runtime {
    #[derive(Clone, Default)]
    pub struct Scope;
}

use std::time::{Duration, Instant};

use conv_db::{Context, Db, Model, SaveError, Val};

static P: Model = Model { table: "P", key: &["Id"], parents: &[], columns: &["Id", "V"] };
static K: Model = Model { table: "K", key: &["Code"], parents: &[], columns: &["Code"] };

static FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn check(what: &str, good: bool, seen: impl std::fmt::Debug) {
    println!("{} {what}: {seen:?}", if good { "ok  " } else { "FAIL" });
    if !good {
        FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Transactions that sessions have open on the server.
const OPEN: &str = "SELECT COUNT(*) FROM sys.dm_tran_session_transactions WHERE is_user_transaction = 1 AND session_id <> @@SPID";

fn context() -> Context<()> {
    Context::new(&["ConnectionStrings:Probe"], None)
}

/// A context whose statements may take `seconds`.
fn limited() -> Context<()> {
    Context::new(&["ConnectionStrings:Short"], None)
}

async fn number(sql: &str) -> i32 {
    let rows = context().fetch(sql, &[]).await.unwrap();
    rows[0].int(0).unwrap().unwrap()
}

async fn run(sql: &str) {
    context().execute(sql, &[]).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

#[tokio::main]
async fn main() {
    let address = std::env::var("ConnectionStrings__Probe").unwrap();
    let db = Db::open(&address.replace("Database=probe", "Database=master")).await.unwrap();
    let mut s = db.session().await.unwrap();
    s.execute("IF DB_ID('probe') IS NOT NULL BEGIN ALTER DATABASE probe SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE probe END", &[]).await.unwrap();
    s.execute("CREATE DATABASE probe", &[]).await.unwrap();
    drop(s);
    for sql in [
        "CREATE TABLE A (Id int PRIMARY KEY, V int)",
        "CREATE TABLE B (Id int PRIMARY KEY, V int)",
        "CREATE TABLE Log (Id int IDENTITY PRIMARY KEY, Line nvarchar(100))",
        "CREATE TABLE T (Id int IDENTITY PRIMARY KEY, V int)",
        "CREATE TABLE R (Id int PRIMARY KEY, V int)",
        "CREATE TABLE P (Id int IDENTITY PRIMARY KEY, V int)",
        "CREATE TABLE K (Code nvarchar(20) COLLATE Latin1_General_CS_AS PRIMARY KEY)",
        "INSERT INTO A VALUES (1, 0)",
        "INSERT INTO B VALUES (1, 0)",
        // CREATE TRIGGER must be a batch of its own, which `EXEC` gives it.
        "EXEC('CREATE TRIGGER T_log ON T AFTER INSERT, UPDATE, DELETE AS INSERT INTO Log (Line) VALUES (N''T'')')",
        "EXEC('CREATE TRIGGER R_no ON R AFTER INSERT AS IF EXISTS (SELECT 1 FROM inserted WHERE V = 9) ROLLBACK')",
    ] {
        run(sql).await;
    }

    // Take(0) with Skip.
    let zero = context()
        .fetch("SELECT Id FROM A ORDER BY Id OFFSET @P1 ROWS FETCH NEXT @P2 ROWS ONLY", &[Val::Int(Some(0)), Val::Int(Some(0))])
        .await
        .map(|r| r.len());
    check("a limit of 0 gives no rows", matches!(zero, Ok(0)), zero.map_err(|e| e.to_string()));

    // An error that leaves the transaction open changes nothing for what follows.
    let c = context();
    c.begin(false).await.unwrap();
    let twice = c.execute("INSERT INTO A VALUES (1, 0)", &[]).await;
    let after = c.execute("INSERT INTO Log (Line) VALUES (N'kept')", &[]).await;
    let done = c.commit().await;
    check("after a duplicate key the transaction goes on", twice.is_err() && after.is_ok() && done.is_ok(), (after.is_ok(), done.is_ok()));
    check("and commits", number("SELECT COUNT(*) FROM Log WHERE Line = N'kept'").await == 1, ());

    // (a) a deadlock: the server rolls the victim's transaction back.
    let (one, two) = (context(), context());
    one.begin(false).await.unwrap();
    two.begin(false).await.unwrap();
    one.execute("UPDATE A SET V = 1", &[]).await.unwrap();
    two.execute("UPDATE B SET V = 2", &[]).await.unwrap();
    let (first, second) = tokio::join!(one.execute("UPDATE B SET V = 1", &[]), two.execute("UPDATE A SET V = 2", &[]));
    check("one of the two is the deadlock victim", first.is_err() != second.is_err(), (first.is_ok(), second.is_ok()));
    let (victim, winner) = if first.is_err() { (one, two) } else { (two, one) };
    winner.commit().await.unwrap();
    let write = victim.execute("INSERT INTO Log (Line) VALUES (N'after deadlock')", &[]).await;
    let read = victim.fetch("SELECT V FROM A", &[]).await.map(|r| r.len());
    let again = victim.begin(false).await;
    let done = victim.commit().await;
    check("the victim's later write fails", write.is_err(), write.as_ref().map_err(|e| e.to_string()));
    check("and its later read, begin and commit", read.is_err() && again.is_err() && done.is_err(), (read.is_ok(), again.is_ok(), done.is_ok()));
    let gone = victim.rollback().await;
    let late = victim.execute("INSERT INTO Log (Line) VALUES (N'after deadlock')", &[]).await;
    check("also after a rollback", late.is_err(), (gone.is_ok(), late.is_ok()));
    drop(victim);
    check("nothing of the victim was written", number("SELECT COUNT(*) FROM Log WHERE Line = N'after deadlock'").await == 0, ());

    // The same for a trigger that rolls the transaction back.
    let c = context();
    c.begin(false).await.unwrap();
    let refused = c.execute("INSERT INTO R VALUES (1, 9)", &[]).await;
    let write = c.execute("INSERT INTO Log (Line) VALUES (N'after trigger')", &[]).await;
    check("after a trigger's ROLLBACK a later write fails", refused.is_err() && write.is_err(), (refused.is_ok(), write.is_ok()));
    drop(c);
    check("and is not there", number("SELECT COUNT(*) FROM Log WHERE Line = N'after trigger'").await == 0, ());

    // (b) a table with a trigger: what EF sends when the model names none.
    let plain = context().fetch("INSERT INTO T (V) OUTPUT INSERTED.Id VALUES (1)", &[]).await.map(|r| r.len());
    check("OUTPUT on a table with a trigger fails, as for EF (334)", plain.is_err(), plain.map_err(|e| e.to_string()));
    run("INSERT INTO T (V) VALUES (1)").await;
    let update = context().execute("UPDATE T SET V = 2 OUTPUT 1 WHERE Id = 1", &[]).await;
    let delete = context().execute("DELETE FROM T OUTPUT 1 WHERE Id = 1", &[]).await;
    check("an update and a delete as EF writes them fail too", update.is_err() && delete.is_err(), (update.is_ok(), delete.is_ok()));
    check("and nothing changed", number("SELECT COUNT(*) FROM T WHERE V = 1").await == 1, ());

    let one = context().execute("UPDATE A SET V = V OUTPUT 1 WHERE Id = 1", &[]).await;
    check("OUTPUT 1 counts the one row on a table without a trigger", matches!(one, Ok(1)), one.map_err(|e| e.to_string()));

    // Several generated keys in one save: given in the order of adding, as EF's
    // MERGE gives them (spikes/b2wo on SQL Server).
    let c = context();
    let ids: Vec<usize> = [30, 10, 20]
        .into_iter()
        .map(|v| c.tracker().add_numbered(&P, vec![Val::Int(None), Val::Int(Some(v))], vec![]))
        .collect();
    let saved = c.save().await;
    let keys: Vec<i32> = ids
        .iter()
        .map(|id| match c.tracker().value(*id, 0) {
            Val::Int(Some(n)) => n,
            _ => 0,
        })
        .collect();
    check("three generated keys follow the order of adding", saved == Ok(3), &keys);
    check("", keys == [1, 2, 3] && number("SELECT V FROM P WHERE Id = 2").await == 10, ());

    // An update and a delete of the tracker, as `OUTPUT 1` statements.
    let c = context();
    for id in [1, 2] {
        let key = [Val::Int(Some(id))];
        c.tracker().attach(&P, key.to_vec(), vec![]);
        c.tracker().keep(&P, &key, vec![Val::Int(Some(id)), Val::Int(Some(0))]);
    }
    c.tracker().set(&P, &[Val::Int(Some(1))], "V", Val::Int(Some(99)));
    c.tracker().remove(&P, &[Val::Int(Some(2))]);
    let saved = c.save().await;
    check("the tracker updates and deletes one row each", saved == Ok(2), saved.as_ref().ok());
    check("", number("SELECT COUNT(*) FROM P WHERE V = 99 OR Id = 2").await == 1, ());

    // String keys that differ in case only: EF keeps one object for them.
    let c = context();
    for code in ["a", "A"] {
        c.tracker().add(&K, vec![Val::Text(Some(code.to_owned()))], vec![]);
    }
    let saved = c.save_ordinal().await;
    check("such keys are refused before the first statement", saved == Err(SaveError::Update), saved.as_ref().ok());
    check("", number("SELECT COUNT(*) FROM K").await == 0, ());

    // (c) the command limit.
    let start = Instant::now();
    let slow = context().fetch("WAITFOR DELAY '00:00:33'; SELECT 1", &[]).await.map(|r| r.len());
    let took = start.elapsed();
    check("a statement is given up after 30 s", slow.is_err() && took < Duration::from_secs(32), (slow.map_err(|e| e.to_string()), took.as_secs()));

    let holder = context();
    holder.begin(false).await.unwrap();
    holder.execute("UPDATE A SET V = 5", &[]).await.unwrap();
    let waiter = limited();
    let start = Instant::now();
    let blocked = waiter.execute("UPDATE A SET V = 6", &[]).await;
    check("a lock wait is given up at the limit of the address", blocked.is_err() && start.elapsed() < Duration::from_secs(6), (blocked.map_err(|e| e.to_string()), start.elapsed().as_secs()));
    let next = waiter.fetch("SELECT 1", &[]).await.map(|r| r.len());
    check("outside a transaction the next statement works", matches!(next, Ok(1)), next.map_err(|e| e.to_string()));
    let inside = limited();
    inside.begin(false).await.unwrap();
    inside.execute("INSERT INTO Log (Line) VALUES (N'before wait')", &[]).await.unwrap();
    let blocked = inside.execute("UPDATE A SET V = 7", &[]).await;
    let write = inside.execute("INSERT INTO Log (Line) VALUES (N'after wait')", &[]).await;
    let done = inside.commit().await;
    check("inside one, every later statement fails", blocked.is_err() && write.is_err() && done.is_err(), (write.is_ok(), done.is_ok()));
    holder.commit().await.unwrap();
    drop(inside);
    check("and nothing of it stays", number("SELECT COUNT(*) FROM Log WHERE Line LIKE N'%wait'").await == 0, ());
    check("the given up statements did not run later", number("SELECT V FROM A").await == 5, ());

    // Row 3024 (L13): a trigger that rolls back and begins again. No statement
    // fails, but what was written before is gone: the commit must not say ok.
    run("CREATE TABLE W (Id int PRIMARY KEY, V int)").await;
    run("EXEC('CREATE TRIGGER W_again ON W AFTER INSERT AS IF EXISTS (SELECT 1 FROM inserted WHERE V = 9) BEGIN ROLLBACK; BEGIN TRAN END')").await;
    for serializable in [false, true] {
        let c = context();
        c.begin(serializable).await.unwrap();
        c.execute("INSERT INTO W VALUES (1, 1)", &[]).await.unwrap();
        let second = c.execute("INSERT INTO W VALUES (2, 9)", &[]).await;
        let done = c.commit().await;
        check("a commit of a transaction that is another one fails", done.is_err(), (second.is_ok(), done.is_ok()));
        let late = c.execute("INSERT INTO W VALUES (3, 1)", &[]).await;
        check("and nothing is sent after it", late.is_err(), late.is_ok());
        drop(c);
        check("and nothing of it stays", number("SELECT COUNT(*) FROM W").await == 0, ());
    }

    let db = Db::open(&address).await.unwrap();
    // Nine held: one connection is left, as in a quiet app.
    let mut held = Vec::new();
    for _ in 0..9 {
        held.push(db.session().await.unwrap());
    }
    // (I1) the level of a transaction does not stay on the connection.
    for commit in [true, false] {
        let mut s = db.begin(true).await.unwrap();
        s.fetch("SELECT V FROM A", &[]).await.unwrap();
        if commit { s.commit().await.unwrap() } else { s.rollback().await.unwrap() }
        let mut s = db.session().await.unwrap();
        let level = s.fetch("SELECT CAST(transaction_isolation_level AS int) FROM sys.dm_exec_sessions WHERE session_id = @@SPID", &[]).await.unwrap()[0].int(0).unwrap();
        check("after a serializable transaction the connection reads committed", level == Some(2), level);
    }

    // Row 3024 (M3): a caller that hangs up while its statement runs or waits.
    for connections in [1, 10] {
        held.truncate(10 - connections);
        for (what, locked, sql, write) in [
            ("a write that waits for a lock", true, "UPDATE A SET V = 6", true),
            ("a read that waits for a lock", true, "SELECT V FROM A", false),
            ("a slow read", false, "WAITFOR DELAY '00:00:25'; SELECT 1", false),
            ("a slow write", false, "WAITFOR DELAY '00:00:25'; UPDATE A SET V = 8", true),
            ("a statement that failed and goes on", false, "RAISERROR('x', 16, 1) WITH NOWAIT; WAITFOR DELAY '00:00:25'", false),
        ] {
            for inside in [false, true] {
                let holder = context();
                if locked {
                    holder.begin(false).await.unwrap();
                    holder.execute("UPDATE A SET V = V + 1", &[]).await.unwrap();
                }
                let gone = tokio::time::timeout(Duration::from_millis(500), async {
                    let mut s = if inside { db.begin(false).await? } else { db.session().await? };
                    if write { s.execute(sql, &[]).await.map(|_| ()) } else { s.fetch(sql, &[]).await.map(|_| ()) }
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
                        // One is enough to show it: each waits a second.
                        if unanswered == 3 { break; }
                    }
                }
                let case = format!("{connections} connection(s), {what}{}", if inside { ", in a transaction" } else { "" });
                check(&format!("{case}: later requests are answered"), gone.is_err() && unanswered == 0, (gone.is_err(), unanswered));
                let running = number("SELECT COUNT(*) FROM sys.dm_exec_requests WHERE database_id = DB_ID('probe') AND session_id <> @@SPID").await;
                check(&format!("{case}: the server runs nothing of it"), running == 0, running);
                let open = number(OPEN).await;
                check(&format!("{case}: and keeps no transaction"), open == i32::from(locked), open);
                if locked {
                    holder.rollback().await.unwrap();
                }
                let v = number("SELECT V FROM A").await;
                check(&format!("{case}: nothing of it is written"), v == 5, v);
                run("UPDATE A SET V = 5").await;
            }
        }
    }

    std::process::exit(i32::from(FAILED.load(std::sync::atomic::Ordering::SeqCst)));
}
