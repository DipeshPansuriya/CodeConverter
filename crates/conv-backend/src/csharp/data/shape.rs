//! A query built step by step and projected (row 2919): the SQL of its count
//! and of its list, with one `WHERE` part for each step that was taken.

use super::Dialect;
use super::query::{Cond, Piece, Writer, quoted};

/// What one column of the answer is.
#[derive(Debug, Clone)]
pub(crate) enum Item<V> {
    Column(String, String),
    /// The rows of a [`Cond::Exists`], counted.
    Count(Cond<V>),
    Exists(Cond<V>),
}

/// A `LEFT JOIN` to one row, or the list joined to the limited rows.
#[derive(Debug, Clone)]
pub(crate) struct Side {
    pub from: String,
    pub alias: String,
    /// Column there and, here, the alias and column it equals.
    pub on: (String, String, String),
}

#[derive(Debug, Clone)]
pub(crate) struct Shape<V> {
    /// `FROM` of the root table and its alias.
    pub from: String,
    pub alias: String,
    /// The variable that holds a step's values, and its condition.
    pub wheres: Vec<(String, Cond<V>)>,
    pub order: Vec<(String, bool)>,
    pub skip: Option<V>,
    pub take: Option<V>,
    pub joins: Vec<Side>,
    pub items: Vec<Item<V>>,
    /// A list per row: how it is joined and the column read from it. The
    /// column of `on` is then the number of an item.
    pub list: Option<(Side, String)>,
    /// The order of the whole answer, as item numbers.
    pub sort: Vec<(usize, bool)>,
}

fn column(dialect: Dialect, alias: &str, name: &str) -> String {
    format!("{}.{}", quoted(dialect, alias), quoted(dialect, name))
}

fn filtered<V: Clone>(w: &mut Writer<V>, shape: &Shape<V>) {
    let several = shape.wheres.len() > 1;
    for (slot, cond) in &shape.wheres {
        let mut inner = Writer::new(w.dialect, &shape.alias);
        inner.cond(cond, several);
        w.out.push(Piece::When(slot.clone(), inner.out));
    }
}

fn from<V: Clone>(w: &mut Writer<V>, shape: &Shape<V>) {
    let dialect = w.dialect;
    w.text(&format!(
        " FROM {} AS {}",
        shape.from,
        quoted(dialect, &shape.alias)
    ));
}

/// `SELECT COUNT(*)` of the rows the steps leave.
pub(crate) fn count<V: Clone>(dialect: Dialect, shape: &Shape<V>) -> Vec<Piece<V>> {
    let mut w = Writer::new(dialect, &shape.alias);
    w.text(match dialect {
        Dialect::Postgres => "SELECT count(*)::int",
        _ => "SELECT COUNT(*)",
    });
    from(&mut w, shape);
    filtered(&mut w, shape);
    w.out
}

pub(crate) fn list<V: Clone>(dialect: Dialect, shape: &Shape<V>) -> Vec<Piece<V>> {
    let q = |name: &str| quoted(dialect, name);
    let server = dialect == Dialect::SqlServer;
    let mut w: Writer<V> = Writer::new(dialect, &shape.alias);
    let carried = |i: usize| column(dialect, "s", &format!("c{i}"));
    w.text("SELECT ");
    if let Some((side, read)) = &shape.list {
        let mut outside: Vec<String> = (0..shape.items.len()).map(carried).collect();
        outside.push(column(dialect, &side.alias, read));
        outside.push(column(dialect, &side.alias, &side.on.0));
        w.text(&outside.join(", "));
        w.text(" FROM (SELECT ");
    }
    if let (true, None, Some(take)) = (server, &shape.skip, &shape.take) {
        w.text("TOP(");
        w.out.push(Piece::Value(take.clone()));
        w.text(") ");
    }
    for (i, item) in shape.items.iter().enumerate() {
        if i > 0 {
            w.text(", ");
        }
        match item {
            Item::Column(alias, name) => w.text(&column(dialect, alias, name)),
            Item::Count(rows) => {
                w.text("(SELECT ");
                w.text(match dialect {
                    Dialect::Postgres => "count(*)::int",
                    _ => "COUNT(*)",
                });
                w.rows(rows);
                w.text(")");
            }
            Item::Exists(rows) => {
                if server {
                    w.text("CASE WHEN ");
                    w.cond(rows, false);
                    w.text(" THEN CAST(1 AS bit) ELSE CAST(0 AS bit) END");
                } else {
                    w.cond(rows, false);
                }
            }
        }
        if shape.list.is_some() {
            w.text(&format!(" AS {}", q(&format!("c{i}"))));
        }
    }
    from(&mut w, shape);
    for side in &shape.joins {
        w.text(&format!(
            " LEFT JOIN {} AS {} ON {} = {}",
            side.from,
            q(&side.alias),
            column(dialect, &side.on.1, &side.on.2),
            column(dialect, &side.alias, &side.on.0),
        ));
    }
    filtered(&mut w, shape);
    let limited = shape.skip.is_some() || shape.take.is_some();
    // Below a join the order is only kept where rows are cut off by it.
    if shape.list.is_none() || limited {
        for (i, (name, descending)) in shape.order.iter().enumerate() {
            w.text(if i == 0 { " ORDER BY " } else { ", " });
            w.text(&column(dialect, &shape.alias, name));
            if *descending {
                w.text(" DESC");
            }
        }
    }
    if server {
        if let Some(skip) = &shape.skip {
            w.text(" OFFSET ");
            w.out.push(Piece::Value(skip.clone()));
            w.text(" ROWS");
            if let Some(take) = &shape.take {
                w.text(" FETCH NEXT ");
                w.out.push(Piece::Value(take.clone()));
                w.text(" ROWS ONLY");
            }
        }
    } else {
        if let Some(take) = &shape.take {
            w.text(" LIMIT ");
            w.out.push(Piece::Value(take.clone()));
        } else if shape.skip.is_some() && dialect == Dialect::Sqlite {
            w.text(" LIMIT -1");
        }
        if let Some(skip) = &shape.skip {
            w.text(" OFFSET ");
            w.out.push(Piece::Value(skip.clone()));
        }
    }
    if let Some((side, _)) = &shape.list {
        w.text(&format!(
            ") AS {} LEFT JOIN {} AS {} ON {} = {}",
            q("s"),
            side.from,
            q(&side.alias),
            column(dialect, "s", &side.on.2),
            column(dialect, &side.alias, &side.on.0),
        ));
        for (n, (i, descending)) in shape.sort.iter().enumerate() {
            w.text(if n == 0 { " ORDER BY " } else { ", " });
            w.text(&carried(*i));
            if *descending {
                w.text(" DESC");
            }
        }
    }
    w.out
}
