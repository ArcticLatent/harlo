//! Following Harlo's server on another computer over SSH.
//!
//! Harlo reads that computer's server registration, starts the
//! server there when none runs (as on this computer; it never stops it),
//! and opens a tunnel from a local port to it.
//!
//! It runs the system's `ssh`, so the user's SSH config, keys, agent and
//! jump hosts apply as they do in a terminal. A computer is given as what
//! follows `ssh` on the command line: `buildbox`, `me@10.0.0.5`, or
//! `-p 2222 me@host`.

// Rust guideline compliant 2026-10-09

use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use futures_util::Stream;
use harlo_client::{SharedService, parse_registration};
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;

/// Returns the SSH config Harlo offers hosts from: `~/.ssh/config`.
#[must_use]
pub fn config_file() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".ssh").join("config"))
}

/// Returns the hosts the SSH config at `path` names, in order, each once.
///
/// Patterns with wildcards (`*`, `?`) and negated ones name no single
/// computer and are left out. `Include` lines are followed, relative to
/// the folder `path` sits in. A missing or unreadable file names none.
#[must_use]
pub fn config_hosts(path: &Path) -> Vec<String> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut config = ssh2_config::SshConfig::default();
    // Includes resolve against the home holding `.ssh`.
    if let Some(home) = path.parent().and_then(Path::parent) {
        config = config.home_dir(home);
    }
    let rules = ssh2_config::ParseRule::ALLOW_UNKNOWN_FIELDS
        | ssh2_config::ParseRule::ALLOW_UNSUPPORTED_FIELDS;
    let Ok(config) = config.parse(&mut BufReader::new(file), rules) else {
        return Vec::new();
    };
    let mut hosts: Vec<String> = Vec::new();
    for clause in config.get_hosts().iter().flat_map(|h| &h.pattern) {
        let name = &clause.pattern;
        if clause.negated || name.contains(['*', '?']) || hosts.contains(name) {
            continue;
        }
        hosts.push(name.clone());
    }
    hosts
}

/// How long the tunnel may take to open.
const TUNNEL_WAIT: Duration = Duration::from_secs(20);

/// How long reading the registration or starting the service may take.
const COMMAND_WAIT: Duration = Duration::from_secs(60);

/// The options every `ssh` run gets: never ask in a terminal Harlo doesn't
/// have, and notice a dead connection.
const OPTIONS: [&str; 6] = [
    "-o",
    "BatchMode=yes",
    "-o",
    "ServerAliveInterval=15",
    "-o",
    "ServerAliveCountMax=3",
];

/// Reads the registration of `${XDG_STATE_HOME:-~/.local/state}/harlo/service.json`.
const READ_REGISTRATION: &str =
    r#"cat "${XDG_STATE_HOME:-$HOME/.local/state}/harlo/service.json" 2>/dev/null || true"#;

/// Starts Harlo's server, finding the program where its installer puts it
/// too, as a non-interactive SSH session's `PATH` may lack it.
const START_COMMAND: &str =
    r#"PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"; harlo-server service start"#;

/// Prints where Harlo's server is, looking where its installer puts it
/// too; nothing when it isn't there.
const FIND_COMMAND: &str =
    r#"PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"; command -v harlo-server || true"#;

/// Prints the system and processor `target` runs, as `Linux x86_64`.
const PLATFORM_COMMAND: &str = "uname -sm";

/// Prints the home folder there.
const HOME_COMMAND: &str = r#"printf %s "$HOME""#;

/// Takes Harlo's server from its input and puts it in `~/.local/bin`, where
/// [`START_COMMAND`] finds it. `SIZE` is its size in bytes.
///
/// It is written beside its place first, and moved there only whole and
/// once it runs on that computer; whatever stops it leaves nothing behind.
const INSTALL_COMMAND: &str = r#"set -e
bin="$HOME/.local/bin"
mkdir -p "$bin"
part="$bin/harlo-server.part.$$"
trap 'rm -f "$part"' EXIT
cat > "$part"
[ "$(wc -c < "$part")" -eq SIZE ] || { echo "the copy was cut short" >&2; exit 1; }
chmod 755 "$part"
said=$("$part" --version 2>&1) || { echo "it doesn't run there: $said" >&2; exit 1; }
mv -f "$part" "$bin/harlo-server""#;

