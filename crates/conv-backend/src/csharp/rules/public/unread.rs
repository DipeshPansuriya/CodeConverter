//! A file that was not read as text closes every address, unless it can hold
//! no code: a picture, font or archive by its ending and its first bytes, that
//! no build file takes in as anything but a copied file.

use std::io::Read;

use conv_core::model::{Project, Skipped};

use super::build;

/// Reasons of the scan under which the file is still a plain file on disk.
fn plain(reason: &str) -> bool {
    reason == "not UTF-8 text" || reason.starts_with("larger than") || reason == Skipped::IGNORED
}

/// Whether the first bytes are those of the kind the ending names.
fn content(ending: &str, head: &[u8]) -> bool {
    let starts: &[&[u8]] = match ending {
        "png" => &[b"\x89PNG\r\n\x1a\n"],
        "jpg" | "jpeg" => &[b"\xff\xd8\xff"],
        "gif" => &[b"GIF87a", b"GIF89a"],
        "ico" => &[b"\0\0\x01\0"],
        "cur" => &[b"\0\0\x02\0"],
        "bmp" => &[b"BM"],
        "tif" | "tiff" => &[b"II*\0", b"MM\0*"],
        "webp" => return head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP"),
        "woff" => &[b"wOFF"],
        "eot" => return head.get(34..36) == Some(b"LP"),
        "woff2" => &[b"wOF2"],
        "ttf" => &[b"\0\x01\0\0", b"true"],
        "otf" => &[b"OTTO"],
        "ttc" => &[b"ttcf"],
        "zip" => &[b"PK\x03\x04", b"PK\x05\x06"],
        "gz" | "tgz" => &[b"\x1f\x8b"],
        "7z" => &[b"7z\xbc\xaf\x27\x1c"],
        "rar" => &[b"Rar!\x1a\x07"],
        "bz2" => &[b"BZh"],
        "xz" => &[b"\xfd7zXZ\0"],
        _ => &[],
    };
    starts.iter().any(|s| head.starts_with(s))
}

/// `*` and `?` of a file pattern.
fn glob(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n, mut star) = (0, 0, None);
    while n < name.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((at, from)) = star {
            p = at + 1;
            n = from + 1;
            star = Some((at, from + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// `$(..)`, `@(..)`, `%(..)` can be anything; `%XX` is a written character.
fn pattern(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, '$' | '@' | '%') && chars.peek() == Some(&'(') {
            let mut depth = 0;
            for c in chars.by_ref() {
                depth += i32::from(c == '(') - i32::from(c == ')');
                if depth == 0 {
                    break;
                }
            }
            out.push('*');
        } else if c == '%' {
            let code: String = chars.clone().take(2).collect();
            match u8::from_str_radix(&code, 16) {
                Ok(byte) if code.len() == 2 => {
                    out.push(char::from(byte));
                    chars.next();
                    chars.next();
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether `value` can name the file. A value of wildcards alone counts only
/// where `wide`: where it is known to name files.
fn names(value: &str, file: &[char], wide: bool) -> bool {
    let value = pattern(&value.to_lowercase());
    let words = value.split([';', ' ', '\t', '\r', '\n', '"', '\'', ',', '=']);
    value.split(';').chain(words).any(|one| {
        let one = one.rsplit(['/', '\\']).next().unwrap_or(one).trim();
        let literal = one.chars().any(|c| !matches!(c, '*' | '?' | '.'));
        (literal || wide && !one.is_empty() && one != ".")
            && glob(&one.chars().collect::<Vec<_>>(), file)
    })
}

/// Items whose files are copied or packed, never compiled or read into the app.
const COPIED: &[&str] = &["none", "content", "applicationicon", "packageicon"];
/// Attributes that take nothing in.
const APART: &[&str] = &[
    "condition",
    "label",
    "remove",
    "exclude",
    "version",
    "sdk",
    "xmlns",
];
/// Attributes that name files.
const NAMING: &[&str] = &[
    "include",
    "update",
    "project",
    "files",
    "sourcefiles",
    "command",
];

/// Whether a build file takes the file in as something code comes from.
fn taken(project: &Project, path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let file: Vec<char> = file.chars().collect();
    let response = project
        .files
        .iter()
        .any(|f| f.path.to_ascii_lowercase().ends_with(".rsp") && names(&f.text, &file, false));
    response
        || build::files(project).any(|f| {
            let Some(elements) = build::elements(&f.text) else {
                return true;
            };
            elements.iter().any(|e| {
                !COPIED.contains(&e.name.as_str())
                    && (e.attributes.iter().any(|(key, value)| {
                        !APART.contains(&key.as_str())
                            && names(value, &file, NAMING.contains(&key.as_str()))
                    }) || names(&e.text, &file, false))
            })
        })
}

/// Whether the file that was left out holds no code and gives the build none.
pub(super) fn harmless(project: &Project, skipped: &Skipped) -> bool {
    let path = &skipped.path;
    let Some((_, ending)) = path.rsplit_once('.') else {
        return false;
    };
    let full = project.root.join(path);
    if !plain(&skipped.reason) || !std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut head = Vec::new();
    let read = std::fs::File::open(full).and_then(|f| f.take(36).read_to_end(&mut head));
    read.is_ok() && content(&ending.to_ascii_lowercase(), &head) && !taken(project, path)
}
