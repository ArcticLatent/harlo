//! The `shell` tool: one command, without a terminal or input.
//!
//! The command runs in its own process group, so stopping it ends
//! everything it started. An agent's command is started confined, in the
//! sandbox ([`crate::sandbox`]); a person's own isn't. Pagers and editors are turned off so nothing
//! waits for a person. Output is read into a fixed amount of memory, its
//! start and end when it is longer, so a command may print without end.
//! The model is shown a long output cut, and where it is saved. What a
//! command printed before it was stopped or ran out of time is kept.
//!
//! A command is a [`Running`] from its start to its end. [`execute`] waits
//! for one and ends it at its time limit; `run_within` hands one still
//! going at its limit, or one a person asked to stop waiting for, back to
//! the caller, which may let it carry on as a background job instead of
//! losing the work it did.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use regex::Regex;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::Output;
use crate::sandbox::Confined;

/// Lines the model sees of a long output.
const MAX_LINES: usize = 600;
/// Bytes the model sees of a long output.
///
/// Agents ask again for about a quarter of what a cut lost. Showing
/// outputs of up to twice this size whole didn't pay (measured 2026-12-24,
/// `tools/bench/HISTORY.md`).
const MAX_BYTES: usize = 16 * 1024;
/// Lines shown before one that says something failed: a test's own line
/// stands above what was wrong with it.
const BEFORE: usize = 2;
/// Lines shown after one that says something failed: compilers point at
/// the place, and quote it, below.
const AFTER: usize = 5;

/// What marks a line that says something failed, as compilers, test
/// runners and package managers word it.
///
/// Counts such as "0 failed" and code that only handles errors don't
/// match: the word has to start the line, end in a colon or be shouted.
static FAILURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)
        ^\s* (?i: error | fatal | panic | failed | failure ) \b
        | \b (?i: error | fatal | failed | failure ) :\s
        | \b (?: FAILED | FAIL | ERR! ) (?: \s | $ )
        | \b panicked\ at \b
        | ^ \w* (?: Error | Exception ) (?: : | $ )
        | ^ E \s{3}
        | ^ not\ ok \b
        | \*\*\* .* \b Error \s \d",
    )
    .expect("a fixed pattern")
});

/// What the names of saved outputs start with.
const SAVED: &str = "output";
/// How long a saved output is kept: a day's work may come back to it, and
/// the temporary folder can be in memory.
const SAVED_FOR: Duration = Duration::from_hours(24);
/// Characters the model sees of one long line: enough for any line of
/// code, a fraction of a minified file's or a data dump's.
const MAX_LINE: usize = 2_000;
/// Bytes kept of the start, and of the end, of each of a command's two
/// streams while it runs. More than any reader of the output shows, and
/// a fixed cost for a command that never stops printing.
const KEPT_BYTES: usize = 1024 * 1024;
/// How many of a command's last lines show where it has got to, when it
/// carries on in the background: its whole output comes when it ends.
const LATEST_LINES: usize = 15;

/// The most characters of each of those lines.
const LATEST_LINE: usize = 200;

/// How long a stopped command gets to end before it's killed.
const GRACE: Duration = Duration::from_secs(2);

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// It exited by itself, with its code (none when a signal ended it).
    Exited(Option<i32>),
    /// It ran past its time and was stopped.
    TimedOut,
    /// It was stopped.
    Stopped,
    /// It couldn't be started, with why.
    NotStarted(String),
}

/// A command's run: what it printed, standard error after standard output,
/// and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// What it printed, up to when it ended or was stopped. Of a stream
    /// longer than a couple of megabytes, the start and the end, with a
    /// line between them saying how much was left out.
    pub output: String,
    /// How it ended.
    pub ended: Ended,
}

/// What a command finds in its environment besides the host's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Surroundings {
    /// Variables it is given.
    pub set: BTreeMap<String, String>,
    /// Variables of the host's it doesn't get.
    pub unset: Vec<String>,
}

/// A command that was started, and may still be going.
///
/// Dropping it kills the command.
#[derive(Debug)]
pub struct Running {
    child: Child,
    /// Its process group, which holds everything it started.
    group: Option<i32>,
    out: Arc<Mutex<Kept>>,
    err: Arc<Mutex<Kept>>,
    /// The task reading what it prints, until its pipes close.
    readers: Option<JoinHandle<()>>,
}

