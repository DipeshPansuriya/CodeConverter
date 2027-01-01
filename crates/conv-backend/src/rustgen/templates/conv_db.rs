//! The database, in the way of the old app: the same statements, values in EF
//! Core's forms, and the old app's connection string. This module runs statements
//! it is given. It never creates, changes or migrates a table.
//!
//! A `Session` is one pooled connection, with or without a transaction, so a
//! query function works in both. A session dropped inside a transaction never
//! commits. Rows come back in the order the database gives them.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, FixedOffset, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

/// A value bound to a statement. Values are never written into the SQL text.
#[derive(Clone, PartialEq)]
pub enum Val {
    Int(Option<i32>),
    Long(Option<i64>),
    Bool(Option<bool>),
    Double(Option<f64>),
    Text(Option<String>),
    Blob(Option<Vec<u8>>),
    Dec(Option<Decimal>),
    /// A time without a zone.
    Date(Option<NaiveDateTime>),
    Utc(Option<DateTime<Utc>>),
    Offset(Option<DateTime<FixedOffset>>),
    Guid(Option<Uuid>),
}

/// What the column is, where the database needs to be told.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// SQL Server `datetime`: an untyped value does not compare equal to it.
    DateTime,
    /// `varchar`: an untyped value is `nvarchar` and misses the index.
    Varchar,
}

/// The text of parameter number `n`, counted from 1.
pub fn param(n: usize, kind: Kind) -> String {
    //@sqlite
    let _ = (n, kind);
    "?".to_owned()
    //@end
    //@postgres
    let _ = kind;
    format!("${n}")
    //@end
    //@sqlserver
    match kind {
        Kind::Plain => format!("@P{n}"),
        Kind::DateTime => format!("CAST(@P{n} AS datetime)"),
        Kind::Varchar => format!("CAST(@P{n} AS varchar(8000))"),
    }
    //@end
}

/// Errors carry names and codes only: never a value, an address or a password.
#[derive(Debug)]
pub enum DbError {
    /// A unique index or key refused the row. Holds the column or index names.
    Unique(String),
    /// The connection string or the settings cannot be used.
    Settings(String),
    Other(String),
}

impl DbError {
    /// Whether it was the unique index or key over these columns.
    pub fn unique_on(&self, table: &str, columns: &[&str]) -> bool {
        let DbError::Unique(detail) = self else {
            return false;
        };
        let listed: Vec<String> = columns.iter().map(|c| format!("{table}.{c}")).collect();
        let joined = columns.join("_");
        let names = [
            listed.join(", "),
            format!("IX_{table}_{joined}"),
            format!("AK_{table}_{joined}"),
        ];
        names.iter().any(|n| detail == n)
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Unique(on) => write!(f, "a row with this value is there already ({on})"),
            DbError::Settings(why) => f.write_str(why),
            DbError::Other(what) => write!(f, "database error: {what}"),
        }
    }
}

impl std::error::Error for DbError {}

pub type DbResult<T> = Result<T, DbError>;

fn bad(why: impl Into<String>) -> DbError {
    DbError::Settings(why.into())
}

// ----- the address, read at run time as ASP.NET reads it -----

fn member<'a>(value: &'a serde_json::Value, name: &str) -> Option<&'a serde_json::Value> {
    value
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

/// The first of the source's configuration keys that has a value, else its own
/// fallback: the order of `??` in the source.
pub fn address(keys: &[&str], fallback: Option<&str>) -> DbResult<String> {
    for key in keys {
        if let Some(value) = configured(key)? {
            return Ok(value);
        }
    }
    fallback
        .map(str::to_owned)
        .ok_or_else(|| bad(format!("no connection string at {}", keys.join(" or "))))
}

tokio::task_local! {
    /// The claims of a verified token, set around the handler by the login
    /// check and by nothing else.
    pub static SIGNED_IN: Vec<(String, String)>;
}

/// The claims of the signed-in request as (type, value), none when nobody is
/// signed in.
pub fn signed_in_claims(_scope: &crate::conv_runtime::Scope) -> Vec<(String, String)> {
    SIGNED_IN.try_with(Clone::clone).unwrap_or_default()
}

/// What `IHttpContextAccessor` is here. It keeps nothing: it reads the request
/// that is running, so an object that lives longer never holds another caller.
#[derive(Debug, Clone)]
pub struct Caller;

impl Caller {
    pub fn of(_scope: &crate::conv_runtime::Scope) -> Self {
        Self
    }

    /// `User.FindFirst(kind)?.Value`: the exact type (.NET 8 and later).
    pub fn claim(&self, kind: &str) -> Option<String> {
        signed_in_claims(&crate::conv_runtime::Scope::default())
            .into_iter()
            .find(|(k, _)| k == kind)
            .map(|(_, v)| v)
    }
}

/// `ConnectionStrings:<name>`, or the source's own fallback.
pub fn connection_string(name: &str, fallback: Option<&str>) -> DbResult<String> {
    address(&[&format!("ConnectionStrings:{name}")], fallback)
}

