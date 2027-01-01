//! LLM replies on disk, one file per key.

use crate::fsio::not_special;
use std::io::{self, Read, Write};
use std::path::Path;

use crate::model::{LlmReply, sha256_hex};

/// Each part carries its length, so parts cannot run into each other.
pub(super) fn key(prompt: &str, model: &str, version: &str) -> String {
    let joined: String = [prompt, model, version]
        .iter()
        .map(|part| format!("{}:{part}", part.len()))
        .collect();
    sha256_hex(joined.as_bytes())
}

/// Far above the largest reply that can pass the checks.
const MAX_ENTRY: u64 = 1 << 20;

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_symlink())
}

/// The output folder can come from somewhere else, with links in it that lead
/// out: the cache folder and its `.converter` must be real folders.
fn linked(folder: &Path) -> bool {
    let state = folder
        .parent()
        .filter(|parent| parent.ends_with(".converter"));
    is_link(folder) || state.is_some_and(is_link)
}

/// A missing or damaged file is a miss, as is anything that is not a small
/// regular file.
pub(super) fn get(folder: &Path, key: &str) -> Option<LlmReply> {
    let path = folder.join(format!("{key}.json"));
    // Asked before opening: a FIFO would block the open itself.
    // ponytail: a swap between this and the open needs a process that already
    // runs as the user; `O_NOFOLLOW` would need `libc`.
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if linked(folder) || !meta.is_file() || meta.len() > MAX_ENTRY || not_special(&path).is_err() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(&path)
        .ok()?
        .take(MAX_ENTRY)
        .read_to_string(&mut text)
        .ok()?;
    serde_json::from_str(&text).ok()
}

/// Creates `folder` and makes it the user's own: it holds source text.
fn private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    if linked(folder) {
        return Err(io::Error::other("the folder is a link"));
    }
    #[cfg(unix)]
    std::fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// A new file of the user's own. `create_new` never writes through a link, or
/// into a pipe.
fn private_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// `prompts/<hash>.json` beside the cache folder: what was sent for a
/// function. A file that cannot be written loses only the record.
pub(super) fn save_prompt(cache: &Path, symbol: &str, messages: &[serde_json::Value]) {
    let folder = cache.with_file_name("prompts");
    let text = serde_json::json!({ "symbol": symbol, "messages": messages }).to_string();
    let path = folder.join(format!("{}.json", sha256_hex(text.as_bytes())));
    // Named by content, so an existing file already says this.
    let written = private_folder(&folder).and_then(|()| match private_file(&path) {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    });
    if let Err(error) = written {
        tracing::warn!("prompt not saved: {error}");
    }
}

/// Atomic. A cache that cannot be written only costs a second call.
pub(super) fn put(folder: &Path, key: &str, reply: &LlmReply) {
    let temp = folder.join(format!("{key}.{}.tmp", std::process::id()));
    let written = private_folder(folder)
        .and_then(|()| private_file(&temp)?.write_all(&serde_json::to_vec(reply)?))
        .and_then(|()| std::fs::rename(&temp, folder.join(format!("{key}.json"))));
    if let Err(error) = written {
        tracing::warn!("LLM reply not cached: {error}");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn prompts_and_replies_are_readable_by_the_user_only() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join(".converter/cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o755)).unwrap();

        put(&cache, "k", &LlmReply { code: "1".into() });
        save_prompt(&cache, "s", &[]);

        for folder in [cache.clone(), cache.with_file_name("prompts")] {
            let mode = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700, "{}", folder.display());
            for entry in std::fs::read_dir(&folder).unwrap() {
                assert_eq!(mode(&entry.unwrap().path()), 0o600);
            }
        }
    }
}
