//! The `Db` module a generated project would get. A project has one dialect; this trial holds three.
//! A `Session` is one pooled connection, with or without a transaction: the same query function
//! works in both. A session dropped inside a transaction never commits.
use b2s_common::{DbError, Engine, R, unique_field};
use chrono::{DateTime, FixedOffset, NaiveDateTime, Timelike, Utc};
use rust_decimal::Decimal;
use sqlx::{Column as _, Row as _};
use std::str::FromStr;
use tokio_util::compat::Compat;
use uuid::Uuid;

/// A value bound to a statement. Values are never put into the SQL text.
#[derive(Clone)]
pub enum Val {
    Int(Option<i32>),
    Long(i64),
    Bool(bool),
    Text(Option<String>),
    Blob(Vec<u8>),
    Dec(Option<Decimal>),
    /// `datetime`, `datetime2`, `timestamp without time zone`.
    Naive(NaiveDateTime),
    /// `timestamp with time zone`: always UTC.
    Utc(DateTime<Utc>),
    Offset(DateTime<FixedOffset>),
    Guid(Uuid),
    /// PostgreSQL `= ANY($1)` only.
    List(Vec<String>),
}

impl From<i32> for Val { fn from(v: i32) -> Val { Val::Int(Some(v)) } }
impl From<i64> for Val { fn from(v: i64) -> Val { Val::Long(v) } }
impl From<bool> for Val { fn from(v: bool) -> Val { Val::Bool(v) } }
impl From<&str> for Val { fn from(v: &str) -> Val { Val::Text(Some(v.to_string())) } }
impl From<&String> for Val { fn from(v: &String) -> Val { Val::Text(Some(v.clone())) } }
impl From<Option<String>> for Val { fn from(v: Option<String>) -> Val { Val::Text(v) } }

// EF's text forms in SQLite (Microsoft.Data.Sqlite). Another form would break order and equality.
pub fn sqlite_date(d: NaiveDateTime) -> String {
    let frac = format!("{:07}", d.nanosecond() / 100);
    let frac = frac.trim_end_matches('0');
    let dot = if frac.is_empty() { "" } else { "." };
    format!("{}{dot}{frac}", d.format("%Y-%m-%d %H:%M:%S"))
}
pub fn sqlite_offset(d: DateTime<FixedOffset>) -> String {
    format!("{}{}", sqlite_date(d.naive_local()), d.format("%:z"))
}
pub fn sqlite_decimal(d: Decimal) -> String {
    let s = d.normalize().to_string();
    if s.contains('.') { s } else { format!("{s}.0") }
}
fn parse_date(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").expect("date text in the EF form")
}

pub enum Row {
    Sqlite(sqlx::sqlite::SqliteRow),
    Pg(sqlx::postgres::PgRow),
    Ms(tiberius::Row),
}

macro_rules! sqlx_get {
    ($r:expr, $i:expr, $t:ty) => { $r.try_get::<$t, _>($i).unwrap_or_else(|e| panic!("column {} ({}): {e}", $i, $r.column($i).name())) };
}
macro_rules! ms_get {
    ($r:expr, $i:expr, $t:ty) => { $r.try_get::<$t, _>($i).expect("column type") };
}