/// One key as ASP.NET reads it: the environment, then `appsettings.<env>.json`,
/// then `appsettings.json` in the working folder.
fn configured(key: &str) -> DbResult<Option<String>> {
    let variable = key.replace(':', "__");
    for (name, value) in std::env::vars_os() {
        if name.to_string_lossy().eq_ignore_ascii_case(&variable) {
            return value
                .into_string()
                .map(Some)
                .map_err(|_| bad(format!("{variable} is not text")));
        }
    }
    let environment = std::env::var("ASPNETCORE_ENVIRONMENT")
        .or_else(|_| std::env::var("DOTNET_ENVIRONMENT"))
        .unwrap_or_else(|_| "Production".to_owned());
    for file in [
        format!("appsettings.{environment}.json"),
        "appsettings.json".to_owned(),
    ] {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| bad(format!("{file} cannot be read (line {})", e.line())))?;
        let found = key
            .split(':')
            .try_fold(&json, |at, name| member(at, name))
            .and_then(|v| v.as_str());
        if let Some(found) = found {
            return Ok(Some(found.to_owned()));
        }
    }
    Ok(None)
}

/// The `key=value;` parts of a .NET connection string, keys in lower case.
fn parts(address: &str) -> DbResult<Vec<(String, String)>> {
    let broken = || bad("the connection string is not understood");
    let mut out = Vec::new();
    let mut rest = address.trim_start_matches([';', ' ']);
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=').ok_or_else(broken)?;
        let after = after.trim_start();
        let (value, after) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let (value, after) = after[1..].split_once(quote).ok_or_else(broken)?;
                (value, after.trim_start())
            }
            _ => {
                let end = after.find(';').unwrap_or(after.len());
                (after[..end].trim_end(), &after[end..])
            }
        };
        if !after.is_empty() && !after.starts_with(';') {
            return Err(broken());
        }
        out.push((key.trim().to_ascii_lowercase(), value.to_owned()));
        rest = after.trim_start_matches([';', ' ']);
    }
    Ok(out)
}

/// The name of a part is shown, never what it holds.
fn unknown(key: &str) -> DbError {
    let name: String = key.chars().filter(|c| c.is_alphanumeric() || *c == ' ').take(40).collect();
    bad(format!("the connection string part '{name}' is not supported"))
}

fn truth(key: &str, value: &str) -> DbResult<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" => Ok(true),
        "false" | "no" => Ok(false),
        _ => Err(bad(format!("the connection string part '{key}' is neither true nor false"))),
    }
}

fn number<T: FromStr>(key: &str, value: &str) -> DbResult<T> {
    value
        .parse()
        .map_err(|_| bad(format!("the connection string part '{key}' is not a number")))
}

//@sqlite
/// Microsoft.Data.Sqlite's text forms: another form would break order and equality.
pub fn date_text(d: NaiveDateTime) -> String {
    use chrono::Timelike;
    let fraction = format!("{:07}", d.nanosecond() / 100);
    let fraction = fraction.trim_end_matches('0');
    let dot = if fraction.is_empty() { "" } else { "." };
    format!("{}{dot}{fraction}", d.format("%Y-%m-%d %H:%M:%S"))
}

pub fn offset_text(d: DateTime<FixedOffset>) -> String {
    format!("{}{}", date_text(d.naive_local()), d.format("%:z"))
}

pub fn decimal_text(d: Decimal) -> String {
    let text = d.normalize().to_string();
    if text.contains('.') { text } else { format!("{text}.0") }
}

pub fn guid_text(g: Uuid) -> String {
    g.hyphenated().to_string().to_uppercase()
}

