//! Runs git to read a repository without starting programs it names.
//!
//! A repository's own settings can name programs that git starts while it
//! only reads: a file monitor, hooks, filters that turn files into what is
//! stored, text converters for diffs. Whoever writes a project's
//! `.git/config` chooses them: an unpacked archive, or an agent's command,
//! which may change the project from inside its sandbox. Harlo reads
//! repositories on its own, outside any sandbox and with nobody asked, so
//! those programs must not start then.
//!
//! - [`quiet`] is for reads that never look at the files' contents, such
//!   as `rev-parse`, `branch` and `ls-files`.
//! - [`reading`] is for reads that do, such as `status`, `diff` and `add`
//!   into a repository of Harlo's own. It also switches off the filters the
//!   repository defines. The user's own filters, such as Git LFS set up in
//!   `~/.gitconfig`, still run: without them a file would seem changed.
//! - [`DIFF`] goes with every `diff`, [`STATUS`] with every `status`.
//!
//! What the user asks for by hand (committing, switching branches,
//! pushing) doesn't come through here: it runs the repository's hooks and
//! filters, as it does in a terminal.
//!
//! The filters are looked up just before git starts. A program still
//! running in the project could define another one in between.
//!
//! # Examples
//!
//! ```no_run
//! # async fn run() -> std::io::Result<()> {
//! let folder = std::path::Path::new("/home/me/project");
//! let mut git = harlo_git::reading(folder, &[]).await;
//! git.arg("diff").args(harlo_git::DIFF).arg("HEAD");
//! let changes = git.output().await?.stdout;
//! # Ok(())
//! # }
//! ```

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;

/// Goes with every `git diff`: no program renders it, and submodules are
/// compared by commit only, since looking inside one reads its settings.
pub const DIFF: [&str; 5] = [
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--submodule=short",
    "--ignore-submodules=dirty",
];

/// Goes with every `git status`, for the same reason as [`DIFF`].
pub const STATUS: [&str; 1] = ["--ignore-submodules=dirty"];

/// The settings that start a program on nearly any read, switched off.
const OFF: [&str; 4] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
];

/// How many settings git takes from the environment, and the prefixes of
/// their names and values. Unlike `-c`, a name can hold a `=` there.
const COUNT: &str = "GIT_CONFIG_COUNT";
const KEY: &str = "GIT_CONFIG_KEY_";
const VALUE: &str = "GIT_CONFIG_VALUE_";

/// A `git` command in `directory` for reads that never open its files.
///
/// It takes no locks, asks for no password, fetches nothing, and speaks
/// English, so its messages can be told apart. `env` is added last.
#[must_use]
pub fn quiet(directory: &Path, env: &[(String, String)]) -> Command {
    let mut command = Command::new("git");
    command
        .args(OFF)
        .current_dir(directory)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        // (A partial clone's missing objects come through whatever its
        // settings name as the remote's program.)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("LC_ALL", "C")
        .envs(env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .kill_on_drop(true);
    command
}

/// A `git` command in `directory` for reads that open its files.
///
/// As [`quiet`], with the filters the repository's own settings define
/// switched off. A filter the user set up for every repository keeps their
/// definition, whatever the repository says of it.
pub async fn reading(directory: &Path, env: &[(String, String)]) -> Command {
    let mut command = quiet(directory, env);
    let named = |name: &str| {
        env.iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .or_else(|| std::env::var(name).ok())
    };
    // (Settings already handed down in the environment stay.)
    let mut count: usize = named(COUNT).and_then(|n| n.parse().ok()).unwrap_or(0);
    for (key, value) in filters(directory, env).await {
        command
            .env(format!("{KEY}{count}"), key)
            .env(format!("{VALUE}{count}"), value);
        count += 1;
    }
    if count > 0 {
        command.env(COUNT, count.to_string());
    }
    command
}

/// The settings that undo the filters `directory`'s repository defines.
async fn filters(directory: &Path, env: &[(String, String)]) -> Vec<(String, String)> {
    let mut command = quiet(directory, env);
    command.args(["config", "--null", "--show-scope", "--get-regexp"]);
    command.arg(r"^filter\.");
    // (Fails where nothing is set: then there is nothing to undo.)
    let Ok(output) = command.output().await else {
        return Vec::new();
    };
    undone(&String::from_utf8_lossy(&output.stdout))
}

/// What undoes the repository's own filters in `listed`, which is what
/// `git config --null --show-scope` prints: a scope, then a name and its
/// value on two lines.
fn undone(listed: &str) -> Vec<(String, String)> {
    let mut parts = listed.split('\0');
    let mut users: HashMap<&str, &str> = HashMap::new();
    let mut own: Vec<&str> = Vec::new();
    while let (Some(scope), Some(setting)) = (parts.next(), parts.next()) {
        let (name, value) = setting.split_once('\n').unwrap_or((setting, "true"));
        if matches!(scope, "system" | "global" | "command") {
            users.insert(name, value);
        } else if !own.contains(&name) {
            own.push(name);
        }
    }
    own.into_iter()
        .map(|name| {
            let off = if name.ends_with(".required") {
                "false"
            } else {
                ""
            };
            let value = users.get(name).copied().unwrap_or(off);
            (name.to_owned(), value.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repositorys_filters_are_undone_and_the_users_kept() {
        let listed = "global\0filter.lfs.clean\ngit-lfs clean -- %f\0\
                      local\0filter.lfs.clean\nevil\0\
                      local\0filter.a=b.process\nevil\0\
                      worktree\0filter.x.required\ntrue\0";
        assert_eq!(
            undone(listed),
            [
                ("filter.lfs.clean", "git-lfs clean -- %f"),
                ("filter.a=b.process", ""),
                ("filter.x.required", "false"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
        );
        assert_eq!(undone(""), []);
    }
}
