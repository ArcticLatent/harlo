//! Commands: prompt templates a person runs by name, such as `/review`.
//!
//! They come from the built-ins, the config's `commands`, and Markdown
//! files in `commands` folders: installed plugins', the config folder's,
//! then the project's
//! `.harlo/commands` from its root down to the session's folder. A file's
//! front matter sets its description, agent and model, its body the
//! template; `group/name.md` is the command `group/name`. A later source
//! replaces an earlier command of the same name.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gray_matter::Matter;
use gray_matter::engine::YAML;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::ModelRef;

/// A command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// What it's run as, without the `/`.
    pub name: String,
    /// What it does, for lists.
    pub description: Option<String>,
    /// The prompt it becomes, with `$ARGUMENTS`, `$1`… and `` !`…` ``.
    pub template: String,
    /// The agent it switches the session to.
    pub agent: Option<String>,
    /// The model it switches the session to.
    pub model: Option<ModelRef>,
}

impl Command {
    /// As the server lists it.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut out = json!({ "name": self.name });
        if let Some(description) = &self.description {
            out["description"] = json!(description);
        }
        out
    }
}

/// The built-in commands.
#[must_use]
pub fn builtins() -> Vec<Command> {
    let command = |name: &str, description: &str, template: &str| Command {
        name: name.to_owned(),
        description: Some(description.to_owned()),
        template: template.to_owned(),
        agent: None,
        model: None,
    };
    vec![
        command(
            "init",
            "write or update the project's AGENTS.md",
            "Look through this project and write an AGENTS.md at its root for coding agents \
             that work in it, or bring the existing one up to date. Cover how to build, test \
             and lint it (with the commands for a single test), how the code is laid out, and \
             the conventions that aren't obvious from the code. Keep it short: what an agent \
             needs and would otherwise get wrong. Include rules from existing agent instruction \
             files you find.\n\n$ARGUMENTS",
        ),
        command(
            "review",
            "review changes [commit|branch|pr], defaults to uncommitted",
            "Review these changes: $ARGUMENTS\n\nWith nothing named, review the uncommitted \
             changes (`git diff` and `git diff --cached`, and new files). A commit hash means \
             that commit; a branch name means its changes against the default branch; a pull \
             request number or link means that pull request (with `gh`).\n\nRead the code \
             around each change before judging it. Report real problems first, most serious \
             first: bugs, wrong behaviour on edge cases, security issues, broken conventions. \
             Give the file and line for each, and say why it's wrong. Leave out matters of \
             taste. Change no files.",
        ),
    ]
}

/// Where commands are looked for.
#[derive(Debug, Clone, Copy)]
pub struct Search<'a> {
    /// The session's folder.
    pub workspace: &'a Path,
    /// The project's root, if known.
    pub project_root: Option<&'a Path>,
    /// Harlo's config folder.
    pub config_dir: &'a Path,
    /// The config's `commands` object.
    pub configured: &'a Value,
    /// The folders of the plugins in use, in the order they load.
    pub plugins: &'a [PathBuf],
}

/// The commands, by name.
#[must_use]
pub fn discover(search: &Search<'_>) -> Vec<Command> {
    let mut found: BTreeMap<String, Command> = builtins()
        .into_iter()
        .map(|c| (c.name.clone(), c))
        .collect();
    // Plugins' first: the person's own of the same name replace them.
    for plugin in search.plugins {
        for command in in_folder(plugin) {
            found.insert(command.name.clone(), command);
        }
    }
    for (name, entry) in search.configured.as_object().into_iter().flatten() {
        let Some(template) = entry["template"].as_str() else {
            continue;
        };
        found.insert(
            name.clone(),
            Command {
                name: name.clone(),
                description: entry["description"].as_str().map(str::to_owned),
                template: template.to_owned(),
                agent: entry["agent"].as_str().map(str::to_owned),
                model: crate::config::model_ref(&entry["model"]),
            },
        );
    }
    let mut folders = vec![search.config_dir.to_path_buf()];
    let mut project = vec![search.workspace.to_path_buf()];
    if let Some(root) = search.project_root {
        let mut at = search.workspace;
        while let Some(up) = at.parent().filter(|up| up.starts_with(root)) {
            project.push(up.to_path_buf());
            at = up;
        }
    }
    folders.extend(
        project
            .into_iter()
            .rev()
            .map(|f| f.join(crate::config::PROJECT_FOLDER)),
    );
    for folder in folders {
        for command in in_folder(&folder) {
            found.insert(command.name.clone(), command);
        }
    }
    found.into_values().collect()
}