/// Takes Harlo's server from its input and puts it in place of the one in
/// `~/.local/bin`, which it stops first and starts again after. `SIZE` is
/// its size in bytes and `SERVER_PID` the running server's process, or 0.
///
/// Nothing is stopped until the new one is there whole and runs on that
/// computer. A server running from anywhere else is one Harlo didn't
/// install, and is left alone. If the new one doesn't start, the earlier
/// one is put back and started.
const UPDATE_COMMAND: &str = r#"set -e
bin="$HOME/.local/bin"
own="$bin/harlo-server"
[ -x "$own" ] || { echo "Harlo installed no server there" >&2; exit 1; }
part="$bin/harlo-server.part.$$"
old="$bin/harlo-server.old.$$"
trap 'rm -f "$part"' EXIT
cat > "$part"
[ "$(wc -c < "$part")" -eq SIZE ] || { echo "the copy was cut short" >&2; exit 1; }
chmod 755 "$part"
said=$("$part" --version 2>&1) || { echo "it doesn't run there: $said" >&2; exit 1; }
pid=SERVER_PID
if [ "$pid" -gt 0 ] && kill -0 "$pid" 2>/dev/null; then
  running=$(readlink "/proc/$pid/exe" 2>/dev/null || ps -o comm= -p "$pid" 2>/dev/null || true)
  real="$(cd "$bin" && pwd -P)/harlo-server"
  case "$running" in
    "$real"|"$real (deleted)") ;;
    *) echo "the server there runs from ${running:-another place}, where Harlo didn't put it" >&2; exit 1 ;;
  esac
  kill -TERM "$pid"
  n=0
  while kill -0 "$pid" 2>/dev/null; do
    n=$((n + 1))
    [ "$n" -le 150 ] || { echo "the server there didn't stop in time" >&2; exit 1; }
    sleep 0.1
  done
fi
mv -f "$own" "$old"
mv -f "$part" "$own"
if "$own" service start > /dev/null 2>&1; then
  rm -f "$old"
else
  mv -f "$old" "$own"
  "$own" service start > /dev/null 2>&1 || true
  echo "the new server didn't start there; the earlier one is back" >&2
  exit 1
fi"#;

/// Prints the version and the SHA-256 of the server Harlo installed
/// there, a line each; nothing when it installed none.
const COMPARE_COMMAND: &str = r#"own="$HOME/.local/bin/harlo-server"
[ -x "$own" ] || exit 0
"$own" --version 2>/dev/null || echo unknown
sha256sum "$own" 2>/dev/null || shasum -a 256 "$own""#;

/// How much of the program is handed to `ssh` at a time.
const CHUNK: usize = 256 * 1024;

/// How much of what the other computer said of a failure is shown.
const SAID_MOST: usize = 300;

/// `target`'s words, as `ssh` takes them.
///
/// # Errors
///
/// When `target` is empty or its quotes don't close.
pub fn words(target: &str) -> Result<Vec<String>, String> {
    let words = shell_words::split(target).map_err(|e| format!("Couldn't read that: {e}."))?;
    if words.is_empty() {
        return Err("Give a computer to reach, as for ssh.".to_owned());
    }
    Ok(words)
}

/// The computer `target` names: its last word, such as `me@host`.
#[must_use]
pub fn destination(target: &str) -> String {
    shell_words::split(target)
        .ok()
        .and_then(|words| words.last().cloned())
        .unwrap_or_else(|| target.trim().to_owned())
}

/// `command` as one word for the shell `ssh` hands its command to.
fn shell(command: &str) -> String {
    format!("sh -c '{}'", command.replace('\'', r"'\''"))
}

/// Runs `command` on `target` with the shell there; gives what it printed.
async fn run(target: &str, command: &str) -> Result<String, String> {
    let mut ssh = tokio::process::Command::new("ssh");
    ssh.args(OPTIONS)
        .args(words(target)?)
        .arg("--")
        .arg(shell(command))
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(COMMAND_WAIT, ssh.output())
        .await
        .map_err(|_elapsed| format!("{} didn't answer in time.", destination(target)))?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "There's no ssh on this computer.".to_owned(),
            _ => format!("Couldn't run ssh: {e}"),
        })?;
    // 255 is ssh's own failure; anything else is the command's.
    if output.status.code() == Some(255) {
        return Err(ssh_error(&output.stderr, target));
    }
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "On {}: {}",
            destination(target),
            said.trim().lines().last().unwrap_or("it failed")
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Why `ssh` couldn't reach `target`, from what it printed.
fn ssh_error(stderr: &[u8], target: &str) -> String {
    let said = String::from_utf8_lossy(stderr);
    let line = said
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("Warning: Permanently added"))
        .unwrap_or("it gave no reason");
    format!("Couldn't reach {} over SSH: {line}", destination(target))
}

