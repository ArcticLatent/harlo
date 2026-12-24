//! Files as the tools find, read and replace them.
//!
//! A path is followed to where it leads before anything is decided about
//! it. A file is read only when it's an ordinary one of a bounded size: a
//! pipe would keep the call waiting, and a device may never end. A change
//! goes in whole or not at all.

// Rust guideline compliant 2026-10-09

use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

/// How many links are followed for one path before giving up, as Linux
/// does: links can lead to each other.
const MOST_LINKS: usize = 40;

/// A file or folder a call names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// Where it is, links and `..` followed.
    pub path: PathBuf,
    /// How it's shown and decided: relative to the project when it's
    /// inside.
    pub shown: String,
    /// The name the call used, when a link leads from it to `shown`. What
    /// is refused by either name is refused.
    pub link: Option<String>,
}

/// The place `named` in a call made in project folder `cwd`.
pub(crate) fn place(named: &str, cwd: &Path) -> Place {
    let written = cwd.join(named);
    let path = real_path(&written);
    let shown = within(&path, cwd);
    let named = within(&tidied(&written), cwd);
    Place {
        link: (named != shown).then_some(named),
        path,
        shown,
    }
}

/// `path` as shown in project folder `cwd`: relative when it's inside it,
/// by either of the folder's names.
pub(super) fn within(path: &Path, cwd: &Path) -> String {
    path.strip_prefix(cwd)
        .or_else(|_| path.strip_prefix(real_path(cwd)))
        .unwrap_or(path)
        .display()
        .to_string()
}

/// `path` without its `.` and `..`, taken out as text, links not followed.
fn tidied(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// `path` with its symbolic links and `..` followed, as far as it exists.
///
/// The part that doesn't exist yet is kept as written: a file about to be
/// created is placed by the folders that do exist. A link to something
/// that doesn't exist is followed all the same, since writing to it makes
/// a file where it leads.
#[must_use]
pub fn real_path(path: &Path) -> PathBuf {
    followed(path, &mut MOST_LINKS.clone())
}

/// [`real_path`], following at most `links` more links.
fn followed(path: &Path, links: &mut usize) -> PathBuf {
    let mut out = PathBuf::new();
    let mut exists = true;
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
                // What follows may exist again, and be a link.
                exists = true;
            }
            other => {
                out.push(other);
                if !exists {
                    continue;
                }
                if let Ok(real) = out.canonicalize() {
                    out = real;
                } else if let Ok(to) = out.read_link()
                    && *links > 0
                {
                    *links -= 1;
                    out.pop();
                    out = followed(&out.join(to), links);
                } else {
                    exists = false;
                }
            }
        }
    }
    out
}

/// The bytes of the ordinary file at `path`, shown as `shown`, when it
/// holds at most `most` of them.
///
/// # Errors
///
/// Fails, with a message for the model, when it isn't such a file or
/// can't be read.
pub(super) fn contents(path: &Path, shown: &str, most: u64) -> Result<Vec<u8>, String> {
    let failed = |e: std::io::Error| format!("Couldn't read {shown}: {e}");
    let kind = std::fs::metadata(path).map_err(failed)?;
    if kind.is_dir() {
        return Err(format!("{shown} is a folder. List what's in it with glob."));
    }
    if !kind.is_file() {
        return Err(format!("{shown} isn't an ordinary file."));
    }
    let too_large = |size: u64| {
        format!(
            "{shown} is {} MB, too large to read. Search it with grep, or take the part you \
             need with a command.",
            size / (1024 * 1024)
        )
    };
    if kind.len() > most {
        return Err(too_large(kind.len()));
    }
    // (It may grow while it's read, and some files say they are empty.)
    let mut bytes = Vec::with_capacity(usize::try_from(kind.len()).unwrap_or(0));
    std::fs::File::open(path)
        .and_then(|file| file.take(most + 1).read_to_end(&mut bytes))
        .map_err(failed)?;
    if bytes.len() as u64 > most {
        return Err(too_large(bytes.len() as u64));
    }
    Ok(bytes)
}

/// The text of the file at `path`, as [`contents`] reads it.
///
/// # Errors
///
/// As [`contents`], and when it isn't text.
pub(super) fn text(path: &Path, shown: &str, most: u64) -> Result<String, String> {
    String::from_utf8(contents(path, shown, most)?)
        .map_err(|_bytes| format!("Couldn't read {shown}: it isn't text."))
}

/// What a file held when a change to it was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// There was no file.
    Nothing,
    /// Text.
    Text(String),
    /// Anything else, by its fingerprint.
    Other(u64),
}

impl Held {
    /// What the file at `path`, shown as `shown`, holds now.
    ///
    /// # Errors
    ///
    /// As [`contents`], except for a file that doesn't exist.
    pub(super) fn now(path: &Path, shown: &str, most: u64) -> Result<Self, String> {
        // (Not when it can't be told: that's an error to report.)
        if matches!(path.try_exists(), Ok(false)) {
            return Ok(Self::Nothing);
        }
        Ok(match String::from_utf8(contents(path, shown, most)?) {
            Ok(text) => Self::Text(text),
            Err(e) => Self::Other(crate::stale::fingerprint(e.as_bytes())),
        })
    }

    /// The text, when it was text.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Nothing | Self::Other(_) => None,
        }
    }
}

