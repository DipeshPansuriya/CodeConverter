//! What a proof is of: a stamp of the generated code and of the source. The
//! generated `conv_front.rs` holds this same file, so it uses `std` only.
//!
//! It tells that a file changed. It is no protection against someone who can
//! write the folders: that one can write the list too.

use std::fs;
use std::path::Path;

const MOST_FILES: usize = 20_000;
const MOST_BYTES: u64 = 64 * 1024 * 1024;

/// What of a source folder decides what the old app does.
pub fn source_file(name: &str) -> bool {
    [
        ".cs", ".csproj", ".props", ".targets", ".config", ".json", ".sln", ".slnx", ".resx",
        ".cshtml", ".razor",
    ]
    .iter()
    .any(|end| name.to_ascii_lowercase().ends_with(end))
}

/// Path below the folder and content of one file.
pub type File = (String, Vec<u8>);

/// The kept files below `root`, in one order; `None` where not all can be read
/// (a link is not followed, so it is not read).
pub fn files(root: &Path, keep: fn(&str) -> bool) -> Option<Vec<File>> {
    fn walk(
        folder: &Path,
        below: &str,
        keep: fn(&str) -> bool,
        found: &mut Vec<File>,
        room: &mut u64,
    ) -> Option<()> {
        let mut entries = fs::read_dir(folder)
            .ok()?
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name().into_string().ok()?;
            let at = format!("{below}{name}");
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                if !["bin", "obj", "node_modules", ".git", "target"].contains(&name.as_str()) {
                    walk(&entry.path(), &format!("{at}/"), keep, found, room)?;
                }
            } else if keep(&name) {
                if !kind.is_file() || found.len() >= MOST_FILES {
                    return None;
                }
                *room = room.checked_sub(entry.metadata().ok()?.len())?;
                found.push((at, fs::read(entry.path()).ok()?));
            }
        }
        Some(())
    }
    let mut found = Vec::new();
    let mut room = MOST_BYTES;
    walk(root, "", keep, &mut found, &mut room)?;
    Some(found)
}

/// FNV-1a, 128 bits, over names, lengths and contents.
pub fn of(files: &[File]) -> String {
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    let mut add = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u128::from(*byte);
            hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        }
    };
    for (name, content) in files {
        add(&(name.len() as u64).to_le_bytes());
        add(name.as_bytes());
        add(&(content.len() as u64).to_le_bytes());
        add(content);
    }
    format!("{hash:032x}")
}

/// The stamp of the generated project at `out`: its `src`, manifest and lock file.
pub fn generated(out: &Path) -> Option<String> {
    let mut all = files(&out.join("src"), |name| !name.starts_with('.'))?;
    all.push(("Cargo.toml".into(), fs::read(out.join("Cargo.toml")).ok()?));
    // A built project has one; without it no built program matches.
    if let Ok(lock) = fs::read(out.join("Cargo.lock")) {
        all.push(("Cargo.lock".into(), lock));
    }
    Some(of(&all))
}

/// The stamp of a source folder.
pub fn source(folder: &Path) -> Option<String> {
    let all = files(folder, source_file)?;
    (!all.is_empty()).then(|| of(&all))
}