fn options(address: &str) -> DbResult<sqlx::sqlite::SqliteConnectOptions> {
    let mut file = None;
    let mut read_only = false;
    let mut foreign_keys = true;
    for (key, value) in parts(address)? {
        match key.as_str() {
            "data source" | "datasource" | "filename" => file = Some(value),
            "mode" => match value.to_ascii_lowercase().as_str() {
                "readwrite" | "readwritecreate" => {}
                "readonly" => read_only = true,
                _ => return Err(bad("the SQLite mode is not supported")),
            },
            "foreign keys" => foreign_keys = truth(&key, &value)?,
            "cache" | "pooling" | "default timeout" | "command timeout" => {}
            other => return Err(unknown(other)),
        }
    }
    let file = file
        .filter(|f| !f.is_empty() && f != ":memory:" && !f.starts_with("file:"))
        .ok_or_else(|| bad("the connection string names no database file"))?;
    Ok(sqlx::sqlite::SqliteConnectOptions::new()
        .filename(file)
        // The database is the old app's: it is there already.
        .create_if_missing(false)
        .read_only(read_only)
        .foreign_keys(foreign_keys)
        // EF writes this collation into statements that order or compare decimals.
        .collation("EF_DECIMAL", |a, b| {
            Decimal::from_str(a).ok().cmp(&Decimal::from_str(b).ok())
        }))
}
//@end
//@postgres
fn options(address: &str) -> DbResult<sqlx::postgres::PgConnectOptions> {
    use sqlx::postgres::{PgConnectOptions, PgSslMode};
    // Npgsql's defaults.
    let mut options = PgConnectOptions::new_without_pgpass()
        .port(5432)
        .ssl_mode(PgSslMode::Prefer);
    let mut host = false;
    for (key, value) in parts(address)? {
        options = match key.as_str() {
            "host" | "server" if !value.contains(',') => {
                host = true;
                options.host(&value)
            }
            "port" => options.port(number(&key, &value)?),
            "database" | "db" => options.database(&value),
            "username" | "user name" | "user id" | "userid" => options.username(&value),
            "password" | "pwd" => options.password(&value),
            "ssl mode" | "sslmode" => options.ssl_mode(
                match value.to_ascii_lowercase().replace(['-', ' '], "").as_str() {
                    "disable" => PgSslMode::Disable,
                    "allow" => PgSslMode::Allow,
                    "prefer" => PgSslMode::Prefer,
                    "require" => PgSslMode::Require,
                    "verifyca" => PgSslMode::VerifyCa,
                    "verifyfull" => PgSslMode::VerifyFull,
                    _ => return Err(bad("the SSL mode is not supported")),
                },
            ),
            "root certificate" => options.ssl_root_cert(&value),
            "application name" => options.application_name(&value),
            "search path" => options.options([("search_path", value.as_str())]),
            "pooling" | "minimum pool size" | "maximum pool size" | "timeout"
            | "command timeout" | "include error detail" | "trust server certificate"
            | "persist security info" => options,
            other => return Err(unknown(other)),
        };
    }
    if !host {
        return Err(bad("the connection string names no single host"));
    }
    Ok(options)
}
//@end
//@sqlserver
fn options(address: &str) -> DbResult<tiberius::Config> {
    let mut config = tiberius::Config::new();
    let (mut host, mut user, mut password) = (false, None, None);
    let (mut trust, mut encrypt) = (false, true);
    for (key, value) in parts(address)? {
        match key.as_str() {
            "server" | "data source" | "addr" | "address" | "network address" => {
                let value = value.strip_prefix("tcp:").unwrap_or(&value);
                let (name, port) = value.split_once(',').unwrap_or((value, "1433"));
                if name.contains(['\\', ':', '(']) {
                    return Err(bad("a named or local SQL Server instance is not supported"));
                }
                config.host(if name == "." { "localhost" } else { name });
                config.port(number(&key, port.trim())?);
                host = true;
            }
            "database" | "initial catalog" => config.database(&value),
            "user id" | "uid" | "user" => user = Some(value),
            "password" | "pwd" => password = Some(value),
            "application name" => config.application_name(&value),
            "trustservercertificate" | "trust server certificate" => {
                trust = truth(&key, &value)?;
            }
            "encrypt" => {
                encrypt = !matches!(value.to_ascii_lowercase().as_str(), "false" | "no" | "optional");
            }
            "integrated security" | "trusted_connection" => {
                if !value.eq_ignore_ascii_case("false") && !value.eq_ignore_ascii_case("no") {
                    return Err(bad("Windows sign-in to SQL Server is not supported"));
                }
            }
            // 30 seconds where the address says nothing, as in .NET; 0 is no limit.
            "command timeout" => {
                let seconds: u64 = number(&key, &value)?;
                let limit = (seconds > 0).then(|| std::time::Duration::from_secs(seconds));
                config.command_timeout(limit);
            }
            "multipleactiveresultsets" | "connect timeout" | "connection timeout"
            | "pooling" | "max pool size" | "min pool size" | "persist security info" => {}
            other => return Err(unknown(other)),
        }
    }
    let (true, Some(user), Some(password)) = (host, user, password) else {
        return Err(bad("the connection string needs a server, a user and a password"));
    };
    config.authentication(tiberius::AuthMethod::sql_server(user, password));
    config.encryption(if encrypt {
        tiberius::EncryptionLevel::Required
    } else {
        tiberius::EncryptionLevel::Off
    });
    if trust {
        config.trust_cert();
    }
    Ok(config)
}
//@end

// ----- errors of the driver -----

//@sqlite postgres
fn driver(e: sqlx::Error) -> DbError {
    match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            // SQLite names the columns in its message, PostgreSQL the index.
            let named = d.constraint().map(str::to_owned).unwrap_or_else(|| {
                let message = d.message();
                message.rsplit(": ").next().unwrap_or_default().to_owned()
            });
            DbError::Unique(named)
        }
        sqlx::Error::Database(d) => DbError::Other(format!(
            "code {}",
            d.code().as_deref().unwrap_or("unknown")
        )),
        sqlx::Error::Io(_) | sqlx::Error::Tls(_) => DbError::Other("no connection".into()),
        sqlx::Error::PoolTimedOut => DbError::Other("no free connection".into()),
        _ => DbError::Other("the statement failed".into()),
    }
}
//@end
//@sqlserver
fn driver(e: tiberius::error::Error) -> DbError {
    match e.code() {
        // Only the index name is taken: the message also shows the value.
        Some(code @ (2601 | 2627)) => {
            let message = e.to_string();
            let named: Vec<&str> = message.split('\'').collect();
            let index = if code == 2601 { named.get(3) } else { named.get(1) };
            DbError::Unique(index.map_or_else(String::new, |s| (*s).to_owned()))
        }
        Some(code) => DbError::Other(format!("code {code}")),
        None => DbError::Other("no connection or the statement failed".into()),
    }
}
//@end

