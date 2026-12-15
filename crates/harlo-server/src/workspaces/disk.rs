//! Private, atomic workspace files and the one-time import journal.

// Rust guideline compliant 2026-10-09

use std::fs;
use std::io::{self, ErrorKind, Write as _};
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};

use harlo_engine::memory::Note;
use jiff::civil::Date;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tempfile::NamedTempFile;

use super::{Document, MEMORY, USER};

pub(super) const IMPORT: &str = ".legacy-v1";
const AGENT_PREFIX: &str = ".agent-";

pub(super) fn daily(path: &str) -> Option<Date> {
    let name = path.strip_prefix("memory/")?.strip_suffix(".md")?;
    // The date parser also accepts timestamps and compact dates. Require
    // the exact round-trip so no other path components can be smuggled in.
    let date = name.parse::<Date>().ok()?;
    (name.len() == "YYYY-MM-DD".len() && date.to_string() == name).then_some(date)
}

fn agent_dir(id: &str) -> String {
    // Slash, dot and case aliases must never select a different workspace.
    // Keep names well under the common 255-byte component limit.
    if !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
    {
        id.to_owned()
    } else {
        format!("{AGENT_PREFIX}{}", hex::encode(Sha256::digest(id)))
    }
}

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn directory(path: &Path) -> io::Result<bool> {
    match metadata(path)? {
        Some(meta) if meta.is_dir() => Ok(true),
        Some(_) => Err(io::Error::other(
            "Expected a directory, not a link or file.",
        )),
        None => Ok(false),
    }
}

fn regular(path: &Path) -> io::Result<Option<fs::Metadata>> {
    let meta = metadata(path)?;
    if meta.as_ref().is_some_and(|m| !m.is_file()) {
        return Err(io::Error::other(
            "Expected a regular file, not a link or directory.",
        ));
    }
    Ok(meta)
}

fn mkdir(path: &Path) -> io::Result<()> {
    if !directory(path)? {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        builder.recursive(true).create(path)?;
    }
    Ok(())
}

fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn stage(parent: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

fn create(parent: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    stage(parent, bytes)?.persist_noclobber(parent.join(name))?;
    sync_dir(parent)
}

fn prepare(root: &Path, agent: &str) -> io::Result<PathBuf> {
    let name = agent_dir(agent);
    let folder = root.join(&name);
    mkdir(&folder)?;
    if name.starts_with(AGENT_PREFIX) {
        let id = folder.join(".id");
        if regular(&id)?.is_none() {
            create(&folder, ".id", agent.as_bytes())?;
        } else if fs::read_to_string(id)? != agent {
            return Err(io::Error::other("Mismatched workspace ID."));
        }
    }
    mkdir(&folder.join("memory"))?;
    for file in [MEMORY, USER] {
        if regular(&folder.join(file))?.is_none() {
            create(&folder, file, &[])?;
        }
    }
    Ok(folder)
}

pub(super) fn agents(root: &Path) -> io::Result<Vec<String>> {
    directory(root)?;
    let mut agents = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with(AGENT_PREFIX) {
            let path = entry.path().join(".id");
            if regular(&path)?.is_some() {
                let id = fs::read_to_string(path)?;
                if agent_dir(&id) == name {
                    agents.push(id);
                }
            }
        } else if agent_dir(&name) == name {
            agents.push(name);
        }
    }
    agents.sort();
    Ok(agents)
}

pub(super) fn files(root: &Path, agent: &str) -> io::Result<Vec<String>> {
    let mut files = vec![MEMORY.to_owned(), USER.to_owned()];
    let folder = root.join(agent_dir(agent));
    let days = folder.join("memory");
    if directory(root)? && directory(&folder)? && directory(&days)? {
        for entry in fs::read_dir(days)? {
            let entry = entry?;
            let path = format!("memory/{}", entry.file_name().to_string_lossy());
            if daily(&path).is_some() && entry.file_type()?.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn validate(path: &str) -> io::Result<()> {
    if !matches!(path, MEMORY | USER) && daily(path).is_none() {
        return Err(io::Error::other(
            "Expected MEMORY.md, USER.md or memory/YYYY-MM-DD.md.",
        ));
    }
    Ok(())
}

pub(super) fn read(root: &Path, agent: &str, path: &str) -> io::Result<String> {
    validate(path)?;
    let folder = root.join(agent_dir(agent));
    let file = folder.join(path);
    if !directory(root)?
        || !directory(&folder)?
        || (path.starts_with("memory/") && !directory(&folder.join("memory"))?)
        || regular(&file)?.is_none()
    {
        return Ok(String::new());
    }
    fs::read_to_string(file)
}

pub(super) fn conflict() -> io::Error {
    io::Error::other("The file changed. Read it again before saving.")
}

pub(super) fn write(
    root: &Path,
    agent: &str,
    path: &str,
    expected: &str,
    content: &str,
) -> io::Result<()> {
    validate(path)?;
    if !directory(root)? {
        return Err(conflict());
    }
    let folder = prepare(root, agent)?;
    let file = folder.join(path);
    let parent = file
        .parent()
        .ok_or_else(|| io::Error::other("Missing workspace."))?;
    let staged = stage(parent, content.as_bytes())?;
    if read(root, agent, path)? != expected {
        return Err(conflict());
    }
    if let Some(meta) = regular(&file)? {
        if meta.permissions().readonly() {
            return Err(io::Error::other("The file is read-only."));
        }
        staged.persist(&file)?;
    } else if expected.is_empty() {
        staged.persist_noclobber(&file)?;
    } else {
        return Err(conflict());
    }
    sync_dir(parent)
}

// Publish the backup and the pending file together *before* installing it.
// The rename that commits MEMORY.md consumes pending.md. Even a crash just
// after that rename leaves no instruction to import the legacy rows again.
pub(super) fn initialize(root: &Path, legacy: &[Note], backup: &Value) -> io::Result<()> {
    mkdir(root)?;
    let main = prepare(root, "main")?;
    let journal = root.join(IMPORT);
    if !directory(&journal)? {
        let staging = tempfile::tempdir_in(root)?;
        if !backup.is_null() || !legacy.is_empty() {
            create(staging.path(), "backup.json", &serde_json::to_vec(backup)?)?;
        }
        if !legacy.is_empty() {
            let before = read(root, "main", MEMORY)?;
            let after = Document::parse("main", MEMORY, &before).import(legacy)?;
            if before != after {
                create(staging.path(), "original.sha256", &Sha256::digest(&before))?;
                create(staging.path(), "pending.md", after.as_bytes())?;
            }
        }
        fs::rename(staging.path(), &journal)?;
        sync_dir(root)?;
    }
    let pending = journal.join("pending.md");
    if regular(&pending)?.is_some() {
        let digest = journal.join("original.sha256");
        let target = main.join(MEMORY);
        if regular(&digest)?.is_none()
            || fs::read(digest)? != Sha256::digest(read(root, "main", MEMORY)?)[..]
            || regular(&target)?.is_some_and(|meta| meta.permissions().readonly())
        {
            return Err(conflict());
        }
        fs::rename(pending, target)?;
        sync_dir(&main)?;
        sync_dir(&journal)?;
    }
    Ok(())
}
