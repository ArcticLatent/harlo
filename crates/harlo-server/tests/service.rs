//! The background service: `service start` starts one and records where
//! it is, a second start finds the same one, and stopping it removes the
//! record.
//!
//! Everything runs under a scratch home; the real service is never seen.

// Rust guideline compliant 2026-10-09

use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Runs `harlo-server service <what>` with `home` as its home.
fn service(home: &Path, what: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_harlo-server"))
        .args(["service", what])
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        // (No system-wide git settings: they can name the login keychain.)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        // A process of its own everywhere, never a job of the system's
        // service manager: these servers are the tests' to stop.
        .env(harlo_server::service::MANAGER_VARIABLE, "none")
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("harlo-server runs")
}

/// The registration under `home`, if any.
fn registration(home: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(home.join("state/harlo/service.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// The session, by its leader's process ID, that process `pid` is in.
#[cfg(target_os = "linux")]
fn session_of(pid: &str) -> String {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("stat");
    let after_name = stat.rsplit_once(") ").expect("fields").1;
    after_name
        .split(' ')
        .nth(3)
        .expect("the session")
        .to_owned()
}

#[test]
fn the_service_starts_once_and_unregisters_when_stopped() {
    let home = tempfile::tempdir().expect("scratch");
    let home = home.path();
    assert!(
        !service(home, "status").status.success(),
        "nothing runs yet"
    );

    let started = service(home, "start");
    assert!(started.status.success(), "{started:?}");
    let first = registration(home).expect("registered");
    let pid = first["pid"].as_u64().expect("pid");
    let password = first["password"].as_str().expect("a password");
    assert_eq!(password.len(), 48);
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(home.join("state/harlo/service.json"))
            .expect("file")
            .permissions(),
    );
    assert_eq!(mode & 0o777, 0o600, "only its owner reads the password");
    // The password isn't in the service's environment, where every program
    // of this user could read it and every command it starts would get it.
    #[cfg(target_os = "linux")]
    assert!(
        !String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/environ")).expect("environ"))
            .contains(password),
        "the password went down a pipe"
    );

    // It's in a session of its own: closing the terminal it was started
    // from doesn't end it.
    #[cfg(target_os = "linux")]
    assert_eq!(session_of(&pid.to_string()), pid.to_string());

    // A second one on the same data, started by hand, doesn't run.
    let second = Command::new(env!("CARGO_BIN_EXE_harlo-server"))
        .args(["serve", "--port", "0"])
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        .output()
        .expect("harlo-server runs");
    assert!(!second.status.success());
    let why = String::from_utf8_lossy(&second.stderr).into_owned();
    assert!(why.contains("Another harlo-server is running"), "{why}");

    let again = service(home, "start");
    assert!(again.status.success());
    assert_eq!(
        registration(home).expect("registered")["pid"],
        pid,
        "the same one"
    );
    assert!(service(home, "status").status.success());

    Command::new("kill")
        .arg(pid.to_string())
        .status()
        .expect("kill");
    for _ in 0..100 {
        if registration(home).is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(registration(home).is_none(), "the record goes with it");
}

/// The servers running with `home` as their home, by process ID.
#[cfg(target_os = "linux")]
fn servers(home: &Path) -> Vec<u32> {
    let wanted = format!("HOME={}", home.display());
    std::fs::read_dir("/proc")
        .expect("/proc")
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            let read =
                |what: &str| std::fs::read(format!("/proc/{pid}/{what}")).unwrap_or_default();
            let serves = read("cmdline")
                .split(|b| *b == 0)
                .any(|arg| arg == b"serve");
            serves
                && read("environ")
                    .split(|b| *b == 0)
                    .any(|var| var == wanted.as_bytes())
        })
        .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn starts_asked_for_at_once_bring_up_one_service() {
    let home = tempfile::tempdir().expect("scratch");
    let home = home.path();
    // A window and its phone bridge both ask as they open.
    let asked: Vec<_> = (0..4)
        .map(|_| {
            let home = home.to_owned();
            std::thread::spawn(move || service(&home, "start"))
        })
        .collect();
    let ended: Vec<std::process::Output> = asked
        .into_iter()
        .map(|start| start.join().expect("a start"))
        .collect();
    // (Whatever was started is stopped before anything is judged; what it
    // registered is read first, as a server that stops takes it away.)
    let running = servers(home);
    let registered = registration(home);
    for pid in &running {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
    let said: Vec<String> = ended
        .iter()
        .map(|output| {
            assert!(output.status.success(), "{output:?}");
            String::from_utf8_lossy(&output.stdout).into_owned()
        })
        .collect();
    let pid = registered.expect("registered")["pid"]
        .as_u64()
        .expect("pid");
    assert_eq!(running, [u32::try_from(pid).expect("a pid")], "one service");
    // Every start answers with that one.
    for line in &said {
        assert!(line.contains(&format!("(process {pid})")), "{line}");
    }
}
