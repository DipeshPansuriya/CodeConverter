
// ----- the change tracker of a request (row 2920) -----
//
// What EF Core does with the rows of a request: one object per key, a removed
// row takes the loaded rows that depend on it, an added row takes its foreign
// keys from what it points to, one save is one transaction, and each statement
// must change one row.

/// One entity as the tracker sees it. Names are quoted for the database.
pub struct Model {
    pub table: &'static str,
    pub key: &'static [&'static str],
    /// Its foreign keys, in the order `attach` is given their values.
    pub parents: &'static [Parent],
    /// Every column, in the order `add` and `keep` are given their values;
    /// none for an entity that is never added or changed.
    pub columns: &'static [&'static str],
}

pub struct Parent {
    pub table: &'static str,
    pub rule: Rule,
    /// Where this foreign key stands in `Model::columns`.
    pub at: &'static [usize],
}

/// What removing the principal does to a loaded row.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Cascade,
    /// Anything not copied from EF yet: the save is refused before it writes.
    Refused,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    /// EF's `DbUpdateException`, or a state that is not supported.
    Update,
    /// A statement did not change exactly one row.
    Concurrency,
}

/// What a foreign key of a tracked row points to: the columns it holds, or the
/// id of the tracked object the navigation of a new row is set to.
enum Link {
    Key(Vec<Val>),
    Row(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Unchanged,
    Added,
    Deleted,
    /// A column was found to differ from what was loaded or last saved.
    Modified,
    /// Deleted and saved. The entry stays, so that the ids stay.
    Detached,
}

struct Entry {
    model: &'static Model,
    key: Vec<Val>,
    links: Vec<Link>,
    state: State,
    /// The values of an added row, and of a kept one as they are now.
    values: Vec<Val>,
    /// A kept row as loaded or last saved; empty for any other.
    original: Vec<Val>,
    /// The columns of a kept row that were seen to differ. As in EF one stays
    /// so when the value is put back.
    changed: Vec<bool>,
    /// The columns assigned as part of a unique index.
    unique: Vec<usize>,
    /// The turn in which it was deleted, and whether a cascade did it.
    removed: usize,
    cascaded: bool,
    /// An added row whose key the database numbers.
    numbered: bool,
    /// The object a tracked query gave.
    row: Option<Box<dyn std::any::Any + Send>>,
}

#[derive(Default)]
pub struct Tracker {
    entries: Vec<Entry>,
    refused: bool,
    deletes: usize,
    /// What the database said of the unique index the last save ran into.
    unique: Option<String>,
}

impl Tracker {
    /// The unique index the last save ran into, asked once.
    pub fn take_unique(&mut self) -> Option<String> {
        self.unique.take()
    }

    /// A failed statement, kept for the context's own answer to it.
    fn said(&mut self, error: DbError) -> SaveError {
        if let DbError::Unique(detail) = error {
            self.unique = Some(detail);
        }
        SaveError::Update
    }

    /// The id of the tracked row of this key.
    pub fn id(&self, model: &Model, key: &[Val]) -> Option<usize> {
        self.entries.iter().position(|e| {
            e.state != State::Detached && e.model.table == model.table && e.key == key
        })
    }

    /// A row a tracked query gave. One that is tracked already keeps what it
    /// had; a `LEFT JOIN` without a row has no key.
    pub fn attach(&mut self, model: &'static Model, key: Vec<Val>, refs: Vec<Vec<Val>>) {
        if key.iter().any(Val::is_null) || self.id(model, &key).is_some() {
            return;
        }
        self.entries.push(Entry {
            model,
            key,
            links: refs.into_iter().map(Link::Key).collect(),
            state: State::Unchanged,
            values: Vec::new(),
            original: Vec::new(),
            changed: Vec::new(),
            unique: Vec::new(),
            removed: 0,
            cascaded: false,
            numbered: false,
            row: None,
        });
    }

    /// The columns of an attached row, as loaded. A row that has them already
    /// keeps them: EF gives the tracked object, not what was just read.
    pub fn keep(&mut self, model: &Model, key: &[Val], values: Vec<Val>) {
        let Some(at) = self.id(model, key) else {
            return;
        };
        if values.len() != model.columns.len() {
            self.refused = true;
        } else if self.entries[at].values.is_empty() {
            self.entries[at].changed = vec![false; values.len()];
            self.entries[at].original = values.clone();
            self.entries[at].values = values;
        }
    }

