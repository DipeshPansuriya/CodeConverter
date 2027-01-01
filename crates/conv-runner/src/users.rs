//! Whose a changed row is. Where the old app lets any signed-in user write,
//! what the second user's request wrote has to be the second user's own. The
//! made-up users are found by their made-up names, and the columns that name a
//! user by the foreign keys of the database, not by their names.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::judge::Rows;

/// As [`crate::requests::as_user`] is asked to make them.
pub(crate) const MADE: [&str; 2] = ["made-up-user-a", "made-up-user-b"];

/// A foreign key: `table.column` points at `to_table.to`.
pub(crate) struct Link {
    pub table: String,
    pub column: String,
    pub to_table: String,
    pub to: String,
}

#[derive(Default)]
pub(crate) struct Users {
    /// By table and column, small letters: what stands for each of the users.
    columns: BTreeMap<(String, String), [Value; 2]>,
}

fn names(row: &Map<String, Value>, who: usize) -> bool {
    let email = format!("{}@example.invalid", MADE[who]);
    row.values().any(|v| {
        v.as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case(MADE[who]) || v.eq_ignore_ascii_case(&email))
    })
}

fn column<'a>(row: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    row.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

impl Users {
    /// From the rows of the start, which hold both users.
    pub fn of(rows: &Rows, links: &[Link]) -> Self {
        let mut columns = BTreeMap::new();
        for link in links {
            let Some((_, all)) = rows
                .iter()
                .find(|(table, _)| table.eq_ignore_ascii_case(&link.to_table))
            else {
                continue;
            };
            let of = |who| {
                let row = all
                    .iter()
                    .filter_map(Value::as_object)
                    .find(|r| names(r, who))?;
                column(row, &link.to).cloned()
            };
            if let (Some(a), Some(b)) = (of(0), of(1))
                && a != b
            {
                let at = (
                    link.table.to_ascii_lowercase(),
                    link.column.to_ascii_lowercase(),
                );
                columns.insert(at, [a, b]);
            }
        }
        Self { columns }
    }

    /// `changed`: what the second user's request alone did. Every row that
    /// names a user names the second one, and at least one does.
    pub fn second_wrote_their_own(&self, changed: &Rows) -> Result<(), String> {
        if self.columns.is_empty() {
            return Err("which columns name a user could not be told from the database".into());
        }
        let mut theirs = 0;
        for (table, all) in changed {
            for change in all {
                // The row itself: what was added or removed, or what changed
                // and the keys that say in which row.
                let mut row = Map::new();
                for part in ["added", "removed", "in the row", "changed"] {
                    if let Some(found) = change.get(part).and_then(Value::as_object) {
                        row.extend(found.clone());
                    }
                }
                let named = |who: usize| {
                    names(&row, who)
                        || row.iter().any(|(name, value)| {
                            let at = (table.to_ascii_lowercase(), name.to_ascii_lowercase());
                            self.columns.get(&at).is_some_and(|c| &c[who] == value)
                        })
                };
                match (named(0), named(1)) {
                    (_, true) => theirs += 1,
                    (true, false) => {
                        return Err(format!(
                            "the second user's request changed a row of the first user (table \
                             {table})"
                        ));
                    }
                    (false, false) => {}
                }
            }
        }
        if theirs == 0 {
            return Err("the second user's request changed no row that names that user".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn rows(table: &str, all: Value) -> Rows {
        Rows::from([(table.to_string(), all.as_array().unwrap().clone())])
    }

    fn users() -> Users {
        let link = |column: &str| Link {
            table: "Follows".into(),
            column: column.into(),
            to_table: "people".into(),
            to: "Id".into(),
        };
        let people = rows(
            "People",
            json!([{"Id": 1, "Name": MADE[0]}, {"Id": 2, "Name": MADE[1]}]),
        );
        Users::of(&people, &[link("Who"), link("Whom")])
    }

    #[test]
    fn the_second_user_writes_only_their_own_rows() {
        let said = |all: Value| users().second_wrote_their_own(&rows("Follows", all));
        // It names the first user too, as the one followed.
        assert_eq!(said(json!([{"added": {"Who": 2, "Whom": 1}}])), Ok(()));
        let first = said(json!([{"added": {"Who": 1, "Whom": 1}}]));
        assert!(first.unwrap_err().contains("first user"));
        let both = json!([{"removed": {"Who": 2, "Whom": 1}}, {"removed": {"Who": 1, "Whom": 1}}]);
        assert!(said(both).unwrap_err().contains("first user"));
        assert!(said(json!([])).unwrap_err().contains("no row"));
        // A column that no key ties to a user says nothing.
        let other = users().second_wrote_their_own(&rows("Posts", json!([{"added": {"Who": 2}}])));
        assert!(other.unwrap_err().contains("no row"));
        let none = Users::default().second_wrote_their_own(&rows("Follows", json!([])));
        assert!(none.unwrap_err().contains("could not be told"));
    }
}
