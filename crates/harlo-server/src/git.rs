//! What the server asks git: a folder's project and its uncommitted
//! changes.
//!
//! The server asks on its own, outside the sandbox, so its reads go
//! through `harlo_git`: they start no program the repository names.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::path::Path;
use std::process::Stdio;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::process::Command;

/// The ID of the project `directory` belongs to: its repository's first
/// commit, so every worktree of a repository shares it; for a folder
/// outside git, a hash of its path.
pub async fn project_id(directory: &str) -> String {
    let root = git(directory, &["rev-list", "--max-parents=0", "HEAD"]).await;
    if let Some(first) = root
        .as_deref()
        .and_then(|out| out.lines().next())
        .filter(|l| !l.is_empty())
    {
        return first.to_owned();
    }
    let digest = Sha256::digest(directory.as_bytes());
    hex::encode(digest)[..40].to_owned()
}

/// The top folder of the checkout `directory` is in, if it's in one.
pub async fn toplevel(directory: &str) -> Option<String> {
    git(directory, &["rev-parse", "--show-toplevel"])
        .await
        .map(|o| o.trim().to_owned())
        .filter(|t| !t.is_empty())
}

/// Whether `directory` is in a git repository.
pub async fn is_repo(directory: &str) -> bool {
    git(directory, &["rev-parse", "--is-inside-work-tree"])
        .await
        .is_some_and(|o| o.trim() == "true")
}

/// The largest untracked file whose lines are read for its patch; a larger
/// one is listed without them, as a binary file is. It keeps a forgotten
/// disk image from being read into memory.
const LARGEST_NEW: u64 = 8 << 20;

/// How far into a file git looks for a NUL before it calls it text.
const BINARY_LOOK: usize = 8_000;

/// The uncommitted changes in `directory`, one entry per file, as
/// clients read them: `{ file, patch, additions, deletions, status }`.
/// With `only`, just those files, named from `directory`; else the whole
/// repository's. Files are named from the repository's top folder.
pub async fn changes(directory: &str, only: Option<&[String]>) -> Vec<Value> {
    if only.is_some_and(<[String]>::is_empty) {
        return Vec::new();
    }
    let Some(top) = toplevel(directory).await else {
        return Vec::new();
    };
    let from = if only.is_some() { directory } else { &top };
    // (Paths as they are: `[id].tsx` names one file, not a pattern.)
    let mut command = harlo_git::reading(Path::new(from), &[]).await;
    command
        .args(["--literal-pathspecs", "-c", "core.quotePath=false", "diff"])
        .args(harlo_git::DIFF)
        .args(["--src-prefix=a/", "--dst-prefix=b/", "HEAD", "--"])
        .args(only.unwrap_or_default());
    let mut out = printed(command)
        .await
        .map(|text| split(&text))
        .unwrap_or_default();
    let untracked = git(from, &["ls-files", "-z", "--others", "--exclude-standard"])
        .await
        .unwrap_or_default();
    let new: Vec<String> = untracked
        .split('\0')
        // (A repository inside this one is listed as a folder.)
        .filter(|file| !file.is_empty() && !file.ends_with('/'))
        .filter(|file| only.is_none_or(|only| only.iter().any(|one| one == file)))
        .map(str::to_owned)
        .collect();
    let prefix = Path::new(from)
        .canonicalize()
        .ok()
        .and_then(|from| Some(from.strip_prefix(&top).ok()?.to_path_buf()))
        .unwrap_or_default();
    let from = from.to_owned();
    let read = tokio::task::spawn_blocking(move || {
        new.iter()
            .filter_map(|file| added(&Path::new(&from).join(file), &prefix.join(file)))
            .collect::<Vec<Value>>()
    });
    out.extend(read.await.unwrap_or_default());
    out
}