impl Row {
    pub fn opt_int(&self, i: usize) -> Option<i32> {
        match self { Row::Sqlite(r) => sqlx_get!(r, i, Option<i32>), Row::Pg(r) => sqlx_get!(r, i, Option<i32>), Row::Ms(r) => ms_get!(r, i, i32) }
    }
    pub fn int(&self, i: usize) -> i32 { self.opt_int(i).expect("not null") }
    pub fn long(&self, i: usize) -> i64 {
        match self { Row::Sqlite(r) => sqlx_get!(r, i, i64), Row::Pg(r) => sqlx_get!(r, i, i64), Row::Ms(r) => ms_get!(r, i, i32).expect("count").into() }
    }
    pub fn bool(&self, i: usize) -> bool {
        match self { Row::Sqlite(r) => sqlx_get!(r, i, bool), Row::Pg(r) => sqlx_get!(r, i, bool), Row::Ms(r) => ms_get!(r, i, bool).expect("not null") }
    }
    pub fn opt_text(&self, i: usize) -> Option<String> {
        match self { Row::Sqlite(r) => sqlx_get!(r, i, Option<String>), Row::Pg(r) => sqlx_get!(r, i, Option<String>), Row::Ms(r) => ms_get!(r, i, &str).map(str::to_string) }
    }
    pub fn text(&self, i: usize) -> String { self.opt_text(i).expect("not null") }
    pub fn blob(&self, i: usize) -> Vec<u8> {
        match self { Row::Sqlite(r) => sqlx_get!(r, i, Vec<u8>), Row::Pg(r) => sqlx_get!(r, i, Vec<u8>), Row::Ms(r) => ms_get!(r, i, &[u8]).expect("not null").to_vec() }
    }
    pub fn opt_dec(&self, i: usize) -> Option<Decimal> {
        match self {
            Row::Sqlite(r) => sqlx_get!(r, i, Option<String>).map(|s| Decimal::from_str(&s).expect("decimal text")),
            Row::Pg(r) => sqlx_get!(r, i, Option<Decimal>),
            Row::Ms(r) => ms_get!(r, i, Decimal),
        }
    }
    pub fn naive(&self, i: usize) -> NaiveDateTime {
        match self { Row::Sqlite(r) => parse_date(&sqlx_get!(r, i, String)), Row::Pg(r) => sqlx_get!(r, i, NaiveDateTime), Row::Ms(r) => ms_get!(r, i, NaiveDateTime).expect("not null") }
    }
    /// A column the model converts to UTC (`timestamp with time zone` in PostgreSQL).
    pub fn utc(&self, i: usize) -> NaiveDateTime {
        match self { Row::Pg(r) => sqlx_get!(r, i, DateTime<Utc>).naive_utc(), _ => self.naive(i) }
    }
    pub fn offset(&self, i: usize) -> DateTime<FixedOffset> {
        match self {
            Row::Sqlite(r) => DateTime::parse_from_str(&sqlx_get!(r, i, String), "%Y-%m-%d %H:%M:%S%.f%:z").expect("offset text"),
            // PostgreSQL keeps the instant only; the driver gives UTC.
            Row::Pg(r) => sqlx_get!(r, i, DateTime<Utc>).fixed_offset(),
            Row::Ms(r) => ms_get!(r, i, DateTime<FixedOffset>).expect("not null"),
        }
    }
    pub fn guid(&self, i: usize) -> Uuid {
        match self {
            Row::Sqlite(r) => Uuid::parse_str(&sqlx_get!(r, i, String)).expect("guid text"),
            Row::Pg(r) => sqlx_get!(r, i, Uuid),
            Row::Ms(r) => ms_get!(r, i, Uuid).expect("not null"),
        }
    }
}

fn sqlx_error(e: sqlx::Error) -> DbError {
    match e {
        // SQLite: 2067 and 1555. PostgreSQL: 23505.
        sqlx::Error::Database(d) if d.is_unique_violation() => DbError::Unique(unique_field(d.constraint().unwrap_or(d.message()))),
        other => DbError::Other(other.to_string()),
    }
}
fn ms_error(e: tiberius::error::Error) -> DbError {
    match e.code() {
        Some(2601 | 2627) => DbError::Unique(unique_field(&e.to_string())),
        _ => DbError::Other(e.to_string()),
    }
}

macro_rules! bind {
    ($q:expr, $vals:expr, sqlite) => {{
        let mut q = $q;
        for v in $vals {
            q = match v {
                Val::Int(x) => q.bind(*x),
                Val::Long(x) => q.bind(*x),
                Val::Bool(x) => q.bind(*x),
                Val::Text(x) => q.bind(x.clone()),
                Val::Blob(x) => q.bind(x.clone()),
                Val::Dec(x) => q.bind(x.map(sqlite_decimal)),
                Val::Naive(x) => q.bind(sqlite_date(*x)),
                Val::Utc(x) => q.bind(sqlite_date(x.naive_utc())),
                Val::Offset(x) => q.bind(sqlite_offset(*x)),
                Val::Guid(x) => q.bind(x.hyphenated().to_string().to_uppercase()),
                Val::List(_) => panic!("lists are expanded into parameters for SQLite"),
            };
        }
        q
    }};
    ($q:expr, $vals:expr, pg) => {{
        let mut q = $q;
        for v in $vals {
            q = match v {
                Val::Int(x) => q.bind(*x),
                Val::Long(x) => q.bind(*x),
                Val::Bool(x) => q.bind(*x),
                Val::Text(x) => q.bind(x.clone()),
                Val::Blob(x) => q.bind(x.clone()),
                Val::Dec(x) => q.bind(*x),
                Val::Naive(x) => q.bind(*x),
                Val::Utc(x) => q.bind(*x),
                Val::Offset(x) => q.bind(x.with_timezone(&Utc)),
                Val::Guid(x) => q.bind(*x),
                Val::List(x) => q.bind(x.clone()),
            };
        }
        q
    }};
}

