//! The background service: one `harlo-server` per person on a computer,
//! started by whichever client needs it first and left running.
//!
//! A running service records where it listens and its password in
//! `$XDG_STATE_HOME/harlo/service.json` (or `~/.local/state/harlo/…`),
//! readable only by its owner; clients find it there.
//!
//! On macOS the service is a launchd agent ([`launchd`]), which also
//! starts it at login and after a crash; elsewhere it's a process of its
//! own that `service start` leaves behind. [`MANAGER_VARIABLE`] set to
//! `none` asks for the latter everywhere.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
mod launchd;

/// How long `service start` waits for a new service to answer.
const START_WAIT: Duration = Duration::from_secs(15);

/// The environment variable that turns the system's service manager off.
///
/// Set to `none`, `service start` runs the server as a plain process even
/// where the system has a service manager Harlo uses. Tests set it: their
/// servers are theirs to stop.
pub const MANAGER_VARIABLE: &str = "HARLO_SERVICE_MANAGER";

/// How long the login shell may take to say what its `PATH` is.
const LOGIN_SHELL_WAIT: Duration = Duration::from_secs(10);

/// What the login shell prints before its `PATH`, to tell it from
/// whatever the shell's own start-up files print.
const PATH_MARK: &str = "__harlo_path__";

/// A running service, as its registration records it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Registration {
    /// Its base URL, such as `http://127.0.0.1:41234`.
    pub url: String,
    /// The password clients send.
    pub password: Option<String>,
    /// The server's version.
    pub version: String,
    /// Its process ID.
    pub pid: u32,
}

/// The folder the service keeps its registration and log in.
#[must_use]
pub fn state_folder() -> PathBuf {
    // (Without a home folder, under the folder the server runs in.)
    harlo_core::paths::state().unwrap_or_else(|| PathBuf::from(".local/state/harlo"))
}

/// The registration file.
#[must_use]
pub fn registration_path() -> PathBuf {
    state_folder().join("service.json")
}

/// Records this process as the running service.
///
/// # Errors
///
/// When the file can't be written.
pub fn register(registration: &Registration) -> Result<(), String> {
    let path = registration_path();
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("Couldn't make {}: {e}", folder.display()))?;
    let text = serde_json::to_string_pretty(registration)
        .map_err(|e| format!("Couldn't write the registration: {e}"))?;
    // Written beside and renamed, readable by its owner only: it holds the password.
    let partial = folder.join(format!("service.json.{}", std::process::id()));
    write_private(&partial, &text)
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|e| format!("Couldn't write {}: {e}", path.display()))
}

/// Writes `text` to `path`, readable and writable by its owner only.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())
}

/// Removes the registration if it's still this process's.
pub fn unregister() {
    let path = registration_path();
    if read().is_some_and(|r| r.pid == std::process::id()) {
        let _ = std::fs::remove_file(path);
    }
}

/// The registration, if there's one that reads.
#[must_use]
pub fn read() -> Option<Registration> {
    let text = std::fs::read_to_string(registration_path()).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether the service `registration` names answers.
async fn answers(registration: &Registration) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        // It's on this computer, which no proxy could reach.
        .no_proxy()
        .build()
    else {
        return false;
    };
    client
        .get(format!("{}/api/info", registration.url))
        .basic_auth("harlo", registration.password.as_deref())
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

/// The running service, if one answers.
pub async fn running() -> Option<Registration> {
    let registration = read()?;
    answers(&registration).await.then_some(registration)
}

/// A new random password.
///
/// # Errors
///
/// When the system has no randomness to give.
pub fn password() -> Result<String, String> {
    let mut bytes = [0_u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| format!("No randomness for a password: {e}"))?;
    Ok(bytes.iter().fold(String::new(), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    }))
}