/// The entry of the untracked file at `path`, named `name`; none when it
/// can't be read.
fn added(path: &Path, name: &Path) -> Option<Value> {
    use std::os::unix::fs::PermissionsExt as _;
    let meta = std::fs::symlink_metadata(path).ok()?;
    let name = name.display();
    let mode = if meta.is_symlink() {
        "120000"
    } else if meta.permissions().mode() & 0o111 != 0 {
        "100755"
    } else {
        "100644"
    };
    let bytes = if meta.is_symlink() {
        std::fs::read_link(path)
            .ok()?
            .into_os_string()
            .into_encoded_bytes()
    } else if !meta.is_file() {
        return None;
    } else if meta.len() > LARGEST_NEW {
        vec![0]
    } else {
        std::fs::read(path).ok()?
    };
    let head = format!("diff --git a/{name} b/{name}\nnew file mode {mode}\n");
    if bytes[..bytes.len().min(BINARY_LOOK)].contains(&0) {
        let whole = format!("{head}Binary files /dev/null and b/{name} differ\n");
        return Some(entry(&name.to_string(), &whole, "added"));
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut whole = head;
    if !text.is_empty() {
        let lines = text.split_inclusive('\n').count();
        let range = if lines == 1 {
            "1".to_owned()
        } else {
            format!("1,{lines}")
        };
        // (Writing to a string can't fail.)
        let _ = write!(whole, "--- /dev/null\n+++ b/{name}\n@@ -0,0 +{range} @@\n");
        for line in text.split_inclusive('\n') {
            whole.push('+');
            whole.push_str(line);
        }
        if !text.ends_with('\n') {
            whole.push_str("\n\\ No newline at end of file\n");
        }
    }
    Some(entry(&name.to_string(), &whole, "added"))
}

/// One file's change as clients read it, its lines counted.
fn entry(file: &str, patch: &str, status: &str) -> Value {
    let (mut additions, mut deletions) = (0, 0);
    for line in patch.lines().skip_while(|line| !line.starts_with("@@")) {
        match line.as_bytes().first() {
            Some(b'+') => additions += 1,
            Some(b'-') => deletions += 1,
            _ => {}
        }
    }
    json!({ "file": file, "patch": patch, "additions": additions, "deletions": deletions, "status": status })
}

/// `git diff` output, split into one entry per file.
pub(crate) fn split(text: &str) -> Vec<Value> {
    // (A file's own lines never start a line: each has its ` `, `+` or `-`
    // before it.)
    let mut starts: Vec<usize> = text
        .match_indices("diff --git ")
        .map(|(at, _)| at)
        .filter(|at| *at == 0 || text.as_bytes()[at - 1] == b'\n')
        .collect();
    starts.push(text.len());
    starts
        .windows(2)
        .map(|span| {
            let patch = &text[span[0]..span[1]];
            let head = patch.split("\n@@").next().unwrap_or(patch);
            let status = if head.contains("\nnew file mode") {
                "added"
            } else if head.contains("\ndeleted file mode") {
                "deleted"
            } else {
                "modified"
            };
            entry(&named(head), patch, status)
        })
        .collect()
}

/// The file a patch with the header `head` changes: its name afterwards,
/// or the one it had when it's gone.
fn named(head: &str) -> String {
    let after = |mark: &str| head.lines().find_map(|line| line.strip_prefix(mark));
    if let Some(name) = after("rename to ").or_else(|| after("copy to ")) {
        return unquoted(name);
    }
    for (mark, side) in [("+++ ", "b/"), ("--- ", "a/")] {
        // (A name with spaces has a tab after it.)
        let name = after(mark).map(|name| unquoted(name.trim_end_matches('\t')));
        if let Some(name) = name.as_deref().and_then(|name| name.strip_prefix(side)) {
            return name.to_owned();
        }
    }
    // Only its mode changed, or it's empty or binary: the first line has
    // the same name twice.
    let line = head.lines().next().unwrap_or_default();
    let names = line.strip_prefix("diff --git ").unwrap_or(line);
    let half = unquoted(names.get(..names.len() / 2).unwrap_or(names));
    half.strip_prefix("a/").unwrap_or(&half).to_owned()
}

/// A name as git prints it, without the quotes and escapes it puts around
/// one with a quote, a backslash or a control character in it.
fn unquoted(name: &str) -> String {
    let Some(inner) = name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) else {
        return name.to_owned();
    };
    let mut out = Vec::with_capacity(inner.len());
    let mut bytes = inner.bytes().peekable();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match bytes.next() {
            Some(b'a') => out.push(0x07),
            Some(b'b') => out.push(0x08),
            Some(b't') => out.push(b'\t'),
            Some(b'n') => out.push(b'\n'),
            Some(b'v') => out.push(0x0b),
            Some(b'f') => out.push(0x0c),
            Some(b'r') => out.push(b'\r'),
            // Three octal digits, for one byte.
            Some(first @ b'0'..=b'7') => {
                let mut value = first - b'0';
                for _ in 0..2 {
                    if let Some(digit) = bytes.next_if(|b| (b'0'..=b'7').contains(b)) {
                        value = value.wrapping_mul(8).wrapping_add(digit - b'0');
                    }
                }
                out.push(value);
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The branch checked out in `directory`, and the repository's default
/// branch: the one `origin` points at, else the current one.
pub async fn branches(directory: &str) -> (Option<String>, Option<String>) {
    let current = git(directory, &["branch", "--show-current"])
        .await
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    let default = git(
        directory,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .await
    .map(|b| b.trim().trim_start_matches("origin/").to_owned())
    .filter(|b| !b.is_empty())
    .or_else(|| current.clone());
    (current, default)
}

/// The main checkout of the repository `directory` is in, shared by its
/// worktrees; `directory` itself outside git.
pub async fn canonical(directory: &str) -> String {
    let common = git(
        directory,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await;
    if let Some(parent) = common
        .as_deref()
        .map(str::trim)
        .and_then(|c| c.strip_suffix("/.git"))
    {
        return parent.to_owned();
    }
    toplevel(directory)
        .await
        .unwrap_or_else(|| directory.to_owned())
}

/// The extra worktrees of the repository whose main checkout is `main`.
pub async fn worktrees(main: &str) -> Vec<String> {
    let listed = git(main, &["worktree", "list", "--porcelain"])
        .await
        .unwrap_or_default();
    listed
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .filter(|w| *w != main)
        .map(str::to_owned)
        .collect()
}

/// Runs git with `args` in `directory`.
///
/// # Errors
///
/// What git said when it failed, or why it didn't start.
pub async fn run(directory: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(directory)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("Couldn't run git: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// What `git args` prints in `directory`, when it succeeds.
async fn git(directory: &str, args: &[&str]) -> Option<String> {
    let mut command = harlo_git::quiet(Path::new(directory), &[]);
    command.args(args);
    printed(command).await
}

/// What `command` prints, when it succeeds.
async fn printed(mut command: Command) -> Option<String> {
    let output = command.stderr(Stdio::null()).output().await.ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn changes_cover_edited_and_new_files() {
        let dir = tempfile::tempdir().expect("dir");
        let d = dir.path().to_str().expect("utf-8").to_owned();
        let run = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&d)
                .output()
                .expect("git");
        };
        run(&["init", "-q"]);
        std::fs::write(dir.path().join("a.txt"), "alpha\n").expect("write");
        run(&["add", "."]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "init",
        ]);
        let id = project_id(&d).await;
        assert_eq!(id.len(), 40);
        assert!(is_repo(&d).await);

        std::fs::write(dir.path().join("a.txt"), "omega\n").expect("write");
        std::fs::write(dir.path().join("new.txt"), "one\ntwo\n").expect("write");
        let all = changes(&d, None).await;
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(all[0]["file"], "a.txt");
        assert_eq!(
            (all[0]["additions"].as_u64(), all[0]["deletions"].as_u64()),
            (Some(1), Some(1))
        );
        assert!(
            all[0]["patch"]
                .as_str()
                .is_some_and(|p| p.contains("-alpha\n+omega"))
        );
        assert_eq!(
            (all[1]["file"].as_str(), all[1]["status"].as_str()),
            (Some("new.txt"), Some("added"))
        );
        assert_eq!(all[1]["additions"].as_u64(), Some(2));
        let only = changes(&d, Some(&["a.txt".to_owned()])).await;
        assert_eq!(only.len(), 1);
    }

    /// A repository with `files` committed, on nobody's own settings.
    fn repository(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("dir");
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("made");
            std::fs::write(path, text).expect("written");
        }
        for args in [
            &["init", "-q"][..],
            &["add", "."],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "init",
            ],
        ] {
            let done = std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .output()
                .expect("git");
            assert!(done.status.success(), "git {args:?}");
        }
        dir
    }

    fn names(changes: &[Value]) -> Vec<&str> {
        changes.iter().filter_map(|c| c["file"].as_str()).collect()
    }

    #[tokio::test]
    async fn files_keep_their_names_whatever_is_in_them() {
        let odd = [
            "größe.txt",
            "a b.txt",
            "日本語.md",
            "[id].tsx",
            "say \"hi\".txt",
        ];
        let files: Vec<(&str, &str)> = odd.iter().map(|name| (*name, "one\n")).collect();
        let dir = repository(&files);
        for name in odd {
            std::fs::write(dir.path().join(name), "two\n").expect("written");
        }
        std::fs::write(dir.path().join("neu – é.txt"), "new\n").expect("written");
        let directory = dir.path().to_str().expect("utf-8");
        let all = changes(directory, None).await;
        let mut found = names(&all);
        found.sort_unstable();
        let mut expected = [&odd[..], &["neu – é.txt"]].concat();
        expected.sort_unstable();
        assert_eq!(found, expected);
        let one = changes(directory, Some(&["[id].tsx".to_owned()])).await;
        assert_eq!(names(&one), ["[id].tsx"]);
    }

    #[tokio::test]
    async fn a_line_that_looks_like_a_header_stays_in_its_file() {
        let dir = repository(&[("a.md", "x\n"), ("b.md", "y\n")]);
        let text = "see diff --git a/z b/z\n++ counted\n";
        std::fs::write(dir.path().join("a.md"), text).expect("written");
        std::fs::write(dir.path().join("b.md"), "-- counted\n").expect("written");
        let all = changes(dir.path().to_str().expect("utf-8"), None).await;
        assert_eq!(names(&all), ["a.md", "b.md"]);
        assert_eq!(all[0]["additions"], 2);
        assert_eq!(all[1]["additions"], 1);
    }

    #[tokio::test]
    async fn a_new_files_patch_is_the_one_git_writes() {
        let dir = repository(&[("a.txt", "x\n")]);
        let directory = dir.path().to_str().expect("utf-8");
        for (name, text) in [
            ("one.txt", "one\n"),
            ("open.txt", "one\ntwo"),
            ("empty.txt", ""),
            ("bin.dat", "a\0b"),
        ] {
            std::fs::write(dir.path().join(name), text).expect("written");
        }
        for change in changes(directory, None).await {
            let name = change["file"].as_str().expect("a name");
            let git = std::process::Command::new("git")
                .args(["diff", "--no-index", "--", "/dev/null", name])
                .current_dir(dir.path())
                .output()
                .expect("git");
            let expected: String = String::from_utf8_lossy(&git.stdout)
                .split_inclusive('\n')
                .filter(|line| !line.starts_with("index "))
                .collect();
            assert_eq!(change["patch"], expected, "{name}");
            assert_eq!(change["status"], "added");
        }
    }

    #[tokio::test]
    async fn a_new_file_in_a_subfolder_is_named_from_the_top() {
        let dir = repository(&[("app/a.txt", "x\n")]);
        std::fs::write(dir.path().join("app/a.txt"), "y\n").expect("written");
        std::fs::write(dir.path().join("app/b.txt"), "new\n").expect("written");
        let app = dir.path().join("app");
        let app = app.to_str().expect("utf-8");
        assert_eq!(names(&changes(app, None).await), ["app/a.txt", "app/b.txt"]);
        let only = ["a.txt".to_owned(), "b.txt".to_owned()];
        let only = changes(app, Some(&only)).await;
        assert_eq!(names(&only), ["app/a.txt", "app/b.txt"]);
    }
}
