//! What the new app said when it failed, with every value of the source and of
//! the settings hidden. It is shown only when asked for; when in doubt, hide.

use std::collections::BTreeSet;
use std::path::Path;

use crate::hide::lexical::{self, Kind};

const MOST_FILES: usize = 20_000;
const MOST_LINES: usize = 8;
const SHORTEST: usize = 3;

/// The values that must not be shown.
#[derive(Default)]
struct Private {
    whole: BTreeSet<String>,
    words: BTreeSet<String>,
}

impl Private {
    fn add(&mut self, value: &str) {
        if value.chars().count() >= SHORTEST {
            self.whole.insert(value.to_owned());
        }
        self.words.extend(
            value
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.chars().count() >= SHORTEST)
                .map(str::to_lowercase),
        );
    }
}

fn settings(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with(".env")
        || [
            ".json",
            ".config",
            ".xml",
            ".yml",
            ".yaml",
            ".ini",
            ".properties",
            ".toml",
            ".env",
        ]
        .iter()
        .any(|end| name.ends_with(end))
}

/// Takes in the settings files below `folder`, and with `code` the texts of the
/// C#. `false`: not all could be read.
fn read(folder: &Path, code: bool, private: &mut Private) -> bool {
    let mut folders = vec![folder.to_owned()];
    let mut files = 0;
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return false;
        };
        for entry in entries {
            let Ok(entry) = entry else { return false };
            let Ok(kind) = entry.file_type() else {
                return false;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            files += 1;
            if files > MOST_FILES {
                return false;
            }
            if kind.is_dir() {
                if !matches!(
                    name.as_str(),
                    ".git" | "bin" | "obj" | "node_modules" | "target"
                ) {
                    folders.push(entry.path());
                }
                continue;
            }
            let is_code = code && name.to_ascii_lowercase().ends_with(".cs");
            if !(is_code || settings(&name)) || name == "Cargo.toml" {
                continue;
            }
            let Ok(text) = conv_core::fsio::read_text(&entry.path()) else {
                return false;
            };
            match is_code.then(|| lexical::read(&text)).flatten() {
                Some(reading) => {
                    for (range, kind) in reading.quoted {
                        if matches!(kind, Kind::Text) {
                            let written = text.get(range).unwrap_or_default();
                            private.add(written.trim_matches(['@', '$', '"']));
                        }
                    }
                }
                // Not read surely, or settings: all of it is private.
                None => private.add(&text),
            }
        }
    }
    true
}

fn hide_words(line: &str, private: &Private) -> String {
    let mut line = conv_core::llm::hide_quoted(line);
    for value in private.whole.iter().rev() {
        line = line.replace(value.as_str(), "…");
    }
    line.split_whitespace()
        .map(|word| {
            if word.contains("://") || word.contains('=') || word.contains('@') {
                return "…".to_owned();
            }
            let mut out = String::new();
            let mut run = String::new();
            for c in word.chars().chain([' ']) {
                if c.is_alphanumeric() {
                    run.push(c);
                    continue;
                }
                let hidden = run.chars().any(|c| c.is_ascii_digit())
                    || run.chars().count() > 24
                    || private.words.contains(&run.to_lowercase());
                out.push_str(if hidden { "…" } else { &run });
                run.clear();
                out.push(c);
            }
            out.pop();
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The last lines of `errors` as they may be shown. `None`: the source or the
/// settings could not all be read, so nothing of them can be shown.
pub fn safe(errors: &[String], source: &Path, out: &Path) -> Option<Vec<String>> {
    let mut private = Private::default();
    if !read(source, true, &mut private) || (out.is_dir() && !read(out, false, &mut private)) {
        return None;
    }
    let mut lines: Vec<String> = errors
        .iter()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(MOST_LINES)
        .map(|l| hide_words(l, &private))
        .collect();
    lines.reverse();
    Some(lines)
}
