
// ----- what a Python (asyncpg) project needs -----

impl Db {
    /// `address` is a `postgresql://` address, as asyncpg takes it.
    pub async fn open_url(address: &str) -> DbResult<Db> {
        let options: sqlx::postgres::PgConnectOptions = address
            .parse()
            .map_err(|_| bad("the database address is not understood"))?;
        let pool = sqlx::pool::PoolOptions::<Engine>::new().max_connections(10);
        Ok(Db(pool.connect_with(options).await.map_err(driver)?))
    }
}

impl Row {
    /// The column of this name; none where there is no one such column.
    pub fn position(&self, name: &str) -> Option<usize> {
        use sqlx::{Column as _, Row as _};
        let mut found = self.0.columns().iter().enumerate().filter(|c| c.1.name() == name);
        found.next().filter(|_| found.next().is_none()).map(|c| c.0)
    }

    /// A whole number of any width, or a time with or without a zone.
    pub fn whole(&self, at: usize) -> DbResult<Option<i64>> {
        if let Ok(value) = self.long(at) {
            return Ok(value);
        }
        if let Ok(value) = self.int(at) {
            return Ok(value.map(i64::from));
        }
        let short: DbResult<Option<i16>> = get!(self, at, i16);
        Ok(short?.map(i64::from))
    }

    pub fn moment(&self, at: usize) -> DbResult<Option<(chrono::NaiveDateTime, Option<i32>)>> {
        let zoned: DbResult<Option<DateTime<Utc>>> = get!(self, at, DateTime<Utc>);
        if let Ok(value) = zoned {
            return Ok(value.map(|d| (d.naive_utc(), Some(0))));
        }
        let naive: DbResult<Option<chrono::NaiveDateTime>> = get!(self, at, chrono::NaiveDateTime);
        Ok(naive?.map(|d| (d, None)))
    }
}
