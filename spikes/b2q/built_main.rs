// Row 2930: calls the converted built queries (the routes are closed), one scope each.
// Written together with judge-built/Program.cs: the same calls in the same order.
use crate::Reads::ReadsController;
use crate::conv_runtime::{Scope, net_json};

/// A stub panics: that is printed as `refused`, so no case vanishes.
macro_rules! call {
    ($label:expr, $method:expr, |$c:ident| $body:expr) => {{
        let run = tokio::spawn(async move {
            let $c = ReadsController::conv_new(&Scope::default()).expect("controller");
            match $body.await {
                Ok(value) => String::from_utf8(net_json::to_vec(&value).expect("json")).expect("text"),
                Err(e) => {
                    let text = format!("{e:?}");
                    if text.contains("DbException") { "database error".to_owned() } else { text }
                }
            }
        });
        match run.await {
            Ok(result) => println!("{}: {result}", $label),
            Err(_) => println!("{}: refused {}", $label, $method),
        }
    }};
}

#[tokio::main]
async fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    part0().await;
    part1().await;
    part2().await;
    part3().await;
    part4().await;
    part5().await;
    part6().await;
}

async fn part0() {
    call!("search none", "Search", |c| c.Search(None, None, None, None, None, None, None, None));
    call!("search none as 1", "Search", |c| c.Search(None, None, None, None, None, None, None, Some(1)));
    call!("search title", "Search", |c| c.Search(Some("apple".to_owned()), None, None, None, None, None, None, None));
    call!("search note", "Search", |c| c.Search(None, Some("a".to_owned()), None, None, None, None, None, None));
    call!("search word", "Search", |c| c.Search(None, None, Some("red".to_owned()), None, None, None, None, None));
    call!("search owner", "Search", |c| c.Search(None, None, None, Some("amit".to_owned()), None, None, None, None));
    call!("search liker", "Search", |c| c.Search(None, None, None, None, Some("Zoë".to_owned()), None, None, Some(2)));
    call!("search title+note", "Search", |c| c.Search(Some("apple".to_owned()), Some("a".to_owned()), None, None, None, None, None, None));
    call!("search word+owner", "Search", |c| c.Search(None, None, Some("red".to_owned()), Some("amit".to_owned()), None, None, None, None));
    call!("search word+liker", "Search", |c| c.Search(None, None, Some("red".to_owned()), None, Some("amit".to_owned()), None, None, None));
    call!("search three", "Search", |c| c.Search(None, Some("a".to_owned()), Some("red".to_owned()), Some("amit".to_owned()), None, None, None, Some(1)));
    call!("search all five", "Search", |c| c.Search(Some("apple".to_owned()), Some("a".to_owned()), Some("red".to_owned()), Some("amit".to_owned()), Some("amit".to_owned()), None, None, Some(1)));
    call!("search blank", "Search", |c| c.Search(Some("".to_owned()), Some(" ".to_owned()), Some("  ".to_owned()), Some("".to_owned()), Some("\t".to_owned()), None, None, None));
    call!("search hindi", "Search", |c| c.Search(None, None, Some("हिन्दी".to_owned()), None, None, None, None, None));
    call!("search nothing", "Search", |c| c.Search(None, None, Some("nothing".to_owned()), None, None, None, None, None));
    call!("search page", "Search", |c| c.Search(None, None, None, None, None, Some(2), Some(2), Some(1)));
    call!("search beyond", "Search", |c| c.Search(None, None, None, None, None, None, Some(100), None));
    call!("search take 0", "Search", |c| c.Search(None, None, None, None, None, Some(0), None, None));
    call!("search negative take", "Search", |c| c.Search(None, None, None, None, None, Some(-1), None, None));
    call!("search negative skip", "Search", |c| c.Search(None, None, None, None, None, None, Some(-2), None));
    call!("ByTitle None", "ByTitle", |c| c.ByTitle(None));
    call!("ByTitle ''", "ByTitle", |c| c.ByTitle(Some("".to_owned())));
    call!("ByTitle 'apple'", "ByTitle", |c| c.ByTitle(Some("apple".to_owned())));
    call!("ByTitle 'Apple'", "ByTitle", |c| c.ByTitle(Some("Apple".to_owned())));
    call!("ByTitle 'APPLE'", "ByTitle", |c| c.ByTitle(Some("APPLE".to_owned())));
    call!("ByTitle 'apple '", "ByTitle", |c| c.ByTitle(Some("apple ".to_owned())));
    call!("ByTitle 'éclair'", "ByTitle", |c| c.ByTitle(Some("éclair".to_owned())));
    call!("ByTitle 'Éclair'", "ByTitle", |c| c.ByTitle(Some("Éclair".to_owned())));
    call!("ByTitle 'e\u{301}clair'", "ByTitle", |c| c.ByTitle(Some("e\u{301}clair".to_owned())));
    call!("ByTitle 'हिन्दी'", "ByTitle", |c| c.ByTitle(Some("हिन्दी".to_owned())));
    call!("ByTitle \"it's\"", "ByTitle", |c| c.ByTitle(Some("it's".to_owned())));
    call!("ByTitle 'say \"hi\"'", "ByTitle", |c| c.ByTitle(Some("say \"hi\"".to_owned())));
    call!("ByTitle '100%'", "ByTitle", |c| c.ByTitle(Some("100%".to_owned())));
    call!("ByTitle '%'", "ByTitle", |c| c.ByTitle(Some("%".to_owned())));
    call!("ByTitle 'a_b'", "ByTitle", |c| c.ByTitle(Some("a_b".to_owned())));
    call!("ByTitle '_'", "ByTitle", |c| c.ByTitle(Some("_".to_owned())));
    call!("ByTitle 'x\\'; DROP TABLE \"Entries\"; --'", "ByTitle", |c| c.ByTitle(Some("x'; DROP TABLE \"Entries\"; --".to_owned())));
    call!("NotTitle None", "NotTitle", |c| c.NotTitle(None));
    call!("NotTitle ''", "NotTitle", |c| c.NotTitle(Some("".to_owned())));
    call!("NotTitle 'apple'", "NotTitle", |c| c.NotTitle(Some("apple".to_owned())));
}

