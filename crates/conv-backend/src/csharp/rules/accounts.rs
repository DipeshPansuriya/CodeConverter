//! The switch of account handlers: login, registration and the change of one's
//! own user (row 3025). A rule that writes their code asks first whether the
//! project's database is one they are opened for.

use crate::csharp::data::Dialect;

/// karan-security reviewed the three handlers: yes, with conditions
/// (internal report), for [`OPEN_DIALECTS`] only.
pub(super) const KARAN_REVIEWED_ACCOUNTS: bool = true;

/// The databases the three handlers were judged on.
const OPEN_DIALECTS: &[Dialect] = &[Dialect::Sqlite, Dialect::Postgres];

#[cfg(test)]
std::thread_local! {
    /// What [`opens`] says in this test: what is shipped, unless the test
    /// asks for the other side with [`with_accounts`].
    static ACCOUNTS: std::cell::Cell<bool> = const { std::cell::Cell::new(KARAN_REVIEWED_ACCOUNTS) };
}

/// Runs `test` as if the switch said `on`.
#[cfg(test)]
pub(super) fn with_accounts<T>(on: bool, test: impl FnOnce() -> T) -> T {
    let before = ACCOUNTS.replace(on);
    let found = test();
    ACCOUNTS.set(before);
    found
}

/// Whether the rules of account handlers are on.
pub(super) fn opens() -> bool {
    #[cfg(test)]
    let on = ACCOUNTS.get();
    #[cfg(not(test))]
    let on = KARAN_REVIEWED_ACCOUNTS;
    on
}

/// [`opens`], for a project on `dialect`; `None`: no certain database.
pub(super) fn opens_on(dialect: Option<Dialect>) -> bool {
    opens() && dialect.is_some_and(|d| OPEN_DIALECTS.contains(&d))
}

/// Why the handlers of a project on `dialect` stay closed, with them reviewed.
pub(super) fn closed_for(dialect: Option<Dialect>) -> Option<String> {
    if !opens() || opens_on(dialect) {
        return None;
    }
    let uses = match dialect {
        Some(d) => format!("this project uses {}", d.name()),
        None => "which database this project uses is not certain".to_owned(),
    };
    Some(format!(
        "login, registration and the change of one's own user are opened for SQLite and \
         PostgreSQL only, and {uses}"
    ))
}

impl super::types::Project<'_> {
    /// Whether account handlers are written for this project.
    pub(super) fn accounts(&self) -> bool {
        opens_on(self.facts().map(|f| f.dialect()))
    }
}
