//! What is left, as a table to keep: group, name, file, line and plain reason.
//! Names and places only, never a value of the code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use conv_backend::csharp::CSharp;
use conv_core::convert::Converter;
use conv_core::model::SourceFile;

use crate::logic::Cause;

/// A field of the table. A sheet program takes one that starts with `=`, `+`,
/// `-` or `@` for a formula.
fn field(value: &str) -> String {
    let value = if value.starts_with(['=', '+', '-', '@']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// The line of every function of one file.
fn places(source: &Path, path: &str) -> BTreeMap<String, u32> {
    let Ok(text) = conv_core::fsio::read_text(&source.join(path)) else {
        return BTreeMap::new();
    };
    let index = CSharp.index(&SourceFile::new(path, text));
    let symbols = index.value.symbols.iter();
    symbols
        .map(|s| (s.id.0.clone(), s.span.start_line))
        .collect()
}

/// The groups in the order of the screen; inside one, by file and line.
pub fn csv(causes: &[Cause], source: &Path) -> String {
    let mut files: BTreeMap<&str, BTreeMap<String, u32>> = BTreeMap::new();
    let mut out = String::from("group,name,file,line,reason\n");
    for cause in causes {
        let mut rows: Vec<_> = cause
            .functions
            .iter()
            .map(|left| {
                let of_file = files
                    .entry(&left.source_path)
                    .or_insert_with(|| places(source, &left.source_path));
                (&left.source_path, of_file.get(&left.symbol).copied(), left)
            })
            .collect();
        rows.sort_by_key(|(path, line, _)| (*path, *line));
        for (path, line, left) in rows {
            let line = line.map(|l| l.to_string()).unwrap_or_default();
            let row = [cause.title, &left.name, path, &line, cause.what];
            out.push_str(&row.map(field).join(","));
            out.push('\n');
        }
    }
    out
}

/// Writes the table into `folder` beside what is there; nothing is replaced.
pub fn save(folder: &Path, table: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    for n in 1..1000 {
        let name = match n {
            1 => "left-for-you.csv".to_owned(),
            n => format!("left-for-you-{n}.csv"),
        };
        let path = folder.join(name);
        match std::fs::File::create_new(&path) {
            Ok(mut file) => return file.write_all(table.as_bytes()).map(|()| path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}
