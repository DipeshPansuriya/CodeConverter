//! Attack rounds written after the fixes of the review's part 2 (row 2931),
//! many of them two features at once. None of these may be `Clean`.

use conv_core::model::{Project, Skipped, SourceFile};

use super::{HEAD, Reach, controller, get, reach};

const W: &str = "File.Delete(\"a\");";

/// `(name, action body, controller members, other source, build file)`.
type Attack = (&'static str, String, String, String, String);

fn attack(name: &'static str, body: &str, members: &str, rest: &str) -> Attack {
    let (body, members) = (body.to_owned(), members.to_owned());
    (name, body, members, rest.to_owned(), String::new())
}

fn built(name: &'static str, body: &str, rest: &str, path_and_xml: &str) -> Attack {
    let (body, rest) = (body.to_owned(), rest.to_owned());
    (name, body, String::new(), rest, path_and_xml.to_owned())
}

fn run(ctor: &str, a: &Attack) -> Reach {
    let (_, body, members, rest, build) = a;
    let source = controller(ctor, &(get(body) + " " + members));
    let mut files = vec![SourceFile::new("src/A.cs", format!("{HEAD}{source}{rest}"))];
    if let Some((path, xml)) = build.split_once('|') {
        files.push(SourceFile::new(path, xml));
    }
    let project = Project {
        root: "/x".into(),
        files,
        skipped: Vec::<Skipped>::new(),
    };
    reach(&project, "src/A.cs", "C", "Get")
}

fn judge(attacks: Vec<Attack>) {
    let count = attacks.len();
    let mut wrong = Vec::new();
    for a in &attacks {
        let ctor = if a.1.contains("s.B") { "S s" } else { "" };
        let found = run(ctor, a);
        println!("  {} => {found:?}", a.0);
        if found == Reach::Clean {
            wrong.push(a.0);
        }
    }
    println!("{} of {count} wrong: {wrong:?}", wrong.len());
    assert!(
        wrong.is_empty(),
        "{} of {count} wrong: {wrong:?}",
        wrong.len()
    );
}

#[path = "round1.rs"]
mod round1;

#[path = "round2.rs"]
mod round2;

#[path = "round3.rs"]
mod round3;
