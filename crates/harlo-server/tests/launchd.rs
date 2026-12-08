//! The background service as a launchd agent, on macOS: `service start`
//! has launchd run it, launchd brings it back after a crash, and one told
//! to stop stays stopped until it's started again.
//!
//! The agent is a scratch one: its home, state folder and label (made
//! from that folder) are this test's, never the user's, and it's unloaded
//! when the test ends, however it ends.

// Rust guideline compliant 2026-10-09

#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// How long launchd may take to bring a crashed server back: it waits ten
/// seconds between starts of one agent.
const BACK_WAIT: Duration = Duration::from_secs(40);

/// How long a server told to stop is watched staying stopped: longer than
/// launchd waits before it would start it again.
const STAYS_STOPPED: Duration = Duration::from_secs(13);

/// Runs `harlo-server service <what>` with `home` as its home and nothing
/// of the real setup in reach.
fn service(home: &Path, what: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_harlo-server"))
        .args(["service", what])
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        // What the server would reach for leads nowhere; the agent
        // carries these to it.
        .env("HARLO_RELAY", "http://127.0.0.1:9")
        .env("HARLO_KEY_CHECK_BASE", "http://127.0.0.1:9")
        .env("HARLO_USAGE_BASE", "http://127.0.0.1:9")
        .env("HARLO_PLUGIN_GALLERY_BASE", "http://127.0.0.1:9")
        .env("HARLO_MODEL_SOURCES", "http://127.0.0.1:9")
        .env("HARLO_LOCAL_PORT_BASE", "9")
        .env("HARLO_CLAUDE_PATH", home.join("no-claude"))
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("harlo-server runs")
}

/// The registered server's process under `home`, if one is registered.
fn registered(home: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(home.join("state/harlo/service.json")).ok()?;
    let registration: serde_json::Value = serde_json::from_str(&text).ok()?;
    u32::try_from(registration["pid"].as_u64()?).ok()
}

/// Waits until `met`, at most `wait`; whether it was.
fn until(wait: Duration, met: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if met() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    met()
}

/// Sends `signal` to the process `pid`.
fn signal(pid: u32, signal: &str) {
    Command::new("/bin/kill")
        .args([format!("-{signal}"), pid.to_string()])
        .status()
        .expect("kill runs");
}

/// This user's launchd domain, such as `gui/501`.
fn domain() -> String {
    let id = Command::new("/usr/bin/id")
        .arg("-u")
        .output()
        .expect("id runs");
    format!("gui/{}", String::from_utf8_lossy(&id.stdout).trim())
}

/// The scratch home's agents, unloaded when dropped.
struct Agents {
    /// The scratch home's `Library/LaunchAgents`.
    folder: PathBuf,
}

impl Agents {
    /// The labels of the agents written there.
    fn labels(&self) -> Vec<String> {
        std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.strip_suffix(".plist").map(str::to_owned)
            })
            .collect()
    }

    /// Whether launchd has the agent `label` loaded.
    fn loaded(label: &str) -> bool {
        Command::new("/bin/launchctl")
            .args(["print", &format!("{}/{label}", domain())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
}

impl Drop for Agents {
    fn drop(&mut self) {
        for label in self.labels() {
            // Errors are ignored: it may never have been loaded.
            let _ = Command::new("/bin/launchctl")
                .args(["bootout", &format!("{}/{label}", domain())])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            // Gone before its scratch home is.
            until(Duration::from_secs(10), || !Self::loaded(&label));
        }
    }
}

#[test]
fn launchd_runs_the_service_brings_it_back_after_a_crash_and_leaves_it_stopped() {
    let scratch = tempfile::tempdir().expect("scratch");
    // (By its real path: the label is made from the state folder's.)
    let home = scratch.path().canonicalize().expect("the scratch home");
    let home = home.as_path();
    // (An interactive shell with no start-up file of its own asks questions.)
    std::fs::write(home.join(".zshrc"), "").expect("a start-up file");
    let agents = Agents {
        folder: home.join("Library/LaunchAgents"),
    };

    let started = service(home, "start");
    assert!(started.status.success(), "{started:?}");
    let labels = agents.labels();
    assert_eq!(labels.len(), 1, "one agent: {labels:?}");
    let label = &labels[0];
    assert!(
        label.starts_with("com.arcticlatent.harlo.server."),
        "{label}"
    );
    assert!(Agents::loaded(label), "launchd has it");
    let first = registered(home).expect("registered");

    // A second start finds the same one.
    let again = service(home, "start");
    assert!(again.status.success(), "{again:?}");
    assert_eq!(registered(home), Some(first));

    // Killed outright, it comes back by itself.
    signal(first, "KILL");
    assert!(
        until(BACK_WAIT, || {
            registered(home).is_some_and(|pid| pid != first)
                && service(home, "status").status.success()
        }),
        "launchd started it again"
    );
    let second = registered(home).expect("registered again");

    // Told to stop, it stays stopped.
    signal(second, "TERM");
    assert!(
        until(Duration::from_secs(15), || registered(home).is_none()),
        "it stopped"
    );
    std::thread::sleep(STAYS_STOPPED);
    assert_eq!(registered(home), None, "it stayed stopped");
    assert!(!service(home, "status").status.success());

    // Until it's started again: the same agent, still loaded.
    let restarted = service(home, "start");
    assert!(restarted.status.success(), "{restarted:?}");
    assert!(registered(home).is_some_and(|pid| pid != second));
    assert_eq!(agents.labels().len(), 1);
}