async fn part1() {
    call!("NotTitle 'Apple'", "NotTitle", |c| c.NotTitle(Some("Apple".to_owned())));
    call!("NotTitle 'APPLE'", "NotTitle", |c| c.NotTitle(Some("APPLE".to_owned())));
    call!("NotTitle 'apple '", "NotTitle", |c| c.NotTitle(Some("apple ".to_owned())));
    call!("NotTitle 'éclair'", "NotTitle", |c| c.NotTitle(Some("éclair".to_owned())));
    call!("NotTitle 'Éclair'", "NotTitle", |c| c.NotTitle(Some("Éclair".to_owned())));
    call!("NotTitle 'e\u{301}clair'", "NotTitle", |c| c.NotTitle(Some("e\u{301}clair".to_owned())));
    call!("NotTitle 'हिन्दी'", "NotTitle", |c| c.NotTitle(Some("हिन्दी".to_owned())));
    call!("NotTitle \"it's\"", "NotTitle", |c| c.NotTitle(Some("it's".to_owned())));
    call!("NotTitle 'say \"hi\"'", "NotTitle", |c| c.NotTitle(Some("say \"hi\"".to_owned())));
    call!("NotTitle '100%'", "NotTitle", |c| c.NotTitle(Some("100%".to_owned())));
    call!("NotTitle '%'", "NotTitle", |c| c.NotTitle(Some("%".to_owned())));
    call!("NotTitle 'a_b'", "NotTitle", |c| c.NotTitle(Some("a_b".to_owned())));
    call!("NotTitle '_'", "NotTitle", |c| c.NotTitle(Some("_".to_owned())));
    call!("NotTitle 'x\\'; DROP TABLE \"Entries\"; --'", "NotTitle", |c| c.NotTitle(Some("x'; DROP TABLE \"Entries\"; --".to_owned())));
    call!("ByNote None", "ByNote", |c| c.ByNote(None));
    call!("ByNote ''", "ByNote", |c| c.ByNote(Some("".to_owned())));
    call!("ByNote 'apple'", "ByNote", |c| c.ByNote(Some("apple".to_owned())));
    call!("ByNote 'Apple'", "ByNote", |c| c.ByNote(Some("Apple".to_owned())));
    call!("ByNote 'APPLE'", "ByNote", |c| c.ByNote(Some("APPLE".to_owned())));
    call!("ByNote 'apple '", "ByNote", |c| c.ByNote(Some("apple ".to_owned())));
    call!("ByNote 'éclair'", "ByNote", |c| c.ByNote(Some("éclair".to_owned())));
    call!("ByNote 'Éclair'", "ByNote", |c| c.ByNote(Some("Éclair".to_owned())));
    call!("ByNote 'e\u{301}clair'", "ByNote", |c| c.ByNote(Some("e\u{301}clair".to_owned())));
    call!("ByNote 'हिन्दी'", "ByNote", |c| c.ByNote(Some("हिन्दी".to_owned())));
    call!("ByNote \"it's\"", "ByNote", |c| c.ByNote(Some("it's".to_owned())));
    call!("ByNote 'say \"hi\"'", "ByNote", |c| c.ByNote(Some("say \"hi\"".to_owned())));
    call!("ByNote '100%'", "ByNote", |c| c.ByNote(Some("100%".to_owned())));
    call!("ByNote '%'", "ByNote", |c| c.ByNote(Some("%".to_owned())));
    call!("ByNote 'a_b'", "ByNote", |c| c.ByNote(Some("a_b".to_owned())));
    call!("ByNote '_'", "ByNote", |c| c.ByNote(Some("_".to_owned())));
    call!("ByNote 'x\\'; DROP TABLE \"Entries\"; --'", "ByNote", |c| c.ByNote(Some("x'; DROP TABLE \"Entries\"; --".to_owned())));
    call!("NotNote None", "NotNote", |c| c.NotNote(None));
    call!("NotNote ''", "NotNote", |c| c.NotNote(Some("".to_owned())));
    call!("NotNote 'apple'", "NotNote", |c| c.NotNote(Some("apple".to_owned())));
    call!("NotNote 'Apple'", "NotNote", |c| c.NotNote(Some("Apple".to_owned())));
    call!("NotNote 'APPLE'", "NotNote", |c| c.NotNote(Some("APPLE".to_owned())));
    call!("NotNote 'apple '", "NotNote", |c| c.NotNote(Some("apple ".to_owned())));
    call!("NotNote 'éclair'", "NotNote", |c| c.NotNote(Some("éclair".to_owned())));
    call!("NotNote 'Éclair'", "NotNote", |c| c.NotNote(Some("Éclair".to_owned())));
    call!("NotNote 'e\u{301}clair'", "NotNote", |c| c.NotNote(Some("e\u{301}clair".to_owned())));
}

