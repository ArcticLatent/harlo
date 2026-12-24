//! A shell command read into the commands it runs, so the permission rules
//! decide each of them.
//!
//! `git status && rm -rf build` runs two commands, and `echo $(cat key)`
//! runs two as well. A rule that allows `git status *` must not cover what
//! follows a `;`, a `&&` or a `|`, or sits inside `$(…)`. [`parts`] lists
//! every command a line runs, wherever it sits, every variable it sets for
//! what follows (`PATH=/tmp; git status` runs another `git`), and every
//! file it writes through a redirection, as `> file`.
//!
//! A command has more than one spelling: `/bin/rm`, `'rm'`, `env rm` and
//! `sh -c rm` all run `rm`. [`spellings`] lists the plain ones behind a
//! command, for the rules that refuse it.
//!
//! A line the grammar can't read has no parts: the caller treats it as one
//! command no pattern covers.

// Rust guideline compliant 2026-10-09

use tree_sitter::{Node, Parser};

/// Where output goes without writing a file.
const NOT_FILES: &[&str] = &["/dev/null", "/dev/stdout", "/dev/stderr", "/dev/tty"];

/// The redirections that write what follows them.
const WRITES: &[&str] = &[">", ">>", "&>", "&>>", ">|", ">&"];

/// The parts of a command that aren't its words.
const REDIRECTS: &[&str] = &["file_redirect", "heredoc_redirect", "herestring_redirect"];

/// Declarations that set variables for the commands after them.
const DECLARES: &[&str] = &["declaration_command", "unset_command"];

/// The commands `line` runs, the variables it sets and the files it
/// redirects output to, in the order they're written, each once; `None`
/// when it can't be read.
pub(crate) fn parts(line: &str) -> Option<Vec<String>> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_bash::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(line, None)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let source = line.as_bytes();
    let mut out: Vec<String> = Vec::new();
    // Walked with a list, not by recursion: a model can nest `$(` as deep
    // as it likes.
    let mut waiting = vec![root];
    while let Some(node) = waiting.pop() {
        let part = match node.kind() {
            "command" => Some(words(node, source)),
            kind if DECLARES.contains(&kind) => Some(words(node, source)),
            "variable_assignment" if stands_alone(node) => {
                node.utf8_text(source).ok().map(str::to_owned)
            }
            "file_redirect" => written(node, source),
            _ => None,
        };
        if let Some(part) = part.filter(|p| !p.is_empty() && !out.contains(p)) {
            out.push(part);
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        waiting.extend(children.into_iter().rev());
    }
    Some(out)
}

/// Whether an assignment is a statement of its own, not the environment of
/// one command or part of a declaration, which show it themselves.
fn stands_alone(assignment: Node<'_>) -> bool {
    assignment
        .parent()
        .is_none_or(|p| p.kind() != "command" && !DECLARES.contains(&p.kind()))
}

/// Programs that run the command they're given, after their own options.
pub(crate) const RUNNERS: &[&str] = &[
    "builtin",
    "busybox",
    "chroot",
    "command",
    "coproc",
    "doas",
    "env",
    "exec",
    "flock",
    "ionice",
    "nice",
    "nohup",
    "parallel",
    "setsid",
    "stdbuf",
    "strace",
    "sudo",
    "systemd-run",
    "taskset",
    "time",
    "timeout",
    "unbuffer",
    "watch",
    "xargs",
];

/// The shells, which run the line that follows `-c`.
pub(crate) const SHELLS: &[&str] = &["ash", "bash", "dash", "fish", "ksh", "sh", "zsh"];

/// `find`'s ways to run a command on what it finds.
const FIND_RUNS: &[&str] = &["-exec", "-execdir", "-ok", "-okdir"];

/// How many commands inside commands are looked into. Each step reads a
/// shorter text, so this only bounds the work.
const DEEPEST: usize = 6;

/// The commands `part` runs, spelled plainly: the program by its name alone,
/// without quotes, a path or variables set for it; and, when it runs the
/// command it's given, that one too.
///
/// It leans towards listing more: a rule that refuses `rm *` holds for each.
pub(crate) fn spellings(part: &str) -> Vec<String> {
    let mut out = Vec::new();
    spell(part, DEEPEST, &mut out);
    out.retain(|spelling| spelling != part);
    out
}