// ----- rows -----

//@sqlite
pub struct Row(sqlx::sqlite::SqliteRow);
//@end
//@postgres
pub struct Row(sqlx::postgres::PgRow);
//@end
//@sqlserver
pub struct Row(tiberius::Row);
//@end

fn wrong(column: usize) -> DbError {
    DbError::Other(format!("column {column} is not of the expected type"))
}

/// A value of a required column.
pub fn required<T>(value: Option<T>, column: usize) -> DbResult<T> {
    value.ok_or_else(|| wrong(column))
}

//@sqlite postgres
macro_rules! get {
    ($row:expr, $at:expr, $t:ty) => {{
        use sqlx::Row as _;
        $row.0.try_get::<Option<$t>, _>($at).map_err(|_| wrong($at))
    }};
}
//@end
//@sqlserver
macro_rules! get {
    ($row:expr, $at:expr, $t:ty) => {
        $row.0.try_get::<$t, _>($at).map_err(|_| wrong($at))
    };
}
//@end

impl Row {
    pub fn int(&self, at: usize) -> DbResult<Option<i32>> {
        get!(self, at, i32)
    }
    pub fn bool(&self, at: usize) -> DbResult<Option<bool>> {
        get!(self, at, bool)
    }
    //@sqlite postgres
    pub fn long(&self, at: usize) -> DbResult<Option<i64>> {
        get!(self, at, i64)
    }
    pub fn double(&self, at: usize) -> DbResult<Option<f64>> {
        get!(self, at, f64)
    }
    pub fn text(&self, at: usize) -> DbResult<Option<String>> {
        get!(self, at, String)
    }
    pub fn blob(&self, at: usize) -> DbResult<Option<Vec<u8>>> {
        get!(self, at, Vec<u8>)
    }
    //@end
    //@sqlserver
    /// `COUNT(*)` is `int` here.
    pub fn long(&self, at: usize) -> DbResult<Option<i64>> {
        match self.0.try_get::<i64, _>(at) {
            Ok(value) => Ok(value),
            Err(_) => Ok(self.int(at)?.map(i64::from)),
        }
    }
    pub fn double(&self, at: usize) -> DbResult<Option<f64>> {
        get!(self, at, f64)
    }
    pub fn text(&self, at: usize) -> DbResult<Option<String>> {
        Ok(get!(self, at, &str)?.map(str::to_owned))
    }
    pub fn blob(&self, at: usize) -> DbResult<Option<Vec<u8>>> {
        Ok(get!(self, at, &[u8])?.map(<[u8]>::to_vec))
    }
    //@end
    //@sqlite
    pub fn decimal(&self, at: usize) -> DbResult<Option<Decimal>> {
        self.text(at)?
            .map(|t| Decimal::from_str(&t).map_err(|_| wrong(at)))
            .transpose()
    }
    pub fn date(&self, at: usize) -> DbResult<Option<NaiveDateTime>> {
        self.text(at)?
            .map(|t| {
                NaiveDateTime::parse_from_str(&t, "%Y-%m-%d %H:%M:%S%.f").map_err(|_| wrong(at))
            })
            .transpose()
    }
    pub fn utc(&self, at: usize) -> DbResult<Option<DateTime<Utc>>> {
        Ok(self.date(at)?.map(|d| d.and_utc()))
    }
    pub fn offset(&self, at: usize) -> DbResult<Option<DateTime<FixedOffset>>> {
        self.text(at)?
            .map(|t| {
                DateTime::parse_from_str(&t, "%Y-%m-%d %H:%M:%S%.f%:z").map_err(|_| wrong(at))
            })
            .transpose()
    }
    pub fn guid(&self, at: usize) -> DbResult<Option<Uuid>> {
        self.text(at)?
            .map(|t| Uuid::parse_str(&t).map_err(|_| wrong(at)))
            .transpose()
    }
    //@end
    //@postgres sqlserver
    pub fn decimal(&self, at: usize) -> DbResult<Option<Decimal>> {
        get!(self, at, Decimal)
    }
    pub fn date(&self, at: usize) -> DbResult<Option<NaiveDateTime>> {
        get!(self, at, NaiveDateTime)
    }
    pub fn guid(&self, at: usize) -> DbResult<Option<Uuid>> {
        get!(self, at, Uuid)
    }
    //@end
    //@postgres
    /// `timestamp with time zone`.
    pub fn utc(&self, at: usize) -> DbResult<Option<DateTime<Utc>>> {
        get!(self, at, DateTime<Utc>)
    }
    /// PostgreSQL keeps the instant only: the offset read back is zero, as with Npgsql.
    pub fn offset(&self, at: usize) -> DbResult<Option<DateTime<FixedOffset>>> {
        Ok(self.utc(at)?.map(|d| d.fixed_offset()))
    }
    //@end
    //@sqlserver
    /// A `datetime2` column the model converts to UTC.
    pub fn utc(&self, at: usize) -> DbResult<Option<DateTime<Utc>>> {
        Ok(self.date(at)?.map(|d| d.and_utc()))
    }
    pub fn offset(&self, at: usize) -> DbResult<Option<DateTime<FixedOffset>>> {
        get!(self, at, DateTime<FixedOffset>)
    }
    //@end
}