fn ms_query(sql: &str, vals: &[Val]) -> tiberius::Query<'static> {
    let mut q = tiberius::Query::new(sql.to_string());
    for v in vals {
        match v {
            Val::Int(x) => q.bind(*x),
            Val::Long(x) => q.bind(*x),
            Val::Bool(x) => q.bind(*x),
            Val::Text(x) => q.bind(x.clone()),
            Val::Blob(x) => q.bind(x.clone()),
            Val::Dec(x) => q.bind(*x),
            Val::Naive(x) => q.bind(*x),
            Val::Utc(x) => q.bind(x.naive_utc()),
            Val::Offset(x) => q.bind(*x),
            Val::Guid(x) => q.bind(*x),
            Val::List(_) => panic!("lists are expanded into parameters for SQL Server"),
        }
    }
    q
}

/// A tiberius connection that knows whether a transaction is open. bb8-tiberius 0.17 returns a
/// connection to the pool as it is (`has_broken` is always false), transaction and all.
pub struct MsConn { client: tiberius::Client<Compat<tokio::net::TcpStream>>, in_tx: bool }
pub struct MsManager(bb8_tiberius::ConnectionManager);

impl bb8::ManageConnection for MsManager {
    type Connection = MsConn;
    type Error = bb8_tiberius::Error;
    async fn connect(&self) -> Result<MsConn, Self::Error> {
        Ok(MsConn { client: self.0.connect().await?, in_tx: false })
    }
    async fn is_valid(&self, c: &mut MsConn) -> Result<(), Self::Error> {
        c.client.simple_query("SELECT 1").await?.into_results().await?;
        Ok(())
    }
    /// Closing the connection makes the server roll the transaction back.
    fn has_broken(&self, c: &mut MsConn) -> bool { c.in_tx }
}

pub enum Db {
    Sqlite(sqlx::SqlitePool),
    Pg(sqlx::PgPool),
    Ms(bb8::Pool<MsManager>),
}