impl Running {
    /// Starts `command` with `bash` in `cwd`, in the sandbox when it is
    /// `confined`.
    ///
    /// # Errors
    ///
    /// With why, when `bash` couldn't be started.
    pub fn start(command: &str, cwd: &Path, confined: Option<&Confined>) -> Result<Self, String> {
        Self::start_among(&Surroundings::default(), command, cwd, confined)
    }

    /// [`Self::start`], with `surroundings` in the command's environment.
    ///
    /// # Errors
    ///
    /// As [`Self::start`].
    pub fn start_among(
        surroundings: &Surroundings,
        command: &str,
        cwd: &Path,
        confined: Option<&Confined>,
    ) -> Result<Self, String> {
        let mut child = spawn(command, cwd, confined, surroundings)
            .map_err(|e| format!("Couldn't start bash: {e}"))?;
        let group = child.id().and_then(|id| i32::try_from(id).ok());
        let (out, err) = (Arc::default(), Arc::default());
        let (out_pipe, err_pipe) = (child.stdout.take(), child.stderr.take());
        let (out_kept, err_kept) = (Arc::clone(&out), Arc::clone(&err));
        let readers = tokio::spawn(async move {
            tokio::join!(
                read_into(out_pipe, &out_kept),
                read_into(err_pipe, &err_kept)
            );
        });
        Ok(Self {
            child,
            group,
            out,
            err,
            readers: Some(readers),
        })
    }

    /// Waits for the command to end, for at most `limit`.
    ///
    /// Returns how it ended, or `None` when `limit` passed first: the
    /// command is then still going, and can be waited for again. A
    /// command `stop` cancels is ended, with everything it started.
    pub async fn wait(
        &mut self,
        limit: Option<Duration>,
        stop: &CancellationToken,
    ) -> Option<Ended> {
        let ended = {
            let (readers, child) = (&mut self.readers, &mut self.child);
            let waiting = async {
                if let Some(reading) = readers.as_mut() {
                    // (A reader that failed just ends what we show.)
                    let _ = reading.await;
                    *readers = None;
                }
                child.wait().await
            };
            let limit = async {
                match limit {
                    Some(t) => tokio::time::sleep(t).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                status = waiting => Some(Ended::Exited(status.ok().and_then(|s| s.code()))),
                () = limit => None,
                () = stop.cancelled() => Some(Ended::Stopped),
            }
        };
        if ended == Some(Ended::Stopped) {
            self.end().await;
        }
        ended
    }

    /// How the command ended, once it has, without waiting for it.
    pub fn ended(&mut self) -> Option<Ended> {
        let status = self.child.try_wait().ok()??;
        Some(Ended::Exited(status.code()))
    }

    /// Ends the command and everything it started: asks first, then kills.
    pub async fn end(&mut self) {
        end_group(self.group).await;
    }

    /// What it printed so far, standard error after standard output.
    #[must_use]
    pub fn printed(&self) -> String {
        let text = |kept: &Mutex<Kept>| kept.lock().unwrap_or_else(PoisonError::into_inner).text();
        let (mut output, stderr) = (text(&self.out), text(&self.err));
        if !stderr.is_empty() {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str(&stderr);
        }
        output
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(readers) = &self.readers {
            readers.abort();
        }
    }
}

/// Runs `command` with `bash` in `cwd` until it ends, `timeout` passes or
/// `stop` is cancelled; a stopped command's process group is ended. It
/// runs in the sandbox when it is `confined`.
pub async fn execute(
    command: &str,
    cwd: &Path,
    confined: Option<&Confined>,
    timeout: Option<Duration>,
    stop: &CancellationToken,
) -> Ran {
    let mut running = match Running::start(command, cwd, confined) {
        Ok(running) => running,
        Err(why) => {
            return Ran {
                output: String::new(),
                ended: Ended::NotStarted(why),
            };
        }
    };
    let ended = if let Some(ended) = running.wait(timeout, stop).await {
        ended
    } else {
        running.end().await;
        Ended::TimedOut
    };
    // What was read so far: all of it, for a command that ended by itself.
    Ran {
        output: running.printed(),
        ended,
    }
}

/// Starts `command` with `bash` in `cwd`, in a process group of its own.
///
/// A `confined` one is started by the sandbox's helper, which becomes
/// `bash` once it has confined itself: the same process, in the same
/// group.
fn spawn(
    command: &str,
    cwd: &Path,
    confined: Option<&Confined>,
    surroundings: &Surroundings,
) -> std::io::Result<Child> {
    let mut cmd = match confined.map(Confined::wrapper) {
        Some((helper, args)) => {
            let mut cmd = Command::new(helper);
            cmd.args(args).arg("bash");
            cmd
        }
        None => Command::new("bash"),
    };
    cmd.arg("-c")
        .arg(command)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    for (key, value) in [
        ("PAGER", "cat"),
        ("GIT_PAGER", "cat"),
        ("GH_PAGER", "cat"),
        ("MANPAGER", "cat"),
        ("SYSTEMD_PAGER", ""),
        ("GIT_EDITOR", "false"),
        ("GIT_SEQUENCE_EDITOR", "false"),
        ("GIT_TERMINAL_PROMPT", "0"),
    ] {
        cmd.env(key, value);
    }
    for name in &surroundings.unset {
        cmd.env_remove(name);
    }
    cmd.envs(&surroundings.set);
    cmd.spawn()
}

/// The start and the end of what a stream gave, and how much it gave.
#[derive(Debug, Default)]
struct Kept {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    total: usize,
}

impl Kept {
    /// Takes the stream's next bytes.
    fn push(&mut self, mut bytes: &[u8]) {
        self.total += bytes.len();
        let room = KEPT_BYTES - self.head.len();
        let (first, rest) = bytes.split_at(room.min(bytes.len()));
        self.head.extend_from_slice(first);
        bytes = rest;
        // Of the rest, the last `KEPT_BYTES` stay.
        if bytes.len() >= KEPT_BYTES {
            self.tail.clear();
            bytes = &bytes[bytes.len() - KEPT_BYTES..];
        }
        let over = (self.tail.len() + bytes.len()).saturating_sub(KEPT_BYTES);
        self.tail.drain(..over);
        self.tail.extend(bytes);
    }