    /// A value assigned to a column of a kept row. Nothing else of the graph
    /// is fixed up, so a key or a foreign key that changes makes the save fail.
    pub fn set(&mut self, model: &'static Model, key: &[Val], column: &str, value: Val) {
        let found = self.id(model, key).zip(model.columns.iter().position(|c| *c == column));
        let Some((at, column_at)) = found else {
            self.refused = true;
            return;
        };
        let fixed = model.key.contains(&column) || model.parents.iter().any(|p| p.at.contains(&column_at));
        let entry = &mut self.entries[at];
        match entry.values.get_mut(column_at) {
            Some(held) if !fixed || held.same(&value) => *held = value,
            _ => self.refused = true,
        }
    }

    /// `set` of a column that is part of a unique index.
    pub fn set_unique(&mut self, model: &'static Model, key: &[Val], column: &str, value: Val) {
        self.set(model, key, column, value);
        let found = self.id(model, key).zip(model.columns.iter().position(|c| *c == column));
        if let Some((at, column_at)) = found {
            self.entries[at].unique.push(column_at);
        }
    }

    /// EF's `DetectChanges` of one row, then whether its state is `Modified`.
    pub fn modified(&mut self, model: &Model, key: &[Val]) -> bool {
        let Some(at) = self.id(model, key) else {
            return false;
        };
        self.detect(at);
        self.entries[at].state == State::Modified
    }

    fn detect(&mut self, at: usize) {
        let entry = &mut self.entries[at];
        if !matches!(entry.state, State::Unchanged | State::Modified) {
            return;
        }
        for n in 0..entry.original.len() {
            if !entry.values[n].same(&entry.original[n]) {
                entry.changed[n] = true;
                entry.state = State::Modified;
            }
        }
    }

    /// The object of a tracked query of one row: EF gives the object it tracks
    /// already, with the values it has, not the ones just read.
    pub fn read<T: Clone + Send + 'static>(
        &mut self,
        model: &'static Model,
        key: Vec<Val>,
        refs: Vec<Vec<Val>>,
        row: T,
    ) -> T {
        self.attach(model, key.clone(), refs);
        let Some(at) = self.id(model, &key) else {
            return row;
        };
        let held = &mut self.entries[at].row;
        if let Some(kept) = held.as_ref().and_then(|kept| kept.downcast_ref::<T>()) {
            return kept.clone();
        }
        *held = Some(Box::new(row.clone()));
        row
    }