/// Harlo's server registered on `target`, if any.
///
/// # Errors
///
/// When `target` can't be reached, or its registration doesn't read.
pub async fn registered(target: &str) -> Result<Option<SharedService>, String> {
    let text = run(target, READ_REGISTRATION).await?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    parse_registration(&text)
        .map(Some)
        .map_err(|e| format!("{}'s service.json doesn't read: {e}", destination(target)))
}

/// The home folder on `target`, for a server there that doesn't tell its
/// own: one from before servers did.
///
/// # Errors
///
/// When `target` can't be reached, or names no home folder.
pub async fn home(target: &str) -> Result<String, String> {
    let home = run(target, HOME_COMMAND).await?;
    let home = home.trim();
    if home.starts_with('/') {
        Ok(home.to_owned())
    } else {
        Err(format!("{} names no home folder.", destination(target)))
    }
}

/// Whether Harlo's server is installed on `target`.
///
/// # Errors
///
/// When `target` can't be reached.
pub async fn installed(target: &str) -> Result<bool, String> {
    let found = run(target, FIND_COMMAND).await?;
    Ok(!found.trim().is_empty())
}

/// Harlo's server on another computer, when it isn't this computer's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outdated {
    /// The version there, such as `2.0.0`.
    pub there: String,
    /// This computer's version.
    pub here: String,
}

/// The last word of a `harlo-server --version` line: the version.
fn version_of(said: &str) -> String {
    let line = said.lines().next().unwrap_or_default();
    line.split_whitespace()
        .next_back()
        .unwrap_or("unknown")
        .to_owned()
}

/// The SHA-256 of the file at `path`, in hex.
fn digest(path: &Path) -> std::io::Result<String> {
    use sha2::Digest as _;

    let mut file = std::fs::File::open(path)?;
    let mut hash = sha2::Sha256::new();
    let mut buffer = vec![0_u8; 1 << 20];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            return Ok(hex::encode(hash.finalize()));
        }
        hash.update(&buffer[..read]);
    }
}

/// Whether the server Harlo installed on `target` is another than
/// `program`, this computer's, and not a newer one.
///
/// `None` when it is the same, when it is newer, and when Harlo installed
/// none there: a server from a package is that computer's to update.
///
/// # Errors
///
/// When `target` can't be reached, or `program` can't be read or run.
pub async fn outdated(target: &str, program: &Path) -> Result<Option<Outdated>, String> {
    let said = run(target, COMPARE_COMMAND).await?;
    let mut lines = said.lines();
    let (Some(version), Some(sum)) = (lines.next(), lines.next()) else {
        return Ok(None);
    };
    let (there, sum) = (version_of(version), sum.split_whitespace().next());
    let unread = |e: &dyn std::fmt::Display| format!("Couldn't read {}: {e}", program.display());
    let file = program.to_owned();
    let here_sum = tokio::task::spawn_blocking(move || digest(&file))
        .await
        .map_err(|e| unread(&e))?
        .map_err(|e| unread(&e))?;
    if sum == Some(here_sum.as_str()) {
        return Ok(None);
    }
    let here = tokio::process::Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("Couldn't run {}: {e}", program.display()))?;
    let here = version_of(&String::from_utf8_lossy(&here.stdout));
    if crate::updates::newer(&there, &here) {
        return Ok(None);
    }
    Ok(Some(Outdated { there, here }))
}

/// A step of installing Harlo's server on another computer.
#[derive(Debug, Clone, PartialEq)]
pub enum InstallStep {
    /// This much of the program has been sent, from 0 to 1.
    Sent(f64),
    /// It ended: the server is installed there, or why not.
    Done(Result<(), String>),
}

/// Whether a computer that says `uname` of itself (`uname -sm`) runs
/// programs built for this one.
fn same_platform(uname: &str) -> bool {
    let mut words = uname.split_whitespace();
    let (Some(system), Some(processor)) = (words.next(), words.next()) else {
        return false;
    };
    let system = match system {
        "Linux" => "linux",
        "Darwin" => "macos",
        other => other,
    };
    let processor = match processor {
        "amd64" => "x86_64",
        "arm64" => "aarch64",
        other => other,
    };
    system == std::env::consts::OS && processor == std::env::consts::ARCH
}