/// The file a start holds locked while it looks for a running service
/// and brings one up, in `folder`; the lock goes when the file is dropped.
///
/// Blocks while another start holds it.
fn start_lock(folder: &Path) -> Result<std::fs::File, String> {
    let path = folder.join("service.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
    file.lock()
        .map_err(|e| format!("Couldn't lock {}: {e}", path.display()))?;
    Ok(file)
}

/// How long a server waits for one that's stopping to let go of the data.
const HOLD_WAIT: Duration = Duration::from_secs(10);

/// How long until one that still answers isn't taken to be stopping: a
/// little longer than a server takes to.
const STOPPING: Duration = Duration::from_secs(3);

/// Takes the data around `database` for this process: two servers on the
/// same data would run the same sessions and schedules twice.
///
/// The data is let go when the returned file is dropped, or this process
/// ends however it does. It's `None` where the disk has no locks.
///
/// # Errors
///
/// When another server still has it after a wait.
pub async fn hold(database: &Path) -> Result<Option<std::fs::File>, String> {
    hold_within(database, HOLD_WAIT).await
}

async fn hold_within(database: &Path, wait: Duration) -> Result<Option<std::fs::File>, String> {
    let folder = database.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("Couldn't make {}: {e}", folder.display()))?;
    let path = folder.join("server.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
    let asked = tokio::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(e)) => {
                tracing::warn!(name: "service.unlocked", error = %e, "the data can't be locked");
                return Ok(None);
            }
        }
        let waited = asked.elapsed();
        if waited >= wait || (waited >= STOPPING && running().await.is_some()) {
            return Err(format!(
                "Another harlo-server is running on the data in {}.",
                folder.display()
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What a service that ended as it started said last, from its log.
fn last_words(folder: &Path) -> String {
    let log = folder.join("server.log");
    std::fs::read_to_string(&log)
        .ok()
        .and_then(|text| text.lines().next_back().map(str::to_owned))
        .filter(|line| !line.trim().is_empty())
        .unwrap_or_else(|| format!("The service stopped at once; see {}", log.display()))
}

/// Starts the service unless one already answers, and returns it.
///
/// The new service runs on its own, with a random port and password; its
/// output goes to `server.log` beside the registration. On macOS launchd
/// runs it; elsewhere it's a process in a session of its own.
///
/// Starts asked for at the same moment (a window and its phone bridge
/// both find no service as they open) bring up one service between them:
/// one start runs at a time, and the next finds what it started.
///
/// # Errors
///
/// When it can't be started, or doesn't answer in time.
pub async fn start() -> Result<Registration, String> {
    if let Some(registration) = running().await {
        return Ok(registration);
    }
    let program =
        std::env::current_exe().map_err(|e| format!("Couldn't find harlo-server itself: {e}"))?;
    let folder = state_folder();
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("Couldn't make {}: {e}", folder.display()))?;
    // Held until this start's service answers, or it gives up.
    let _one_at_a_time = {
        let folder = folder.clone();
        tokio::task::spawn_blocking(move || start_lock(&folder))
            .await
            .map_err(|e| format!("Couldn't wait for another start: {e}"))??
    };
    // (Another start may have brought one up while this one waited.)
    if let Some(registration) = running().await {
        return Ok(registration);
    }
    let mut started = {
        let folder = folder.clone();
        tokio::task::spawn_blocking(move || begin(&program, &folder))
            .await
            .map_err(|e| format!("Couldn't start the service: {e}"))??
    };
    let deadline = tokio::time::Instant::now() + START_WAIT;
    while tokio::time::Instant::now() < deadline {
        let its = |r: &Registration| started.as_ref().is_none_or(|child| r.pid == child.id());
        if let Some(registration) = read().filter(its)
            && answers(&registration).await
        {
            return Ok(registration);
        }
        if let Some(child) = &mut started
            && let Ok(Some(_ended)) = child.try_wait()
        {
            return Err(last_words(&folder));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(format!(
        "The service didn't answer within {} s; see {}",
        START_WAIT.as_secs(),
        folder.join("server.log").display()
    ))
}

/// Whether launchd runs the service: it does unless [`MANAGER_VARIABLE`]
/// says `none`.
#[cfg(target_os = "macos")]
fn managed() -> bool {
    std::env::var_os(MANAGER_VARIABLE).is_none_or(|v| v != "none")
}

/// Brings up `program` as the service that keeps its state in `folder`,
/// and returns the process when this call started it itself.
fn begin(program: &Path, folder: &Path) -> Result<Option<std::process::Child>, String> {
    #[cfg(target_os = "macos")]
    if managed() {
        return launchd::start(program, folder).map(|()| None);
    }
    spawn(program, folder).map(Some)
}

/// What [`spawn`] starts the service with: a port of its own choosing, its
/// password on standard input, registered for clients to find, with the
/// login shell's `PATH`.
const SPAWN_ARGUMENTS: [&str; 7] = [
    "serve",
    "--port",
    "0",
    "--register",
    "--password-stdin",
    "--login-path",
    DETACH_FLAG,
];

/// The `serve` flag that has the server leave the session it was started
/// in, with its terminal.
pub const DETACH_FLAG: &str = "--detach";

/// Puts this process in a session of its own, without a terminal.
///
/// Closing the terminal the service was started from doesn't end it then,
/// and an interactive shell it starts, as [`login_path`] does, doesn't
/// stop to wait for that terminal. A process that leads a group already
/// stays where it is.
pub fn detach() {
    // (The only failure is that of a group's leader.)
    let _ = rustix::process::setsid();
}

/// Starts `program` as a process of its own that outlives this one:
/// dropping what's returned leaves it running.
fn spawn(program: &Path, folder: &Path) -> Result<std::process::Child, String> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("server.log"))
        .map_err(|e| format!("Couldn't open the log: {e}"))?;
    let errors = log
        .try_clone()
        .map_err(|e| format!("Couldn't open the log: {e}"))?;
    let mut child = std::process::Command::new(program)
        // With the login shell's `PATH`: a window opened from the
        // desktop's launcher hands down the session's, which on some
        // systems lacks the user's own folders (`~/.local/bin`), so
        // the programs they installed there wouldn't be found.
        //
        // (It leaves this process's group itself, with its session: see
        // [`detach`]. As a group's leader it couldn't.)
        .args(SPAWN_ARGUMENTS)
        .stdin(std::process::Stdio::piped())
        .stdout(log)
        .stderr(errors)
        .spawn()
        .map_err(|e| format!("Couldn't start the service: {e}"))?;
    // The password goes down a pipe, not into the service's environment,
    // where any program of this user could read it for as long as it runs.
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| "Couldn't reach the service to start it.".to_owned())?;
    std::io::Write::write_all(&mut input, format!("{}\n", password()?).as_bytes())
        .map_err(|e| format!("Couldn't start the service: {e}"))?;
    drop(input);
    Ok(child)
}

/// The `PATH` the user's login shell `shell` ends up with, start-up files
/// read; `None` when it doesn't say in time.
///
/// A server launchd starts has launchd's `PATH`, which lacks everything
/// the user installed (Homebrew, language toolchains): the commands an
/// agent runs need the one a terminal would have.
///
/// Whatever the start-up files leave running may keep the shell's output
/// open, so it's read only up to the answer.
#[must_use]
pub fn login_path(shell: &Path) -> Option<String> {
    login_path_within(shell, LOGIN_SHELL_WAIT)
}

fn login_path_within(shell: &Path, wait: Duration) -> Option<String> {
    use std::io::BufRead as _;
    // (Interactive too: many keep their `PATH` in the interactive file.)
    let mut child = std::process::Command::new(shell)
        .args(["-l", "-i", "-c"])
        .arg(format!(r#"printf '\n%s%s\n' {PATH_MARK} "$PATH""#))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let output = std::io::BufReader::new(child.stdout.take()?);
    let (said, heard) = std::sync::mpsc::channel();
    // Not waited for: it may read on for as long as something the shell
    // left running keeps the output open.
    std::thread::spawn(move || {
        let path = output
            .split(b'\n')
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix(PATH_MARK.as_bytes()).map(<[u8]>::to_vec));
        let _ = said.send(path);
    });
    let path = heard.recv_timeout(wait).ok().flatten();
    // It said all it was asked for, or it won't.
    let _ = child.kill();
    let _ = child.wait();
    String::from_utf8(path?)
        .ok()
        .filter(|path| !path.is_empty())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// A stand-in shell in `folder` that runs `script` whatever it's asked.
    fn shell(folder: &Path, script: &str) -> PathBuf {
        let path = folder.join("shell");
        std::fs::write(
            &path,
            format!("#!/bin/sh\n[ -n \"$HARLO_TEST_PROBE\" ] && exit\n{script}\n"),
        )
        .expect("the shell");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("runs");
        // A program another test starts at this moment holds the file open
        // for writing until it's running, and the system starts no such file.
        while let Err(e) = std::process::Command::new(&path)
            .env("HARLO_TEST_PROBE", "1")
            .stdout(std::process::Stdio::null())
            .status()
        {
            assert_eq!(e.kind(), std::io::ErrorKind::ExecutableFileBusy, "{e}");
            std::thread::sleep(Duration::from_millis(1));
        }
        path
    }

    #[tokio::test]
    async fn one_server_has_the_data_at_a_time() {
        let folder = tempfile::tempdir().expect("a folder");
        let database = folder.path().join("harlo/server.db");
        let first = hold(&database).await.expect("free");
        assert!(first.is_some(), "it's locked");
        let second = hold_within(&database, Duration::from_millis(100)).await;
        assert!(second.expect_err("taken").contains("Another harlo-server"));
        // One that starts as the other stops waits for it.
        let (freed, ()) = tokio::join!(hold(&database), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(first);
        });
        assert!(freed.expect("free again").is_some());
    }

    #[test]
    fn a_shell_that_leaves_something_running_still_says_its_path() {
        let folder = tempfile::tempdir().expect("a folder");
        // The program left behind keeps the output open.
        let leaves = shell(folder.path(), "sleep 20 & PATH=/opt/bin; eval \"$4\"");
        let asked = std::time::Instant::now();
        assert_eq!(login_path(&leaves).as_deref(), Some("/opt/bin"));
        // One that never answers is given up on, whatever it left running.
        let hangs = shell(folder.path(), "sleep 20 & sleep 20");
        assert_eq!(login_path_within(&hangs, Duration::from_millis(200)), None);
        assert!(asked.elapsed() < Duration::from_secs(10), "neither waits");
    }

    #[test]
    fn the_login_shells_path_is_read_past_what_its_start_up_prints() {
        let folder = tempfile::tempdir().expect("a folder");
        // As asked: the real command, after a greeting of the shell's own.
        let chatty = shell(
            folder.path(),
            "echo 'Welcome back!'; PATH=/opt/tools/bin:/usr/bin; eval \"$4\"",
        );
        assert_eq!(
            login_path(&chatty).as_deref(),
            Some("/opt/tools/bin:/usr/bin")
        );
    }

    #[test]
    fn a_service_started_by_hand_takes_the_login_shells_path() {
        // A window opened from the desktop's launcher has the session's
        // `PATH`, which can lack `~/.local/bin`.
        assert!(SPAWN_ARGUMENTS.contains(&"--login-path"));
        assert!(SPAWN_ARGUMENTS.contains(&"--password-stdin"));
        assert!(SPAWN_ARGUMENTS.contains(&DETACH_FLAG));
    }

    #[test]
    fn a_shell_that_says_nothing_useful_gives_no_path() {
        let folder = tempfile::tempdir().expect("a folder");
        assert_eq!(login_path(&shell(folder.path(), "echo hello")), None);
        assert_eq!(login_path(&folder.path().join("no-such-shell")), None);
    }
}