async fn part2() {
    call!("NotNote 'हिन्दी'", "NotNote", |c| c.NotNote(Some("हिन्दी".to_owned())));
    call!("NotNote \"it's\"", "NotNote", |c| c.NotNote(Some("it's".to_owned())));
    call!("NotNote 'say \"hi\"'", "NotNote", |c| c.NotNote(Some("say \"hi\"".to_owned())));
    call!("NotNote '100%'", "NotNote", |c| c.NotNote(Some("100%".to_owned())));
    call!("NotNote '%'", "NotNote", |c| c.NotNote(Some("%".to_owned())));
    call!("NotNote 'a_b'", "NotNote", |c| c.NotNote(Some("a_b".to_owned())));
    call!("NotNote '_'", "NotNote", |c| c.NotNote(Some("_".to_owned())));
    call!("NotNote 'x\\'; DROP TABLE \"Entries\"; --'", "NotNote", |c| c.NotNote(Some("x'; DROP TABLE \"Entries\"; --".to_owned())));
    call!("ByWord None", "ByWord", |c| c.ByWord(None));
    call!("ByWord ''", "ByWord", |c| c.ByWord(Some("".to_owned())));
    call!("ByWord 'apple'", "ByWord", |c| c.ByWord(Some("apple".to_owned())));
    call!("ByWord 'Apple'", "ByWord", |c| c.ByWord(Some("Apple".to_owned())));
    call!("ByWord 'APPLE'", "ByWord", |c| c.ByWord(Some("APPLE".to_owned())));
    call!("ByWord 'apple '", "ByWord", |c| c.ByWord(Some("apple ".to_owned())));
    call!("ByWord 'éclair'", "ByWord", |c| c.ByWord(Some("éclair".to_owned())));
    call!("ByWord 'Éclair'", "ByWord", |c| c.ByWord(Some("Éclair".to_owned())));
    call!("ByWord 'e\u{301}clair'", "ByWord", |c| c.ByWord(Some("e\u{301}clair".to_owned())));
    call!("ByWord 'हिन्दी'", "ByWord", |c| c.ByWord(Some("हिन्दी".to_owned())));
    call!("ByWord \"it's\"", "ByWord", |c| c.ByWord(Some("it's".to_owned())));
    call!("ByWord 'say \"hi\"'", "ByWord", |c| c.ByWord(Some("say \"hi\"".to_owned())));
    call!("ByWord '100%'", "ByWord", |c| c.ByWord(Some("100%".to_owned())));
    call!("ByWord '%'", "ByWord", |c| c.ByWord(Some("%".to_owned())));
    call!("ByWord 'a_b'", "ByWord", |c| c.ByWord(Some("a_b".to_owned())));
    call!("ByWord '_'", "ByWord", |c| c.ByWord(Some("_".to_owned())));
    call!("ByWord 'x\\'; DROP TABLE \"Entries\"; --'", "ByWord", |c| c.ByWord(Some("x'; DROP TABLE \"Entries\"; --".to_owned())));
    call!("WithoutWord None", "WithoutWord", |c| c.WithoutWord(None));
    call!("WithoutWord ''", "WithoutWord", |c| c.WithoutWord(Some("".to_owned())));
    call!("WithoutWord 'apple'", "WithoutWord", |c| c.WithoutWord(Some("apple".to_owned())));
    call!("WithoutWord 'Apple'", "WithoutWord", |c| c.WithoutWord(Some("Apple".to_owned())));
    call!("WithoutWord 'APPLE'", "WithoutWord", |c| c.WithoutWord(Some("APPLE".to_owned())));
    call!("WithoutWord 'apple '", "WithoutWord", |c| c.WithoutWord(Some("apple ".to_owned())));
    call!("WithoutWord 'éclair'", "WithoutWord", |c| c.WithoutWord(Some("éclair".to_owned())));
    call!("WithoutWord 'Éclair'", "WithoutWord", |c| c.WithoutWord(Some("Éclair".to_owned())));
    call!("WithoutWord 'e\u{301}clair'", "WithoutWord", |c| c.WithoutWord(Some("e\u{301}clair".to_owned())));
    call!("WithoutWord 'हिन्दी'", "WithoutWord", |c| c.WithoutWord(Some("हिन्दी".to_owned())));
    call!("WithoutWord \"it's\"", "WithoutWord", |c| c.WithoutWord(Some("it's".to_owned())));
    call!("WithoutWord 'say \"hi\"'", "WithoutWord", |c| c.WithoutWord(Some("say \"hi\"".to_owned())));
    call!("WithoutWord '100%'", "WithoutWord", |c| c.WithoutWord(Some("100%".to_owned())));
    call!("WithoutWord '%'", "WithoutWord", |c| c.WithoutWord(Some("%".to_owned())));
    call!("WithoutWord 'a_b'", "WithoutWord", |c| c.WithoutWord(Some("a_b".to_owned())));
}