/// The C library version a program was refused for the lack of, such as
/// `GLIBC_2.44`, from what the loader `said`.
fn newer_library(said: &str) -> Option<&str> {
    const BEFORE: &str = "version `";
    let at = said.find("version `GLIBC_")? + BEFORE.len();
    let (library, after) = said[at..].split_once('\'')?;
    after
        .trim_start()
        .starts_with("not found")
        .then_some(library)
}

/// Installs `program`, this computer's `harlo-server`, on `target`: in
/// `~/.local/bin` there, where following that computer finds and starts it.
///
/// A server installed there already is left as it is. The stream tells how
/// much has been sent and ends with how it went; dropping it stops the
/// copy, which leaves nothing on the other computer.
pub fn install_server(
    target: &str,
    program: &Path,
) -> impl Stream<Item = InstallStep> + Send + 'static {
    send(target, program, false)
}

/// Puts `program`, this computer's `harlo-server`, in place of the one
/// Harlo installed on `target`, and restarts the server there.
///
/// The server there stops only once the new one is on that computer whole
/// and runs there; the sessions it was running stop where they are, and
/// what follows it reconnects. One that runs from anywhere but
/// `~/.local/bin` is left alone. The stream tells how much has been sent
/// and ends with how it went; dropping it while it copies leaves the
/// other computer as it was.
pub fn update_server(
    target: &str,
    program: &Path,
) -> impl Stream<Item = InstallStep> + Send + 'static {
    send(target, program, true)
}

/// [`install_server`], or [`update_server`] when `replace`.
fn send(
    target: &str,
    program: &Path,
    replace: bool,
) -> impl Stream<Item = InstallStep> + Send + 'static {
    let (sender, receiver) = tokio::sync::mpsc::channel(16);
    let (target, program) = (target.to_owned(), program.to_owned());
    let work = async move {
        let done = send_server(&target, &program, replace, &sender).await;
        let _ = sender.send(InstallStep::Done(done)).await;
    };
    // The work runs while the stream is polled, and stops with it.
    let work = futures_util::stream::once(work);
    let steps = futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver.recv().await.map(|step| (step, receiver))
    });
    futures_util::stream::select(
        futures_util::StreamExt::filter_map(work, |()| std::future::ready(None)),
        steps,
    )
}

/// Sends `program` to `target` and has it installed there, or put in
/// place of the one there when `replace`, telling `steps` how much has
/// gone.
async fn send_server(
    target: &str,
    program: &Path,
    replace: bool,
    steps: &tokio::sync::mpsc::Sender<InstallStep>,
) -> Result<(), String> {
    let there = destination(target);
    let (verb, command) = if replace {
        let pid = registered(target).await?.and_then(|service| service.pid);
        let pid = pid.unwrap_or(0).to_string();
        ("update", UPDATE_COMMAND.replace("SERVER_PID", &pid))
    } else {
        if installed(target).await? {
            return Ok(());
        }
        ("install", INSTALL_COMMAND.to_owned())
    };
    let platform = run(target, PLATFORM_COMMAND).await?;
    let platform = platform.trim();
    if !same_platform(platform) {
        return Err(format!(
            "{there} runs {platform}, and this computer's server is built for {} {}: \
             install Harlo on {there} itself.",
            std::env::consts::OS,
            std::env::consts::ARCH,
        ));
    }
    let mut file = tokio::fs::File::open(program)
        .await
        .map_err(|e| format!("Couldn't read {}: {e}", program.display()))?;
    let size = file
        .metadata()
        .await
        .map_err(|e| format!("Couldn't read {}: {e}", program.display()))?
        .len();
    let mut ssh = tokio::process::Command::new("ssh")
        .args(OPTIONS)
        .args(["-o", "Compression=yes"])
        .args(words(target)?)
        .arg("--")
        .arg(shell(&command.replace("SIZE", &size.to_string())))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Couldn't run ssh: {e}"))?;
    let mut input = ssh.stdin.take().ok_or("ssh takes no input")?;
    let mut chunk = vec![0_u8; CHUNK];
    let (mut sent, mut told) = (0_u64, 0_u64);
    loop {
        let read = file
            .read(&mut chunk)
            .await
            .map_err(|e| format!("Couldn't read {}: {e}", program.display()))?;
        // A write that fails is ssh gone: why is in what it printed.
        if read == 0 || input.write_all(&chunk[..read]).await.is_err() {
            break;
        }
        sent += read as u64;
        // One step a hundredth, not one a chunk.
        let hundredth = sent * 100 / size.max(1);
        if hundredth > told {
            told = hundredth;
            #[expect(clippy::cast_precision_loss, reason = "a fraction for a progress bar")]
            let fraction = sent as f64 / size.max(1) as f64;
            if steps.send(InstallStep::Sent(fraction)).await.is_err() {
                // Nobody's listening: stopped.
                return Err("Stopped.".to_owned());
            }
        }
    }
    drop(input);
    let output = ssh
        .wait_with_output()
        .await
        .map_err(|e| format!("Couldn't run ssh: {e}"))?;
    if output.status.code() == Some(255) {
        return Err(ssh_error(&output.stderr, target));
    }
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        if let Some(library) = newer_library(&said) {
            return Err(format!(
                "Couldn't {verb} Harlo's server on {there}: this computer's build of it needs \
                 a newer C library ({library}) than {there} has. Harlo's releases are built for \
                 older systems."
            ));
        }
        let said: Vec<&str> = said.split_whitespace().collect();
        let mut said = said.join(" ");
        if let Some((cut, _)) = said.char_indices().nth(SAID_MOST) {
            said.truncate(cut);
            said.push('…');
        }
        return Err(format!(
            "Couldn't {verb} Harlo's server on {there}: {}",
            if said.is_empty() { "it failed" } else { &said }
        ));
    }
    Ok(())
}

