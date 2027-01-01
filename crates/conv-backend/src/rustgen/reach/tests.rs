use conv_core::model::{OutputFile, Part, Reach, SymbolId};

use super::Calls;

pub(super) fn id(name: &str) -> SymbolId {
    SymbolId(format!("A.cs#{name}~1"))
}

/// A file: fixed text, or a function part under a source name.
pub(super) fn file(path: &str, parts: &[(Option<&str>, &str)]) -> OutputFile {
    OutputFile {
        path: path.into(),
        parts: parts
            .iter()
            .map(|(name, text)| match name {
                Some(name) => Part::function(id(name), *text, ""),
                None => Part::fixed(*text),
            })
            .collect(),
    }
}

const ERRORS: (&str, &[(Option<&str>, &str)]) = (
    "src/Errors/ApiException.rs",
    &[
        (None, "pub struct ApiException;\nimpl ApiException {\n"),
        (
            Some("ApiException.ApiException"),
            "    pub fn new(code: i32) -> AppError {\n        unimplemented!(\"BE-X007: x\")\n    }\n",
        ),
        (None, "}\n"),
    ],
);

fn errors() -> OutputFile {
    file(ERRORS.0, ERRORS.1)
}

#[test]
fn a_file_that_does_not_parse_cannot_be_told() {
    let caller = file(
        "src/a.rs",
        &[(Some("D.d"), "pub fn d() { crate::broken::e(); }\n")],
    );
    let broken = file("src/broken.rs", &[(Some("E.e"), "pub fn e( {\n")]);
    let found = reach(&[caller, broken], "D.d").expect("not clean");
    assert!(
        found
            .unknown
            .contains(&"`src/broken.rs` does not parse".into()),
        "{found:?}"
    );
}

fn reach(files: &[OutputFile], name: &str) -> Option<Reach> {
    Calls::of(files, &[]).function(&id(name))
}

