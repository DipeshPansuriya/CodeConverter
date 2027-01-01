//! What a request changed in a database. An app that makes values anew at each
//! start (a seeded user's password hash, ids, times) is not the same twice as a
//! whole; what one request does to it is.
//!
//! Each app is started twice with nothing asked. A column that differs between
//! those two starts is one the start makes, and is not compared in rows that
//! were there before. Rows a request adds are compared in full, but for a
//! password hash.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::judge::Rows;

/// Said in the place of a password hash that a request wrote.
pub(crate) const UNCOMPARED: &str = "<changed, value not compared>";

/// The database of one app as it is before a request.
pub(crate) struct Start {
    rows: Rows,
    /// By table, the columns that two starts did not give alike.
    volatile: BTreeMap<String, BTreeSet<String>>,
}

/// What a request left different.
#[derive(Default)]
pub(crate) struct Changes {
    /// By table: what was added, removed and changed.
    pub rows: Rows,
    /// A password hash was written; its value is in neither side.
    pub hashed: bool,
}

fn object(row: &Value) -> Map<String, Value> {
    row.as_object().cloned().unwrap_or_default()
}

fn hash_column(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["password", "hash", "salt"]
        .iter()
        .any(|w| name.contains(w))
}

/// What stays of a value that is not the same twice: how long it is, and the
/// marks of a known format. An empty value and no value are kept as they are.
fn kind(value: &str) -> String {
    let format = match value.split('$').collect::<Vec<_>>()[..] {
        ["", id, cost, ..] => format!(", starts ${id}${cost}$"),
        _ => value
            .get(..4)
            .filter(|start| *start == "AQAA")
            .map(|start| format!(", starts {start}"))
            .unwrap_or_default(),
    };
    format!(
        "{UNCOMPARED} ({} characters{format})",
        value.chars().count()
    )
}

/// A password hash is never the same twice: its salt is random.
fn kept(row: &Map<String, Value>, hashed: &mut bool) -> Map<String, Value> {
    row.iter()
        .map(|(name, value)| {
            let secret = hash_column(name) && value.as_str().is_some_and(|v| !v.is_empty());
            *hashed |= secret;
            let value = if secret {
                json!(kind(value.as_str().unwrap_or_default()))
            } else {
                value.clone()
            };
            (name.clone(), value)
        })
        .collect()
}

impl Start {
    /// From the databases of two starts with nothing asked.
    pub fn new(first: Rows, second: &Rows) -> Self {
        let mut volatile: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (table, rows) in &first {
            let other = second.get(table).map_or(&[][..], Vec::as_slice);
            for (a, b) in rows.iter().zip(other) {
                let (a, b) = (object(a), object(b));
                for (column, value) in &a {
                    if b.get(column) != Some(value) {
                        volatile
                            .entry(table.clone())
                            .or_default()
                            .insert(column.clone());
                    }
                }
            }
        }
        Self {
            rows: first,
            volatile,
        }
    }

    /// No database was seen.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The rows before any request.
    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    /// The columns that are not compared in rows that were there before.
    pub fn made_at_start(&self) -> Vec<String> {
        self.volatile
            .iter()
            .flat_map(|(table, columns)| columns.iter().map(move |c| format!("{table}.{c}")))
            .collect()
    }

    /// What one request did: from the rows before it to the rows after it.
    pub fn step(&self, before: &Rows, after: &Rows) -> Changes {
        let at = Self {
            rows: before.clone(),
            volatile: self.volatile.clone(),
        };
        at.changes(after)
    }

    pub fn changes(&self, after: &Rows) -> Changes {
        let mut done = Changes::default();
        let none = Vec::new();
        let tables: BTreeSet<&String> = self.rows.keys().chain(after.keys()).collect();
        for table in tables {
            let volatile = self.volatile.get(table);
            let steady = |row: &Value| -> Map<String, Value> {
                let mut row = object(row);
                row.retain(|column, _| !volatile.is_some_and(|v| v.contains(column)));
                row
            };
            let before = self.rows.get(table).unwrap_or(&none);
            let now = after.get(table).unwrap_or(&none);
            // Rows that are still there as they were.
            let mut left: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (at, row) in before.iter().enumerate().rev() {
                left.entry(Value::Object(steady(row)).to_string())
                    .or_default()
                    .push(at);
            }
            let mut there = vec![false; before.len()];
            let mut new = Vec::new();
            for row in now {
                let key = Value::Object(steady(row)).to_string();
                match left.get_mut(&key).and_then(Vec::pop) {
                    Some(at) => there[at] = true,
                    None => new.push(row),
                }
            }
            let mut gone: Vec<Map<String, Value>> = before
                .iter()
                .zip(there)
                .filter(|(_, there)| !there)
                .map(|(row, _)| steady(row))
                .collect();
            let mut said = Vec::new();
            for row in new {
                let now = steady(row);
                match pair(&gone, &now) {
                    Some(at) => {
                        let was = gone.remove(at);
                        let changed: Map<String, Value> = now
                            .iter()
                            .filter(|(c, v)| was.get(*c) != Some(*v))
                            .map(|(c, v)| (c.clone(), v.clone()))
                            .collect();
                        let which: Map<String, Value> = was
                            .iter()
                            .filter(|(c, _)| !changed.contains_key(*c) && key_column(c))
                            .map(|(c, v)| (c.clone(), v.clone()))
                            .collect();
                        said.push(json!({
                            "changed": kept(&changed, &mut done.hashed),
                            "in the row": which,
                        }));
                    }
                    None => said.push(json!({"added": kept(&object(row), &mut done.hashed)})),
                }
            }
            // The values of a row that is gone say which one it was.
            let mut unused = false;
            said.extend(
                gone.iter()
                    .map(|row| json!({"removed": kept(row, &mut unused)})),
            );
            if !said.is_empty() {
                done.rows.insert(table.clone(), said);
            }
        }
        done
    }
}

