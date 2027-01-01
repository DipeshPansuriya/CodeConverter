//! Row 2983, ownership: the route's C# reads the caller, so the converted code
//! on the way has to use what it reads of the caller. Each body below is a
//! shape the translator writes, whole or with one thing lost.

use conv_core::model::SymbolId;

use super::tests::{file, id};
use super::{CALLER_MARK, Calls};

const READ: &str = "crate::who::IWho::Id(&*self.who)?";

/// Whether the rule closes a marked route whose action has this body.
fn closed(body: &str) -> bool {
    listed(&format!("    {CALLER_MARK}\n"), body) == [id("C.Post")]
}

fn listed(marked: &str, body: &str) -> Vec<SymbolId> {
    let route = file(
        "src/conv_routes.rs",
        &[(
            None,
            &format!(
                "async fn route_C_Post() -> AppResult<()> {{\n{marked}    let c = crate::a::C::conv_new()?;\n    c.Post().await\n}}\n"
            ),
        )],
    );
    let who = file(
        "src/who.rs",
        &[
            (
                None,
                "pub trait IWho { fn Id(&self) -> AppResult<Option<i32>>; }\npub struct Who { pub http: crate::conv_db::Caller }\nimpl IWho for Who {\n",
            ),
            (
                Some("Who.Id"),
                "    fn Id(&self) -> AppResult<Option<i32>> {\n        let conv_value = self.http.claim(\"sub\");\n        return Ok(conv_value.as_deref().and_then(|v| v.strip_prefix(\"user:\")).and_then(|v| v.parse::<i32>().ok()));\n    }\n",
            ),
            (None, "}\n"),
        ],
    );
    let action = file(
        "src/a.rs",
        &[
            (
                None,
                "pub struct C { pub who: std::sync::Arc<crate::who::Who> }\nimpl C {\n",
            ),
            (
                Some("C.conv_new"),
                "    pub fn conv_new() -> AppResult<C> { todo(); }\n",
            ),
            (
                Some("C.Post"),
                &format!("    pub async fn Post(&self) -> AppResult<()> {{\n{body}\n    }}\n"),
            ),
            (None, "}\n"),
        ],
    );
    let files = [route, who, action];
    Calls::of(&files, &[]).unread_caller(&files)
}

#[test]
fn the_owner_comparison_keeps_a_route_open() {
    assert!(!closed(&format!(
        "if row.Author.as_ref().map(|a| a.PersonId) != {READ} {{ return Err(forbidden()); }}\nOk(())"
    )));
}

#[test]
fn a_query_by_the_caller_keeps_a_route_open() {
    assert!(!closed(&format!(
        "let mut sql = String::new();\nmatch {READ} {{ Some(conv_value) => {{ sql.push_str(\"x = \"); values.push(Val::Int(Some(conv_value.clone()))); }} None => sql.push_str(\"x IS NULL\") }}\nOk(())"
    )));
    assert!(!closed(&format!(
        "let mut me: Option<i32> = {READ};\nif me.is_some() {{ self.db.fetch(&[Val::Int(me)]).await?; }}\nOk(())"
    )));
}

#[test]
fn a_value_sent_or_stored_keeps_a_route_open() {
    assert!(!closed(&format!(
        "self.send(Query {{ PersonId: {READ}.unwrap_or_else(|| 0) }}).await?;\nOk(())"
    )));
    // A method of the source, written in its own casing.
    assert!(!closed(&format!(
        "let me = {READ};\nExt::PopulateFavorited(&mut list, me)?;\nOk(())"
    )));
    assert!(!closed(&format!(
        "let me = {READ};\nrow.AuthorId = me;\nOk(())"
    )));
}

#[test]
fn a_stub_in_the_place_of_the_handler_closes() {
    assert!(closed("unimplemented!(\"BE-X007: x\")"));
}

#[test]
fn a_removed_branch_closes() {
    // The read and the comparison both gone.
    assert!(closed("self.db.remove(row).await?;\nOk(())"));
    // The read is left, what it was compared with is gone.
    assert!(closed(&format!("let me = {READ};\nOk(())")));
    assert!(closed(&format!("{READ};\nOk(())")));
    assert!(closed(&format!("let _ = {READ};\nOk(())")));
    assert!(closed(&format!(
        "match {READ} {{ Some(conv_value) => {{ sql.push_str(\"x = \"); }} None => {{}} }}\nOk(())"
    )));
    // Only "is somebody signed in" is left, or a log line.
    assert!(closed(&format!(
        "if {READ}.is_none() {{ return Err(forbidden()); }}\nOk(())"
    )));
    assert!(closed(&format!(
        "let me = {READ};\nlet _text = format!(\"{{me:?}}\");\nlet _kept = Some(me);\nOk(())"
    )));
}

#[test]
fn a_comparison_of_the_wrong_variable_closes() {
    assert!(closed(&format!(
        "let me = {READ};\nif row.AuthorId != message.AuthorId {{ return Err(forbidden()); }}\nOk(())"
    )));
}

/// One read used does not make up for another that is dropped.
#[test]
fn each_read_has_to_be_used() {
    assert!(closed(&format!(
        "let owner = {READ};\nself.send(Query {{ PersonId: {READ} }}).await?;\nOk(())"
    )));
}

#[test]
fn a_route_whose_source_does_not_read_the_caller_is_not_judged() {
    assert_eq!(listed("", "Ok(())"), []);
}
