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

/// Starts the service unless one already answers, and returns it.
///
/// The new service runs on its own, with a random port and password; its
/// output goes to `server.log` beside the registration. On macOS launchd
/// runs it; elsewhere it's a process in its own process group.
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
    let started = {
        let folder = folder.clone();
        tokio::task::spawn_blocking(move || begin(&program, &folder))
            .await
            .map_err(|e| format!("Couldn't start the service: {e}"))??
    };
    let deadline = tokio::time::Instant::now() + START_WAIT;
    while tokio::time::Instant::now() < deadline {
        if let Some(registration) = read().filter(|r| started.is_none_or(|pid| r.pid == pid))
            && answers(&registration).await
        {
            return Ok(registration);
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
/// and returns its process ID when this call started the process itself.
fn begin(program: &Path, folder: &Path) -> Result<Option<u32>, String> {
    #[cfg(target_os = "macos")]
    if managed() {
        return launchd::start(program, folder).map(|()| None);
    }
    spawn(program, folder).map(Some)
}

/// What [`spawn`] starts the service with: a port of its own choosing, its
/// password on standard input, registered for clients to find, with the
/// login shell's `PATH`.
const SPAWN_ARGUMENTS: [&str; 6] = [
    "serve",
    "--port",
    "0",
    "--register",
    "--password-stdin",
    "--login-path",
];

/// Starts `program` as a process of its own that outlives this one, and
/// returns its process ID.
fn spawn(program: &Path, folder: &Path) -> Result<u32, String> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("server.log"))
        .map_err(|e| format!("Couldn't open the log: {e}"))?;
    let errors = log
        .try_clone()
        .map_err(|e| format!("Couldn't open the log: {e}"))?;
    let mut child = {
        use std::os::unix::process::CommandExt as _;
        std::process::Command::new(program)
            // With the login shell's `PATH`: a window opened from the
            // desktop's launcher hands down the session's, which on some
            // systems lacks the user's own folders (`~/.local/bin`), so
            // the programs they installed there wouldn't be found.
            .args(SPAWN_ARGUMENTS)
            .stdin(std::process::Stdio::piped())
            .stdout(log)
            .stderr(errors)
            .process_group(0)
            .spawn()
            .map_err(|e| format!("Couldn't start the service: {e}"))?
    };
    // The password goes down a pipe, not into the service's environment,
    // where any program of this user could read it for as long as it runs.
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| "Couldn't reach the service to start it.".to_owned())?;
    std::io::Write::write_all(&mut input, format!("{}\n", password()?).as_bytes())
        .map_err(|e| format!("Couldn't start the service: {e}"))?;
    drop(input);
    // Dropping the handle leaves the process running, which is the aim.
    Ok(child.id())
}

/// The `PATH` the user's login shell `shell` ends up with, start-up files
/// read; `None` when it doesn't say in time.
///
/// A server launchd starts has launchd's `PATH`, which lacks everything
/// the user installed (Homebrew, language toolchains): the commands an
/// agent runs need the one a terminal would have.
#[must_use]
pub fn login_path(shell: &Path) -> Option<String> {
    use std::io::Read as _;
    // (Interactive too: many keep their `PATH` in the interactive file.)
    let mut child = std::process::Command::new(shell)
        .args(["-l", "-i", "-c"])
        .arg(format!(r#"printf '\n%s%s\n' {PATH_MARK} "$PATH""#))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut output = child.stdout.take()?;
    let (said, heard) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        // (What was read before an error still counts.)
        let _ = output.read_to_string(&mut text);
        let _ = said.send(text);
    });
    let text = heard.recv_timeout(LOGIN_SHELL_WAIT).ok();
    if text.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let _ = reader.join();
    text?
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(PATH_MARK))
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// A stand-in shell in `folder` that runs `script` whatever it's asked.
    fn shell(folder: &Path, script: &str) -> PathBuf {
        let path = folder.join("shell");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("the shell");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("runs");
        path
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
    }

    #[test]
    fn a_shell_that_says_nothing_useful_gives_no_path() {
        let folder = tempfile::tempdir().expect("a folder");
        assert_eq!(login_path(&shell(folder.path(), "echo hello")), None);
        assert_eq!(login_path(&folder.path().join("no-such-shell")), None);
    }
}