fn key_column(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "id" || name.ends_with("id")
}

/// The row that is gone which this new one most likely is: the same `Id`, else
/// at least half of its values.
fn pair(gone: &[Map<String, Value>], now: &Map<String, Value>) -> Option<usize> {
    let id = |row: &Map<String, Value>| {
        row.iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("id"))
            .map(|(_, v)| v.clone())
    };
    if let Some(wanted) = id(now) {
        return gone
            .iter()
            .position(|row| id(row).as_ref() == Some(&wanted));
    }
    let alike =
        |row: &Map<String, Value>| now.iter().filter(|(c, v)| row.get(*c) == Some(*v)).count();
    gone.iter()
        .enumerate()
        .map(|(at, row)| (alike(row), at))
        .filter(|(same, _)| 2 * same >= now.len().max(1))
        .max_by_key(|(same, _)| *same)
        .map(|(_, at)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users(rows: Value) -> Rows {
        Rows::from([("Users".to_string(), rows.as_array().unwrap().clone())])
    }

    fn admin(hash: &str, stamp: &str) -> Value {
        json!({"Id": stamp, "Name": "made-up-admin", "PasswordHash": hash, "Logins": 0})
    }

    /// CleanArchitecture makes its seeded user again at each start.
    #[test]
    fn what_each_start_makes_is_not_a_change() {
        let start = Start::new(
            users(json!([admin("h1", "a")])),
            &users(json!([admin("h2", "b")])),
        );
        assert_eq!(start.made_at_start(), ["Users.Id", "Users.PasswordHash"]);
        let done = start.changes(&users(json!([admin("h3", "c")])));
        assert!(done.rows.is_empty() && !done.hashed, "{:?}", done.rows);
    }

    #[test]
    fn what_a_request_adds_removes_and_changes_is_said() {
        let row = |id: u8, name: &str| json!({"Id": id, "Name": name, "Note": "n"});
        let first = users(json!([row(1, "a"), row(2, "b"), row(3, "c")]));
        let start = Start::new(first.clone(), &first);
        let done = start.changes(&users(json!([row(2, "B"), row(3, "c"), row(4, "d")])));
        assert_eq!(
            done.rows["Users"],
            [
                json!({"changed": {"Name": "B"}, "in the row": {"Id": 2}}),
                json!({"added": row(4, "d")}),
                json!({"removed": row(1, "a")}),
            ]
        );
    }

    /// A row that goes must not move the values of the next one into it, also
    /// where the start makes a column anew.
    #[test]
    fn a_row_is_known_without_what_the_start_makes() {
        let rows =
            |a: &str, b: &str| users(json!([{"Name": "a", "Stamp": a}, {"Name": "b", "Stamp": b}]));
        let start = Start::new(rows("1", "2"), &rows("3", "4"));
        let done = start.changes(&users(json!([{"Name": "b", "Stamp": "9"}])));
        assert_eq!(done.rows["Users"], [json!({"removed": {"Name": "a"}})]);
    }

    #[test]
    fn a_password_hash_of_a_request_is_said_and_not_compared() {
        let none = users(json!([]));
        let start = Start::new(none.clone(), &none);
        let side = |hash: &str| {
            start.changes(&users(
                json!([{"Id": 1, "Name": "new", "PasswordHash": hash, "Salt": ""}]),
            ))
        };
        let (old, new) = (side("made-up-hash-1"), side("made-up-hash-2"));
        assert!(old.hashed);
        assert_eq!(old.rows, new.rows);
        let said = old.rows["Users"][0]["added"]["PasswordHash"]
            .as_str()
            .unwrap();
        assert!(
            said.starts_with(UNCOMPARED) && said.contains("characters"),
            "{said}"
        );
        // Clear text is another length; nothing stored stays nothing.
        assert_ne!(kind("Made-up-Passw0rd!"), kind(&"A".repeat(64)));
        assert!(kind("$2a$10$abcdefg").contains("starts $2a$10$"));
        // No hash against a hash is still a difference.
        assert_ne!(old.rows, side("").rows);
    }
}