async fn part3() {
    call!("WithoutWord '_'", "WithoutWord", |c| c.WithoutWord(Some("_".to_owned())));
    call!("WithoutWord 'x\\'; DROP TABLE \"Entries\"; --'", "WithoutWord", |c| c.WithoutWord(Some("x'; DROP TABLE \"Entries\"; --".to_owned())));
    call!("ByOwner None", "ByOwner", |c| c.ByOwner(None));
    call!("ByOwner ''", "ByOwner", |c| c.ByOwner(Some("".to_owned())));
    call!("ByOwner 'apple'", "ByOwner", |c| c.ByOwner(Some("apple".to_owned())));
    call!("ByOwner 'Apple'", "ByOwner", |c| c.ByOwner(Some("Apple".to_owned())));
    call!("ByOwner 'APPLE'", "ByOwner", |c| c.ByOwner(Some("APPLE".to_owned())));
    call!("ByOwner 'apple '", "ByOwner", |c| c.ByOwner(Some("apple ".to_owned())));
    call!("ByOwner 'éclair'", "ByOwner", |c| c.ByOwner(Some("éclair".to_owned())));
    call!("ByOwner 'Éclair'", "ByOwner", |c| c.ByOwner(Some("Éclair".to_owned())));
    call!("ByOwner 'e\u{301}clair'", "ByOwner", |c| c.ByOwner(Some("e\u{301}clair".to_owned())));
    call!("ByOwner 'हिन्दी'", "ByOwner", |c| c.ByOwner(Some("हिन्दी".to_owned())));
    call!("ByOwner \"it's\"", "ByOwner", |c| c.ByOwner(Some("it's".to_owned())));
    call!("ByOwner 'say \"hi\"'", "ByOwner", |c| c.ByOwner(Some("say \"hi\"".to_owned())));
    call!("ByOwner '100%'", "ByOwner", |c| c.ByOwner(Some("100%".to_owned())));
    call!("ByOwner '%'", "ByOwner", |c| c.ByOwner(Some("%".to_owned())));
    call!("ByOwner 'a_b'", "ByOwner", |c| c.ByOwner(Some("a_b".to_owned())));
    call!("ByOwner '_'", "ByOwner", |c| c.ByOwner(Some("_".to_owned())));
    call!("ByOwner 'x\\'; DROP TABLE \"Entries\"; --'", "ByOwner", |c| c.ByOwner(Some("x'; DROP TABLE \"Entries\"; --".to_owned())));
    call!("anywhere None", "AnyWordAnywhere", |c| c.AnyWordAnywhere(None));
    call!("anywhere 'red'", "AnyWordAnywhere", |c| c.AnyWordAnywhere(Some("red".to_owned())));
    call!("anywhere 'RED'", "AnyWordAnywhere", |c| c.AnyWordAnywhere(Some("RED".to_owned())));
    call!("anywhere 'nothing'", "AnyWordAnywhere", |c| c.AnyWordAnywhere(Some("nothing".to_owned())));
    call!("mixed None 2", "Mixed", |c| c.Mixed(None, 2));
    call!("mixed 'a' 4", "Mixed", |c| c.Mixed(Some("a".to_owned()), 4));
    call!("mixed '' 0", "Mixed", |c| c.Mixed(Some("".to_owned()), 0));
    call!("ownerLikes", "OwnerLikes", |c| c.OwnerLikes(0));
    call!("shape (0, 0, 0, 0)", "Shape", |c| c.Shape(false, false, false, false));
    call!("shape (1, 0, 0, 0)", "Shape", |c| c.Shape(true, false, false, false));
    call!("shape (0, 1, 0, 0)", "Shape", |c| c.Shape(false, true, false, false));
    call!("shape (0, 0, 1, 0)", "Shape", |c| c.Shape(false, false, true, false));
    call!("shape (0, 0, 0, 1)", "Shape", |c| c.Shape(false, false, false, true));
    call!("shape (1, 0, 1, 0)", "Shape", |c| c.Shape(true, false, true, false));
    call!("shape (0, 1, 0, 1)", "Shape", |c| c.Shape(false, true, false, true));
    call!("shape (1, 1, 0, 0)", "Shape", |c| c.Shape(true, true, false, false));
    call!("bothWords None None", "BothWords", |c| c.BothWords(None, None));
    call!("eitherWord None None", "EitherWord", |c| c.EitherWord(None, None));
    call!("two None None", "Two", |c| c.Two(None, None));
    call!("bothWords red None", "BothWords", |c| c.BothWords(Some("red".to_owned()), None));
    call!("eitherWord red None", "EitherWord", |c| c.EitherWord(Some("red".to_owned()), None));
}