    /// What was kept, as text, saying how much was left out between.
    fn text(&self) -> String {
        let mut text = String::from_utf8_lossy(&self.head).into_owned();
        let left_out = self.total - self.head.len() - self.tail.len();
        if left_out > 0 {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            let _ = writeln!(text, "… ({left_out} bytes left out) …");
        }
        let (a, b) = self.tail.as_slices();
        text.push_str(&String::from_utf8_lossy(&[a, b].concat()));
        text
    }
}

/// Reads a pipe to its end into `kept`.
async fn read_into(pipe: Option<impl AsyncRead + Unpin + Send>, kept: &Mutex<Kept>) {
    let Some(mut pipe) = pipe else { return };
    let mut chunk = vec![0; 64 * 1024];
    // (A read error just ends what we show.)
    while let Ok(read @ 1..) = pipe.read(&mut chunk).await {
        kept.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(&chunk[..read]);
    }
}

/// Runs `command` in `cwd` for the model; never fails, since what went
/// wrong is output the model should read.
pub(crate) async fn run(
    command: &str,
    cwd: &Path,
    confined: Option<&Confined>,
    timeout_ms: u64,
    stop: &CancellationToken,
) -> Output {
    let limit = Some(Duration::from_millis(timeout_ms));
    let ran = execute(command, cwd, confined, limit, stop).await;
    shown(&ran, timeout_ms)
}

/// A command run for the model: ended, or still going.
#[derive(Debug)]
pub(crate) enum Within {
    /// It ended, or couldn't start: what the model reads of it.
    Ended(Output),
    /// It was still going when its time was up, and wasn't stopped.
    OutOfTime(Box<Running>),
    /// It was still going when a person asked not to wait for it.
    Asked(Box<Running>),
}

/// Runs `command` in `cwd` for the model, until `limit` passes or `asked`
/// resolves.
///
/// Like [`run`], except that a command still going then is handed back
/// as it is instead of being stopped.
pub(crate) async fn run_within(
    command: &str,
    cwd: &Path,
    confined: Option<&Confined>,
    limit: Duration,
    stop: &CancellationToken,
    asked: impl Future<Output = ()>,
) -> Within {
    let mut running = match Running::start(command, cwd, confined) {
        Ok(running) => running,
        Err(why) => return Within::Ended(said(why, None)),
    };
    let waited = tokio::select! {
        ended = running.wait(Some(limit), stop) => Some(ended),
        () = asked => None,
    };
    match waited {
        Some(Some(ended)) => {
            let ran = Ran {
                output: running.printed(),
                ended,
            };
            Within::Ended(shown(&ran, 0))
        }
        Some(None) => Within::OutOfTime(Box::new(running)),
        None => Within::Asked(Box::new(running)),
    }
}

/// Stops `running`, which had `timeout_ms` to run and outran them; what
/// the model reads of it.
pub(crate) async fn out_of_time(mut running: Running, timeout_ms: u64) -> Output {
    running.end().await;
    let ran = Ran {
        output: running.printed(),
        ended: Ended::TimedOut,
    };
    shown(&ran, timeout_ms)
}

/// The last of `text`, for a look at where a command has got to: its
/// last [`LATEST_LINES`] lines, long ones cut short.
#[must_use]
pub(crate) fn latest(text: &str) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let from = lines.len().saturating_sub(LATEST_LINES);
    let mut out = String::new();
    if from > 0 {
        let _ = writeln!(out, "… ({from} lines before these) …");
    }
    for line in &lines[from..] {
        let line: String = line.chars().take(LATEST_LINE).collect();
        let _ = writeln!(out, "{line}");
    }
    out.trim_end().to_owned()
}