// ----- binding -----

//@sqlite
type Query<'q> = sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>;

fn bound(sql: &str, values: &[Val]) -> Query<'static> {
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()));
    for value in values {
        query = match value.clone() {
            Val::Int(x) => query.bind(x),
            Val::Long(x) => query.bind(x),
            Val::Bool(x) => query.bind(x),
            Val::Double(x) => query.bind(x),
            Val::Text(x) => query.bind(x),
            Val::Blob(x) => query.bind(x),
            Val::Dec(x) => query.bind(x.map(decimal_text)),
            Val::Date(x) => query.bind(x.map(date_text)),
            Val::Utc(x) => query.bind(x.map(|d| date_text(d.naive_utc()))),
            Val::Offset(x) => query.bind(x.map(offset_text)),
            Val::Guid(x) => query.bind(x.map(guid_text)),
        };
    }
    query
}
//@end
//@postgres
type Query<'q> = sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>;

fn bound(sql: &str, values: &[Val]) -> Query<'static> {
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()));
    for value in values {
        query = match value.clone() {
            Val::Int(x) => query.bind(x),
            Val::Long(x) => query.bind(x),
            Val::Bool(x) => query.bind(x),
            Val::Double(x) => query.bind(x),
            Val::Text(x) => query.bind(x),
            Val::Blob(x) => query.bind(x),
            Val::Dec(x) => query.bind(x),
            Val::Date(x) => query.bind(x),
            Val::Utc(x) => query.bind(x),
            Val::Offset(x) => query.bind(x.map(|d| d.with_timezone(&Utc))),
            Val::Guid(x) => query.bind(x),
        };
    }
    query
}
//@end
//@sqlserver
fn bound(sql: &str, values: &[Val]) -> tiberius::Query<'static> {
    let mut query = tiberius::Query::new(sql.to_owned());
    for value in values {
        match value.clone() {
            Val::Int(x) => query.bind(x),
            Val::Long(x) => query.bind(x),
            Val::Bool(x) => query.bind(x),
            Val::Double(x) => query.bind(x),
            Val::Text(x) => query.bind(x),
            Val::Blob(x) => query.bind(x),
            Val::Dec(x) => query.bind(x),
            Val::Date(x) => query.bind(x),
            Val::Utc(x) => query.bind(x.map(|d| d.naive_utc())),
            Val::Offset(x) => query.bind(x),
            Val::Guid(x) => query.bind(x),
        }
    }
    query
}
//@end

// ----- the pool and its sessions -----

//@sqlite postgres
//@sqlite
type Engine = sqlx::Sqlite;
//@end
//@postgres
type Engine = sqlx::Postgres;
//@end

/// `Command Timeout` of the address in milliseconds: 30 seconds where it says
/// nothing, as in .NET; 0 is no limit.
fn command_limit(address: &str) -> DbResult<u64> {
    let mut seconds: u32 = 30;
    for (key, value) in parts(address)? {
        //@sqlite
        // Microsoft.Data.Sqlite has two names for it.
        let named = key == "command timeout" || key == "default timeout";
        //@end
        //@postgres
        let named = key == "command timeout";
        //@end
        if named {
            seconds = number(&key, &value)?;
        }
    }
    // Both databases count the milliseconds in 32 bits.
    Ok(u64::from(seconds).saturating_mul(1000).min(i32::MAX as u64))
}

#[derive(Clone)]
pub struct Db(sqlx::Pool<Engine>);

pub enum Session {
    Plain(sqlx::pool::PoolConnection<Engine>),
    Transaction(sqlx::Transaction<'static, Engine>),
}

impl Db {
    /// `address` is a .NET connection string, read with [`connection_string`].
    pub async fn open(address: &str) -> DbResult<Db> {
        let pool = sqlx::pool::PoolOptions::<Engine>::new().max_connections(10);
        //@sqlite
        // Microsoft.Data.Sqlite limits the wait for a lock, not a statement
        // that runs.
        let limit = match command_limit(address)? {
            0 => i32::MAX as u64,
            limit => limit,
        };
        let options = options(address)?.busy_timeout(std::time::Duration::from_millis(limit));
        //@end
        //@postgres
        // The server stops the statement and answers with an error, so the
        // connection is read to the end and good for the next request.
        let limit = command_limit(address)?;
        let pool = pool.after_connect(move |connection, _| {
            Box::pin(async move {
                if limit > 0 {
                    let set = format!("SET statement_timeout = {limit}");
                    sqlx::query(sqlx::AssertSqlSafe(set)).execute(connection).await?;
                }
                Ok(())
            })
        });
        let options = options(address)?;
        //@end
        let pool = pool.connect_with(options).await.map_err(driver)?;
        Ok(Db(pool))
    }