    /// The object of a tracked query with this key, as `Find` gives it before
    /// it asks the database.
    pub fn find<T: Clone + Send + 'static>(&self, model: &Model, key: &[Val]) -> Option<T> {
        let at = self.id(model, key)?;
        self.entries[at].row.as_ref()?.downcast_ref::<T>().cloned()
    }

    /// `Add` of a new row. A navigation that is set gives its foreign key; a
    /// navigation to a row that is not tracked, or a key that is tracked, makes
    /// the save fail. The id of the entry is given.
    pub fn add(&mut self, model: &'static Model, values: Vec<Val>, navs: Vec<Option<Option<usize>>>) -> usize {
        self.added(model, values, navs, false)
    }

    /// `Add` of a row whose one key column the database numbers: it is left
    /// out of the insert and read back.
    pub fn add_numbered(&mut self, model: &'static Model, values: Vec<Val>, navs: Vec<Option<Option<usize>>>) -> usize {
        self.added(model, values, navs, true)
    }

    /// A value of an added row, as the save left it.
    pub fn value(&self, id: usize, at: usize) -> Val {
        self.entries
            .get(id)
            .and_then(|e| e.values.get(at))
            .cloned()
            .unwrap_or(Val::Int(None))
    }

    fn added(&mut self, model: &'static Model, mut values: Vec<Val>, navs: Vec<Option<Option<usize>>>, numbered: bool) -> usize {
        let mut links = Vec::new();
        // The columns a numbered principal has yet to give.
        let mut waiting = Vec::new();
        for (parent, nav) in model.parents.iter().zip(navs) {
            match nav {
                Some(Some(id)) => {
                    let principal = &self.entries[id];
                    let key = principal.key.clone();
                    if principal.numbered && principal.state == State::Added {
                        waiting.extend_from_slice(parent.at);
                    }
                    for (at, value) in parent.at.iter().zip(&key) {
                        values[*at] = value.clone();
                    }
                    links.push(Link::Row(id));
                }
                Some(None) => {
                    self.refused = true;
                    return usize::MAX;
                }
                None => links.push(Link::Key(parent.at.iter().map(|at| values[*at].clone()).collect())),
            }
        }
        let at: Vec<usize> = model
            .key
            .iter()
            .filter_map(|name| model.columns.iter().position(|column| column == name))
            .filter(|at| *at < values.len())
            .collect();
        let key: Vec<Val> = at.iter().map(|at| values[*at].clone()).collect();
        let unset = at
            .iter()
            .any(|at| values[*at].is_null() && !numbered && !waiting.contains(at));
        if key.len() != model.key.len()
            || unset
            || (numbered && key.len() != 1)
            || (!numbered && self.id(model, &key).is_some())
        {
            self.refused = true;
            return usize::MAX;
        }
        self.entries.push(Entry {
            model,
            key,
            links,
            state: State::Added,
            values,
            original: Vec::new(),
            changed: Vec::new(),
            unique: Vec::new(),
            removed: 0,
            cascaded: false,
            numbered,
            row: None,
        });
        self.entries.len() - 1
    }

    /// `Remove`, with EF's cascade to the loaded rows at once.
    pub fn remove(&mut self, model: &'static Model, key: &[Val]) {
        match self.id(model, key) {
            Some(at) if self.entries[at].state != State::Added => self.delete(at, false),
            _ => self.refused = true,
        }
    }

    fn key_of<'a>(&'a self, link: &'a Link) -> &'a [Val] {
        match link {
            Link::Key(key) => key,
            Link::Row(id) => &self.entries[*id].key,
        }
    }

    fn delete(&mut self, at: usize, cascaded: bool) {
        if self.entries[at].state == State::Deleted {
            return;
        }
        self.deletes += 1;
        self.entries[at].state = State::Deleted;
        self.entries[at].removed = self.deletes;
        self.entries[at].cascaded = cascaded;
        let (table, key) = (self.entries[at].model.table, self.entries[at].key.clone());
        for other in 0..self.entries.len() {
            let entry = &self.entries[other];
            if entry.state == State::Detached {
                continue;
            }
            let rules: Vec<Rule> = entry
                .model
                .parents
                .iter()
                .zip(&entry.links)
                .filter(|(parent, held)| parent.table == table && self.key_of(held) == key)
                .map(|(parent, _)| parent.rule)
                .collect();
            if rules.contains(&Rule::Refused) && entry.state != State::Deleted {
                self.refused = true;
            } else if rules.contains(&Rule::Cascade) {
                self.delete(other, true);
            }
        }
    }

    /// Whether `child` holds a foreign key to the row of `parent`.
    fn depends(&self, child: usize, parent: usize) -> bool {
        let (child, id) = (&self.entries[child], parent);
        let parent = &self.entries[id];
        // Two rows not yet numbered have the same empty key: only the
        // navigation tells them apart.
        let waits = parent.numbered && parent.state == State::Added;
        child
            .model
            .parents
            .iter()
            .zip(&child.links)
            .any(|(to, held)| match held {
                Link::Row(at) if *at == id => true,
                _ => !waits && to.table == parent.model.table && self.key_of(held) == parent.key,
            })
    }

    /// The rows to write in EF's order (spikes/b2wo, row 2942): layer by layer,
    /// each layer what waits for nothing still to be written; inside a layer by
    /// table name, then deletes, updates, inserts, then key. What EF was not
    /// seen to do is refused before the first statement.
    fn order(&self, ordinal: bool) -> Result<Vec<usize>, SaveError> {
        let mut left: Vec<usize> = (0..self.entries.len())
            .filter(|at| !matches!(self.entries[*at].state, State::Unchanged | State::Detached))
            .collect();
        //@sqlserver
        // EF keeps such rows as one object: what it would write is not known.
        if self.keys_one_to_ef() {
            return Err(SaveError::Update);
        }
        //@end
        let entry = |at: usize| &self.entries[at];
        let is = |at: usize, state: State| entry(at).state == state;
        // Per table with deletes and inserts: the delete removed last.
        let mut last: Vec<usize> = Vec::new();
        for &at in &left {
            let table = entry(at).model.table;
            let of_table = || left.iter().copied().filter(move |o| entry(*o).model.table == table);
            // EF orders by the values freed and taken, which is not copied.
            let unique = entry(at).unique.iter().any(|n| entry(at).changed[*n]);
            if is(at, State::Modified) && unique && of_table().count() > 1 {
                return Err(SaveError::Update);
            }
            if is(at, State::Added) {
                // A new row under a removed one is not inserted by EF.
                if left.iter().any(|d| is(*d, State::Deleted) && self.depends(at, *d)) {
                    return Err(SaveError::Update);
                }
                let deletes = || of_table().filter(|d| is(*d, State::Deleted));
                // Which delete of a cascade is last is not known.
                if deletes().any(|d| entry(d).cascaded) {
                    return Err(SaveError::Update);
                }
                last.extend(deletes().max_by_key(|d| entry(*d).removed));
            }
        }
        if self.refused {
            return Err(SaveError::Update);
        }
        let waits = |a: usize, b: usize| -> bool {
            let same = entry(a).model.table == entry(b).model.table;
            match (entry(a).state, entry(b).state) {
                (State::Added, State::Added) => self.depends(a, b),
                (State::Deleted, State::Deleted) => self.depends(b, a) || (same && last.contains(&a)),
                (State::Added, State::Deleted) => same && last.contains(&b),
                _ => false,
            }
        };
        let rank = |at: usize| match entry(at).state {
            State::Deleted => 0,
            State::Modified => 1,
            _ => 2,
        };
        let mut out = Vec::new();
        while !left.is_empty() {
            let mut layer: Vec<usize> = left
                .iter()
                .copied()
                .filter(|a| !left.iter().any(|b| a != b && waits(*a, *b)))
                .collect();
            if layer.is_empty() {
                return Err(SaveError::Update);
            }
            left.retain(|at| !layer.contains(at));
            // EF sorts string keys by the current culture: not copied, so two
            // rows of one table and state that differ there have no known order.
            let unknown = layer.iter().any(|&a| {
                layer.iter().any(|&b| {
                    entry(a).model.table == entry(b).model.table
                        && entry(a).state == entry(b).state
                        && !((is(a, State::Added) || is(a, State::Deleted)) && ordinal)
                        && Val::by_culture(&entry(a).key, &entry(b).key)
                })
            });
            // `ordinal`: the saved rows are the same; the order in which a
            // later read without ORDER BY returns them may differ on
            // PostgreSQL (DECISIONS 24).
            if unknown {
                return Err(SaveError::Update);
            }
            while let Some(first) = (0..layer.len()).min_by(|a, b| {
                let (a, b) = (layer[*a], layer[*b]);
                entry(a)
                    .model
                    .table
                    .cmp(entry(b).model.table)
                    .then_with(|| rank(a).cmp(&rank(b)))
                    .then_with(|| Val::order(&entry(a).key, &entry(b).key))
            }) {
                out.push(layer.remove(first));
            }
        }
        Ok(out)
    }

    //@sqlserver
    /// Whether a row of the table is tracked under a key EF takes for this one
    /// and [`Tracker::id`] does not: its `Add` would throw.
    pub fn one_to_ef(&self, model: &Model, key: &[Val]) -> bool {
        self.entries.iter().any(|entry| {
            entry.model.table == model.table
                && entry.key.iter().ne(key)
                && entry.key.iter().zip(key).all(|pair| match pair {
                    (Val::Text(Some(a)), Val::Text(Some(b))) => a == b || one_key_to_ef(a, b),
                    (a, b) => a == b,
                })
        })
    }

    /// Whether a row's key, or a key it points to, differs from another of the
    /// same table in case or trailing spaces only.
    fn keys_one_to_ef(&self) -> bool {
        let mut keys: Vec<(&str, &[Val])> = Vec::new();
        for entry in &self.entries {
            keys.push((entry.model.table, &entry.key));
            for (parent, link) in entry.model.parents.iter().zip(&entry.links) {
                keys.push((parent.table, self.key_of(link)));
            }
        }
        keys.iter().enumerate().any(|(n, (table, key))| {
            keys.iter().skip(n + 1).any(|(other, against)| {
                table == other
                    && key.iter().zip(*against).any(|pair| {
                        matches!(pair, (Val::Text(Some(a)), Val::Text(Some(b))) if one_key_to_ef(a, b))
                    })
            })
        })
    }
    //@end

    /// The statement of one row. `numbers`: the keys read back so far in
    /// this save. True for an insert that answers its key.
    fn command(&self, at: usize, numbers: &[(usize, Val)]) -> (String, Vec<Val>, bool) {
        let entry = &self.entries[at];
        if entry.state == State::Added {
            let values = self.filled(at, numbers);
            let columns = entry.model.columns;
            let skip = entry
                .numbered
                .then(|| columns.iter().position(|c| *c == entry.model.key[0]))
                .flatten();
            let kept = |n: &usize| Some(*n) != skip;
            let names: Vec<&str> = (0..columns.len()).filter(kept).map(|n| columns[n]).collect();
            let marks: Vec<String> =
                (0..names.len()).map(|n| param(n + 1, Kind::Plain)).collect();
            let values: Vec<Val> = values
                .into_iter()
                .enumerate()
                .filter(|(n, _)| kept(n))
                .map(|(_, v)| v)
                .collect();
            let (table, names, marks) = (entry.model.table, names.join(", "), marks.join(", "));
            let sql = if entry.numbered {
                numbered_insert(table, &names, &marks, entry.model.key[0])
            } else {
                format!("INSERT INTO {table} ({names}) VALUES ({marks})")
            };
            return (sql, values, entry.numbered);
        }
        // Only the columns that changed are written.
        let changed: Vec<usize> = (0..entry.changed.len())
            .filter(|n| entry.state == State::Modified && entry.changed[*n])
            .collect();
        let tests: Vec<String> = entry
            .model
            .key
            .iter()
            .zip(&entry.key)
            .enumerate()
            .map(|(n, (column, _))| format!("{column} = {}", param(changed.len() + n + 1, Kind::Plain)))
            .collect();
        let tests = tests.join(" AND ");
        if entry.state == State::Deleted {
            let sql = format!("DELETE FROM {}{ONE_ROW} WHERE {tests}", entry.model.table);
            return (sql, entry.key.clone(), false);
        }
        let sets: Vec<String> = changed
            .iter()
            .enumerate()
            .map(|(n, at)| format!("{} = {}", entry.model.columns[*at], param(n + 1, Kind::Plain)))
            .collect();
        let sql = format!("UPDATE {} SET {}{ONE_ROW} WHERE {tests}", entry.model.table, sets.join(", "));
        let mut values: Vec<Val> = changed.iter().map(|at| entry.values[*at].clone()).collect();
        values.extend(entry.key.iter().cloned());
        (sql, values, false)
    }

    /// The values of an added row, with the keys its principals were given.
    fn filled(&self, at: usize, numbers: &[(usize, Val)]) -> Vec<Val> {
        let entry = &self.entries[at];
        let mut values = entry.values.clone();
        for (parent, held) in entry.model.parents.iter().zip(&entry.links) {
            let Link::Row(id) = held else { continue };
            if let Some((_, number)) = numbers.iter().find(|n| n.0 == *id) {
                for at in parent.at {
                    values[*at] = number.clone();
                }
            }
        }
        values
    }

    /// Added rows are now as the database has them; deleted ones are gone.
    fn accept(&mut self, numbers: &[(usize, Val)]) {
        for at in 0..self.entries.len() {
            if self.entries[at].state != State::Added {
                continue;
            }
            let mut values = self.filled(at, numbers);
            let model = self.entries[at].model;
            let number = numbers.iter().find(|n| n.0 == at);
            let place = |name: &&str| model.columns.iter().position(|c| c == name);
            if let Some(((_, number), key)) = number.zip(model.key.first().and_then(place)) {
                values[key] = number.clone();
            }
            self.entries[at].key = model
                .key
                .iter()
                .filter_map(place)
                .map(|at| values[at].clone())
                .collect();
            self.entries[at].values = values;
        }
        for entry in &mut self.entries {
            if entry.state == State::Modified {
                entry.original = entry.values.clone();
                entry.changed.fill(false);
            }
            entry.state = match entry.state {
                State::Added | State::Modified => State::Unchanged,
                State::Deleted => State::Detached,
                other => other,
            };
        }
    }
}

