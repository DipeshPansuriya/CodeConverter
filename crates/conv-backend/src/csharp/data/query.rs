//! Read queries (row 2905): what the rules need of the data model, and the one
//! SQL text of a query for the project's database, as EF Core writes it.
//!
//! Nothing here reads C#: the rules hand in what they read, and get SQL only
//! where the meaning is certain. Values are never part of the text.

use serde::{Deserialize, Serialize};

use super::{DataModel, Dialect, OnDelete};

/// The setting that holds [`Facts`].
pub(crate) const MODEL: &str = "data_model";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Field {
    pub property: String,
    pub column: String,
    pub nullable: bool,
    pub cs: String,
    /// `varchar` rather than `nvarchar` on SQL Server.
    pub varchar: bool,
    /// Why a value of this column is not read or compared yet.
    pub refused: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Table {
    pub context: String,
    pub class: String,
    pub schema: Option<String>,
    pub name: String,
    pub fields: Vec<Field>,
    /// Why no query of this entity is written.
    pub refused: Option<String>,
    /// Column names of the primary key.
    pub key: Vec<String>,
    pub links: Vec<Link>,
    /// The foreign keys this table holds.
    #[serde(default)]
    pub parents: Vec<Parent>,
    /// Columns of a unique index or alternate key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unique: Vec<String>,
    /// Columns of an alternate key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternate: Vec<String>,
}

/// A foreign key, as the tracker needs it when a row is removed.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Parent {
    /// The class of the row pointed to.
    pub class: String,
    pub columns: Vec<String>,
    /// EF deletes a loaded row of this table with the row it points to.
    pub cascade: bool,
}

/// A navigation property: how its rows are found.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Link {
    pub property: String,
    pub class: String,
    pub many: bool,
    /// The foreign key cannot be null (EF joins `INNER` to the one row).
    pub required: bool,
    /// Column here and column there.
    pub on: Vec<(String, String)>,
    /// The navigation back, which EF also fills.
    pub inverse: Option<String>,
}

/// Where the old app takes a connection string from, in the order it asks.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Address {
    /// Configuration keys, `ConnectionStrings:Name` or any other.
    pub keys: Vec<String>,
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Facts {
    pub dialect: String,
    pub tables: Vec<Table>,
    pub address: Option<Address>,
    /// Why no statement at all is written for this project.
    pub refused: Option<String>,
    /// The source changes how Mapperly maps everywhere.
    #[serde(default)]
    pub mapper_options: bool,
    /// The project's query chains that are read in place.
    #[serde(default)]
    pub chains: Vec<Chain>,
    /// The project's methods that change the objects of a list given to them.
    #[serde(default)]
    pub changers: Vec<Changer>,
    #[serde(default)]
    pub writes: Vec<super::writes::Writes>,
    /// Some function of the project saves, so EF may store a change that
    /// another one made.
    #[serde(default)]
    pub saves: bool,
    /// Services whose calls cannot reach a context (`writes::apart`).
    #[serde(default)]
    pub apart: Vec<String>,
    /// Services that only read through a context (`data/reader.rs`).
    #[serde(default)]
    pub readers: Vec<super::reader::Reader>,
    /// `[Mapper]` classes that hold nothing.
    #[serde(default)]
    pub mappers: Vec<String>,
    /// The project's extension methods (`data/extensions.rs`).
    #[serde(default)]
    pub extensions: Vec<super::extensions::Extension>,
    /// Properties that only return what their class keeps (`data/layers.rs`).
    #[serde(default)]
    pub held: Vec<super::layers::Held>,
    /// Methods that only give a query of their context (`data/layers.rs`).
    #[serde(default)]
    pub given: Vec<super::layers::Given>,
    /// (interface, context) it can stand for (`data/layers.rs`).
    #[serde(default)]
    pub faces: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Changer {
    pub class: String,
    pub name: String,
    pub element: String,
    /// Parameters after the list.
    pub values: usize,
}

/// An extension method that only adds known steps to a query.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Chain {
    pub name: String,
    pub element: String,
    /// Written for `DbSet<T>`: it can only be the first step.
    pub set_only: bool,
    /// (operator, the member its `x => x.Member` names)
    pub steps: Vec<(String, Option<String>)>,
}

impl Facts {
    pub fn of(model: &DataModel, address: Result<Address, String>) -> Option<Self> {
        let dialect = model.database()?;
        let mut tables: Vec<Table> = model.entities.iter().map(|e| table(dialect, e)).collect();
        links(model, &mut tables);
        let (address, refused) = match address {
            Ok(address) => (Some(address), None),
            Err(why) => (None, Some(why)),
        };
        Some(Facts {
            dialect: dialect.key().to_owned(),
            tables,
            address,
            refused,
            mapper_options: false,
            chains: Vec::new(),
            changers: Vec::new(),
            writes: Vec::new(),
            saves: false,
            apart: Vec::new(),
            readers: Vec::new(),
            mappers: Vec::new(),
            extensions: Vec::new(),
            held: Vec::new(),
            given: Vec::new(),
            faces: Vec::new(),
        })
    }