fn path(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn a_constructor_called_through_an_import_is_followed_by_the_shortest_path() {
    let check = file(
        "src/Features/Check.rs",
        &[
            (
                None,
                "use crate::Errors::ApiException::ApiException;\npub struct V;\nimpl V {\n",
            ),
            (
                Some("V.Check"),
                "    pub fn Check(n: String) -> AppResult<()> {\n        if n.trim().is_empty() {\n            return Err(ApiException::new(400));\n        }\n        Ok(())\n    }\n",
            ),
            (
                Some("V.Twice"),
                "    pub fn Twice(n: String) -> AppResult<()> {\n        V::Check(n.clone())?;\n        Self::Check(n)\n    }\n",
            ),
            (
                Some("V.Fine"),
                "    pub fn Fine(n: String) -> usize {\n        n.len()\n    }\n",
            ),
            (None, "}\n"),
        ],
    );
    let files = [errors(), check];
    assert_eq!(
        reach(&files, "V.Check").unwrap().stops,
        [path(&["V.Check", "ApiException.ApiException"])]
    );
    assert_eq!(
        reach(&files, "V.Twice").unwrap().stops,
        [path(&["V.Twice", "V.Check", "ApiException.ApiException"])]
    );
    assert_eq!(reach(&files, "V.Fine"), None);
}

#[test]
fn fields_accessors_parameters_locals_traits_function_values_and_macros_are_followed() {
    let service = file(
        "src/S.rs",
        &[
            (
                None,
                "pub trait Store {\n    fn Load(&self) -> AppResult<i32>;\n}\npub struct Item;\npub struct Db;\nimpl Store for Db {\n",
            ),
            (
                Some("Db.Load"),
                "    fn Load(&self) -> AppResult<i32> {\n        unimplemented!(\"BE-X002: x\")\n    }\n",
            ),
            (None, "}\nimpl Item {\n"),
            (
                Some("Item.Price"),
                "    pub fn Price(&self) -> AppResult<i32> {\n        unimplemented!(\"BE-X007: x\")\n    }\n",
            ),
            (
                Some("Item.Map"),
                "    pub fn Map(v: i32) -> i32 {\n        todo!()\n    }\n",
            ),
            (
                None,
                "}\npub struct S {\n    store: Box<dyn Store>,\n    item: Item,\n}\nimpl S {\n    pub fn make() -> AppResult<Item> {\n        Ok(Item)\n    }\n",
            ),
            (
                Some("S.Trait"),
                "    fn Trait(&self) -> AppResult<i32> {\n        self.store.Load()\n    }\n",
            ),
            (
                Some("S.Field"),
                "    fn Field(&self) -> AppResult<i32> {\n        self.item.Price()\n    }\n",
            ),
            (
                Some("S.Param"),
                "    fn Param(items: Vec<Item>, one: &Item) -> AppResult<i32> {\n        one.Price()\n    }\n",
            ),
            (
                Some("S.Local"),
                "    fn Local() -> AppResult<i32> {\n        let made = S::make()?;\n        made.Price()\n    }\n",
            ),
            (
                Some("S.Value"),
                "    fn Value(v: Vec<i32>) -> Vec<i32> {\n        v.into_iter().map(Item::Map).collect()\n    }\n",
            ),
            (
                Some("S.Macro"),
                "    fn Macro(one: Item) -> String {\n        format!(\"{:?}\", one.Price())\n    }\n",
            ),
            (None, "}\n"),
        ],
    );
    let files = [service];
    for (name, stub) in [
        ("S.Trait", "Db.Load"),
        ("S.Field", "Item.Price"),
        ("S.Param", "Item.Price"),
        ("S.Local", "Item.Price"),
        ("S.Value", "Item.Map"),
        ("S.Macro", "Item.Price"),
    ] {
        let found = reach(&files, name).unwrap_or_default();
        assert_eq!(found.stops, [path(&[name, stub])], "{name}");
        assert!(found.unknown.is_empty(), "{name}: {found:?}");
    }
}

#[test]
fn a_call_that_cannot_be_resolved_is_unknown_only_where_a_stub_could_be_meant() {
    let files = [file(
        "src/S.rs",
        &[
            (None, "pub struct Item;\nimpl Item {\n"),
            (
                Some("Item.Price"),
                "    pub fn Price(&self) -> i32 {\n        unimplemented!(\"BE-X007: x\")\n    }\n",
            ),
            (
                Some("Item.Name"),
                "    pub fn Name(&self) -> i32 {\n        1\n    }\n",
            ),
            (None, "}\npub struct S;\nimpl S {\n"),
            (
                Some("S.Closure"),
                "    fn Closure(v: Vec<i32>) -> Vec<i32> {\n        v.iter().map(|x| x.Price()).collect()\n    }\n",
            ),
            (
                Some("S.Clean"),
                "    fn Clean(v: Vec<i32>) -> Vec<i32> {\n        v.iter().map(|x| x.Name()).collect()\n    }\n",
            ),
            (
                Some("S.Std"),
                "    fn Std(v: String) -> usize {\n        v.len()\n    }\n",
            ),
            (
                Some("S.Outer"),
                "    fn Outer(v: Vec<i32>) -> Vec<i32> {\n        S::Closure(v)\n    }\n",
            ),
            (None, "}\n"),
        ],
    )];
    for name in ["S.Closure", "S.Outer"] {
        let found = reach(&files, name).unwrap();
        assert!(found.stops.is_empty(), "{found:?}");
        assert_eq!(found.unknown, ["Price"], "{name}");
    }
    assert_eq!(reach(&files, "S.Clean"), None);
    assert_eq!(reach(&files, "S.Std"), None);
}

#[test]
fn cycles_end_and_a_file_of_the_user_is_not_judged() {
    let cycle = file(
        "src/C.rs",
        &[
            (Some("C.a"), "pub fn a() {\n    b()\n}\n"),
            (Some("C.b"), "pub fn b() {\n    a()\n}\n"),
        ],
    );
    assert_eq!(reach(&[cycle], "C.a"), None);
    let caller = file(
        "src/D.rs",
        &[(
            Some("D.d"),
            "pub fn d() {\n    crate::Errors::ApiException::ApiException::new(1);\n}\n",
        )],
    );
    let files = [errors(), caller];
    let kept = [ERRORS.0.to_owned()];
    let found = Calls::of(&files, &kept).function(&id("D.d")).unwrap();
    assert!(found.stops.is_empty());
    assert_eq!(found.unknown, ["ApiException.ApiException"]);
}

#[test]
fn a_function_that_writes_and_then_meets_a_stub_is_named_even_through_a_call() {
    let files = [file(
        "src/A.rs",
        &[
            (
                Some("A.reader"),
                "pub fn reader() { unimplemented!(\"BE-X001: x\") }\n",
            ),
            (
                Some("A.saver"),
                "pub async fn saver(c: &C) { c.save().await; }\n",
            ),
            (
                Some("A.after"),
                "pub async fn after(c: &C) { c.save().await; reader(); }\n",
            ),
            (
                Some("A.through"),
                "pub async fn through(c: &C) { saver(c).await; reader(); }\n",
            ),
            (Some("A.only_reads"), "pub fn only_reads() { reader(); }\n"),
            (
                Some("A.only_saves"),
                "pub async fn only_saves(c: &C) { saver(c).await; }\n",
            ),
        ],
    )];
    let found = Calls::of(&files, &[]).halfway(&files);
    assert_eq!(found, vec![id("A.after"), id("A.through")]);
}

/// Row 2983: `send_*` on the converter's own `Sender` is followed to the one
/// handler it was written for, also through a transaction's `Arc::get_mut`.
#[test]
fn a_send_is_followed_to_its_one_handler() {
    let controller = file(
        "src/c.rs",
        &[
            (
                None,
                "pub struct C {\n    pub mediator: crate::conv_runtime::Sender,\n}\nimpl C {\n",
            ),
            (
                Some("C.Post"),
                "    pub async fn Post(&self, m: i32) -> AppResult<()> { self.mediator.send_a(m).await }\n",
            ),
            (None, "}\n"),
        ],
    );
    let handler = |name: &str, body: &str| {
        file(
            &format!("src/{}.rs", name.to_lowercase()),
            &[
                (
                    None,
                    &format!(
                        "pub struct {name};\nimpl {name} {{\n    pub fn conv_make() -> AppResult<std::sync::Arc<Self>> {{ Ok(std::sync::Arc::new(Self)) }}\n"
                    ),
                ),
                (Some(&format!("{name}.Handle")), body),
                (None, "}\n"),
            ],
        )
    };
    let sent = file(
        "src/a.rs",
        &[(
            None,
            "impl crate::conv_runtime::Sender {\n    pub async fn send_a(&self, m: i32) -> AppResult<()> {\n        let mut conv_handler = crate::h::H::conv_make()?;\n        match std::sync::Arc::get_mut(&mut conv_handler).ok_or_else(|| AppError::internal(\"x\"))?.Handle(m).await {\n            Ok(r) => Ok(r),\n            Err(e) => Err(e),\n        }\n    }\n}\n",
        )],
    );
    let writes = "    pub async fn Handle(&mut self, m: i32) -> AppResult<()> {\n        self.db.execute(m).await?;\n        unimplemented!(\"BE-X007: x\")\n    }\n";
    let other = "    pub async fn Handle(&mut self, m: i32) -> AppResult<()> { unimplemented!(\"BE-X007: y\") }\n";
    let fine = "    pub async fn Handle(&mut self, m: i32) -> AppResult<()> { Ok(()) }\n";
    let with = |body: &str| {
        [
            controller.clone(),
            sent.clone(),
            handler("H", body),
            handler("K", other),
        ]
    };

    let files = with(writes);
    let found = reach(&files, "C.Post").unwrap();
    assert_eq!(
        found.stops,
        [path(&["C.Post", "Sender.send_a", "H.Handle"])]
    );
    assert_eq!(found.unknown, Vec::<String>::new());
    assert_eq!(
        Calls::of(&files, &[]).halfway(&files),
        [id("C.Post")],
        "the sender writes through the send and can stop"
    );
    // Another handler of the same method name is not reached.
    assert!(reach(&with(fine), "C.Post").is_none());
}

/// Row 2983: calling a closure of the same body adds nothing, its body is
/// read where it is written. A function kept in a value is still unknown.
#[test]
fn a_closure_of_the_same_body_is_not_an_unknown_call() {
    let with = |body: &str| {
        file(
            "src/a.rs",
            &[
                (None, "pub struct A;\nimpl A {\n"),
                (
                    Some("A.f"),
                    &format!("    fn f(g: fn()) -> AppResult<()> {{ {body} Ok(()) }}\n"),
                ),
                (None, "}\n"),
            ],
        )
    };
    let unknown = |body: &str| {
        let found = reach(&[errors(), with(body)], "A.f");
        found.map_or_else(Vec::new, |r| r.unknown)
    };
    assert!(unknown("let known = |n: i32| n; known(1); (|| 2)();").is_empty());
    assert_eq!(unknown("g();"), ["g"]);
    assert_eq!(unknown("let h = |n: i32| n; let h = g; h();"), ["h"]);
}

/// Row 2998: a closure's name is one only inside its block.
#[test]
fn a_closure_of_an_inner_block_does_not_hide_a_function_value() {
    let f = file(
        "src/a.rs",
        &[
            (None, "pub struct A;\nimpl A {\n"),
            (
                Some("A.f"),
                "    fn f(g: fn()) { { let g = || 1; g(); } g(); }\n",
            ),
            (None, "}\n"),
        ],
    );
    assert_eq!(reach(&[f], "A.f").unwrap().unknown, ["g"]);
}

/// Row 2998: the three answers of a route, behind a send: it answers, it
/// stops behind one branch of a repository call, or it cannot be told.
#[test]
fn a_mediator_and_a_repository_give_the_three_answers() {
    let sent = file(
        "src/a.rs",
        &[(
            None,
            "use crate::h::{Fine, Branch, Value};\nimpl crate::conv_runtime::Sender {\n    pub async fn send_fine(&self) { Fine::conv_make().Handle().await }\n    pub async fn send_branch(&self) { Branch::conv_make().Handle().await }\n    pub async fn send_value(&self) { Value::conv_make().Handle().await }\n}\n",
        )],
    );
    let handlers = file(
        "src/h.rs",
        &[
            (
                None,
                "use crate::r::Repo;\npub struct Fine { repo: Repo }\npub struct Branch { repo: Repo }\npub struct Value { run: fn() }\nimpl Fine {\n    pub fn conv_make() -> Self { make() }\n",
            ),
            (
                Some("Fine.Handle"),
                "    pub async fn Handle(&self) { let sql = |a: i32| a; sql((|| 1)()); self.repo.all() }\n",
            ),
            (
                None,
                "}\nimpl Branch {\n    pub fn conv_make() -> Self { make() }\n",
            ),
            (
                Some("Branch.Handle"),
                "    pub async fn Handle(&self) { self.repo.one(true) }\n",
            ),
            (
                None,
                "}\nimpl Value {\n    pub fn conv_make() -> Self { make() }\n",
            ),
            (
                Some("Value.Handle"),
                "    pub async fn Handle(&self) { let run = self.run; run() }\n",
            ),
            (None, "}\n"),
        ],
    );
    let repo = file(
        "src/r.rs",
        &[
            (None, "pub struct Repo;\nimpl Repo {\n"),
            (Some("Repo.all"), "    pub fn all(&self) {}\n"),
            (
                Some("Repo.one"),
                "    pub fn one(&self, odd: bool) { if odd { self.odd() } }\n",
            ),
            (
                Some("Repo.odd"),
                "    fn odd(&self) { unimplemented!(\"BE-X007: x\") }\n",
            ),
            (None, "}\n"),
        ],
    );
    let routes = file(
        "src/conv_routes.rs",
        &[(
            None,
            "async fn fine(mediator: crate::conv_runtime::Sender) { mediator.send_fine().await }\nasync fn branch(mediator: crate::conv_runtime::Sender) { mediator.send_branch().await }\nasync fn value(mediator: crate::conv_runtime::Sender) { mediator.send_value().await }\n",
        )],
    );
    let calls = Calls::of(&[sent, handlers, repo, routes], &[]);
    let found = |name: &str| calls.reach(calls.free("conv_routes", name).unwrap());

    assert_eq!(found("fine"), None);
    let branch = found("branch").unwrap();
    assert_eq!(
        branch.stops,
        [path(&[
            "branch",
            "Sender.send_branch",
            "Branch.Handle",
            "Repo.one",
            "Repo.odd"
        ])]
    );
    assert!(branch.unknown.is_empty());
    let value = found("value").unwrap();
    assert!(value.stops.is_empty());
    assert_eq!(value.unknown, ["run"]);
}