impl Val {
    /// EF's value comparer: equal values, and NaN equals NaN.
    fn same(&self, other: &Val) -> bool {
        match (self, other) {
            (Val::Double(Some(a)), Val::Double(Some(b))) if a.is_nan() => b.is_nan(),
            _ => self == other,
        }
    }

    fn is_null(&self) -> bool {
        matches!(
            self,
            Val::Int(None) | Val::Long(None) | Val::Text(None) | Val::Guid(None)
        )
    }

    /// Whether a string decides the order of two keys.
    fn by_culture(a: &[Val], b: &[Val]) -> bool {
        a.iter()
            .zip(b)
            .find(|(a, b)| a != b)
            .is_some_and(|pair| matches!(pair, (Val::Text(_), _)))
    }

    /// The order of two keys of one table.
    fn order(a: &[Val], b: &[Val]) -> std::cmp::Ordering {
        a.iter()
            .zip(b)
            .map(|pair| match pair {
                (Val::Int(a), Val::Int(b)) => a.cmp(b),
                (Val::Long(a), Val::Long(b)) => a.cmp(b),
                (Val::Text(a), Val::Text(b)) => a.cmp(b),
                (Val::Guid(a), Val::Guid(b)) => a.cmp(b),
                _ => std::cmp::Ordering::Equal,
            })
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}

//@sqlite postgres
const ONE_ROW: &str = "";
fn numbered_insert(table: &str, names: &str, marks: &str, key: &str) -> String {
    format!("INSERT INTO {table} ({names}) VALUES ({marks}) RETURNING {key}")
}
//@end
//@sqlserver
/// As EF writes an update and a delete: SQL Server refuses it on a table with a
/// trigger the model does not name, where the old app fails too.
const ONE_ROW: &str = " OUTPUT 1";
fn numbered_insert(table: &str, names: &str, marks: &str, key: &str) -> String {
    format!("INSERT INTO {table} ({names}) OUTPUT INSERTED.{key} VALUES ({marks})")
}
//@end

//@sqlite postgres
const SAVE_POINT: &str = "SAVEPOINT conv_save";
const BACK_TO_SAVE_POINT: &str = "ROLLBACK TO SAVEPOINT conv_save";
//@end
//@sqlserver
const SAVE_POINT: &str = "SAVE TRANSACTION conv_save";
const BACK_TO_SAVE_POINT: &str = "ROLLBACK TRANSACTION conv_save";
//@end

impl<C> Context<C> {
    /// The tracker of this request. Never held over an `await`.
    pub fn tracker(&self) -> std::sync::MutexGuard<'_, Tracker> {
        locked(&self.tracker)
    }