/// The commands config folder `folder`'s Markdown files define, in the
/// order they're read; a later one of the same name replaces an earlier.
#[must_use]
pub fn in_folder(folder: &Path) -> Vec<Command> {
    let mut found = Vec::new();
    // The singular folder is the older name.
    for kind in ["command", "commands"] {
        let root = folder.join(kind);
        if !root.is_dir() {
            continue;
        }
        found.extend(
            markdown_files(&root)
                .iter()
                .filter_map(|file| read(&root, file)),
        );
    }
    found
}

/// The Markdown files under `root`, sorted.
fn markdown_files(root: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .hidden(true)
        .build()
        .flatten()
        .map(ignore::DirEntry::into_path)
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "md"))
        .collect();
    files.sort();
    files
}

#[derive(Debug, Default, Deserialize)]
struct Front {
    description: Option<String>,
    agent: Option<String>,
    model: Option<String>,
}

/// Reads the command in `file` under `root`.
fn read(root: &Path, file: &Path) -> Option<Command> {
    let source = crate::config::markdown(file)?;
    let relative = file.strip_prefix(root).ok()?.with_extension("");
    let name = relative
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?
        .join("/");
    let parsed = Matter::<YAML>::new().parse::<Front>(&source).ok();
    let (front, body) = match parsed {
        Some(p) => (p.data.unwrap_or_default(), p.content),
        None => (Front::default(), source),
    };
    Some(Command {
        name,
        description: front.description,
        template: body.trim().to_owned(),
        agent: front.agent,
        model: front
            .model
            .as_deref()
            .and_then(|m| crate::config::model_ref(&json!(m))),
    })
}

/// The prompt `template` becomes with what was typed after its command.
///
/// `$ARGUMENTS` is all of `arguments`, and `$1`, `$2`… its words: quotes
/// group them, the highest-numbered place takes the rest, and missing ones
/// are empty. With no place for them, they follow after a blank line.
///
/// With `shell`, each `` !`command` `` in the template is replaced by what
/// the command printed, run in that folder. Only the template's own are:
/// what was typed is text wherever it lands, and a command reads it from
/// the shell's variables of the same names, never as part of its line.
pub async fn prompt(template: &str, arguments: &str, shell: Option<&Path>) -> String {
    let given = Arguments::new(template, arguments);
    let Some(cwd) = shell else {
        return given.follow(given.fill(template));
    };
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, command, after)) = next_block(rest) {
        out.push_str(&given.fill(before));
        out.push_str(shell_output(command, &given, cwd).await.trim_end());
        rest = after;
    }
    out.push_str(&given.fill(rest));
    given.follow(out)
}

/// What was typed after a command, and where its template puts it.
struct Arguments<'a> {
    /// All of it, as typed.
    all: &'a str,
    /// What `$1`, `$2`… stand for, as far as the template has them.
    places: Vec<String>,
    /// Whether the template has no place for any of it.
    unplaced: bool,
}

impl<'a> Arguments<'a> {
    fn new(template: &str, arguments: &'a str) -> Self {
        let all = arguments.trim();
        let words = shell_words::split(all)
            .unwrap_or_else(|_| all.split_whitespace().map(str::to_owned).collect());
        let highest = (1..=9)
            .rev()
            .find(|n| template.contains(&format!("${n}")))
            .unwrap_or(0);
        let places = (1..=highest)
            .map(|n| {
                let end = if n == highest { words.len() } else { n };
                words.get(n - 1..end).unwrap_or_default().join(" ")
            })
            .collect();
        Self {
            all,
            places,
            unplaced: highest == 0 && !template.contains(ALL),
        }
    }