    pub fn dialect(&self) -> Dialect {
        match self.dialect.as_str() {
            "postgres" => Dialect::Postgres,
            "sqlserver" => Dialect::SqlServer,
            _ => Dialect::Sqlite,
        }
    }

    pub fn is_context(&self, class: &str) -> bool {
        self.tables.iter().any(|t| t.context == class)
    }

    /// The one table of an entity class.
    pub fn table(&self, class: &str) -> Result<&Table, String> {
        let mut found = self.tables.iter().filter(|t| t.class == class);
        let first = found
            .next()
            .ok_or_else(|| format!("`{class}` is not a table of the data model"))?;
        if found.any(|other| other != first) {
            return Err(format!("`{class}` is mapped in two ways"));
        }
        match first.refused.as_ref().or(self.refused.as_ref()) {
            Some(why) => Err(why.clone()),
            None => Ok(first),
        }
    }
}

fn table(dialect: Dialect, entity: &super::Entity) -> Table {
    let refused = if !entity.certain() {
        Some(format!("`{}` is not certain", entity.class))
    } else if !entity.filters.is_empty() {
        Some(format!("`{}` has a global filter", entity.class))
    } else {
        None
    };
    let fields = entity
        .columns
        .iter()
        .map(|c| {
            let why = if c.stored_as.is_some() {
                Some("a converted or enum value")
            } else if c.property.contains('.') {
                Some("an owned type")
            } else if !matches!(
                c.cs.as_str(),
                "int"
                    | "long"
                    | "bool"
                    | "string"
                    | "double"
                    | "decimal"
                    | "Guid"
                    | "DateTime"
                    | "byte[]"
            ) {
                Some("a type with no reader")
            } else if c.cs == "DateTime" && dialect != Dialect::Postgres && c.converter.is_none() {
                // EF gives the kind Unspecified, written in JSON without `Z`.
                Some("a DateTime with no kind")
            } else {
                None
            };
            Field {
                property: c.property.clone(),
                column: c.name.clone(),
                nullable: c.nullable,
                cs: c.cs.clone(),
                varchar: c.cs == "string" && !c.unicode,
                refused: why.map(|w| format!("`{}` is {w}", c.property)),
            }
        })
        .collect();
    Table {
        context: entity.context.clone(),
        class: entity.class.clone(),
        schema: entity.schema.clone(),
        name: entity.table.clone(),
        fields,
        refused,
        key: entity.key.clone(),
        links: Vec::new(),
        parents: Vec::new(),
        unique: entity.unique.concat(),
        alternate: entity.alternate.concat(),
    }
}