/// What the model reads of `ran`, a command that had `timeout_ms` to run.
fn shown(ran: &Ran, timeout_ms: u64) -> Output {
    // What it printed is shown however it ended: a build that ran out of
    // time got somewhere first.
    let output = || fitted(&ran.output, &crate::web::saved_pages());
    let printed = |ending: String| {
        let mut shown = output();
        if !shown.is_empty() {
            shown.push('\n');
        }
        shown.push_str(&ending);
        shown
    };
    match &ran.ended {
        Ended::Exited(code) => {
            let mut shown = output();
            if shown.is_empty() {
                shown.push_str("(no output)");
            }
            if let Some(code) = code.filter(|c| *c != 0) {
                let _ = write!(shown, "\n(exit code {code})");
            }
            said(shown, *code)
        }
        Ended::TimedOut => said(
            printed(format!(
                "Stopped after {} s: it took too long.",
                timeout_ms / 1000
            )),
            None,
        ),
        Ended::Stopped => said(printed("Stopped.".to_owned()), None),
        Ended::NotStarted(why) => said(why.clone(), None),
    }
}

/// Ends process group `group` (the pid of a process started with
/// `process_group(0)`): asks it to stop, then kills what's left after a
/// moment. Nothing for none.
pub async fn end_group(group: Option<i32>) {
    if group.is_none() {
        return;
    }
    ask_to_end(group);
    tokio::time::sleep(GRACE).await;
    kill_group(group);
}

/// Asks what's in process group `group` to stop; nothing for none.
pub(crate) fn ask_to_end(group: Option<i32>) {
    signal(group, libc::SIGTERM);
}

/// Kills what's left in process group `group`; nothing for none.
pub(crate) fn kill_group(group: Option<i32>) {
    signal(group, libc::SIGKILL);
}

/// Sends `signal` to process group `group`; nothing for none.
fn signal(group: Option<i32>, signal: libc::c_int) {
    // (1 and 0 would name every process, and this one's own group.)
    let Some(pid) = group.filter(|pid| *pid > 1) else {
        return;
    };
    // SAFETY: `kill` takes plain integers; a negative pid names the process
    // group the command was started in, which only holds its processes.
    unsafe { libc::kill(-pid, signal) };
}

/// `line`, cut to [`MAX_LINE`] characters with a note of what was left out.
pub(super) fn short_line(line: &str) -> Cow<'_, str> {
    // (Bytes first: no shorter line has more characters than bytes.)
    if line.len() <= MAX_LINE {
        return Cow::Borrowed(line);
    }
    let count = line.chars().count();
    if count <= MAX_LINE {
        return Cow::Borrowed(line);
    }
    let start: String = line.chars().take(MAX_LINE).collect();
    Cow::Owned(format!(
        "{start}… ({} more characters on this line)",
        count - MAX_LINE
    ))
}