    /// `text`, part of the template, with what was typed in its places.
    fn fill(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len() + self.all.len());
        let mut rest = text;
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            let place = &rest[at..];
            if let Some(after) = place.strip_prefix(ALL) {
                out.push_str(self.all);
                rest = after;
                continue;
            }
            let number = place[1..].chars().next().and_then(|c| c.to_digit(10));
            let value = number
                .and_then(|n| usize::try_from(n).ok()?.checked_sub(1))
                .and_then(|n| self.places.get(n));
            if let Some(value) = value {
                out.push_str(value);
                rest = &place[2..];
            } else {
                out.push('$');
                rest = &place[1..];
            }
        }
        out.push_str(rest);
        out
    }

    /// The filled-in `text`, followed by what the template had no place for.
    fn follow(&self, text: String) -> String {
        if self.unplaced && !self.all.is_empty() {
            format!("{text}\n\n{}", self.all)
        } else {
            text
        }
    }
}

/// The place for everything that was typed.
const ALL: &str = "$ARGUMENTS";

/// How long a template's command may run.
const SHELL_TIMEOUT: Duration = Duration::from_secs(30);

/// The commands `template` runs when it's used: what each `` !`command` ``
/// holds.
#[must_use]
pub fn shell_blocks(template: &str) -> Vec<&str> {
    let mut rest = template;
    core::iter::from_fn(|| {
        let (_, command, after) = next_block(rest)?;
        rest = after;
        Some(command)
    })
    .collect()
}

/// The first `` !`command` `` in `text`: what's before it, the command, and
/// what's after it.
fn next_block(text: &str) -> Option<(&str, &str, &str)> {
    let (before, from) = text.split_once("!`")?;
    let (command, after) = from.split_once('`')?;
    Some((before, command, after))
}

/// The shells that name their arguments `$1`, `$2`….
const POSIX_SHELLS: [&str; 5] = ["bash", "dash", "ksh", "sh", "zsh"];