    /// `SaveChangesAsync`: the number of rows written. On an error nothing of
    /// this save stays, and the tracker is as it was.
    pub async fn save(&self) -> Result<i32, SaveError> {
        self.saved(false).await
    }

    /// The same, inserts that differ only in a string key written in ordinal
    /// order, where EF sorts by the current culture.
    pub async fn save_ordinal(&self) -> Result<i32, SaveError> {
        self.saved(true).await
    }

    async fn saved(&self, ordinal: bool) -> Result<i32, SaveError> {
        let order = {
            let mut tracker = self.tracker();
            tracker.unique = None;
            for at in 0..tracker.entries.len() {
                tracker.detect(at);
            }
            tracker.order(ordinal)?
        };
        if order.is_empty() {
            return Ok(0);
        }
        let open = locked(&self.session)
            .1
            .as_ref()
            .is_some_and(Session::in_transaction);
        let begun = !open && order.len() > 1;
        if begun {
            self.begin(false).await.map_err(|_| SaveError::Update)?;
        } else if open {
            self.execute(SAVE_POINT, &[]).await.map_err(|_| SaveError::Update)?;
        }
        let mut numbers: Vec<(usize, Val)> = Vec::new();
        for &at in &order {
            let (sql, values, numbered) = self.tracker().command(at, &numbers);
            let failed = if numbered {
                let long = {
                    let tracker = self.tracker();
                    let entry = &tracker.entries[at];
                    matches!(entry.key.first(), Some(Val::Long(_)))
                };
                match self.fetch(&sql, &values).await {
                    Ok(rows) if rows.len() == 1 => {
                        let number = if long {
                            rows[0].long(0).map(Val::Long)
                        } else {
                            rows[0].int(0).map(Val::Int)
                        };
                        match number {
                            Ok(number) if !number.is_null() => {
                                numbers.push((at, number));
                                continue;
                            }
                            _ => SaveError::Update,
                        }
                    }
                    Ok(_) => SaveError::Concurrency,
                    Err(error) => self.tracker().said(error),
                }
            } else {
                match self.execute(&sql, &values).await {
                    Ok(1) => continue,
                    Ok(_) => SaveError::Concurrency,
                    Err(error) => self.tracker().said(error),
                }
            };
            // The first error is the one told.
            if begun {
                let _ = self.rollback().await;
            } else if open {
                let _ = self.execute(BACK_TO_SAVE_POINT, &[]).await;
            }
            return Err(failed);
        }
        if begun {
            self.commit().await.map_err(|_| SaveError::Update)?;
        }
        self.tracker().accept(&numbers);
        i32::try_from(order.len()).map_err(|_| SaveError::Update)
    }
}
