//! The database of a FastAPI project, read through `conv_db`. Written by the
//! tool. It reads only: no table is created or changed.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::conv_db::{Db, DbError, Row, Session};
use crate::conv_py::{DateTime, Stop};

static POOL: tokio::sync::OnceCell<Db> = tokio::sync::OnceCell::const_new();

/// What Starlette answers to an error nothing handles.
fn server_error() -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
}

/// The statement failed: the reason is logged, not answered.
pub fn failed(error: DbError) -> Stop {
    tracing::error!("{error}");
    Stop(server_error())
}

/// One connection of the pool for one request. The address is read from the
/// environment variable `variable`; the `.env` file of the original is not read.
pub async fn session(variable: &str) -> Result<Session, Response> {
    let pool = POOL
        .get_or_try_init(|| async {
            let address = std::env::var(variable).map_err(|_| {
                DbError::Settings(format!("the environment variable {variable} is not set"))
            })?;
            Db::open_url(&address).await
        })
        .await
        .map_err(|e| failed(e).0)?;
    pool.session().await.map_err(|e| failed(e).0)
}

/// `row[...]` of no row is an error in Python.
pub fn some(row: &Option<Row>) -> Result<&Row, Stop> {
    row.as_ref().ok_or_else(|| Stop(server_error()))
}

/// A column as the type its place declares. Another type, or NULL where the
/// place takes none, is answered 501: it is not certain what the original does.
pub trait Column: Sized {
    fn read(row: &Row, at: usize) -> Option<Self>;
    fn absent() -> Option<Self> {
        None
    }
}

impl Column for String {
    fn read(row: &Row, at: usize) -> Option<Self> {
        row.text(at).ok().flatten()
    }
}

impl Column for i64 {
    fn read(row: &Row, at: usize) -> Option<Self> {
        row.whole(at).ok().flatten()
    }
}

impl Column for f64 {
    fn read(row: &Row, at: usize) -> Option<Self> {
        row.double(at).ok().flatten()
    }
}

impl Column for bool {
    fn read(row: &Row, at: usize) -> Option<Self> {
        row.bool(at).ok().flatten()
    }
}

impl Column for DateTime {
    fn read(row: &Row, at: usize) -> Option<Self> {
        let (at, offset) = row.moment(at).ok().flatten()?;
        Some(DateTime { at, offset })
    }
}

macro_rules! nullable {
    ($t:ty, $get:ident) => {
        impl Column for Option<$t> {
            fn read(row: &Row, at: usize) -> Option<Self> {
                row.$get(at).ok()
            }
            fn absent() -> Option<Self> {
                Some(None)
            }
        }
    };
}
nullable!(String, text);
nullable!(i64, whole);
nullable!(f64, double);
nullable!(bool, bool);

impl Column for Option<DateTime> {
    fn read(row: &Row, at: usize) -> Option<Self> {
        let value = row.moment(at).ok()?;
        Some(value.map(|(at, offset)| DateTime { at, offset }))
    }
    fn absent() -> Option<Self> {
        Some(None)
    }
}

fn unfit() -> Stop {
    Stop::unsupported("a column of another type or NULL where the source declares none")
}

/// `row[0]`.
pub fn at<T: Column>(row: &Row, column: usize) -> Result<T, Stop> {
    T::read(row, column).ok_or_else(unfit)
}

/// `row["name"]`.
pub fn named<T: Column>(row: &Row, name: &str) -> Result<T, Stop> {
    let column = row.position(name).ok_or_else(|| Stop(server_error()))?;
    at(row, column)
}

/// What a `$` query and `fetchval` give: the first column, or None for no row.
pub fn value<T: Column>(row: &Option<Row>) -> Result<T, Stop> {
    match row {
        Some(row) => at(row, 0),
        None => T::absent().ok_or_else(unfit),
    }
}