/// Both ends of every foreign key.
fn links(model: &DataModel, tables: &mut [Table]) {
    for (at, entity) in model.entities.iter().enumerate() {
        for foreign in &entity.foreign {
            let Some(other) = model
                .entities
                .iter()
                .position(|e| e.context == entity.context && e.class == foreign.principal)
            else {
                continue;
            };
            let principal = &model.entities[other];
            tables[at].parents.push(Parent {
                class: principal.class.clone(),
                columns: foreign.columns.clone(),
                cascade: foreign.on_delete == OnDelete::Cascade,
            });
            if principal.key.len() != foreign.columns.len() {
                continue;
            }
            let on = || {
                foreign
                    .columns
                    .iter()
                    .cloned()
                    .zip(principal.key.iter().cloned())
            };
            let required = foreign.columns.iter().all(|name| {
                entity
                    .columns
                    .iter()
                    .any(|c| &c.name == name && !c.nullable)
            });
            if let Some(property) = &foreign.reference {
                tables[at].links.push(Link {
                    property: property.clone(),
                    class: principal.class.clone(),
                    many: false,
                    required,
                    on: on().collect(),
                    inverse: foreign.inverse.clone(),
                });
            }
            // The principal end of a one-to-one is not written.
            if let Some(property) = foreign.inverse.as_ref().filter(|_| !foreign.one_to_one) {
                tables[other].links.push(Link {
                    property: property.clone(),
                    class: entity.class.clone(),
                    many: true,
                    required: false,
                    on: on().map(|(there, here)| (here, there)).collect(),
                    inverse: foreign.reference.clone(),
                });
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compare {
    Equal,
    Unequal,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Compare {
    fn sql(self) -> &'static str {
        match self {
            Compare::Equal => "=",
            Compare::Unequal => "<>",
            Compare::Less => "<",
            Compare::LessOrEqual => "<=",
            Compare::Greater => ">",
            Compare::GreaterOrEqual => ">=",
        }
    }

    /// `!(a op b)`, only for the two where C# and SQL agree on it.
    pub fn not(self) -> Option<Self> {
        match self {
            Compare::Equal => Some(Compare::Unequal),
            Compare::Unequal => Some(Compare::Equal),
            _ => None,
        }
    }

    /// `value op column` as `column op value`.
    pub fn turned(self) -> Self {
        match self {
            Compare::Less => Compare::Greater,
            Compare::LessOrEqual => Compare::GreaterOrEqual,
            Compare::Greater => Compare::Less,
            Compare::GreaterOrEqual => Compare::LessOrEqual,
            same => same,
        }
    }
}

/// One condition of `Where`. `V` names a value of the body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cond<V> {
    And(Box<Cond<V>>, Box<Cond<V>>),
    Or(Box<Cond<V>>, Box<Cond<V>>),
    /// A required `bool` column, or its opposite.
    Flag(String, bool),
    Null(String, bool),
    /// A `bool` of the body alone, as `!id.HasValue`: EF sends it as a value.
    Bound(V),
    /// The column is one of a list, bound as one JSON text so that no engine's
    /// parameter limit is met. `cast` is what PostgreSQL reads each element as.
    In {
        column: String,
        value: V,
        cast: &'static str,
    },
    With {
        column: String,
        nullable: bool,
        op: Compare,
        value: V,
        /// The value may be null when the query runs.
        optional: bool,
    },
    /// Rows of another table, joined to an outer alias: `(column there, alias,
    /// column)`. With `column`, one of theirs also equals a value.
    Exists {
        not: bool,
        from: String,
        alias: String,
        on: Vec<(String, String, String)>,
        wheres: Vec<Cond<V>>,
        column: Option<(String, V, bool)>,
    },
    /// A column equals one of the single row another row points to.
    Same {
        column: String,
        select: String,
        from: String,
        alias: String,
        on: Vec<(String, String, String)>,
    },
}

/// A part of the text: fixed, or decided by whether a value is null.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Piece<V> {
    Text(String),
    /// A parameter.
    Value(V),
    /// What stands in place of a comparison: `.1` when the value is null,
    /// `.2` with the parameter when it is not.
    Optional(V, String, Vec<Piece<V>>),
    /// A part of `WHERE` that stands only where its step was taken.
    When(String, Vec<Piece<V>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Terminal {
    List,
    Any,
    Count,
    First,
    FirstOrDefault,
    Single,
    SingleOrDefault,
}

#[derive(Debug, Clone)]
pub(crate) struct Select<V> {
    pub wheres: Vec<Cond<V>>,
    /// Column and whether it is descending.
    pub order: Vec<(String, bool)>,
    pub skip: Option<V>,
    pub take: Option<V>,
    /// The columns read, in order.
    pub columns: Vec<String>,
    pub terminal: Terminal,
}

/// One `Include` or `ThenInclude`.
#[derive(Debug, Clone)]
pub(crate) struct Join {
    pub link: Link,
    pub table: Table,
    /// The columns read, in order.
    pub columns: Vec<String>,
    /// `ThenInclude` of a single row below this one.
    pub then: Vec<Join>,
}

pub(super) struct Writer<V> {
    pub dialect: Dialect,
    alias: String,
    pub out: Vec<Piece<V>>,
}

impl<V: Clone> Writer<V> {
    pub fn new(dialect: Dialect, alias: &str) -> Self {
        Writer {
            dialect,
            alias: alias.to_owned(),
            out: Vec::new(),
        }
    }

    /// `FROM .. WHERE ..` of the rows of a [`Cond::Exists`].
    pub fn rows(&mut self, cond: &Cond<V>) {
        let Cond::Exists {
            from,
            alias,
            on,
            wheres,
            column,
            ..
        } = cond
        else {
            return;
        };
        self.joined_rows(from, alias, on);
        let outer = std::mem::replace(&mut self.alias, alias.clone());
        let mut first = on.is_empty();
        for inner in wheres {
            self.text(if first { " WHERE " } else { " AND " });
            first = false;
            self.cond(inner, true);
        }
        if let Some((name, value, optional)) = column {
            self.text(if first { " WHERE " } else { " AND " });
            self.cond(
                &Cond::With {
                    column: name.clone(),
                    nullable: false,
                    op: Compare::Equal,
                    value: value.clone(),
                    optional: *optional,
                },
                true,
            );
        }
        self.alias = outer;
    }

    fn joined_rows(&mut self, from: &str, alias: &str, on: &[(String, String, String)]) {
        let there = self.name(alias);
        self.text(&format!(" FROM {from} AS {there}"));
        for (i, (column, outer, name)) in on.iter().enumerate() {
            let text = format!(
                "{}{there}.{} = {}.{}",
                if i == 0 { " WHERE " } else { " AND " },
                self.name(column),
                self.name(outer),
                self.name(name)
            );
            self.text(&text);
        }
    }

    pub fn text(&mut self, text: &str) {
        match self.out.last_mut() {
            Some(Piece::Text(last)) => last.push_str(text),
            _ => self.out.push(Piece::Text(text.to_owned())),
        }
    }

    fn name(&self, name: &str) -> String {
        quoted(self.dialect, name)
    }

    fn column(&self, column: &str) -> String {
        format!("{}.{}", self.name(&self.alias), self.name(column))
    }

    pub fn cond(&mut self, cond: &Cond<V>, inside_and: bool) {
        match cond {
            Cond::Exists {
                column: Some((name, value, true)),
                not,
                from,
                alias,
                on,
                wheres,
            } => {
                // With a null value: no such row has the column set.
                let mut absent = Writer::<V>::new(self.dialect, &self.alias);
                absent.text("NOT EXISTS (SELECT 1");
                absent.joined_rows(from, alias, on);
                let text = format!(
                    "{}{}.{} IS NOT NULL)",
                    if on.is_empty() { " WHERE " } else { " AND " },
                    self.name(alias),
                    self.name(name)
                );
                absent.text(&text);
                let absent = match absent.out.pop() {
                    Some(Piece::Text(text)) => text,
                    _ => String::new(),
                };
                let mut present = Writer::new(self.dialect, &self.alias);
                present.text(if *not {
                    "NOT EXISTS (SELECT 1"
                } else {
                    "EXISTS (SELECT 1"
                });
                present.rows(&Cond::Exists {
                    not: *not,
                    from: from.clone(),
                    alias: alias.clone(),
                    on: on.clone(),
                    wheres: wheres.clone(),
                    column: Some((name.clone(), value.clone(), false)),
                });
                present.text(")");
                self.out
                    .push(Piece::Optional(value.clone(), absent, present.out));
            }
            Cond::Exists { not, .. } => {
                self.text(if *not {
                    "NOT EXISTS (SELECT 1"
                } else {
                    "EXISTS (SELECT 1"
                });
                self.rows(cond);
                self.text(")");
            }
            Cond::Same {
                column,
                select,
                from,
                alias,
                on,
            } => {
                let text = format!(
                    "{} = (SELECT {}.{}",
                    self.column(column),
                    self.name(alias),
                    self.name(select)
                );
                self.text(&text);
                self.joined_rows(from, alias, on);
                self.text(")");
            }
            Cond::And(a, b) => {
                self.cond(a, true);
                self.text(" AND ");
                self.cond(b, true);
            }
            Cond::Or(a, b) => {
                if inside_and {
                    self.text("(");
                }
                self.cond(a, false);
                self.text(" OR ");
                self.cond(b, false);
                if inside_and {
                    self.text(")");
                }
            }
            Cond::Flag(column, wanted) => {
                let column = self.column(column);
                let text = match (self.dialect, wanted) {
                    (Dialect::SqlServer, true) => format!("{column} = CAST(1 AS bit)"),
                    (Dialect::SqlServer, false) => format!("{column} = CAST(0 AS bit)"),
                    (_, true) => column,
                    (_, false) => format!("NOT ({column})"),
                };
                self.text(&text);
            }
            Cond::In {
                column,
                value,
                cast,
            } => {
                let column = self.column(column);
                let (before, after) = match self.dialect {
                    Dialect::Postgres => (
                        "SELECT jsonb_array_elements_text(".to_owned(),
                        format!("::jsonb){cast}"),
                    ),
                    // Every value of the JSON text in the column's own kind, however many
                    // there are; `cast` is that type.
                    Dialect::SqlServer => (
                        "SELECT [value] FROM OPENJSON(".to_owned(),
                        format!(") WITH ([value] {cast} '$')"),
                    ),
                    _ => (
                        "SELECT \"value\" FROM json_each(".to_owned(),
                        ")".to_owned(),
                    ),
                };
                self.text(&format!("{column} IN ({before}"));
                self.out.push(Piece::Value(value.clone()));
                self.text(&format!("{after})"));
            }
            Cond::Bound(value) => {
                // SQL Server has no condition that is a value alone.
                self.out.push(Piece::Value(value.clone()));
                if self.dialect == Dialect::SqlServer {
                    self.text(" = 1");
                }
            }
            Cond::Null(column, null) => {
                let not = if *null { "" } else { "NOT " };
                let text = format!("{} IS {not}NULL", self.column(column));
                self.text(&text);
            }
            Cond::With {
                column,
                nullable,
                op,
                value,
                optional,
            } => {
                let column = self.column(column);
                // C#: `null != x` is true; SQL says unknown.
                let or_null = *nullable && *op == Compare::Unequal;
                let open = if or_null { "(" } else { "" };
                let close = if or_null {
                    format!(" OR {column} IS NULL)")
                } else {
                    String::new()
                };
                let present = vec![
                    Piece::Text(format!("{open}{column} {} ", op.sql())),
                    Piece::Value(value.clone()),
                    Piece::Text(close),
                ];
                if !optional {
                    for piece in present {
                        match piece {
                            Piece::Text(t) => self.text(&t),
                            other => self.out.push(other),
                        }
                    }
                    return;
                }
                // With a null value: `== null` is `IS NULL`, `!= null` is
                // `IS NOT NULL`, and any other comparison is false.
                let absent = match op {
                    Compare::Equal => format!("{column} IS NULL"),
                    Compare::Unequal => format!("{column} IS NOT NULL"),
                    _ => "1 = 0".to_owned(),
                };
                self.out
                    .push(Piece::Optional(value.clone(), absent, present));
            }
        }
    }

    fn wheres(&mut self, wheres: &[Cond<V>]) {
        for (i, cond) in wheres.iter().enumerate() {
            self.text(if i == 0 { " WHERE " } else { " AND " });
            self.cond(cond, wheres.len() > 1);
        }
    }
}

pub(crate) fn quoted(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::SqlServer => format!("[{}]", name.replace(']', "]]")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// Whether the column can stand in `ORDER BY` or a comparison and mean what it
/// means to EF.
pub(crate) fn comparable(dialect: Dialect, cs: &str, ordering: bool) -> bool {
    match cs {
        "int" | "long" | "string" | "bool" | "Guid" => true,
        "DateTime" => ordering,
        // SQLite keeps a decimal as text: EF orders it with a collation of its own.
        "decimal" | "double" => ordering && dialect != Dialect::Sqlite,
        _ => false,
    }
}

pub(crate) fn from_table(dialect: Dialect, table: &Table) -> String {
    let schema = table
        .schema
        .as_ref()
        .filter(|_| dialect != Dialect::Sqlite)
        .map(|s| format!("{}.", quoted(dialect, s)))
        .unwrap_or_default();
    format!("{schema}{}", quoted(dialect, &table.name))
}

/// The query with its `Include`s as EF writes it: one statement, the lists
/// joined, the root limited first when there is a list. Columns come in the
/// order: root, each single row, then each list followed by its single rows.
pub(crate) fn joined<V: Clone>(
    dialect: Dialect,
    table: &Table,
    query: &Select<V>,
    joins: &[Join],
) -> Vec<Piece<V>> {
    let q = |name: &str| quoted(dialect, name);
    let column = |alias: &str, name: &str| format!("{}.{}", q(alias), q(name));
    let server = dialect == Dialect::SqlServer;
    let limit = match query.terminal {
        Terminal::First | Terminal::FirstOrDefault => Some("1"),
        Terminal::Single | Terminal::SingleOrDefault => Some("2"),
        _ => None,
    };
    let many = joins.iter().any(|j| j.link.many);
    let inside = many && (limit.is_some() || query.skip.is_some() || query.take.is_some());

    // Every column that is read, as (alias, name), and the joins after `FROM`.
    let mut listed: Vec<(String, String)> = Vec::new();
    let mut identifiers: Vec<(String, String)> = Vec::new();
    let mut near = String::new();
    let mut far = String::new();
    let root = "r".to_owned();
    listed.extend(query.columns.iter().map(|c| (root.clone(), c.clone())));
    identifiers.extend(table.key.iter().map(|c| (root.clone(), c.clone())));
    let mut next = 0;
    let mut add = |out: &mut String, from: &str, join: &Join, inner: bool| -> String {
        next += 1;
        let alias = format!("j{next}");
        let on = join
            .link
            .on
            .iter()
            .map(|(here, there)| format!("{} = {}", column(from, here), column(&alias, there)))
            .collect::<Vec<_>>()
            .join(" AND ");
        out.push_str(&format!(
            " {} JOIN {} AS {} ON {on}",
            if inner { "INNER" } else { "LEFT" },
            from_table(dialect, &join.table),
            q(&alias)
        ));
        alias
    };
    for join in joins.iter().filter(|j| !j.link.many) {
        let alias = add(&mut near, &root, join, join.link.required);
        listed.extend(join.columns.iter().map(|c| (alias.clone(), c.clone())));
        identifiers.extend(join.table.key.iter().map(|c| (alias.clone(), c.clone())));
    }
    let near_columns = listed.len();
    for join in joins.iter().filter(|j| j.link.many) {
        let alias = add(&mut far, &root, join, false);
        listed.extend(join.columns.iter().map(|c| (alias.clone(), c.clone())));
        identifiers.extend(join.table.key.iter().map(|c| (alias.clone(), c.clone())));
        for below in &join.then {
            // A row whose required row is missing is left out by the reader.
            let under = add(&mut far, &alias, below, false);
            listed.extend(below.columns.iter().map(|c| (under.clone(), c.clone())));
            identifiers.extend(below.table.key.iter().map(|c| (under.clone(), c.clone())));
        }
    }
    identifiers.pop();
    if !many {
        identifiers.clear();
    }

    let mut w: Writer<V> = Writer {
        dialect,
        alias: root.clone(),
        out: Vec::new(),
    };
    // Where a column of the root or its single rows is found outside.
    let outer = |at: &(String, String)| -> String {
        match listed[..near_columns].iter().position(|c| c == at) {
            Some(i) if inside => column("s", &format!("c{i}")),
            _ => column(&at.0, &at.1),
        }
    };
    let mut order: Vec<(String, bool)> = Vec::new();
    let user: Vec<((String, String), bool)> = query
        .order
        .iter()
        .map(|(name, descending)| ((root.clone(), name.clone()), *descending))
        .collect();
    // A column of the order that is not read is carried out of the subquery.
    let mut carried: Vec<(String, String)> = listed[..near_columns].to_vec();
    for (at, descending) in &user {
        if !carried.contains(at) {
            carried.push(at.clone());
        }
        let i = carried.iter().position(|c| c == at).unwrap_or(0);
        let text = if inside {
            column("s", &format!("c{i}"))
        } else {
            column(&at.0, &at.1)
        };
        order.push((text, *descending));
    }
    for at in &identifiers {
        if !user.iter().any(|(u, _)| u == at) {
            order.push((outer(at), false));
        }
    }

    let limits = |w: &mut Writer<V>, sorted: bool| {
        if server {
            if let Some(skip) = &query.skip {
                // SQL Server takes no `OFFSET` without an order: EF's own.
                if !sorted {
                    w.text(" ORDER BY (SELECT 1)");
                }
                w.text(" OFFSET ");
                w.out.push(Piece::Value(skip.clone()));
                w.text(" ROWS");
                if let Some(take) = &query.take {
                    w.text(" FETCH NEXT ");
                    w.out.push(Piece::Value(take.clone()));
                    w.text(" ROWS ONLY");
                }
            }
            return;
        }
        if let Some(n) = limit {
            w.text(&format!(" LIMIT {n}"));
        } else if let Some(take) = &query.take {
            w.text(" LIMIT ");
            w.out.push(Piece::Value(take.clone()));
        } else if query.skip.is_some() && dialect == Dialect::Sqlite {
            w.text(" LIMIT -1");
        }
        if let Some(skip) = &query.skip {
            w.text(" OFFSET ");
            w.out.push(Piece::Value(skip.clone()));
        }
    };
    let top = |w: &mut Writer<V>| {
        if server && query.skip.is_none() {
            if let Some(n) = limit {
                w.text(&format!("TOP({n}) "));
            } else if let Some(take) = &query.take {
                w.text("TOP(");
                w.out.push(Piece::Value(take.clone()));
                w.text(") ");
            }
        }
    };
    let sorted = |w: &mut Writer<V>, order: &[(String, bool)]| {
        for (i, (text, descending)) in order.iter().enumerate() {
            w.text(if i == 0 { " ORDER BY " } else { ", " });
            w.text(text);
            if *descending {
                w.text(" DESC");
            }
        }
    };
    let root_from = format!(" FROM {} AS {}", from_table(dialect, table), q(&root));

    w.text("SELECT ");
    if inside {
        let outside: Vec<String> = (0..near_columns)
            .map(|i| column("s", &format!("c{i}")))
            .chain(listed[near_columns..].iter().map(|c| column(&c.0, &c.1)))
            .collect();
        w.text(&outside.join(", "));
        w.text(" FROM (SELECT ");
        top(&mut w);
        let selected: Vec<String> = carried
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{} AS {}", column(&c.0, &c.1), q(&format!("c{i}"))))
            .collect();
        w.text(&selected.join(", "));
        w.text(&root_from);
        w.text(&near);
        w.wheres(&query.wheres);
        let inner: Vec<(String, bool)> = user
            .iter()
            .map(|(at, d)| (column(&at.0, &at.1), *d))
            .collect();
        sorted(&mut w, &inner);
        limits(&mut w, !inner.is_empty());
        w.text(&format!(") AS {}", q("s")));
        // The lists hang on columns of the subquery.
        let mut far = far.clone();
        for (i, (alias, name)) in carried.iter().enumerate() {
            if *alias == root {
                far = far.replace(
                    &format!("{} = ", column(alias, name)),
                    &format!("{} = ", column("s", &format!("c{i}"))),
                );
            }
        }
        w.text(&far);
        sorted(&mut w, &order);
    } else {
        top(&mut w);
        let all: Vec<String> = listed.iter().map(|c| column(&c.0, &c.1)).collect();
        w.text(&all.join(", "));
        w.text(&root_from);
        w.text(&near);
        w.text(&far);
        w.wheres(&query.wheres);
        sorted(&mut w, &order);
        limits(&mut w, !order.is_empty());
    }
    w.out
}

/// The text of the query for one database.
pub(crate) fn sql<V: Clone>(dialect: Dialect, table: &Table, query: &Select<V>) -> Vec<Piece<V>> {
    let alias: String = table
        .name
        .chars()
        .next()
        .map_or_else(|| "t".to_owned(), |c| c.to_lowercase().collect());
    let mut w: Writer<V> = Writer {
        dialect,
        alias,
        out: Vec::new(),
    };
    let from = {
        let schema = table
            .schema
            .as_ref()
            .filter(|_| dialect != Dialect::Sqlite)
            .map(|s| format!("{}.", w.name(s)))
            .unwrap_or_default();
        format!(
            " FROM {schema}{} AS {}",
            w.name(&table.name),
            w.name(&w.alias)
        )
    };
    let listed = query
        .columns
        .iter()
        .map(|c| w.column(c))
        .collect::<Vec<_>>()
        .join(", ");
    match query.terminal {
        Terminal::Any => {
            let server = dialect == Dialect::SqlServer;
            w.text(if server {
                "SELECT CASE WHEN EXISTS (SELECT 1"
            } else {
                "SELECT EXISTS (SELECT 1"
            });
            w.text(&from);
            w.wheres(&query.wheres);
            w.text(if server {
                ") THEN CAST(1 AS bit) ELSE CAST(0 AS bit) END"
            } else {
                ")"
            });
            return w.out;
        }
        Terminal::Count => {
            // `COUNT(*)` is `int` on SQL Server, `bigint` on PostgreSQL.
            w.text(match dialect {
                Dialect::Postgres => "SELECT count(*)::int",
                _ => "SELECT COUNT(*)",
            });
            w.text(&from);
            w.wheres(&query.wheres);
            return w.out;
        }
        _ => {}
    }
    let limit = match query.terminal {
        Terminal::First | Terminal::FirstOrDefault => Some("1"),
        Terminal::Single | Terminal::SingleOrDefault => Some("2"),
        _ => None,
    };
    w.text("SELECT ");
    let server = dialect == Dialect::SqlServer;
    if server {
        if let Some(n) = limit.filter(|_| query.skip.is_none()) {
            w.text(&format!("TOP({n}) "));
        } else if let (Some(take), None) = (&query.take, &query.skip) {
            w.text("TOP(");
            w.out.push(Piece::Value(take.clone()));
            w.text(") ");
        }
    }
    w.text(&listed);
    w.text(&from);
    w.wheres(&query.wheres);
    for (i, (column, descending)) in query.order.iter().enumerate() {
        w.text(if i == 0 { " ORDER BY " } else { ", " });
        let column = w.column(column);
        w.text(&column);
        if *descending {
            w.text(" DESC");
        }
    }
    if server {
        if let Some(skip) = &query.skip {
            w.text(" OFFSET ");
            w.out.push(Piece::Value(skip.clone()));
            w.text(" ROWS");
            if let Some(take) = &query.take {
                w.text(" FETCH NEXT ");
                w.out.push(Piece::Value(take.clone()));
                w.text(" ROWS ONLY");
            }
        }
        return w.out;
    }
    if let Some(n) = limit {
        w.text(&format!(" LIMIT {n}"));
    } else if let Some(take) = &query.take {
        w.text(" LIMIT ");
        w.out.push(Piece::Value(take.clone()));
    } else if query.skip.is_some() && dialect == Dialect::Sqlite {
        w.text(" LIMIT -1");
    }
    if let Some(skip) = &query.skip {
        w.text(" OFFSET ");
        w.out.push(Piece::Value(skip.clone()));
    }
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        Table {
            class: "Tag".into(),
            name: "Tags".into(),
            ..Table::default()
        }
    }

    fn query(wheres: Vec<Cond<&'static str>>, terminal: Terminal) -> Select<&'static str> {
        Select {
            wheres,
            order: vec![("TagId".into(), false)],
            skip: None,
            take: None,
            columns: vec!["TagId".into()],
            terminal,
        }
    }

    fn text(pieces: &[Piece<&str>]) -> String {
        pieces
            .iter()
            .map(|p| match p {
                Piece::Text(t) => t.clone(),
                Piece::Value(v) => format!("{{{v}}}"),
                Piece::Optional(v, absent, present) => {
                    format!("<{v}?{}|{absent}>", text(present))
                }
                Piece::When(taken, pieces) => format!("[{taken}:{}]", text(pieces)),
            })
            .collect()
    }

    fn with(op: Compare, nullable: bool, optional: bool) -> Cond<&'static str> {
        Cond::With {
            column: "Name".into(),
            nullable,
            op,
            value: "v",
            optional,
        }
    }

    #[test]
    fn the_ordered_list_is_efs_statement() {
        let sqlite = sql(Dialect::Sqlite, &table(), &query(vec![], Terminal::List));
        assert_eq!(
            text(&sqlite),
            "SELECT \"t\".\"TagId\" FROM \"Tags\" AS \"t\" ORDER BY \"t\".\"TagId\""
        );
        let server = sql(Dialect::SqlServer, &table(), &query(vec![], Terminal::List));
        assert_eq!(
            text(&server),
            "SELECT [t].[TagId] FROM [Tags] AS [t] ORDER BY [t].[TagId]"
        );
    }

    #[test]
    fn a_null_is_compared_as_csharp_compares_it() {
        let of = |cond| {
            text(&sql(
                Dialect::Postgres,
                &table(),
                &query(vec![cond], Terminal::Count),
            ))
        };
        assert!(
            of(with(Compare::Unequal, true, false))
                .ends_with("WHERE (\"t\".\"Name\" <> {v} OR \"t\".\"Name\" IS NULL)")
        );
        assert!(
            of(with(Compare::Equal, true, true))
                .ends_with("<v?\"t\".\"Name\" = {v}|\"t\".\"Name\" IS NULL>")
        );
        assert!(
            of(with(Compare::Unequal, false, true))
                .ends_with("<v?\"t\".\"Name\" <> {v}|\"t\".\"Name\" IS NOT NULL>")
        );
        assert!(of(with(Compare::Less, true, true)).contains("|1 = 0>"));
        assert_eq!(Compare::Less.not(), None);
    }

    #[test]
    fn an_or_beside_another_condition_keeps_its_brackets() {
        let or = Cond::Or(
            Box::new(Cond::Null("A".into(), true)),
            Box::new(Cond::Flag("B".into(), false)),
        );
        let both = query(vec![or, Cond::Null("C".into(), false)], Terminal::Any);
        assert_eq!(
            text(&sql(Dialect::Sqlite, &table(), &both)),
            "SELECT EXISTS (SELECT 1 FROM \"Tags\" AS \"t\" WHERE (\"t\".\"A\" IS NULL OR \
             NOT (\"t\".\"B\")) AND \"t\".\"C\" IS NOT NULL)"
        );
    }

    #[test]
    fn paging_and_one_row_are_limited_as_each_database_does_it() {
        let mut paged = query(vec![], Terminal::List);
        paged.skip = Some("s");
        assert!(text(&sql(Dialect::Sqlite, &table(), &paged)).ends_with("LIMIT -1 OFFSET {s}"));
        assert!(text(&sql(Dialect::Postgres, &table(), &paged)).ends_with("\"TagId\" OFFSET {s}"));
        let one = query(vec![], Terminal::SingleOrDefault);
        assert!(text(&sql(Dialect::Sqlite, &table(), &one)).ends_with("LIMIT 2"));
        assert!(text(&sql(Dialect::SqlServer, &table(), &one)).starts_with("SELECT TOP(2) "));
    }

    #[test]
    fn a_table_that_differs_between_contexts_or_is_refused_gives_no_query() {
        let mut facts = Facts {
            tables: vec![table()],
            ..Facts::default()
        };
        assert!(facts.table("Tag").is_ok());
        assert!(facts.table("Other").is_err());
        facts.tables.push(Table {
            name: "Other".into(),
            ..table()
        });
        assert!(facts.table("Tag").is_err());
        facts.tables.pop();
        facts.refused = Some("no address".into());
        assert_eq!(facts.table("Tag").err().as_deref(), Some("no address"));
        assert!(!comparable(Dialect::Sqlite, "decimal", true));
        assert!(!comparable(Dialect::Postgres, "DateTime", false));
    }

    fn joined_to(name: &str, many: bool, key: &[&str]) -> Join {
        Join {
            link: Link {
                property: name.into(),
                class: name.into(),
                many,
                on: vec![("Id".into(), "Owner".into())],
                ..Link::default()
            },
            table: Table {
                name: name.into(),
                key: key.iter().map(|k| (*k).to_owned()).collect(),
                ..Table::default()
            },
            columns: key.iter().map(|k| (*k).to_owned()).collect(),
            then: Vec::new(),
        }
    }

    #[test]
    fn included_rows_are_ordered_and_limited_as_ef_does_it() {
        let root = Table {
            name: "Posts".into(),
            key: vec!["Id".into()],
            ..Table::default()
        };
        let select = Select::<&str> {
            wheres: Vec::new(),
            order: Vec::new(),
            skip: None,
            take: None,
            columns: vec!["Id".into()],
            terminal: Terminal::FirstOrDefault,
        };
        let joins = [
            joined_to("Writers", false, &["WriterId"]),
            joined_to("Remarks", true, &["RemarkId"]),
            joined_to("Tags", true, &["Owner", "Tag"]),
        ];
        let text = text(&joined(Dialect::Sqlite, &root, &select, &joins));
        // Every key but the last column, and the root limited before the lists.
        assert!(
            text.ends_with(
                "ORDER BY \"s\".\"c0\", \"s\".\"c1\", \"j2\".\"RemarkId\", \"j3\".\"Owner\""
            ),
            "{text}"
        );
        assert!(
            text.contains("LIMIT 1) AS \"s\" LEFT JOIN \"Remarks\""),
            "{text}"
        );
    }
}
