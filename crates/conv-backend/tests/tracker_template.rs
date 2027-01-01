//! Runs the change tracker of the generated app (`conv_db_track.rs`) against a
//! database that only records, in the shapes the translator writes: a lock
//! held while something that needs it is evaluated would never come back, so
//! the program has a time limit (row 2920).

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TRACKER: &str = include_str!("../src/rustgen/templates/conv_db_track.rs");

const DATABASE: &str = include_str!("../src/rustgen/templates/conv_db.rs");

/// `Val` as the template has it, so it cannot drift. The types of the crates
/// it names stand in: the tracker only compares and clones them.
fn value() -> String {
    let start = DATABASE.find("pub enum Val {").unwrap();
    let end = start + DATABASE[start..].find("\n}\n").unwrap() + 3;
    format!(
        "#[derive(Clone, Debug, PartialEq)]\n{}",
        &DATABASE[start..end]
    )
}

const BEFORE: &str = r#"
#![allow(dead_code)]
type Decimal = u8;
type NaiveDateTime = u8;
type Uuid = u8;
type Utc = u8;
type FixedOffset = u8;
type DateTime<Zone> = Zone;
#[derive(Clone, Copy)]
pub enum Kind { Plain }
pub enum DbError { Unique(String), Other(String) }
pub fn param(n: usize, _: Kind) -> String { format!("?{n}") }
fn locked<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
pub struct Session;
impl Session { fn in_transaction(&self) -> bool { false } }
pub struct Row(i32);
impl Row {
    fn int(&self, _: usize) -> Result<Option<i32>, ()> { Ok(Some(self.0)) }
    fn long(&self, _: usize) -> Result<Option<i64>, ()> { Ok(Some(i64::from(self.0))) }
}
#[derive(Default)]
pub struct Context<C> {
    session: std::sync::Mutex<(bool, Option<Session>)>,
    tracker: std::sync::Mutex<Tracker>,
    log: std::sync::Mutex<Vec<String>>,
    of: C,
}
impl<C> Context<C> {
    async fn fetch(&self, sql: &str, values: &[Val]) -> Result<Vec<Row>, DbError> {
        let mut log = locked(&self.log);
        log.push(format!("{sql} {values:?}"));
        Ok(vec![Row(40 + log.len() as i32)])
    }
    async fn execute(&self, sql: &str, values: &[Val]) -> Result<u64, DbError> {
        locked(&self.log).push(format!("{sql} {values:?}"));
        Ok(1)
    }
    async fn begin(&self, _: bool) -> Result<(), ()> { Ok(()) }
    async fn commit(&self) -> Result<(), ()> { Ok(()) }
    async fn rollback(&self) -> Result<(), ()> { Ok(()) }
}
"#;

const AFTER: &str = r#"
static PERSON: Model = Model { table: "P", key: &["Id"], parents: &[], columns: &["Id"] };
static NOTE: Model = Model { table: "N", key: &["Id"],
    parents: &[Parent { table: "P", rule: Rule::Refused, at: &[1] }], columns: &["Id", "Person", "Body"] };
static TAGGED: Model = Model { table: "T", key: &["Note", "Tag"],
    parents: &[Parent { table: "N", rule: Rule::Cascade, at: &[0] }], columns: &["Note", "Tag"] };

static WORD: Model = Model { table: "W", key: &["Word"], parents: &[], columns: &[] };
static MARK: Model = Model { table: "M", key: &["Id"], parents: &[], columns: &["Id", "Name"] };

/// One changed column of a kept row, then a delete, an update and an insert in
/// one save.
async fn changes(context: &Context<()>) {
    let int = |id| Val::Int(Some(id));
    let text = |t: &str| Val::Text(Some(t.to_owned()));
    for id in [1, 2, 3] {
        context.tracker().attach(&MARK, vec![int(id)], vec![]);
        context.tracker().keep(&MARK, &[int(id)], vec![int(id), text("old")]);
    }
    context.tracker().set(&MARK, &[int(2)], "Name", text("two"));
    context.tracker().set(&MARK, &[int(1)], "Name", text("old"));
    { let conv_got = context.tracker().modified(&MARK, &[int(1)]); println!("modified {conv_got}"); }
    assert_eq!(context.save().await, Ok(1));
    context.tracker().set(&MARK, &[int(3)], "Name", text("three"));
    context.tracker().add(&MARK, vec![int(9), text("new")], vec![]);
    context.tracker().remove(&MARK, &[int(1)]);
    assert_eq!(context.save().await, Ok(3));
    assert_eq!(context.save().await, Ok(0));
    // Two deletes of one table that differ only in a string key (DECISIONS 24).
    for word in ["a", "B"] {
        context.tracker().attach(&WORD, vec![text(word)], vec![]);
        context.tracker().remove(&WORD, &[text(word)]);
    }
    assert_eq!(context.save().await, Err(SaveError::Update));
    assert_eq!(context.save_ordinal().await, Ok(2));
}