    pub async fn session(&self) -> DbResult<Session> {
        Ok(Session::Plain(self.0.acquire().await.map_err(driver)?))
    }

    /// `serializable` as the source asks for it; else the database's default.
    pub async fn begin(&self, serializable: bool) -> DbResult<Session> {
        //@sqlite
        // EF's Serializable takes the write lock at once.
        let how = "BEGIN IMMEDIATE";
        //@end
        //@postgres
        let how = "BEGIN ISOLATION LEVEL SERIALIZABLE";
        //@end
        let transaction = if serializable {
            self.0.begin_with(how).await
        } else {
            self.0.begin().await
        };
        Ok(Session::Transaction(transaction.map_err(driver)?))
    }
}

impl Session {
    pub fn in_transaction(&self) -> bool {
        matches!(self, Session::Transaction(_))
    }

    pub async fn commit(self) -> DbResult<()> {
        match self {
            Session::Transaction(t) => t.commit().await.map_err(driver),
            Session::Plain(_) => Ok(()),
        }
    }

    pub async fn rollback(self) -> DbResult<()> {
        match self {
            Session::Transaction(t) => t.rollback().await.map_err(driver),
            Session::Plain(_) => Ok(()),
        }
    }

    pub async fn fetch(&mut self, sql: &str, values: &[Val]) -> DbResult<Vec<Row>> {
        let query = bound(sql, values);
        let rows = match self {
            Session::Plain(c) => query.fetch_all(&mut **c).await,
            Session::Transaction(t) => query.fetch_all(&mut **t).await,
        };
        Ok(rows.map_err(driver)?.into_iter().map(Row).collect())
    }

    pub async fn execute(&mut self, sql: &str, values: &[Val]) -> DbResult<u64> {
        let query = bound(sql, values);
        let done = match self {
            Session::Plain(c) => query.execute(&mut **c).await,
            Session::Transaction(t) => query.execute(&mut **t).await,
        };
        Ok(done.map_err(driver)?.rows_affected())
    }
}
//@end
//@sqlserver
type Client = tiberius::Client<tokio_util::compat::Compat<tokio::net::TcpStream>>;

/// A connection that knows whether a transaction is open: the pool's own
/// manager would hand the next request a connection still inside one.
pub struct Connection {
    client: Client,
    in_transaction: bool,
    /// Something was sent and its answer is not read to the end yet. It stays
    /// set where the caller hangs up, and such a connection is thrown away.
    in_flight: bool,
    /// The server or the driver gave the transaction up: nothing more is sent.
    ended: bool,
    /// `CURRENT_TRANSACTION_ID()` of the transaction that was begun.
    transaction: Option<i64>,
    serializable: bool,
    /// The connection cannot be used again.
    broken: bool,
}

pub struct Manager(bb8_tiberius::ConnectionManager);

impl bb8::ManageConnection for Manager {
    type Connection = Connection;
    type Error = bb8_tiberius::Error;

    async fn connect(&self) -> Result<Connection, Self::Error> {
        Ok(Connection {
            client: self.0.connect().await?,
            in_transaction: false,
            in_flight: false,
            ended: false,
            transaction: None,
            serializable: false,
            broken: false,
        })
    }

    async fn is_valid(&self, c: &mut Connection) -> Result<(), Self::Error> {
        c.in_flight = true;
        c.client.simple_query("SELECT 1").await?.into_results().await?;
        c.in_flight = false;
        Ok(())
    }

