//! The background service as a launchd agent, on macOS.
//!
//! `service start` writes `~/Library/LaunchAgents/<label>.plist` and hands
//! it to launchd, which starts the server now, again at each login, and
//! again if it crashes; a server told to stop stays stopped until the next
//! start. launchd starts programs with next to no environment, so the
//! agent carries the starter's home, XDG folders and `HARLO_*` settings,
//! and has the server take `PATH` from the login shell.
//!
//! The label ends in a few characters made from the state folder: a
//! server under another home (a test's scratch one) is another agent, and
//! never the user's own.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest as _, Sha256};

/// What every Harlo server agent's label starts with.
const LABEL: &str = "com.arcticlatent.harlo.server";

/// How many characters of the state folder's hash end a label: enough to
/// tell a handful of homes apart.
const LABEL_HASH_CHARS: usize = 8;

/// How long launchd may take to let go of an agent it was told to unload.
const UNLOAD_WAIT: Duration = Duration::from_secs(10);

/// What the server is started with, besides `serve`.
///
/// A port of its own choosing and its own password (launchd has no way to
/// hand it one), registered for clients to find, with the login shell's
/// `PATH`.
const ARGUMENTS: [&str; 6] = [
    "serve",
    "--port",
    "0",
    "--register",
    "--new-password",
    "--login-path",
];

/// The agent's property list, as launchd reads it.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
struct Agent {
    label: String,
    program_arguments: Vec<String>,
    /// Started when loaded: now, and at each login.
    run_at_load: bool,
    keep_alive: KeepAlive,
    standard_out_path: PathBuf,
    standard_error_path: PathBuf,
    environment_variables: BTreeMap<String, String>,
}

/// When launchd starts the server again by itself.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
struct KeepAlive {
    /// `false`: only after it ends badly. One that was told to stop
    /// (and ends well) stays stopped.
    successful_exit: bool,
}

/// The label of the agent whose server keeps its state in `state`.
pub(super) fn label(state: &Path) -> String {
    let hash = hex::encode(Sha256::digest(state.as_os_str().as_encoded_bytes()));
    format!("{LABEL}.{}", &hash[..LABEL_HASH_CHARS])
}

/// The variables of `environment` the server gets: the home and XDG
/// folders and Harlo's own settings, so it finds the files its starter
/// would.
fn carried(environment: impl Iterator<Item = (String, String)>) -> BTreeMap<String, String> {
    environment
        .filter(|(name, _)| {
            name == "HOME" || name.starts_with("XDG_") || name.starts_with("HARLO_")
        })
        .collect()
}

/// The agent that runs `program` for the state folder `state`.
fn agent(
    program: &Path,
    state: &Path,
    environment: impl Iterator<Item = (String, String)>,
) -> Agent {
    let log = state.join("server.log");
    let mut arguments = vec![program.display().to_string()];
    arguments.extend(ARGUMENTS.map(str::to_owned));
    Agent {
        label: label(state),
        program_arguments: arguments,
        run_at_load: true,
        keep_alive: KeepAlive {
            successful_exit: false,
        },
        standard_out_path: log.clone(),
        standard_error_path: log,
        environment_variables: carried(environment),
    }
}