/// Puts `bytes` in the file at `path` in place of what it holds, making it
/// and its folders when there are none.
///
/// They are written beside it first and then take its place, so a full
/// disk or a crash leaves what was there. A file that would lose something
/// that way (another name it has, its owner) is written in place.
///
/// # Errors
///
/// Fails when the file can't be written; what it held stays.
pub(super) fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    let Some(folder) = path.parent() else {
        return std::fs::write(path, bytes);
    };
    std::fs::create_dir_all(folder)?;
    let Ok(before) = std::fs::symlink_metadata(path) else {
        return std::fs::write(path, bytes);
    };
    let staged = tempfile::Builder::new()
        .prefix(".harlo-")
        .tempfile_in(folder);
    let (Ok(mut staged), true) = (staged, replaceable(&before)) else {
        return std::fs::write(path, bytes);
    };
    if !same_owner(&before, staged.as_file()) {
        return std::fs::write(path, bytes);
    }
    staged.write_all(bytes)?;
    staged.as_file().set_permissions(before.permissions())?;
    staged.as_file().sync_data()?;
    // (Something mounted over a file can't be replaced, only written.)
    staged
        .persist(path)
        .map(|_| ())
        .or_else(|_| std::fs::write(path, bytes))
}

/// Whether the file `before` describes loses nothing when another takes
/// its place: it's writable, and has no second name.
fn replaceable(before: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if before.nlink() != 1 {
            return false;
        }
    }
    before.is_file() && !before.permissions().readonly()
}

/// Whether `staged` belongs to whom the file `before` describes does.
fn same_owner(before: &std::fs::Metadata, staged: &std::fs::File) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        staged
            .metadata()
            .is_ok_and(|now| (now.uid(), now.gid()) == (before.uid(), before.gid()))
    }
    #[cfg(not(unix))]
    {
        let _ = (before, staged);
        true
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

    use super::*;

    #[test]
    fn a_link_to_nothing_leads_where_it_says() {
        let dir = tempfile::tempdir().expect("dir");
        let top = dir.path().canonicalize().expect("real");
        let project = top.join("project");
        std::fs::create_dir_all(project.join("src")).expect("project");
        symlink("../elsewhere/new.txt", project.join("out")).expect("link");
        symlink(top.join("elsewhere"), project.join("folder")).expect("link");
        symlink("loop", project.join("loop")).expect("link");
        assert_eq!(
            real_path(&project.join("out")),
            top.join("elsewhere/new.txt")
        );
        assert_eq!(
            real_path(&project.join("folder/a")),
            top.join("elsewhere/a")
        );
        // Links that lead to each other end somewhere.
        assert!(real_path(&project.join("loop/a")).starts_with(&project));
    }

    #[test]
    fn a_place_is_named_by_where_it_leads() {
        let dir = tempfile::tempdir().expect("dir");
        let top = dir.path().canonicalize().expect("real");
        let project = top.join("project");
        std::fs::create_dir_all(project.join("src")).expect("project");
        std::fs::create_dir_all(project.join("migrations")).expect("project");
        std::fs::write(project.join("migrations/1.sql"), "").expect("file");
        symlink("migrations", project.join("m")).expect("link");
        symlink(&project, top.join("alias")).expect("link");
        let shown = |named: &str, cwd: &Path| {
            let place = place(named, cwd);
            (place.shown, place.link)
        };
        let same = |name: &str| (name.to_owned(), None);
        for named in [
            "migrations/1.sql",
            "src/../migrations/1.sql",
            "./migrations//1.sql",
        ] {
            assert_eq!(shown(named, &project), same("migrations/1.sql"), "{named}");
        }
        // By a link: what it leads to, and the name used.
        assert_eq!(
            shown("m/1.sql", &project),
            ("migrations/1.sql".to_owned(), Some("m/1.sql".to_owned()))
        );
        // A project opened through a link is the same project.
        let alias = top.join("alias");
        assert_eq!(shown("src/new.rs", &alias), same("src/new.rs"));
        let whole = alias.join("src/new.rs").display().to_string();
        assert_eq!(shown(&whole, &alias), same("src/new.rs"));
        let whole = project.join("src/new.rs").display().to_string();
        assert_eq!(shown(&whole, &alias), same("src/new.rs"));
    }

    #[test]
    fn only_ordinary_files_of_a_bounded_size_are_read() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "alpha").expect("file");
        assert_eq!(contents(&file, "a.txt", 5).as_deref(), Ok(&b"alpha"[..]));
        contents(&file, "a.txt", 4).expect_err("too large");
        contents(dir.path(), ".", 5).expect_err("a folder");
        contents(Path::new("/dev/zero"), "/dev/zero", 5).expect_err("never ends");
        let pipe = dir.path().join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.expect("mkfifo").success());
        contents(&pipe, "pipe", 5).expect_err("nothing would come");
        Held::now(&pipe, "pipe", 5).expect_err("nothing would come");
    }

    #[test]
    fn a_replaced_file_keeps_its_mode_and_its_other_names() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("run.sh");
        std::fs::write(&file, "one").expect("file");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).expect("mode");
        replace(&file, b"two").expect("replaced");
        let meta = std::fs::metadata(&file).expect("there");
        assert_eq!(meta.permissions().mode() & 0o777, 0o750);
        assert_eq!(std::fs::read(&file).expect("read"), b"two");

        let other = dir.path().join("other");
        std::fs::hard_link(&file, &other).expect("a second name");
        replace(&file, b"three").expect("written");
        assert_eq!(std::fs::read(&other).expect("read"), b"three");
        assert_eq!(std::fs::metadata(&file).expect("there").nlink(), 2);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).expect("mode");
        replace(&file, b"four").expect_err("it's read-only");
        assert_eq!(std::fs::read(&file).expect("read"), b"three");
        let made = dir.path().join("new/folder/a.txt");
        replace(&made, b"new").expect("made");
        assert_eq!(std::fs::read(&made).expect("read"), b"new");
        let left = std::fs::read_dir(dir.path()).expect("list").count();
        assert_eq!(left, 3, "nothing staged is left behind");
    }
}