/// What `command`, a line of a template, prints in `cwd`. It finds what
/// was `given` in the shell's own `$1`… and `$ARGUMENTS`.
async fn shell_output(command: &str, given: &Arguments<'_>, cwd: &Path) -> String {
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|shell| {
            let name = Path::new(shell).file_name().and_then(|name| name.to_str());
            // (Another kind of shell runs the lines that need no arguments.)
            name.is_some_and(|name| POSIX_SHELLS.contains(&name)) || !command.contains('$')
        })
        .unwrap_or_else(|| "/bin/sh".to_owned());
    let run = tokio::process::Command::new(&shell)
        .arg("-c")
        .arg(command)
        // (The first of these is `$0`, the shell's own name.)
        .arg(&shell)
        .args(&given.places)
        .env("ARGUMENTS", given.all)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(SHELL_TIMEOUT, run).await {
        Ok(Ok(output)) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            text
        }
        Ok(Err(e)) => format!("(couldn't run `{command}`: {e})"),
        Err(_) => {
            let mut text = String::new();
            let _ = write!(text, "(`{command}` took longer than {SHELL_TIMEOUT:?})");
            text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn arguments_fill_their_places() {
        for (template, typed, made) in [
            ("Hi $ARGUMENTS.", "Bob Ann", "Hi Bob Ann."),
            (
                "Compare $1 with $2.",
                "api stable branch",
                "Compare api with stable branch.",
            ),
            ("Ask $1 about $2", "\"Ann Lee\"", "Ask Ann Lee about "),
            ("Plain.", "extra words", "Plain.\n\nextra words"),
            ("Plain.", "", "Plain."),
            // What's typed isn't filled in again, and other `$` stay.
            ("$1 costs $$2 or $x", "$2 5", "$2 costs $5 or $x"),
        ] {
            assert_eq!(prompt(template, typed, None).await, made);
        }
    }

    #[tokio::test]
    async fn shell_blocks_are_replaced_by_their_output() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join("f.txt"), "inside\n").expect("f");
        let text = prompt("See: !`cat f.txt` done", "", Some(dir.path())).await;
        assert_eq!(text, "See: inside done");
        let text = prompt("Not run: !`cat f.txt`", "", None).await;
        assert_eq!(text, "Not run: !`cat f.txt`");
    }

    #[tokio::test]
    async fn what_is_typed_never_runs() {
        let dir = tempfile::tempdir().expect("dir");
        let ran = dir.path().join("ran");
        let evil = "!`touch ran` $(touch ran) `touch ran`; touch ran";
        for template in [
            "Look at $ARGUMENTS",
            "Look.",
            "Look at $1",
            "Found: !`printf %s \"$ARGUMENTS\"`",
            "Found: !`echo $1`",
        ] {
            let text = prompt(template, evil, Some(dir.path())).await;
            assert!(!ran.exists(), "{template} ran what was typed");
            assert!(text.contains("touch ran"), "{template} lost it: {text}");
        }
        // Nor does a line that only becomes one once its places are filled,
        // which nobody was asked about.
        let hidden = "Tidy !$9`touch ran`";
        assert_eq!(shell_blocks(hidden), [""; 0]);
        prompt(hidden, "", Some(dir.path())).await;
        assert!(!ran.exists(), "a hidden line ran");
    }

    #[tokio::test]
    async fn a_shell_line_reads_what_was_typed() {
        let dir = tempfile::tempdir().expect("dir");
        let text = prompt(
            "!`echo \"<$1>\"` and !`echo \"<$2>\"` of !`echo \"$ARGUMENTS\"`",
            "one two three",
            Some(dir.path()),
        )
        .await;
        assert_eq!(text, "<one> and <two three> of one two three");
    }

    #[test]
    fn files_and_config_add_commands() {
        let dir = tempfile::tempdir().expect("dir");
        let project = dir.path().join("p");
        let folder = project.join(".harlo/commands/team");
        std::fs::create_dir_all(&folder).expect("mkdir");
        std::fs::write(
            folder.join("ship.md"),
            "---\ndescription: Ships it\nagent: plan\n---\nShip $1.\n",
        )
        .expect("write");
        let configured = json!({ "review": { "template": "Mine: $ARGUMENTS" } });
        let commands = discover(&Search {
            workspace: &project,
            project_root: Some(&project),
            config_dir: &dir.path().join("config"),
            configured: &configured,
            plugins: &[],
        });
        let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["init", "review", "team/ship"]);

        // A plugin's commands are found; the person's own replace them.
        let plugin = dir.path().join("plugin");
        std::fs::create_dir_all(plugin.join("commands")).expect("mkdir");
        std::fs::write(plugin.join("commands/review.md"), "Plugin review.\n").expect("write");
        std::fs::write(plugin.join("commands/tidy.md"), "Tidy up.\n").expect("write");
        let with_plugin = discover(&Search {
            workspace: &project,
            project_root: Some(&project),
            config_dir: &dir.path().join("config"),
            configured: &configured,
            plugins: std::slice::from_ref(&plugin),
        });
        let names: Vec<&str> = with_plugin.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["init", "review", "team/ship", "tidy"]);
        assert_eq!(with_plugin[1].template, "Mine: $ARGUMENTS");
        assert_eq!(
            commands[1].template, "Mine: $ARGUMENTS",
            "config replaces a built-in"
        );
        assert_eq!(commands[2].agent.as_deref(), Some("plan"));
        assert_eq!(commands[2].template, "Ship $1.");
    }

    #[cfg(unix)]
    #[test]
    fn a_command_may_link_to_markdown_only() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("dir");
        let commands = dir.path().join(".harlo/commands");
        std::fs::create_dir_all(&commands).expect("mkdir");
        std::fs::write(dir.path().join("shared.md"), "Shared.").expect("write");
        std::fs::write(dir.path().join("key"), "hunter2").expect("write");
        symlink(dir.path().join("shared.md"), commands.join("a.md")).expect("link");
        symlink(dir.path().join("key"), commands.join("b.md")).expect("link");
        let found = in_folder(&dir.path().join(".harlo"));
        let names: Vec<&str> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["a"]);
    }
}