async fn part4() {
    call!("two red None", "Two", |c| c.Two(Some("red".to_owned()), None));
    call!("bothWords red blue", "BothWords", |c| c.BothWords(Some("red".to_owned()), Some("blue".to_owned())));
    call!("eitherWord red blue", "EitherWord", |c| c.EitherWord(Some("red".to_owned()), Some("blue".to_owned())));
    call!("two red blue", "Two", |c| c.Two(Some("red".to_owned()), Some("amit".to_owned())));
    call!("bothWords red red", "BothWords", |c| c.BothWords(Some("red".to_owned()), Some("red".to_owned())));
    call!("eitherWord red red", "EitherWord", |c| c.EitherWord(Some("red".to_owned()), Some("red".to_owned())));
    call!("two red red", "Two", |c| c.Two(Some("red".to_owned()), Some("Zoë".to_owned())));
    call!("bothWords red nothing", "BothWords", |c| c.BothWords(Some("red".to_owned()), Some("nothing".to_owned())));
    call!("eitherWord red nothing", "EitherWord", |c| c.EitherWord(Some("red".to_owned()), Some("nothing".to_owned())));
    call!("two red nothing", "Two", |c| c.Two(Some("red".to_owned()), Some("nothing".to_owned())));
    call!("LookupOwner None None", "LookupOwner", |c| c.LookupOwner(None, None));
    call!("LookupOwner '' 5", "LookupOwner", |c| c.LookupOwner(Some("".to_owned()), Some(5)));
    call!("LookupOwner 'amit' None", "LookupOwner", |c| c.LookupOwner(Some("amit".to_owned()), None));
    call!("LookupOwner 'amit' 5", "LookupOwner", |c| c.LookupOwner(Some("amit".to_owned()), Some(5)));
    call!("LookupOwner 'red' None", "LookupOwner", |c| c.LookupOwner(Some("red".to_owned()), None));
    call!("LookupOwner 'nobody' None", "LookupOwner", |c| c.LookupOwner(Some("nobody".to_owned()), None));
    call!("LookupOwner 'AMIT' None", "LookupOwner", |c| c.LookupOwner(Some("AMIT".to_owned()), None));
    call!("LookupOwner '%' None", "LookupOwner", |c| c.LookupOwner(Some("%".to_owned()), None));
    call!("LookupOwner 'हिन्दी' None", "LookupOwner", |c| c.LookupOwner(Some("हिन्दी".to_owned()), None));
    call!("LookupTracked None None", "LookupTracked", |c| c.LookupTracked(None, None));
    call!("LookupTracked '' 5", "LookupTracked", |c| c.LookupTracked(Some("".to_owned()), Some(5)));
    call!("LookupTracked 'amit' None", "LookupTracked", |c| c.LookupTracked(Some("amit".to_owned()), None));
    call!("LookupTracked 'amit' 5", "LookupTracked", |c| c.LookupTracked(Some("amit".to_owned()), Some(5)));
    call!("LookupTracked 'red' None", "LookupTracked", |c| c.LookupTracked(Some("red".to_owned()), None));
    call!("LookupTracked 'nobody' None", "LookupTracked", |c| c.LookupTracked(Some("nobody".to_owned()), None));
    call!("LookupTracked 'AMIT' None", "LookupTracked", |c| c.LookupTracked(Some("AMIT".to_owned()), None));
    call!("LookupTracked '%' None", "LookupTracked", |c| c.LookupTracked(Some("%".to_owned()), None));
    call!("LookupTracked 'हिन्दी' None", "LookupTracked", |c| c.LookupTracked(Some("हिन्दी".to_owned()), None));
    call!("LookupWord None None", "LookupWord", |c| c.LookupWord(None, None));
    call!("LookupWord '' 5", "LookupWord", |c| c.LookupWord(Some("".to_owned()), Some(5)));
    call!("LookupWord 'amit' None", "LookupWord", |c| c.LookupWord(Some("amit".to_owned()), None));
    call!("LookupWord 'amit' 5", "LookupWord", |c| c.LookupWord(Some("amit".to_owned()), Some(5)));
    call!("LookupWord 'red' None", "LookupWord", |c| c.LookupWord(Some("red".to_owned()), None));
    call!("LookupWord 'nobody' None", "LookupWord", |c| c.LookupWord(Some("nobody".to_owned()), None));
    call!("LookupWord 'AMIT' None", "LookupWord", |c| c.LookupWord(Some("AMIT".to_owned()), None));
    call!("LookupWord '%' None", "LookupWord", |c| c.LookupWord(Some("%".to_owned()), None));
    call!("LookupWord 'हिन्दी' None", "LookupWord", |c| c.LookupWord(Some("हिन्दी".to_owned()), None));
    call!("paged None None", "Paged", |c| c.Paged(None, None));
    call!("paged 0 3", "Paged", |c| c.Paged(Some(0), Some(3)));
    call!("paged 2 2", "Paged", |c| c.Paged(Some(2), Some(2)));
}