/// Runs `launchctl` with `arguments`; what it printed as an error when it
/// fails.
fn launchctl(arguments: &[&str]) -> Result<(), String> {
    let output = Command::new("/bin/launchctl")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Couldn't run launchctl: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// This user's launchd domain, such as `gui/501`.
fn domain() -> Result<String, String> {
    let output = Command::new("/usr/bin/id")
        .arg("-u")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Couldn't ask who this user is: {e}"))?;
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() && !id.is_empty() {
        Ok(format!("gui/{id}"))
    } else {
        Err("Couldn't ask who this user is.".to_owned())
    }
}

/// Has launchd start `program` as the service whose state folder is
/// `state`: loads its agent, or starts the one already loaded.
///
/// An agent loaded from an earlier, different file (another program path,
/// say, after Harlo moved) is unloaded first. It isn't answering, or
/// nothing would be starting it.
///
/// # Errors
///
/// When the agent can't be written, or launchd refuses it.
pub(super) fn start(program: &Path, state: &Path) -> Result<(), String> {
    let home = std::env::home_dir().ok_or("There's no home folder to keep the agent in.")?;
    let folder = home.join("Library/LaunchAgents");
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("Couldn't make {}: {e}", folder.display()))?;
    let agent = agent(program, state, std::env::vars());
    let file = folder.join(format!("{}.plist", agent.label));
    let mut text = Vec::new();
    plist::to_writer_xml(&mut text, &agent)
        .map_err(|e| format!("Couldn't write the agent: {e}"))?;
    let changed = std::fs::read(&file).ok().as_deref() != Some(text.as_slice());
    if changed {
        std::fs::write(&file, &text)
            .map_err(|e| format!("Couldn't write {}: {e}", file.display()))?;
    }

    let domain = domain()?;
    let target = format!("{domain}/{}", agent.label);
    let loaded = || launchctl(&["print", &target]).is_ok();
    if loaded() && !changed {
        return launchctl(&["kickstart", &target])
            .map_err(|e| format!("launchd didn't start the service: {e}"));
    }
    if loaded() {
        // (Its answer doesn't matter: what matters is that it's gone.)
        let _ = launchctl(&["bootout", &target]);
        let deadline = Instant::now() + UNLOAD_WAIT;
        while loaded() {
            if Instant::now() > deadline {
                return Err("launchd didn't let go of the earlier service.".to_owned());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    launchctl(&["bootstrap", &domain, &file.display().to_string()])
        .map_err(|e| format!("launchd didn't take the service: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables(pairs: &[(&str, &str)]) -> impl Iterator<Item = (String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn each_state_folder_has_an_agent_of_its_own() {
        let mine = label(Path::new("/Users/me/.local/state/harlo"));
        let scratch = label(Path::new("/tmp/scratch/state/harlo"));
        assert!(mine.starts_with("com.arcticlatent.harlo.server."));
        assert_ne!(mine, scratch);
        assert_eq!(mine, label(Path::new("/Users/me/.local/state/harlo")));
    }

    #[test]
    fn the_agent_starts_the_server_registered_and_keeps_only_harlos_settings() {
        let state = Path::new("/Users/me/.local/state/harlo");
        let agent = agent(
            Path::new("/Applications/Harlo.app/Contents/MacOS/harlo-server"),
            state,
            variables(&[
                ("HOME", "/Users/me"),
                ("XDG_STATE_HOME", "/Users/me/.local/state"),
                ("HARLO_RELAY", "http://127.0.0.1:9"),
                ("PATH", "/usr/bin"),
                ("SSH_AUTH_SOCK", "/tmp/agent"),
            ]),
        );
        assert_eq!(
            agent.program_arguments,
            [
                "/Applications/Harlo.app/Contents/MacOS/harlo-server",
                "serve",
                "--port",
                "0",
                "--register",
                "--new-password",
                "--login-path",
            ]
        );
        assert_eq!(agent.standard_out_path, state.join("server.log"));
        let kept: Vec<&str> = agent
            .environment_variables
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(kept, ["HARLO_RELAY", "HOME", "XDG_STATE_HOME"]);
    }

    #[test]
    fn launchd_reads_the_agent_as_started_at_login_and_after_a_crash_only() {
        let agent = agent(
            Path::new("/bin/harlo-server"),
            Path::new("/state/harlo"),
            variables(&[]),
        );
        let mut text = Vec::new();
        plist::to_writer_xml(&mut text, &agent).expect("a property list");
        let read: plist::Value = plist::from_bytes(&text).expect("it reads back");
        let read = read.as_dictionary().expect("a dictionary");
        assert_eq!(
            read.get("Label").and_then(plist::Value::as_string),
            Some(agent.label.as_str())
        );
        assert_eq!(
            read.get("RunAtLoad").and_then(plist::Value::as_boolean),
            Some(true)
        );
        let keep = read
            .get("KeepAlive")
            .and_then(plist::Value::as_dictionary)
            .expect("when to restart");
        assert_eq!(
            keep.get("SuccessfulExit")
                .and_then(plist::Value::as_boolean),
            Some(false)
        );
        assert!(read.contains_key("ProgramArguments"));
        assert!(read.contains_key("StandardErrorPath"));
    }
}