/// Starts Harlo's server on `target` when none runs.
///
/// # Errors
///
/// When `target` can't be reached or the service doesn't start.
pub async fn start_service(target: &str) -> Result<(), String> {
    run(target, START_COMMAND).await.map(|_| ())
}

/// Holds a tunnel open for as long as its input stays open.
///
/// `ssh` passes the end of its input on, so the tunnel closes when the
/// program holding it goes away, however it does: nothing has to stop the
/// `ssh` it leaves behind.
const HOLD_COMMAND: &str = "exec cat > /dev/null";

/// A tunnel from a port on this computer to a server on another; it closes
/// when dropped, and when this program ends.
#[derive(Debug)]
pub struct Tunnel {
    /// The `ssh` that holds it open.
    ssh: tokio::process::Child,
    /// Its input, whose end closes it.
    _held: Option<tokio::process::ChildStdin>,
    /// The local end, such as `http://127.0.0.1:50123`.
    url: String,
}

impl Tunnel {
    /// Opens a tunnel over `target` to `url`, an address as seen on that
    /// computer (such as `http://127.0.0.1:4096`), and waits until its
    /// local end takes connections.
    ///
    /// # Errors
    ///
    /// When `url` has no host and port, or `ssh` can't open the tunnel.
    pub async fn open(target: &str, url: &str) -> Result<Self, String> {
        let remote = url
            .split_once("://")
            .map_or(url, |(_, rest)| rest)
            .split('/')
            .next()
            .unwrap_or_default();
        if remote.rsplit_once(':').is_none() {
            return Err(format!(
                "The service on {} has no port: {url}",
                destination(target)
            ));
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .map_err(|e| format!("No free port for the tunnel: {e}"))?;
        let mut ssh = tokio::process::Command::new("ssh")
            .args(OPTIONS)
            .args(["-o", "ExitOnForwardFailure=yes", "-L"])
            .arg(format!("127.0.0.1:{port}:{remote}"))
            .args(words(target)?)
            .arg("--")
            .arg(shell(HOLD_COMMAND))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("Couldn't run ssh: {e}"))?;
        let held = ssh.stdin.take();
        let started = Instant::now();
        loop {
            if let Some(status) = ssh.try_wait().map_err(|e| e.to_string())? {
                let mut said = Vec::new();
                if let Some(mut stderr) = ssh.stderr.take() {
                    let _ = tokio::io::AsyncReadExt::read_to_end(&mut stderr, &mut said).await;
                }
                return Err(if said.is_empty() {
                    format!("The tunnel to {} closed ({status}).", destination(target))
                } else {
                    ssh_error(&said, target)
                });
            }
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                return Ok(Self {
                    ssh,
                    _held: held,
                    url: format!("http://127.0.0.1:{port}"),
                });
            }
            if started.elapsed() > TUNNEL_WAIT {
                return Err(format!(
                    "The tunnel to {} didn't open in time.",
                    destination(target)
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The local end, such as `http://127.0.0.1:50123`.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Whether `ssh` has ended, so the tunnel is gone.
    pub fn closed(&mut self) -> bool {
        !matches!(self.ssh.try_wait(), Ok(None))
    }
}
