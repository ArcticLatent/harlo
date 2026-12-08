//! A private SSH server for tests, standing in for another computer: a
//! loopback port, scratch keys and configs, and sessions with a scratch
//! `HOME` and state folder, no desktop bus and a scratch `bin` first on
//! `PATH`. The client's config never reads the user's `~/.ssh` or agent.

// Rust guideline compliant 2026-10-09

#![allow(dead_code, reason = "each test file uses a different part")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The system's SSH server.
const SSHD: &str = "/usr/bin/sshd";

/// The tools a computer with nothing installed still has.
const BARE_TOOLS: [&str; 11] = [
    "sh",
    "cat",
    "mkdir",
    "wc",
    "chmod",
    "mv",
    "rm",
    "uname",
    "sleep",
    "readlink",
    "sha256sum",
];

/// What a real `harlo-server` started there is told, so it reaches for
/// nothing outside the test: no provider, no download site, no relay, and
/// no model server or Claude Code this computer really has.
const NOTHING_REAL: &str = "HARLO_MODEL_SOURCES=http://127.0.0.1:9 HARLO_LOCAL_PORT_BASE=9 \
     HARLO_RELAY=http://127.0.0.1:9 HARLO_KEY_CHECK_BASE=http://127.0.0.1:9 \
     HARLO_USAGE_BASE=http://127.0.0.1:9 HARLO_PLUGIN_GALLERY_BASE=http://127.0.0.1:9 \
     HARLO_CLAUDE_PATH=/nonexistent/harlo-tests/claude GIT_CONFIG_NOSYSTEM=1 \
     HARLO_SERVICE_MANAGER=none";

/// A private SSH server, stopped when dropped.
pub struct Remote {
    /// The server.
    sshd: Child,
    /// What follows `ssh` to reach it.
    pub target: String,
    /// The scratch folder: keys, configs, and the remote side's folders.
    pub root: PathBuf,
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.sshd.kill();
        let _ = self.sshd.wait();
    }
}

/// A free port on the loopback address.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .expect("a port")
}

/// Makes an ed25519 key at `path`.
fn key(path: &Path) {
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "harlo-test", "-f"])
        .arg(path)
        .status()
        .expect("ssh-keygen runs");
    assert!(made.success());
}

impl Remote {
    /// Starts the server in `root`; `None` when this system has no `sshd`.
    pub fn start(root: &Path) -> Option<Self> {
        Self::start_with(root, true)
    }

    /// Starts the server in `root` as a computer with nothing installed:
    /// its sessions find a shell and the tools every system has, and no
    /// other program of this system's, such as a `harlo-server` installed
    /// here.
    pub fn start_bare(root: &Path) -> Option<Self> {
        Self::start_with(root, false)
    }

