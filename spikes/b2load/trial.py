#!/usr/bin/env python3
"""The proposed change to conv_db.rs, applied to a generated copy (never to the template).
usage: trial.py <generated conv_db.rs> trace|trial
trace: every driver error is printed (both sides of the before/after table get this).
trial: the proposal of row 2935."""
import sys

path, mode = sys.argv[1], sys.argv[2]
text = open(path).read()
postgres = "sqlx::Postgres" in text


def swap(old, new):
    global text
    assert text.count(old) == 1, f"not found once: {old[:60]!r}"
    text = text.replace(old, new)


if mode == "trace":
    swap("fn driver(e: sqlx::Error) -> DbError {\n",
         "fn driver(e: sqlx::Error) -> DbError {\n    eprintln!(\"CONVDB {e:?}\");\n")
    open(path, "w").write(text)
    sys.exit()

HELPER = '''/// A number from the connection string, by any of its .NET names, else ADO.NET's default.
fn setting(address: &str, names: &[&str], default: u64) -> DbResult<u64> {
    let mut value = default;
    for (key, held) in parts(address)? {
        if names.contains(&key.as_str()) {
            value = number(&key, &held)?;
        }
    }
    Ok(value)
}

/// 0 is "no limit" in ADO.NET.
fn seconds(value: u64) -> std::time::Duration {
    std::time::Duration::from_secs(if value == 0 { 24 * 60 * 60 } else { value })
}

'''
swap("#[derive(Clone)]\npub struct Db(", HELPER + "#[derive(Clone)]\npub struct Db(")

if postgres:
    # Npgsql's default is 100 and 15 s. 100 results in memory at once is more than this program can
    # hold on the 1M table (run.sh million), so unset means 20 and a long wait. A set value wins.
    limits = '''        let max = setting(address, &["maximum pool size", "maxpoolsize"], 20)?;
        let wait = seconds(setting(address, &["timeout"], 600)?);'''
    # lock_timeout ends a wait for a lock, as the command timeout does; it never cuts a long read.
    command = '''        let command = setting(address, &["command timeout", "commandtimeout"], 30)?;
        let options = options(address)?.options([("lock_timeout", format!("{}", command * 1000))]);'''
else:
    # Microsoft.Data.Sqlite sets no limit on the pool: the cap stays, the wait for it does not fail early.
    limits = '''        let max = 10;
        let wait = std::time::Duration::from_secs(600);'''
    command = '''        let command = setting(address, &["default timeout", "command timeout"], 30)?;
        let options = options(address)?.busy_timeout(seconds(command));'''

swap('''    pub async fn open(address: &str) -> DbResult<Db> {
        let pool = sqlx::pool::PoolOptions::<Engine>::new()
            .max_connections(10)
            .connect_with(options(address)?)
            .await
            .map_err(driver)?;
        Ok(Db(pool))
    }
''', '''    pub async fn open(address: &str) -> DbResult<Db> {
        let db = Db::lazy(address)?;
        db.0.acquire().await.map_err(driver)?;
        Ok(db)
    }

    /// A pool that connects at its first use: it can be made under a lock, so one only.
    fn lazy(address: &str) -> DbResult<Db> {
''' + limits + "\n" + command + '''
        let pool = sqlx::pool::PoolOptions::<Engine>::new()
            .max_connections(max as u32)
            .acquire_timeout(wait)
            .connect_lazy_with(options);
        Ok(Db(pool))
    }
''')

start = text.index("async fn pool(address: &str) -> DbResult<Db> {")
end = text.index("/// The `DbContext` `C` of one request")
text = text[:start] + '''async fn pool(address: &str) -> DbResult<Db> {
    let mut pools = locked(&POOLS);
    if let Some((_, db)) = pools.iter().find(|(a, _)| a == address) {
        return Ok(db.clone());
    }
    let made = Db::lazy(address)?;
    pools.push((address.to_owned(), made.clone()));
    Ok(made)
}

''' + text[end:]

if not postgres:
    swap('''            self.0.begin().await
        };''', '''            // Microsoft.Data.Sqlite begins every transaction IMMEDIATE unless told "deferred".
            self.0.begin_with("BEGIN IMMEDIATE").await
        };''')

# The cause goes to the log (names and codes only); the answer stays as it is.
swap("fn driver(e: sqlx::Error) -> DbError {\n", "fn driver(e: sqlx::Error) -> DbError {\n    let error = classified(e);\n    tracing::error!(%error, \"database\");\n    error\n}\n\nfn classified(e: sqlx::Error) -> DbError {\n")
open(path, "w").write(text)