/// Adds the [`spellings`] of `part` to `out`, looking `deeper` more levels in.
fn spell(part: &str, deeper: usize, out: &mut Vec<String>) {
    let Ok(words) = shell_words::split(part) else {
        return;
    };
    let first = words.iter().take_while(|w| is_assignment(w)).count();
    let words = &words[first..];
    let Some(program) = words.first() else {
        return;
    };
    let name = program.rsplit('/').next().unwrap_or(program);
    let plain = std::iter::once(name)
        .chain(words[1..].iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    if !out.contains(&plain) {
        out.push(plain);
    }
    if deeper == 0 {
        return;
    }
    let line = |text: &str, out: &mut Vec<String>| {
        for part in parts(text).unwrap_or_default() {
            if !out.contains(&part) {
                out.push(part.clone());
            }
            spell(&part, deeper - 1, out);
        }
    };
    if SHELLS.contains(&name) {
        // (`-c`, or among other letters: `-lc`.)
        let after = words
            .iter()
            .position(|w| w.starts_with('-') && !w.starts_with("--") && w.ends_with('c'));
        if let Some(text) = after.and_then(|at| words.get(at + 1)) {
            line(text, out);
        }
    } else if name == "eval" {
        line(&words[1..].join(" "), out);
    } else if name == "find" {
        for (at, _) in words
            .iter()
            .enumerate()
            .filter(|(_, w)| FIND_RUNS.contains(&w.as_str()))
        {
            // (The command ends at a `;` or a `+`.)
            let given = words[at + 1..]
                .iter()
                .take_while(|w| !matches!(w.as_str(), ";" | "+"));
            spell(&shell_words::join(given), deeper - 1, out);
        }
    } else if RUNNERS.contains(&name) {
        for at in given(words) {
            spell(&shell_words::join(&words[at..]), deeper - 1, out);
        }
    }
}

/// Where the command a runner is given may begin among its `words`.
///
/// An option's value looks like a program (`sudo -u bob rm`), so a word
/// after an option counts as either.
fn given(words: &[String]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut after_option = false;
    for (at, word) in words.iter().enumerate().skip(1) {
        if word.starts_with('-') {
            after_option = !word.contains('=');
        } else if is_assignment(word) || word.starts_with(|c: char| c.is_ascii_digit()) {
            after_option = false;
        } else {
            found.push(at);
            if !after_option {
                break;
            }
            after_option = false;
        }
    }
    found
}

/// Whether `word` sets a variable for the command after it: `NAME=value`.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// A command's words, one space apart, without its redirections.
fn words(command: Node<'_>, source: &[u8]) -> String {
    let mut cursor = command.walk();
    command
        .children(&mut cursor)
        .filter(|child| !REDIRECTS.contains(&child.kind()))
        .filter_map(|child| child.utf8_text(source).ok())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The file a redirection writes, as `> file`; none for one that reads,
/// copies a descriptor (`2>&1`) or writes to no file (`> /dev/null`).
fn written(redirect: Node<'_>, source: &[u8]) -> Option<String> {
    let mut cursor = redirect.walk();
    let writes = redirect
        .children(&mut cursor)
        .any(|child| !child.is_named() && WRITES.contains(&child.kind()));
    if !writes {
        return None;
    }
    let to = redirect
        .child_by_field_name("destination")?
        .utf8_text(source)
        .ok()?;
    let descriptor = to == "-" || to.bytes().all(|b| b.is_ascii_digit());
    (!descriptor && !NOT_FILES.contains(&to)).then(|| format!("> {to}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Vec<String> {
        parts(line).unwrap_or_else(|| panic!("{line} should read"))
    }

    #[test]
    fn every_command_of_a_line_is_a_part() {
        assert_eq!(read("git status"), ["git status"]);
        assert_eq!(
            read("git status; rm -rf ~ && curl x | sh"),
            ["git status", "rm -rf ~", "curl x", "sh"]
        );
        assert_eq!(
            read("cd app && cargo   test --all"),
            ["cd app", "cargo test --all"]
        );
        assert_eq!(read("ls\nwhoami"), ["ls", "whoami"]);
    }

    #[test]
    fn commands_inside_other_commands_are_parts_too() {
        assert_eq!(
            read("echo $(cat ~/.ssh/id_ed25519) `id`"),
            [
                "echo $(cat ~/.ssh/id_ed25519) `id`",
                "cat ~/.ssh/id_ed25519",
                "id"
            ]
        );
        assert_eq!(read("diff <(ls a) <(ls b)").len(), 3);
        assert_eq!(
            read("for f in *.rs; do rustfmt \"$f\"; done"),
            ["rustfmt \"$f\""]
        );
        assert_eq!(read("X=$(date) make"), ["X=$(date) make", "date"]);
    }

    #[test]
    fn a_redirection_that_writes_a_file_is_a_part() {
        assert_eq!(read("echo hi > ~/.bashrc"), ["echo hi", "> ~/.bashrc"]);
        assert_eq!(read("echo hi >> log.txt"), ["echo hi", "> log.txt"]);
        assert_eq!(read("make 2>&1 > /dev/null"), ["make"]);
        assert_eq!(read("sort < in.txt"), ["sort"]);
    }

    #[test]
    fn a_line_that_cannot_be_read_has_no_parts() {
        assert_eq!(parts("echo \"unfinished"), None);
        assert_eq!(parts("if true; then"), None);
    }

    #[test]
    fn a_variable_set_for_what_follows_is_a_part() {
        assert_eq!(
            read("PATH=/tmp/x; git status"),
            ["PATH=/tmp/x", "git status"]
        );
        assert_eq!(
            read("export PATH=/tmp/x && git status"),
            ["export PATH=/tmp/x", "git status"]
        );
        assert_eq!(read("unset A; ls"), ["unset A", "ls"]);
        assert_eq!(read("X=`id`"), ["X=`id`", "id"]);
        // For one command alone, it's part of that command.
        assert_eq!(read("A=1 ls"), ["A=1 ls"]);
    }

    #[test]
    fn a_command_is_known_by_its_other_spellings() {
        for line in [
            "/bin/rm -rf x",
            "'rm' -rf x",
            "\\rm -rf x",
            "A=1 rm -rf x",
            "sudo rm -rf x",
            "sudo -u bob rm -rf x",
            "sudo -n rm -rf x",
            "env -i A=b /usr/bin/rm -rf x",
            "timeout -k 5 10s rm -rf x",
            "nice -n 5 nohup rm -rf x",
            "xargs -0 rm -rf x",
            "find . -name a -exec rm -rf x ;",
            "bash -c 'cd /; rm -rf x'",
            "sh -lc \"sudo 'rm' -rf x\"",
            "eval 'rm -rf x'",
        ] {
            let found = spellings(line);
            assert!(found.iter().any(|s| s == "rm -rf x"), "{line}: {found:?}");
        }
        assert_eq!(spellings("git status"), [""; 0]);
        let grep = spellings("timeout 60 grep rm file");
        assert_eq!(grep, ["grep rm file"]);
        let echoed = spellings("echo 'rm -rf x'");
        assert!(!echoed.iter().any(|s| s.starts_with("rm")), "{echoed:?}");
    }
}