pub enum Session {
    Sqlite(sqlx::pool::PoolConnection<sqlx::Sqlite>),
    SqliteTx(sqlx::Transaction<'static, sqlx::Sqlite>),
    Pg(sqlx::pool::PoolConnection<sqlx::Postgres>),
    PgTx(sqlx::Transaction<'static, sqlx::Postgres>),
    Ms(bb8::PooledConnection<'static, MsManager>),
}

impl Db {
    /// The address is read from settings at run time; it is never written into the output.
    pub async fn connect(engine: Engine, address: &str) -> R<Db> {
        Ok(match engine {
            Engine::Sqlite => {
                let options = sqlx::sqlite::SqliteConnectOptions::from_str(&format!("sqlite:{address}"))
                    .map_err(sqlx_error)?
                    .create_if_missing(false)
                    .foreign_keys(true)
                    // EF SQLite writes this collation into ORDER BY and compares of decimal text.
                    .collation("EF_DECIMAL", |a, b| Decimal::from_str(a).ok().cmp(&Decimal::from_str(b).ok()));
                Db::Sqlite(sqlx::SqlitePool::connect_with(options).await.map_err(sqlx_error)?)
            }
            Engine::Postgres => Db::Pg(sqlx::PgPool::connect(address).await.map_err(sqlx_error)?),
            Engine::SqlServer => {
                let config = tiberius::Config::from_ado_string(address).map_err(ms_error)?;
                let manager = MsManager(bb8_tiberius::ConnectionManager::new(config));
                let pool = bb8::Pool::builder().max_size(10).build(manager).await.map_err(|e| DbError::Other(e.to_string()))?;
                Db::Ms(pool)
            }
        })
    }

    pub fn engine(&self) -> Engine {
        match self { Db::Sqlite(_) => Engine::Sqlite, Db::Pg(_) => Engine::Postgres, Db::Ms(_) => Engine::SqlServer }
    }

    pub async fn session(&self) -> R<Session> {
        Ok(match self {
            Db::Sqlite(p) => Session::Sqlite(p.acquire().await.map_err(sqlx_error)?),
            Db::Pg(p) => Session::Pg(p.acquire().await.map_err(sqlx_error)?),
            Db::Ms(p) => Session::Ms(p.get_owned().await.map_err(|e| DbError::Other(e.to_string()))?),
        })
    }

    pub async fn begin(&self, serializable: bool) -> R<Session> {
        Ok(match self {
            // EF's Serializable on SQLite takes the write lock at once.
            Db::Sqlite(p) => Session::SqliteTx(if serializable { p.begin_with("BEGIN IMMEDIATE").await } else { p.begin().await }.map_err(sqlx_error)?),
            Db::Pg(p) => Session::PgTx(if serializable { p.begin_with("BEGIN ISOLATION LEVEL SERIALIZABLE").await } else { p.begin().await }.map_err(sqlx_error)?),
            Db::Ms(p) => {
                let mut c = p.get_owned().await.map_err(|e| DbError::Other(e.to_string()))?;
                c.in_tx = true;
                let level = if serializable { tiberius::IsolationLevel::Serializable } else { tiberius::IsolationLevel::ReadCommitted };
                c.client.begin_transaction_with_isolation(level).await.map_err(ms_error)?;
                Session::Ms(c)
            }
        })
    }
}

impl Session {
    pub async fn commit(self) -> R<()> {
        match self {
            Session::SqliteTx(t) => t.commit().await.map_err(sqlx_error),
            Session::PgTx(t) => t.commit().await.map_err(sqlx_error),
            Session::Ms(mut c) => {
                c.client.commit_transaction().await.map_err(ms_error)?;
                c.in_tx = false;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub async fn rollback(self) -> R<()> {
        match self {
            Session::SqliteTx(t) => t.rollback().await.map_err(sqlx_error),
            Session::PgTx(t) => t.rollback().await.map_err(sqlx_error),
            Session::Ms(mut c) => {
                c.client.rollback_transaction().await.map_err(ms_error)?;
                c.in_tx = false;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub async fn fetch(&mut self, sql: &str, vals: &[Val]) -> R<Vec<Row>> {
        macro_rules! lite { ($c:expr) => {
            bind!(sqlx::query(sqlx::AssertSqlSafe(sql.to_string())), vals, sqlite).fetch_all(&mut **$c).await.map_err(sqlx_error)?.into_iter().map(Row::Sqlite).collect()
        } }
        macro_rules! pg { ($c:expr) => {
            bind!(sqlx::query(sqlx::AssertSqlSafe(sql.to_string())), vals, pg).fetch_all(&mut **$c).await.map_err(sqlx_error)?.into_iter().map(Row::Pg).collect()
        } }
        Ok(match self {
            Session::Sqlite(c) => lite!(c),
            Session::SqliteTx(t) => lite!(t),
            Session::Pg(c) => pg!(c),
            Session::PgTx(t) => pg!(t),
            Session::Ms(c) => ms_query(sql, vals).query(&mut c.client).await.map_err(ms_error)?
                .into_first_result().await.map_err(ms_error)?.into_iter().map(Row::Ms).collect(),
        })
    }

    pub async fn execute(&mut self, sql: &str, vals: &[Val]) -> R<u64> {
        macro_rules! lite { ($c:expr) => {
            bind!(sqlx::query(sqlx::AssertSqlSafe(sql.to_string())), vals, sqlite).execute(&mut **$c).await.map_err(sqlx_error)?.rows_affected()
        } }
        macro_rules! pg { ($c:expr) => {
            bind!(sqlx::query(sqlx::AssertSqlSafe(sql.to_string())), vals, pg).execute(&mut **$c).await.map_err(sqlx_error)?.rows_affected()
        } }
        Ok(match self {
            Session::Sqlite(c) => lite!(c),
            Session::SqliteTx(t) => lite!(t),
            Session::Pg(c) => pg!(c),
            Session::PgTx(t) => pg!(t),
            Session::Ms(c) => ms_query(sql, vals).execute(&mut c.client).await.map_err(ms_error)?.total(),
        })
    }
}