    /// Thrown away: closing it makes the server give up the statement that runs
    /// or waits, and roll the transaction back.
    fn has_broken(&self, c: &mut Connection) -> bool {
        c.in_transaction || c.in_flight || c.broken
    }
}

#[derive(Clone)]
pub struct Db(bb8::Pool<Manager>);

pub struct Session(bb8::PooledConnection<'static, Manager>);

fn no_connection<E>(_: E) -> DbError {
    DbError::Other("no connection".into())
}

impl Db {
    /// `address` is a .NET connection string, read with [`connection_string`].
    pub async fn open(address: &str) -> DbResult<Db> {
        let manager = Manager(bb8_tiberius::ConnectionManager::new(options(address)?));
        let pool = bb8::Pool::builder()
            .max_size(10)
            .build(manager)
            .await
            .map_err(no_connection)?;
        Ok(Db(pool))
    }

    pub async fn session(&self) -> DbResult<Session> {
        Ok(Session(self.0.get_owned().await.map_err(no_connection)?))
    }

    pub async fn begin(&self, serializable: bool) -> DbResult<Session> {
        let mut session = self.session().await?;
        // Set first: a request dropped half way must not give the connection back.
        session.0.in_transaction = true;
        let level = if serializable {
            tiberius::IsolationLevel::Serializable
        } else {
            tiberius::IsolationLevel::ReadCommitted
        };
        session.0.serializable = serializable;
        session
            .0
            .client
            .begin_transaction_with_isolation(level)
            .await
            .map_err(driver)?;
        session.0.transaction = session.transaction_id().await;
        if session.0.transaction.is_none() {
            return Err(DbError::Other("the transaction cannot be told".into()));
        }
        Ok(session)
    }
}

impl Session {
    pub fn in_transaction(&self) -> bool {
        self.0.in_transaction
    }

    pub async fn commit(mut self) -> DbResult<()> {
        self.end(true).await
    }

    pub async fn rollback(mut self) -> DbResult<()> {
        self.end(false).await
    }

    /// A failed commit or rollback leaves the transaction in an unknown state.
    async fn end(&mut self, commit: bool) -> DbResult<()> {
        self.going()?;
        if !self.0.in_transaction {
            return Ok(());
        }
        // A trigger's `ROLLBACK; BEGIN TRAN` gives no error: what was written
        // before is gone, and only the transaction's number tells it.
        if commit && self.transaction_id().await != self.0.transaction {
            self.0.ended = true;
            return Err(DbError::Other("the transaction is not the one that was begun".into()));
        }
        let done = if commit {
            self.0.client.commit_transaction().await
        } else {
            self.0.client.rollback_transaction().await
        };
        match done {
            Ok(()) => {
                self.0.in_transaction = false;
                if self.0.serializable {
                    self.read_committed().await;
                }
                Ok(())
            }
            Err(error) => {
                self.0.ended = true;
                Err(driver(error))
            }
        }
    }

    async fn transaction_id(&mut self) -> Option<i64> {
        let asked = match self.0.client.simple_query("SELECT CURRENT_TRANSACTION_ID()").await {
            Ok(stream) => stream.into_first_result().await,
            Err(error) => Err(error),
        };
        let first = asked.ok().and_then(|rows| rows.into_iter().next());
        first.and_then(|row| row.try_get::<i64, _>(0).ok().flatten())
    }

    /// The level of a transaction stays on the connection after it. Where it
    /// cannot be set back, the connection is thrown away.
    async fn read_committed(&mut self) {
        self.0.in_flight = true;
        let level = "SET TRANSACTION ISOLATION LEVEL READ COMMITTED";
        let set = match self.0.client.simple_query(level).await {
            Ok(stream) => stream.into_results().await,
            Err(error) => Err(error),
        };
        self.0.in_flight = set.is_err();
    }

    /// After a deadlock the server has rolled the transaction back, and the next
    /// statement would be committed on its own.
    fn going(&self) -> DbResult<()> {
        if self.0.ended {
            return Err(DbError::Other("the transaction has ended: nothing more is sent".into()));
        }
        Ok(())
    }

    /// Notes what a failed statement left of the transaction and the connection.
    async fn failed(&mut self, error: tiberius::error::Error) -> DbError {
        let code = error.code();
        // No number: not the server's answer, so the connection is not trusted.
        self.0.broken |= code.is_none();
        if self.0.in_transaction && transaction_over(code, None) {
            self.0.ended = true;
        } else if code.is_some() {
            // Asking reads what is left of the failed answer first.
            let open = self.open_transactions().await;
            self.0.ended = self.0.in_transaction && transaction_over(code, Some(open));
        }
        driver(error)
    }

    /// `@@TRANCOUNT`, 0 where the server cannot be asked.
    async fn open_transactions(&mut self) -> i32 {
        let asked = match self.0.client.simple_query("SELECT @@TRANCOUNT").await {
            Ok(stream) => stream.into_first_result().await,
            Err(error) => Err(error),
        };
        let first = asked.ok().and_then(|rows| rows.into_iter().next());
        // An answer to this came after all that was there before it.
        self.0.in_flight &= first.is_none();
        first.and_then(|row| row.try_get::<i32, _>(0).ok().flatten()).unwrap_or(0)
    }

    /// Not to be kept for the next statement.
    fn spent(&self) -> bool {
        (self.0.broken || self.0.in_flight) && !self.0.in_transaction
    }

    pub async fn fetch(&mut self, sql: &str, values: &[Val]) -> DbResult<Vec<Row>> {
        self.going()?;
        let is_zero = |n: usize| {
            let value = values.get(n.wrapping_sub(1));
            matches!(value, Some(Val::Int(Some(0)) | Val::Long(Some(0))))
        };
        if takes_nothing(sql, is_zero) {
            return Ok(Vec::new());
        }
        self.0.in_flight = true;
        let asked = match bound(sql, values).query(&mut self.0.client).await {
            Ok(stream) => stream.into_first_result().await,
            Err(error) => Err(error),
        };
        match asked {
            Ok(rows) => {
                self.0.in_flight = false;
                Ok(rows.into_iter().map(Row).collect())
            }
            Err(error) => Err(self.failed(error).await),
        }
    }

    pub async fn execute(&mut self, sql: &str, values: &[Val]) -> DbResult<u64> {
        self.going()?;
        self.0.in_flight = true;
        let done = match bound(sql, values).execute(&mut self.0.client).await {
            Ok(done) => done.total(),
            Err(error) => return Err(self.failed(error).await),
        };
        self.0.in_flight = false;
        Ok(done)
    }
}
//@end

// ----- the DbContext of a request -----

/// Pools, one for each address, made at the first statement that needs it.
static POOLS: std::sync::Mutex<Vec<(String, Db)>> = std::sync::Mutex::new(Vec::new());

fn locked<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

async fn pool(address: &str) -> DbResult<Db> {
    let known = |pools: &[(String, Db)]| {
        pools.iter().find(|(a, _)| a == address).map(|(_, db)| db.clone())
    };
    if let Some(db) = known(&locked(&POOLS)) {
        return Ok(db);
    }
    let made = Db::open(address).await?;
    let mut pools = locked(&POOLS);
    if let Some(db) = known(&pools) {
        return Ok(db);
    }
    pools.push((address.to_owned(), made.clone()));
    Ok(made)
}

/// The `DbContext` `C` of one request: one session, opened at the first
/// statement and used by every statement after it. EF refuses two statements
/// at once on one context, and so does this.
pub struct Context<C> {
    keys: &'static [&'static str],
    fallback: Option<&'static str>,
    session: std::sync::Mutex<(bool, Option<Session>)>,
    tracker: std::sync::Mutex<Tracker>,
    of: std::marker::PhantomData<fn() -> C>,
}

impl<C> fmt::Debug for Context<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Context")
    }
}