async fn part5() {
    call!("paged 8 5", "Paged", |c| c.Paged(Some(8), Some(5)));
    call!("paged 100 5", "Paged", |c| c.Paged(Some(100), Some(5)));
    call!("paged 0 0", "Paged", |c| c.Paged(Some(0), Some(0)));
    call!("paged None 0", "Paged", |c| c.Paged(None, Some(0)));
    call!("paged -1 3", "Paged", |c| c.Paged(Some(-1), Some(3)));
    call!("paged 0 -1", "Paged", |c| c.Paged(Some(0), Some(-1)));
    call!("paged -1 -1", "Paged", |c| c.Paged(Some(-1), Some(-1)));
    call!("paged 2147483647 1", "Paged", |c| c.Paged(Some(2147483647), Some(1)));
    call!("paged 0 2147483647", "Paged", |c| c.Paged(Some(0), Some(2147483647)));
    call!("skipOnly 0", "SkipOnly", |c| c.SkipOnly(0));
    call!("skipOnly 3", "SkipOnly", |c| c.SkipOnly(3));
    call!("skipOnly 100", "SkipOnly", |c| c.SkipOnly(100));
    call!("skipOnly -1", "SkipOnly", |c| c.SkipOnly(-1));
    call!("takeOnly 0", "TakeOnly", |c| c.TakeOnly(0));
    call!("takeOnly 3", "TakeOnly", |c| c.TakeOnly(3));
    call!("takeOnly 100", "TakeOnly", |c| c.TakeOnly(100));
    call!("takeOnly -1", "TakeOnly", |c| c.TakeOnly(-1));
    call!("fullPaged 0 3 1", "FullPaged", |c| c.FullPaged(0, 3, Some(1)));
    call!("fullPaged 3 3 None", "FullPaged", |c| c.FullPaged(3, 3, None));
    call!("fullPaged 0 0 1", "FullPaged", |c| c.FullPaged(0, 0, Some(1)));
    call!("fullPaged 50 3 1", "FullPaged", |c| c.FullPaged(50, 3, Some(1)));
    call!("fullPaged -1 3 1", "FullPaged", |c| c.FullPaged(-1, 3, Some(1)));
    call!("fullPaged 0 -1 1", "FullPaged", |c| c.FullPaged(0, -1, Some(1)));
    call!("ties 0 3", "Ties", |c| c.Ties(0, 3));
    call!("noteOrder 0 3", "NoteOrder", |c| c.NoteOrder(0, 3));
    call!("ties 1 3", "Ties", |c| c.Ties(1, 3));
    call!("noteOrder 1 3", "NoteOrder", |c| c.NoteOrder(1, 3));
    call!("ties 3 3", "Ties", |c| c.Ties(3, 3));
    call!("noteOrder 3 3", "NoteOrder", |c| c.NoteOrder(3, 3));
    call!("ties 0 20", "Ties", |c| c.Ties(0, 20));
    call!("noteOrder 0 20", "NoteOrder", |c| c.NoteOrder(0, 20));
    call!("titleOrder", "TitleOrder", |c| c.TitleOrder());
    call!("rankOnly", "RankOnly", |c| c.RankOnly());
    call!("unordered 0 3", "Unordered", |c| c.Unordered(0, 3));
    call!("unordered 2 2", "Unordered", |c| c.Unordered(2, 2));
    call!("bang amit", "BangOwner", |c| c.BangOwner(Some("amit".to_owned())));
    call!("emptyDefault", "EmptyByDefault", |c| c.EmptyByDefault(None));
    call!("holds %", "Holds", |c| c.Holds("%".to_owned()));
    call!("holds _", "Holds", |c| c.Holds("_".to_owned()));
    call!("starts a", "Starts", |c| c.Starts("a".to_owned()));
}

async fn part6() {
    call!("ownerNot", "OwnerNot", |c| c.OwnerNot(Some("amit".to_owned())));
    call!("entities", "Entities", |c| c.Entities(Some("apple".to_owned())));
    call!("looped", "Looped", |c| c.Looped(vec!["red".to_owned(), "blue".to_owned()]));
    call!("reassigned", "Reassigned", |c| c.Reassigned(3));
    call!("bumped", "Bumped", |c| c.Bumped(3));
    call!("anyBuilt", "AnyBuilt", |c| c.AnyBuilt(Some("apple".to_owned())));
    call!("countPaged", "CountPaged", |c| c.CountPaged(2));
}
