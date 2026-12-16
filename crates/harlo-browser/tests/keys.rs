//! Whether the desktop keeps keys, asked on a private session bus, never the
//! desktop's own.

// Rust guideline compliant 2026-10-09

// Elsewhere there is no browser, and nothing to ask.
#![cfg(target_os = "linux")]

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};

/// A bus that starts no services: those of the computer running the test
/// would answer for it otherwise.
const CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// The bus, stopped when dropped.
struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_desktop_keeps_keys_once_its_secret_service_is_there() {
    let folder = tempfile::tempdir().expect("a folder");
    let config = folder.path().join("bus.conf");
    std::fs::write(&config, CONFIG).expect("the bus's settings");
    let mut daemon = Command::new("dbus-daemon")
        .arg("--config-file")
        .arg(&config)
        .args(["--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("dbus-daemon");
    let output = daemon.stdout.take().expect("its output");
    let _bus = Bus(daemon);
    let mut address = String::new();
    BufReader::new(output)
        .read_line(&mut address)
        .expect("its address");
    // SAFETY: this test is the only one in its binary, and nothing else in
    // it reads the environment while it's set.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address.trim()) };

    assert!(!harlo_browser::keeps_keys(), "nothing there keeps keys");

    let service = zbus::connection::Builder::session()
        .name("org.freedesktop.secrets")
        .build();
    let _service = zbus::block_on(service).expect("a stand-in service");
    assert!(harlo_browser::keeps_keys(), "the service is there");
}