async fn handler(context: &Context<()>) {
    context.tracker().read(&PERSON, vec![Val::Int(Some(7))], vec![], 7_i32);
    let first = {
        let conv_nav0 = { let conv_key = [Val::Int(Some(7))]; let conv_id = context.tracker().id(&PERSON, &conv_key); conv_id };
        let conv_values = vec![Val::Int(None), Val::Int(None), Val::Text(Some("one".into()))];
        let conv_navs = vec![Some(conv_nav0)];
        context.tracker().add_numbered(&NOTE, conv_values, conv_navs)
    };
    let second = {
        let conv_values = vec![Val::Int(None), Val::Int(Some(7)), Val::Text(Some("two".into()))];
        context.tracker().add_numbered(&NOTE, conv_values, vec![None])
    };
    { context.tracker().add(&TAGGED, vec![Val::Int(None), Val::Text(Some("a".into()))], vec![Some(Some(second))]); }
    assert_eq!(context.save().await, Ok(3));
    { let conv_got = context.tracker().value(first, 0); println!("first {conv_got:?}"); }
    { let conv_got = context.tracker().value(second, 0); println!("second {conv_got:?}"); }
    // Saved rows are tracked under the keys they were given.
    let found = context.tracker().id(&NOTE, &[Val::Int(Some(42))]);
    println!("found {}", found == Some(second));
    changes(context).await;
    for line in locked(&context.log).iter() { println!("{line}"); }
}

fn main() {
    let context = Context::<()>::default();
    let mut future = std::pin::pin!(handler(&context));
    let mut waker = std::task::Context::from_waker(std::task::Waker::noop());
    while future.as_mut().poll(&mut waker).is_pending() {}
}
"#;

/// The template as it is written for SQLite.
fn sqlite() -> String {
    let mut out = String::new();
    let mut taken = true;
    for line in TRACKER.lines() {
        if let Some(of) = line.trim_start().strip_prefix("//@") {
            taken = of == "end" || of.split(' ').any(|d| d == "sqlite");
        } else if taken {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[test]
fn a_save_with_numbered_rows_comes_back_and_hands_the_keys_on() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("main.rs");
    std::fs::write(
        &source,
        format!("{BEFORE}\n{}\n{}\n{AFTER}", value(), sqlite()),
    )
    .unwrap();
    let binary = folder.path().join("run");
    let built = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition", "2024", "-o"])
        .arg(&binary)
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut child = Command::new(&binary)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the tracker did not come back: a lock is held twice");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let said = String::from_utf8(out.stdout).unwrap();
    let want = [
        "first Int(Some(41))",
        "second Int(Some(42))",
        "found true",
        "modified false",
        "INSERT INTO N (Person, Body) VALUES (?1, ?2) RETURNING Id [Int(Some(7)), Text(Some(\"one\"))]",
        "INSERT INTO N (Person, Body) VALUES (?1, ?2) RETURNING Id [Int(Some(7)), Text(Some(\"two\"))]",
        "INSERT INTO T (Note, Tag) VALUES (?1, ?2) [Int(Some(42)), Text(Some(\"a\"))]",
        "UPDATE M SET Name = ?1 WHERE Id = ?2 [Text(Some(\"two\")), Int(Some(2))]",
        "DELETE FROM M WHERE Id = ?1 [Int(Some(1))]",
        "UPDATE M SET Name = ?1 WHERE Id = ?2 [Text(Some(\"three\")), Int(Some(3))]",
        "INSERT INTO M (Id, Name) VALUES (?1, ?2) [Int(Some(9)), Text(Some(\"new\"))]",
        "DELETE FROM W WHERE Word = ?1 [Text(Some(\"B\"))]",
        "DELETE FROM W WHERE Word = ?1 [Text(Some(\"a\"))]",
    ];
    assert_eq!(said.lines().collect::<Vec<_>>(), want, "{said}");
}
