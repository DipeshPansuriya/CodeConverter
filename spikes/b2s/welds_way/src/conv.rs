//! Value converters between the common types and what a welds model can hold on each engine.
use b2s_common::{Decimal, Uuid};
use chrono::{DateTime, FixedOffset, NaiveDateTime};

// SQLite: welds binds with sqlx, which has no Decimal there and writes dates and GUIDs in forms
// that EF does not use. So the model holds EF's text and this module converts.
#[cfg(feature = "sqlite")]
mod types {
    use super::*;
    use chrono::Timelike;
    use std::str::FromStr;
    pub type TUtc = String;
    pub type TNaive = String;
    pub type TOff = String;
    pub type TDec = String;
    pub type TGuid = String;
    pub fn naive(d: NaiveDateTime) -> String {
        let frac = format!("{:07}", d.nanosecond() / 100);
        let frac = frac.trim_end_matches('0');
        let dot = if frac.is_empty() { "" } else { "." };
        format!("{}{dot}{frac}", d.format("%Y-%m-%d %H:%M:%S"))
    }
    pub fn utc(d: NaiveDateTime) -> String { naive(d) }
    pub fn off(d: DateTime<FixedOffset>) -> String { format!("{}{}", naive(d.naive_local()), d.format("%:z")) }
    pub fn dec(d: Decimal) -> String {
        let s = d.normalize().to_string();
        if s.contains('.') { s } else { format!("{s}.0") }
    }
    pub fn guid(g: Uuid) -> String { g.hyphenated().to_string().to_uppercase() }
    pub fn from_naive(s: &String) -> NaiveDateTime { NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").expect("date text") }
    pub fn from_utc(s: &String) -> NaiveDateTime { from_naive(s) }
    pub fn from_off(s: &String) -> DateTime<FixedOffset> { DateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f%:z").expect("offset text") }
    pub fn from_dec(s: &String) -> Decimal { Decimal::from_str(s).expect("decimal text") }
    pub fn from_guid(s: &String) -> Uuid { Uuid::parse_str(s).expect("guid text") }
}

#[cfg(not(feature = "sqlite"))]
mod types {
    use super::*;
    #[cfg(feature = "postgres")]
    use chrono::Utc;
    #[cfg(feature = "postgres")]
    pub type TUtc = DateTime<Utc>;
    #[cfg(feature = "mssql")]
    pub type TUtc = NaiveDateTime;
    pub type TNaive = NaiveDateTime;
    #[cfg(feature = "postgres")]
    pub type TOff = DateTime<Utc>;
    #[cfg(feature = "mssql")]
    pub type TOff = DateTime<FixedOffset>;
    pub type TDec = Decimal;
    pub type TGuid = Uuid;
    pub fn naive(d: NaiveDateTime) -> TNaive { d }
    pub fn from_naive(d: &TNaive) -> NaiveDateTime { *d }
    #[cfg(feature = "postgres")]
    pub fn utc(d: NaiveDateTime) -> TUtc { d.and_utc() }
    #[cfg(feature = "postgres")]
    pub fn from_utc(d: &TUtc) -> NaiveDateTime { d.naive_utc() }
    #[cfg(feature = "mssql")]
    pub fn utc(d: NaiveDateTime) -> TUtc { d }
    #[cfg(feature = "mssql")]
    pub fn from_utc(d: &TUtc) -> NaiveDateTime { *d }
    #[cfg(feature = "postgres")]
    pub fn off(d: DateTime<FixedOffset>) -> TOff { d.with_timezone(&Utc) }
    #[cfg(feature = "postgres")]
    pub fn from_off(d: &TOff) -> DateTime<FixedOffset> { d.fixed_offset() }
    #[cfg(feature = "mssql")]
    pub fn off(d: DateTime<FixedOffset>) -> TOff { d }
    #[cfg(feature = "mssql")]
    pub fn from_off(d: &TOff) -> DateTime<FixedOffset> { *d }
    pub fn dec(d: Decimal) -> TDec { d }
    pub fn from_dec(d: &TDec) -> Decimal { *d }
    pub fn guid(g: Uuid) -> TGuid { g }
    pub fn from_guid(g: &TGuid) -> Uuid { *g }
}

pub use types::*;
