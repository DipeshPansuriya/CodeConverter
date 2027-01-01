//@sqlserver
/// SQL Server refuses `FETCH NEXT 0 ROWS`, which `Take(0)` with `Skip` gives.
/// EF sends `WHERE 0 = 1` then and gets no rows, so no statement is needed.
/// `is_zero` is asked about the parameter that holds the number of rows.
fn takes_nothing(sql: &str, is_zero: impl Fn(usize) -> bool) -> bool {
    sql.match_indices(" FETCH NEXT @P").any(|(at, found)| {
        let rest = &sql[at + found.len()..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        rest[..digits].parse().is_ok_and(|n: usize| is_zero(n))
    })
}

/// Whether the transaction is gone after a failed statement: a deadlock victim
/// (1205), no answer of the server's own, or `@@TRANCOUNT` at 0 (`open`).
fn transaction_over(code: Option<u32>, open: Option<i32>) -> bool {
    matches!(code, None | Some(1205)) || open.is_some_and(|n| n < 1)
}

/// Two string keys that EF's SQL Server provider takes for one: it ignores case
/// and trailing spaces, and the tracker here compares them as they are.
pub fn one_key_to_ef(a: &str, b: &str) -> bool {
    a != b && a.trim_end().to_lowercase() == b.trim_end().to_lowercase()
}
//@end