/// `text` as a model reads a command's output.
///
/// One too long to be read whole is cut to its start, its end and what
/// says that something failed in between, and saved under `spill`, so the
/// rest of it can be read without running the command again. Long lines
/// are cut short in either case.
#[must_use]
pub fn fitted(text: &str, spill: &Path) -> String {
    let lines: Vec<Cow<'_, str>> = text.lines().map(short_line).collect();
    if lines.len() <= MAX_LINES && bytes(&lines) <= MAX_BYTES {
        return lines.join("\n").trim_end().to_owned();
    }
    let mut shown = String::new();
    let mut next = 0;
    for part in kept(&lines) {
        if part.start > next {
            let _ = writeln!(
                shown,
                "… ({} lines left out: {} to {}) …",
                part.start - next,
                next + 1,
                part.start
            );
        }
        next = part.end;
        for line in &lines[part] {
            shown.push_str(line);
            shown.push('\n');
        }
    }
    let _ = match save(text, spill) {
        Some(path) => write!(
            shown,
            "(Cut: {} lines, saved in {}. Read what you need there instead of running it again.)",
            lines.len(),
            path.display()
        ),
        None => write!(shown, "(Cut: it has {} lines.)", lines.len()),
    };
    shown
}

/// How many bytes `lines` take, with their line ends.
fn bytes(lines: &[Cow<'_, str>]) -> usize {
    lines.iter().map(|line| line.len() + 1).sum()
}

/// What of a long output's `lines` is shown, in order: its start, its end
/// and, when it has them, the lines between that say something failed,
/// each with those around it.
fn kept(lines: &[Cow<'_, str>]) -> Vec<Range<usize>> {
    let (start, end) = edges(lines, MAX_BYTES / 2, MAX_BYTES / 2);
    if !lines[start..end].iter().any(|line| FAILURE.is_match(line)) {
        return vec![0..start, end..lines.len()];
    }
    // The start says least about a failure, so it makes the most room.
    let (start, end) = edges(lines, MAX_BYTES / 4, MAX_BYTES * 3 / 8);
    let mut failures = Vec::new();
    let mut room = MAX_BYTES * 3 / 8;
    let mut shown = start;
    for at in (start..end).filter(|at| FAILURE.is_match(&lines[*at])) {
        let part = at.saturating_sub(BEFORE).max(shown)..(at + 1 + AFTER).min(end);
        let size = bytes(lines.get(part.clone()).unwrap_or_default());
        if part.is_empty() || size > room {
            continue;
        }
        room -= size;
        shown = part.end;
        failures.push(part);
    }
    std::iter::once(0..start)
        .chain(failures)
        .chain(std::iter::once(end..lines.len()))
        .collect()
}

/// How many of `lines` fit in `head` bytes from the start, and where the
/// ones that fit in `tail` bytes to the end begin; half of [`MAX_LINES`]
/// each at most.
fn edges(lines: &[Cow<'_, str>], head: usize, tail: usize) -> (usize, usize) {
    fn fit<'a>(lines: impl Iterator<Item = &'a Cow<'a, str>>, mut room: usize) -> usize {
        lines
            .take(MAX_LINES / 2)
            .take_while(|line| {
                let left = room.checked_sub(line.len() + 1);
                room = left.unwrap_or(0);
                left.is_some()
            })
            .count()
    }
    let start = fit(lines.iter(), head);
    let end = fit(lines[start..].iter().rev(), tail);
    (start, lines.len() - end)
}

/// Saves a long output under `spill`; where it went, if it could be.
fn save(text: &str, spill: &Path) -> Option<PathBuf> {
    crate::web::private_folder(spill).ok()?;
    forget_old(spill);
    let path = spill.join(format!("{}.txt", crate::id::ascending_id(SAVED)));
    std::fs::write(&path, text).ok()?;
    Some(path)
}

/// Removes the outputs saved under `spill` longer than [`SAVED_FOR`] ago.
fn forget_old(spill: &Path) {
    let Ok(files) = std::fs::read_dir(spill) else {
        return;
    };
    for file in files.flatten() {
        let ours = file.file_name().to_string_lossy().starts_with(SAVED);
        let old = || file.metadata().ok()?.modified().ok()?.elapsed().ok();
        if ours && old().is_some_and(|age| age > SAVED_FOR) {
            // (One that can't be removed only takes up room.)
            let _ = std::fs::remove_file(file.path());
        }
    }
}

fn said(text: String, code: Option<i32>) -> Output {
    let mut metadata = Map::new();
    metadata.insert("output".to_owned(), json!(text));
    metadata.insert("exit".to_owned(), code.map_or(Value::Null, |c| json!(c)));
    Output {
        text,
        metadata,
        changed: Vec::new(),
        pictures: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn output_exit_codes_and_timeouts() {
        let dir = tempfile::tempdir().expect("dir");
        let stop = CancellationToken::new();
        let out = run(
            "echo hi; echo oops >&2; exit 3",
            dir.path(),
            None,
            10_000,
            &stop,
        )
        .await;
        assert_eq!(out.text, "hi\noops\n(exit code 3)");
        let slow = run("sleep 30", dir.path(), None, 100, &stop).await;
        assert!(slow.text.starts_with("Stopped after"), "{}", slow.text);
    }

    #[tokio::test]
    async fn a_command_out_of_time_keeps_what_it_printed() {
        let dir = tempfile::tempdir().expect("dir");
        let stop = CancellationToken::new();
        let slow = run(
            "echo compiled 3 of 9; sleep 30",
            dir.path(),
            None,
            300,
            &stop,
        )
        .await;
        assert_eq!(
            slow.text,
            "compiled 3 of 9\nStopped after 0 s: it took too long."
        );
        // Stopped by the person, too.
        let stopping = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stopping.cancel();
        });
        let stopped = run("echo halfway; sleep 30", dir.path(), None, 60_000, &stop).await;
        assert_eq!(stopped.text, "halfway\nStopped.");
    }

    #[tokio::test]
    async fn endless_output_takes_a_fixed_amount_of_memory() {
        let dir = tempfile::tempdir().expect("dir");
        let stop = CancellationToken::new();
        // 20 MB of numbered lines, then one last line.
        let command = "seq 1 2600000; echo the end";
        let ran = execute(
            command,
            dir.path(),
            None,
            Some(Duration::from_secs(60)),
            &stop,
        )
        .await;
        assert_eq!(ran.ended, Ended::Exited(Some(0)));
        assert!(
            ran.output.len() < 2 * KEPT_BYTES + 100,
            "{}",
            ran.output.len()
        );
        assert!(ran.output.starts_with("1\n2\n3\n"));
        assert!(ran.output.ends_with("2600000\nthe end\n"));
        assert!(ran.output.contains(" bytes left out) …\n"));

        let shown = fitted(&ran.output, &dir.path().join("saved"));
        assert!(shown.len() <= MAX_BYTES + 300, "{}", shown.len());
        assert!(shown.starts_with("1\n"), "{shown}");
        assert!(shown.contains("\nthe end\n(Cut: "), "{shown}");
    }

    #[test]
    fn what_is_kept_of_a_stream_is_its_start_and_end() {
        let mut kept = Kept::default();
        kept.push(b"abc");
        kept.push(b"def");
        assert_eq!((kept.text().as_str(), kept.total), ("abcdef", 6));
        // Past the start's share, only the newest bytes stay.
        let mut long = Kept::default();
        long.push(&vec![b'a'; KEPT_BYTES]);
        long.push(&vec![b'b'; KEPT_BYTES + 10]);
        long.push(b"cd");
        assert_eq!(long.tail.len(), KEPT_BYTES);
        assert_eq!(long.total, 2 * KEPT_BYTES + 12);
        let text = long.text();
        assert!(text.contains("\n… (12 bytes left out) …\n"), "no note");
        assert!(text.starts_with("aaa") && text.ends_with("bbcd"));
    }

    #[test]
    fn one_very_long_line_is_cut_not_dropped() {
        let line = "x".repeat(50_000);
        let shown = fitted(&format!("before\n{line}\nafter\n"), Path::new("/nowhere"));
        assert!(shown.starts_with("before\nxxx"), "{}", &shown[..40]);
        assert!(shown.contains("… (48000 more characters on this line)"));
        assert!(shown.ends_with("\nafter"));
        assert!(shown.len() < 2 * MAX_LINE + 200);
        assert_eq!(short_line("short"), "short");
    }

    /// `count` numbered lines of 40 bytes, line `at` replaced by `with`.
    fn log(count: usize, at: usize, with: &str) -> String {
        (1..=count)
            .map(|i| {
                if i == at {
                    format!("{with}\n")
                } else {
                    format!("{:<39}\n", format!("line {i}"))
                }
            })
            .collect()
    }

    /// The path a cut output names.
    fn saved_in(shown: &str) -> PathBuf {
        let (_, rest) = shown.split_once(" lines, saved in ").expect("a path");
        PathBuf::from(rest.split_once(". Read").expect("its end").0)
    }

    #[test]
    fn a_long_output_is_cut_and_saved_whole() {
        let spill = tempfile::tempdir().expect("scratch");
        let text = log(2000, 0, "");
        let shown = fitted(&text, spill.path());
        assert!(shown.starts_with("line 1 "), "{shown}");
        assert!(shown.contains("\nline 2000 "), "{shown}");
        assert!(shown.len() <= MAX_BYTES + 300, "{}", shown.len());
        assert_eq!(
            std::fs::read_to_string(saved_in(&shown)).expect("saved"),
            text
        );
        // The gap says which lines to read there.
        let (before, gap) = shown.split_once(" lines left out: ").expect("a gap");
        let (from, to) = gap
            .split_once(") …")
            .expect("its end")
            .0
            .split_once(" to ")
            .expect("lines");
        let (from, to): (usize, usize) = (from.parse().expect("from"), to.parse().expect("to"));
        assert!(
            before.ends_with(&format!("… ({}", to - from + 1)),
            "{before}"
        );
        assert!(before.contains(&format!("line {} ", from - 1)));
        assert!(!before.contains(&format!("line {from} ")));
        assert!(gap.contains(&format!("line {} ", to + 1)));
    }

    #[test]
    fn an_output_within_the_cap_is_shown_as_it_is() {
        let text = log(400, 200, "error: it failed");
        assert_eq!(fitted(&text, Path::new("/nowhere")), text.trim_end());
    }

    #[test]
    fn a_long_output_shows_the_failure_in_its_middle() {
        let spill = tempfile::tempdir().expect("scratch");
        for failure in [
            "error[E0308]: mismatched types",
            "src/main.c:3:5: error: expected ';'",
            "test parses_dates ... FAILED",
            "E   assert 3 == 4",
            "ValueError: no such day",
            "make: *** [Makefile:12: all] Error 2",
            "thread 'main' panicked at src/lib.rs:4:5:",
        ] {
            let shown = fitted(&log(3000, 1500, failure), spill.path());
            for line in ["line 1498 ", failure, "line 1505 ", "line 3000 "] {
                assert!(shown.contains(line), "{failure}: no {line}");
            }
            assert!(!shown.contains("line 1520 "), "{failure}");
            assert!(shown.len() <= MAX_BYTES + 400, "{}", shown.len());
        }
        for fine in [
            "test result: ok. 12 passed; 0 failed; 0 ignored",
            "        except ValueError as error:",
            "   Compiling thiserror v2.0.17",
            "0 errors, 2 warnings",
        ] {
            assert!(!FAILURE.is_match(fine), "{fine}");
        }
    }

    #[test]
    fn many_failures_stay_within_the_cap() {
        let text = "error: this one again, in words of some length\n".repeat(20_000);
        let shown = fitted(&text, Path::new("/proc/nowhere"));
        assert!(shown.len() <= MAX_BYTES + 400, "{}", shown.len());
        assert!(shown.ends_with("(Cut: it has 20000 lines.)"), "{shown}");
    }

    #[test]
    fn saved_outputs_are_forgotten_after_a_while_and_other_files_stay() {
        let spill = tempfile::tempdir().expect("scratch");
        let days_ago = std::time::SystemTime::now() - 3 * SAVED_FOR;
        for name in ["output_old.txt", "web_old-page.md"] {
            let file = std::fs::File::create(spill.path().join(name)).expect("a file");
            file.set_modified(days_ago).expect("its time");
        }
        let fresh = saved_in(&fitted(&log(2000, 0, ""), spill.path()));
        assert!(fresh.exists());
        assert!(!spill.path().join("output_old.txt").exists());
        assert!(spill.path().join("web_old-page.md").exists());
    }
}