impl<C> Context<C> {
    pub fn new(keys: &'static [&'static str], fallback: Option<&'static str>) -> Self {
        Self {
            keys,
            fallback,
            session: std::sync::Mutex::new((false, None)),
            tracker: std::sync::Mutex::default(),
            of: std::marker::PhantomData,
        }
    }

    pub async fn fetch(&self, sql: &str, values: &[Val]) -> DbResult<Vec<Row>> {
        let (mut session, _busy) = self.take().await?;
        let rows = session.fetch(sql, values).await;
        self.put(session);
        rows
    }

    /// One statement that writes; the number of rows it changed.
    pub async fn execute(&self, sql: &str, values: &[Val]) -> DbResult<u64> {
        let (mut session, _busy) = self.take().await?;
        let done = session.execute(sql, values).await;
        self.put(session);
        done
    }

    /// `Database.BeginTransaction`: every statement after it is inside, until
    /// `commit` or `rollback`. One dropped with the context never commits.
    pub async fn begin(&self, serializable: bool) -> DbResult<()> {
        let (session, _busy) = self.take_as_is()?;
        if let Some(open) = session.filter(Session::in_transaction) {
            // It stays: dropped, what follows would be committed on its own.
            self.put(open);
            return Err(DbError::Other("a transaction is open already".into()));
        }
        let db = pool(&address(self.keys, self.fallback)?).await?;
        let session = db.begin(serializable).await?;
        self.put(session);
        Ok(())
    }

    /// The transaction of one `SaveChanges`: begun here unless one is open.
    pub async fn begin_save(&self) -> DbResult<bool> {
        let open = {
            let held = locked(&self.session);
            held.1.as_ref().is_some_and(Session::in_transaction)
        };
        if !open {
            self.begin(false).await?;
        }
        Ok(!open)
    }

    //@sqlite postgres
    pub async fn commit(&self) -> DbResult<()> {
        self.ending()?.commit().await
    }

    pub async fn rollback(&self) -> DbResult<()> {
        self.ending()?.rollback().await
    }
    //@end
    //@sqlserver
    pub async fn commit(&self) -> DbResult<()> {
        self.ended(true).await
    }

    pub async fn rollback(&self) -> DbResult<()> {
        self.ended(false).await
    }

    /// A transaction that is lost stays with the request, so that nothing after
    /// it is sent on another connection.
    async fn ended(&self, commit: bool) -> DbResult<()> {
        let mut session = self.ending()?;
        let done = session.end(commit).await;
        if done.is_err() {
            self.put(session);
        }
        done
    }
    //@end

    fn ending(&self) -> DbResult<Session> {
        let (session, _busy) = self.take_as_is()?;
        session
            .filter(Session::in_transaction)
            .ok_or_else(|| DbError::Other("no transaction is open".into()))
    }

    fn take_as_is(&self) -> DbResult<(Option<Session>, Busy<'_>)> {
        let mut held = locked(&self.session);
        if held.0 {
            return Err(DbError::Other("a second statement on one context".into()));
        }
        held.0 = true;
        let taken = held.1.take();
        drop(held);
        // A statement that is dropped half way gives its session up with it.
        Ok((taken, Busy(&self.session)))
    }

    async fn take(&self) -> DbResult<(Session, Busy<'_>)> {
        let (taken, busy) = self.take_as_is()?;
        let session = match taken {
            Some(session) => session,
            None => pool(&address(self.keys, self.fallback)?).await?.session().await?,
        };
        Ok((session, busy))
    }

    fn put(&self, session: Session) {
        //@sqlserver
        if session.spent() {
            return;
        }
        //@end
        locked(&self.session).1 = Some(session);
    }
}

struct Busy<'a>(&'a std::sync::Mutex<(bool, Option<Session>)>);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        locked(self.0).0 = false;
    }
}