    /// Starts the server in `root`, its sessions finding this system's
    /// programs after the scratch `bin` when `system`.
    fn start_with(root: &Path, system: bool) -> Option<Self> {
        if !Path::new(SSHD).exists() {
            eprintln!("no {SSHD}: skipped");
            return None;
        }
        for sub in ["sshd", "client", "home", "state", "bin"] {
            std::fs::create_dir_all(root.join(sub)).expect("a folder");
        }
        key(&root.join("sshd/host_key"));
        key(&root.join("client/id"));
        std::fs::copy(
            root.join("client/id.pub"),
            root.join("sshd/authorized_keys"),
        )
        .expect("authorized keys");
        let port = free_port();
        let path = |p: &str| root.join(p).display().to_string();
        let server = format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile {}\n\
             AuthorizedKeysFile {}\nUsePAM no\nStrictModes no\nPasswordAuthentication no\n\
             KbdInteractiveAuthentication no\nPubkeyAuthentication yes\nAllowTcpForwarding yes\n\
             LogLevel ERROR\nSetEnv HOME={} XDG_STATE_HOME={} \
             DBUS_SESSION_BUS_ADDRESS=unix:path={} {NOTHING_REAL} PATH={}{}\n",
            path("sshd/host_key"),
            path("sshd/pid"),
            path("sshd/authorized_keys"),
            path("home"),
            path("state"),
            path("no-bus"),
            path("bin"),
            if system { ":/usr/bin:/bin" } else { "" },
        );
        if !system {
            for tool in BARE_TOOLS {
                std::os::unix::fs::symlink(
                    Path::new("/bin").join(tool),
                    root.join("bin").join(tool),
                )
                .expect("a link to the tool");
            }
        }
        std::fs::write(root.join("sshd/config"), server).expect("sshd config");
        let user = std::env::var("USER").expect("USER");
        let client = format!(
            "Host harlo-remote\n  HostName 127.0.0.1\n  Port {port}\n  User {user}\n  \
             IdentityFile {}\n  IdentitiesOnly yes\n  IdentityAgent none\n  \
             UserKnownHostsFile {}\n  GlobalKnownHostsFile /dev/null\n  \
             StrictHostKeyChecking accept-new\n  ControlMaster no\n  ControlPath none\n",
            path("client/id"),
            path("client/known_hosts"),
        );
        std::fs::write(root.join("client/config"), client).expect("client config");
        let sshd = Command::new(SSHD)
            .args(["-D", "-e", "-f"])
            .arg(root.join("sshd/config"))
            .stdin(Stdio::null())
            .stderr(std::fs::File::create(root.join("sshd/log")).expect("the sshd log"))
            .spawn()
            .expect("sshd starts");
        let started = Instant::now();
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "sshd never listened"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let target = format!(
            "-F {} harlo-remote",
            shell_words::quote(&path("client/config"))
        );
        Some(Self {
            sshd,
            target,
            root: root.to_owned(),
        })
    }

    /// Registers the server at `url` as the remote computer's Harlo
    /// server.
    pub fn register(&self, url: &str, password: &str) {
        std::fs::create_dir_all(self.root.join("state/harlo")).expect("a folder");
        std::fs::write(
            self.root.join("state/harlo/service.json"),
            registration(url, password),
        )
        .expect("service.json");
    }

    /// Says a server runs on the remote computer as process `pid`, as
    /// [`Self::register`] says where it is.
    pub fn register_running(&self, url: &str, password: &str, pid: u32) {
        let mut registered: serde_json::Value =
            serde_json::from_str(&registration(url, password)).expect("a registration");
        registered["pid"] = pid.into();
        std::fs::create_dir_all(self.root.join("state/harlo")).expect("a folder");
        std::fs::write(
            self.root.join("state/harlo/service.json"),
            registered.to_string(),
        )
        .expect("service.json");
    }

    /// Puts a stand-in `harlo-server` on the remote computer. Started as a
    /// service it registers the server at `url`, as the real one registers
    /// the server it starts.
    pub fn install(&self, url: &str, password: &str) {
        use std::os::unix::fs::PermissionsExt as _;

        let program = self.root.join("bin/harlo-server");
        std::fs::write(&program, stand_in(url, password)).expect("the stand-in");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("a program that runs");
    }

    /// Where a `harlo-server` installed for the remote computer's user is.
    pub fn installed(&self) -> PathBuf {
        self.root.join("home/.local/bin/harlo-server")
    }

    /// Has the remote computer say `platform` of itself, as `uname -sm`
    /// prints it.
    pub fn set_platform(&self, platform: &str) {
        use std::os::unix::fs::PermissionsExt as _;

        let uname = self.root.join("bin/uname");
        let _ = std::fs::remove_file(&uname);
        std::fs::write(&uname, format!("#!/bin/sh\necho '{platform}'\n")).expect("a uname");
        std::fs::set_permissions(&uname, std::fs::Permissions::from_mode(0o755))
            .expect("a program that runs");
    }
}

/// A stand-in `harlo-server`, as a script: it tells a version, and started
/// as a service it registers the server at `url`, making the folder its
/// registration goes in as the real one does.
pub fn stand_in(url: &str, password: &str) -> String {
    format!(
        "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 'harlo-server stand-in'; exit 0; }}\n\
         [ \"$1 $2\" = \"service start\" ] || exit 2\n\
         mkdir -p \"$XDG_STATE_HOME/harlo\"\n\
         printf '%s' '{}' > \"$XDG_STATE_HOME/harlo/service.json\"\n",
        registration(url, password)
    )
}

/// A registration for the server at `url`, as `harlo-server` writes it.
pub fn registration(url: &str, password: &str) -> String {
    serde_json::json!({
        "url": url,
        "password": password,
        "version": env!("CARGO_PKG_VERSION"),
    })
    .to_string()
}
