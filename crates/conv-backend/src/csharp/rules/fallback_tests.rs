//! Names that clash, and errors planted in every kind of generated item: the
//! written project has to build, with each replaced item named.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use conv_core::convert::{Converter, OutputStore, StoreError};
use conv_core::model::{Diagnostic, OutputFile, SourceFile};
use conv_core::verify::{Check, Verified, Verify, verify};

use super::tests::{Converted, convert};
use crate::csharp::CSharp;

struct Store(PathBuf);

impl OutputStore for Store {
    fn read(&self, path: &str) -> Result<Option<String>, StoreError> {
        Ok(std::fs::read_to_string(self.0.join(path)).ok())
    }
    fn write(&self, path: &str, content: &str) -> Result<(), StoreError> {
        let target = self.0.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, content).unwrap();
        Ok(())
    }
}

/// An output folder outside the repository, whose toolchain file the build
/// guard would refuse. Removed with its build output.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("conv-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn build(&self, converted: &Converted, files: Vec<OutputFile>) -> Verified {
        let _ = std::fs::remove_dir_all(self.0.join("src"));
        let holes: Vec<_> = converted
            .drafts
            .iter()
            .flat_map(|(_, d)| d.holes.clone())
            .collect();
        let functions = converted
            .drafts
            .iter()
            .flat_map(|(_, d)| d.functions.clone())
            .collect();
        let input = Verify {
            converter: &CSharp,
            llm: None,
            store: &Store(self.0.clone()),
            plan: &converted.plan,
            out: &self.0,
            timeout: conv_core::verify::CHECK_TIMEOUT,
            cancel: &AtomicBool::new(false),
        };
        verify(&input, files, &holes, functions).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        for command in CSharp.checks(&self.0) {
            if let Some(dir) = command.guard.build_output {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn faults(verified: &Verified) -> Vec<&Diagnostic> {
    verified
        .diagnostics
        .iter()
        .filter(|d| d.message.starts_with("converter fault"))
        .collect()
}

fn said(verified: &Verified) -> String {
    let all: Vec<&str> = verified
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    all.join("\n")
}

fn program() -> SourceFile {
    SourceFile::new(
        "Program.cs",
        "var app = WebApplication.CreateBuilder(args).Build();\napp.Run();\n",
    )
}

/// Names that are keywords, prelude names, crates, names of the writer's own
/// code, or each other's after renaming.
#[test]
fn clashing_names_need_no_stand_in() {
    let sources = [
        (
            "Variants.cs",
            "namespace N;\npublic enum Level { Info = 0, Error = 1, Err = 2, Ok = 3, None = 4, Some = 5, Self = 6, Default = 7, Output = 8, type = 9, Type = 10, TryFrom = 11 }\n",
        ),
        (
            "Prelude.cs",
            "namespace N;\npublic class String { public int A { get; set; } }\npublic class Option { public int A { get; set; } }\npublic class Result { public int A { get; set; } }\npublic class Vec { public int A { get; set; } }\npublic class Box { public int A { get; set; } }\npublic class i32 { public int A { get; set; } }\npublic enum str { A = 0 }\npublic class Debug { public int A { get; set; } }\npublic class Clone { public int A { get; set; } }\npublic class Send { public int A { get; set; } }\npublic interface Sync { void Go(); }\npublic class serde { public int std { get; set; } }\npublic class axum { public serde? S { get; set; } }\npublic class User { public string Name { get; set; } = \"\"; public List<string>? Tags { get; set; } public int? Age { get; set; } }\n",
        ),
        (
            "Own.cs",
            "namespace N;\npublic class AppError { public int A { get; set; } }\npublic class AppResult { public int A { get; set; } }\npublic class StatusCode { public int A { get; set; } }\npublic class UsesAll { public AppError? E { get; set; } public StatusCode? S { get; set; } }\n",
        ),
        (
            "Recursive.cs",
            "namespace N;\npublic class Node { public Node? Parent { get; set; } public List<Node> Kids { get; set; } = new(); }\npublic class Left { public Right Other { get; set; } = null!; }\npublic class Right { public Left? Back { get; set; } }\npublic record Tree(Tree? Child, int V);\n",
        ),
        (
            "Statics.cs",
            "namespace N;\npublic static class One { private static readonly Dictionary<string,int> cache = new(); public const int Max = 3; public static int Get(string cache) { return 1; } }\npublic static class Two { private static readonly Dictionary<string,int> cache = new(); private static readonly List<int> One = new(); private static readonly List<int> Two = new(); }\npublic class Three { public const int Get = 1; public int Get_() => 2; public int conv_new() => 1; public int Price { get; set; } = 5; public int default_Price() => 1; }\n",
        ),
        (
            "Traits.cs",
            "namespace N;\npublic interface IA { void Go(); }\npublic interface IB { void Go(); }\npublic class Both : IA, IB { public void Go() { } }\n",
        ),
    ]
    .map(|(path, text)| SourceFile::new(path, text));
    let mut all = vec![program()];
    all.extend(sources);
    let converted = convert(&all);
    let folder = Folder::new("clash");
    let built = folder.build(&converted, converted.files.values().cloned().collect());
    assert_eq!(built.check, Check::Passed, "{}", said(&built));
    assert!(faults(&built).is_empty(), "{}", said(&built));
}

const KINDS: &str = r#"
using Microsoft.AspNetCore.Mvc;
namespace App;

public enum Colour { Red = 0, Blue = 1 }
public class Paint { public Colour Colour { get; set; } public string Name { get; set; } = ""; }
public interface IName { string Read(); }
public class Named : IName { public string Read() { return "a"; } }
public static class Store { private static readonly List<int> seen = new(); public const int Max = 3; }
public class Outer { public class Inner { public int A { get; set; } } public Inner? One { get; set; } }

[ApiController]
[Route("paint")]
public class PaintController : ControllerBase
{
    [HttpGet]
    public ActionResult<Paint> Get() { return Ok(new Paint()); }
}
"#;

const USES: &str = r#"
using App;
namespace App.Other;
public class Shelf { public List<Paint> Paints { get; set; } = new(); }
"#;

#[test]
fn an_error_in_any_generated_item_leaves_a_project_that_builds() {
    let sources = [
        program(),
        SourceFile::new("Models/Kinds.cs", KINDS),
        SourceFile::new("Other/Shelf.cs", USES),
    ];
    let converted = convert(&sources);
    let folder = Folder::new("fallback");
    let clean = folder.build(&converted, converted.files.values().cloned().collect());
    assert_eq!(clean.check, Check::Passed, "{}", said(&clean));
    assert!(faults(&clean).is_empty(), "{}", said(&clean));

    let items: Vec<_> = converted
        .files
        .values()
        .flat_map(|f| &f.parts)
        .filter(|p| !p.text.starts_with('}'))
        .filter_map(|p| Some((p.symbol.clone()?, p.item.clone()?)))
        .collect();
    let kinds: BTreeSet<&str> = items
        .iter()
        .filter_map(|(_, i)| i.name.split(' ').next())
        .collect();
    let wanted = [
        "enum", "impl", "import", "member", "module", "route", "static", "struct", "trait",
    ];
    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|k| !kinds.contains(k))
        .collect();
    assert!(missing.is_empty(), "no {missing:?} in {kinds:?}");

    for (symbol, item) in items {
        let mut files: Vec<OutputFile> = converted.files.values().cloned().collect();
        for part in files.iter_mut().flat_map(|f| &mut f.parts) {
            if part.symbol.as_ref() == Some(&symbol) {
                part.text = format!("#[no_such_attribute]\n{}", part.text);
            }
        }
        let built = folder.build(&converted, files);
        let name = &item.name;
        assert_eq!(built.check, Check::Passed, "{name}: {}", said(&built));
        let named = faults(&built)
            .into_iter()
            .find(|d| d.message.contains(&format!("generated {name} ")));
        let named = named.unwrap_or_else(|| panic!("{name}: {}", said(&built)));
        assert!(named.message.contains("error"), "{}", named.message);
        let at = named.location.as_ref().unwrap();
        assert!(at.path.ends_with(".cs"), "{name}: {}", at.path);
        assert!(built.functions.iter().all(|f| f.checked));
    }
}
