//! A hidden desktop: an X server that draws to memory, a session bus and an
//! accessibility service, for apps an agent opens away from the person's own
//! desktop.
//!
//! [`open_hidden`] starts the X server and the bus, then becomes the helper
//! that serves them ([`serve_hidden`]), whose environment names them: the
//! variables have to be there before the process has threads, and replacing
//! the program is the way that needs no `unsafe`.
//!
//! What keeps it apart from the person's desktop:
//! - the X server takes only clients that know its cookie, which is in the
//!   desktop's folder, readable to the user alone;
//! - the bus starts no services, so no real keyring, portal or settings
//!   service is reached through it;
//! - the runtime folder is its own, and sound has nowhere to go;
//! - apps keep their settings and data in the desktop's folder.
//!
//! Everything it starts stays in the process group of the helper, which
//! whoever starts the helper gives it: ending the group ends the desktop.

// Rust guideline compliant 2026-10-09

use core::time::Duration;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use harlo_desktop_wire::Tell;

use crate::access::{Access, access, turn_on_access};
use crate::desktop::{Desktop, listed};
use crate::helper::{say, serve};

/// The first argument of the helper once the desktop's environment is there.
pub(crate) const INSIDE: &str = "inside";

/// The screen: room for most windows, and small enough that models look at
/// a picture of it without shrinking it, so that points in it are points on
/// the screen.
const SCREEN: &str = "1280x800x24";

/// Where systems keep the accessibility service's programs, which are on no
/// `PATH`.
const SERVICE_FOLDERS: &[&str] = &[
    "/usr/lib",
    "/usr/libexec",
    "/usr/lib/at-spi2-core",
    "/usr/libexec/at-spi2-core",
];

/// The X server that draws to memory.
const X_SERVER: Program = Program {
    name: "Xvfb",
    package: "xorg-server-xvfb on Arch, xvfb on Debian and Ubuntu, xorg-x11-server-Xvfb on Fedora",
};

/// The session bus.
const SESSION_BUS: Program = Program {
    name: "dbus-daemon",
    package: "dbus-daemon, or dbus",
};

/// What has apps tell of their controls.
const SERVICE: Program = Program {
    name: "at-spi-bus-launcher",
    package: "at-spi2-core",
};

/// The accessibility service's list of apps, of the same package.
const REGISTRY: Program = Program {
    name: "at-spi2-registryd",
    package: "at-spi2-core",
};

/// How long the accessibility service has to answer. It takes a tenth of a
/// second on an idle computer.
const SERVICE_WAIT: Duration = Duration::from_secs(5);

/// How often it is asked whether it is there.
const SERVICE_LOOK: Duration = Duration::from_millis(30);

/// The variables of the person's own desktop, which would lead an app there.
const UNSET: &[&str] = &[
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "AT_SPI_BUS_ADDRESS",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "DESKTOP_SESSION",
    "DESKTOP_STARTUP_ID",
    "XDG_ACTIVATION_TOKEN",
    "GDK_SCALE",
    "QT_SCALE_FACTOR",
];

/// The session bus: open to the user, in the desktop's folder, and without
/// any service it could start.
const BUS: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=@FOLDER@/bus</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// Sound that goes nowhere, for apps that play it without a sound server.
const SILENCE: &str = "pcm.!default { type null }\nctl.!default { type null }\n";

/// A program of the system's that a hidden desktop needs.
#[derive(Debug, Clone, Copy)]
struct Program {
    name: &'static str,
    /// The package it comes in, by system where that differs.
    package: &'static str,
}

/// What this computer lacks for a hidden desktop, each program with the
/// package to install; empty when all is there.
#[must_use]
pub fn hidden_lacks() -> Vec<String> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let on_path = |name: &str| std::env::split_paths(&folders).any(|at| at.join(name).is_file());
    [
        (X_SERVER, on_path(X_SERVER.name)),
        (SESSION_BUS, on_path(SESSION_BUS.name)),
        (SERVICE, service_program(SERVICE).is_some()),
    ]
    .into_iter()
    .filter(|(_, there)| !there)
    .map(|(program, _)| format!("{} ({})", program.name, program.package))
    .collect()
}

/// Starts a hidden desktop that keeps its files in `folder`, and becomes
/// the helper that serves it ([`serve_hidden`]).
///
/// Returns only when that fails: what is missing or went wrong, in words for
/// the agent.
pub(crate) fn open_hidden(folder: &Path) -> String {
    match prepared(folder) {
        Ok(mut inside) => {
            let error = inside.exec();
            format!("Harlo's desktop helper couldn't start: {error}")
        }
        Err(message) => message,
    }
}

/// The X server and the bus of a hidden desktop started, and the helper to
/// become.
fn prepared(folder: &Path) -> Result<Command, String> {
    let made = |what: &str, done: io::Result<()>| {
        done.map_err(|error| format!("Harlo couldn't write the hidden desktop's {what}: {error}"))
    };
    let cookie = folder.join("xauthority");
    made("cookie", write_cookie(&cookie))?;
    made(
        "bus settings",
        fs::write(
            folder.join("bus.conf"),
            BUS.replace("@FOLDER@", &folder.to_string_lossy()),
        ),
    )?;
    made(
        "sound settings",
        fs::write(folder.join("silence.conf"), SILENCE),
    )?;

    let mut server = Command::new(X_SERVER.name);
    server
        .args(["-displayfd", "1", "-screen", "0", SCREEN])
        .args(["-nolisten", "tcp", "-noreset", "-auth"])
        .arg(&cookie);
    let display = started(server, folder, X_SERVER)?;

    let mut bus = Command::new(SESSION_BUS.name);
    bus.args(["--nofork", "--print-address"])
        .arg(format!("--config-file={}/bus.conf", folder.display()));
    let address = started(bus, folder, SESSION_BUS)?;

    let program = std::env::current_exe()
        .map_err(|error| format!("Harlo couldn't find its own program: {error}"))?;
    let mut inside = Command::new(program);
    inside.args(["desktop-helper", INSIDE]).arg(folder);
    for name in UNSET {
        inside.env_remove(name);
    }
    inside.envs(variables(folder, &format!(":{display}"), &address));
    Ok(inside)
}

/// Serves the hidden desktop this process's environment names, whose files
/// are in `folder`, on its standard input and output.
///
/// Says that the desktop is there first ([`Tell::Opened`]). Once its input
/// ends it takes the desktop down with it.
///
/// # Errors
///
/// When its input can't be read or its output written.
pub(crate) fn serve_hidden(folder: &Path) -> io::Result<()> {
    let mut output = io::stdout().lock();
    let served = match start_service(folder) {
        Ok(()) => {
            let opened = Tell::Opened {
                set: told(folder),
                unset: UNSET.iter().map(|&name| name.to_owned()).collect(),
            };
            say(&mut output, &opened)
                .and_then(|()| serve(io::stdin().lock(), &mut output, &mut Desktop::hidden()))
        }
        Err(message) => say(&mut output, &Tell::Failed { message }),
    };
    // (Whoever made the folder removes it too, if they are still there.)
    let _ = fs::remove_dir_all(folder);
    end_group();
    served
}

/// Ends the desktop's process group, and with it this process, when the
/// group is its own: run by hand it is the terminal's.
fn end_group() {
    use rustix::process::{Signal, getpgrp, getpid, kill_process_group};
    if getpgrp() == getpid() {
        let _ = kill_process_group(getpgrp(), Signal::TERM);
    }
}

/// Starts the accessibility service, and has it ask apps for their controls.
fn start_service(folder: &Path) -> Result<(), String> {
    service(folder, SERVICE, &["--launch-immediately"])?;
    let deadline = std::time::Instant::now() + SERVICE_WAIT;
    while access() == Access::Missing {
        if std::time::Instant::now() > deadline {
            return Err(format!(
                "The hidden desktop's accessibility service didn't start: {}",
                last_words(folder, SERVICE.name)
            ));
        }
        thread::sleep(SERVICE_LOOK);
    }
    turn_on_access().map_err(|error| {
        format!("The hidden desktop's accessibility service didn't turn on: {error}")
    })?;
    // Started here, as a bus may only start it through the person's own
    // service manager.
    service(folder, REGISTRY, &[])?;
    // (Asked for apps before it is on the bus, the service answers with an
    // error.)
    while let Err(error) = listed() {
        if std::time::Instant::now() > deadline {
            return Err(format!(
                "The hidden desktop's accessibility service doesn't answer: {error}"
            ));
        }
        thread::sleep(SERVICE_LOOK);
    }
    Ok(())
}

/// Where the accessibility service's `program` is, if it is installed.
fn service_program(program: Program) -> Option<PathBuf> {
    SERVICE_FOLDERS
        .iter()
        .map(|place| Path::new(place).join(program.name))
        .find(|file| file.is_file())
}

/// Starts the accessibility service's `program` with `args`.
fn service(folder: &Path, program: Program, args: &[&str]) -> Result<(), String> {
    let name = program.name;
    let file = service_program(program).ok_or_else(|| missing(program))?;
    Command::new(file)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log(folder, name))
        .spawn()
        .map(drop)
        .map_err(|error| format!("The hidden desktop's {name} couldn't start: {error}"))
}

/// Starts `command`, which runs `program`, and returns the line it prints
/// once it is ready.
fn started(mut command: Command, folder: &Path, program: Program) -> Result<String, String> {
    let name = program.name;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(log(folder, name))
        .spawn()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => missing(program),
            _ => format!("The hidden desktop's {name} couldn't start: {error}"),
        })?;
    let mut line = String::new();
    if let Some(output) = child.stdout.take() {
        // (One that fails closes its output, which ends the read.)
        let _ = BufReader::new(output).read_line(&mut line);
    }
    let line = line.trim();
    if line.is_empty() {
        return Err(format!(
            "The hidden desktop's {name} didn't start: {}",
            last_words(folder, name)
        ));
    }
    Ok(line.to_owned())
}

/// What the agent is told when `program` isn't there.
fn missing(program: Program) -> String {
    let Program { name, package } = program;
    format!(
        "The hidden desktop needs {name}, which isn't installed on this computer. Tell the \
         person to install it ({package}), or go on without the hidden desktop."
    )
}

/// The file that keeps what the program `name` complains of.
fn log(folder: &Path, name: &str) -> Stdio {
    File::create(log_file(folder, name)).map_or_else(|_| Stdio::null(), Stdio::from)
}

fn log_file(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.log"))
}

/// The last line the program `name` complained in.
fn last_words(folder: &Path, name: &str) -> String {
    fs::read_to_string(log_file(folder, name))
        .ok()
        .and_then(|text| {
            text.lines()
                .rev()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "it didn't say why.".to_owned())
}

/// Writes the X server's cookie to `file`, in the format of `.Xauthority`:
/// one entry, for any display.
fn write_cookie(file: &Path) -> io::Result<()> {
    /// "Any host", as `Xauth.h` numbers it.
    const FAMILY_WILD: u16 = 0xffff;
    let mut cookie = [0_u8; 16];
    getrandom::fill(&mut cookie)?;
    let mut entry = FAMILY_WILD.to_be_bytes().to_vec();
    // The address and the display's number, both any, then the kind of
    // cookie and the cookie, each after its length.
    for part in [b"".as_slice(), b"", b"MIT-MAGIC-COOKIE-1", &cookie] {
        let length = u16::try_from(part.len()).map_err(io::Error::other)?;
        entry.extend_from_slice(&length.to_be_bytes());
        entry.extend_from_slice(part);
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?
        .write_all(&entry)
}

/// The environment of the desktop in `folder`, on `display`, with its bus at
/// `address`.
fn variables(folder: &Path, display: &str, address: &str) -> BTreeMap<String, String> {
    let in_folder = |name: &str| folder.join(name).to_string_lossy().into_owned();
    [
        ("DISPLAY", display.to_owned()),
        ("XAUTHORITY", in_folder("xauthority")),
        ("DBUS_SESSION_BUS_ADDRESS", address.to_owned()),
        ("XDG_RUNTIME_DIR", folder.to_string_lossy().into_owned()),
        // Settings and data of the apps' own, gone with the desktop.
        ("XDG_CONFIG_HOME", in_folder("config")),
        ("XDG_DATA_HOME", in_folder("data")),
        ("XDG_STATE_HOME", in_folder("state")),
        ("GSETTINGS_BACKEND", "memory".to_owned()),
        // X11, whatever the person's own desktop is.
        ("XDG_SESSION_TYPE", "x11".to_owned()),
        ("GDK_BACKEND", "x11".to_owned()),
        ("QT_QPA_PLATFORM", "xcb".to_owned()),
        ("SDL_VIDEODRIVER", "x11".to_owned()),
        ("MOZ_ENABLE_WAYLAND", "0".to_owned()),
        ("ELECTRON_OZONE_PLATFORM_HINT", "x11".to_owned()),
        // Drawn by the processor: there is no GPU behind this screen.
        ("LIBGL_ALWAYS_SOFTWARE", "1".to_owned()),
        // Portals would be waited for, and aren't there.
        ("GDK_DEBUG", "no-portals".to_owned()),
        // Every app shows its controls.
        ("NO_AT_BRIDGE", "0".to_owned()),
        ("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1".to_owned()),
        // No sound.
        ("PULSE_SERVER", format!("unix:{}", in_folder("no-sound"))),
        ("PIPEWIRE_REMOTE", in_folder("no-sound")),
        ("ALSA_CONFIG_PATH", in_folder("silence.conf")),
        // Clicks and keys go through the X server and nowhere else.
        ("XA11Y_LINUX_INPUT_BACKEND", "x11".to_owned()),
        ("XA11Y_LINUX_SCREENSHOT_BACKEND", "x11".to_owned()),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect()
}

/// The environment this process was given for the desktop in `folder`.
fn told(folder: &Path) -> BTreeMap<String, String> {
    let given = |name: &str| std::env::var(name).unwrap_or_default();
    variables(
        folder,
        &given("DISPLAY"),
        &given("DBUS_SESSION_BUS_ADDRESS"),
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn the_cookie_is_one_entry_for_any_display_and_nobody_else_reads_it() {
        let folder = std::env::temp_dir().join(format!("harlo-cookie-{}", std::process::id()));
        write_cookie(&folder).expect("the cookie is written");
        let entry = fs::read(&folder).expect("it is there");
        let mode = fs::metadata(&folder)
            .expect("it is there")
            .permissions()
            .mode();
        fs::remove_file(&folder).expect("it goes");
        assert_eq!(mode & 0o777, 0o600);
        // The family, two empty parts, then the kind and 16 bytes.
        assert_eq!(entry[..6], [0xff, 0xff, 0, 0, 0, 0]);
        assert_eq!(entry[6..8], [0, 18]);
        assert_eq!(&entry[8..26], b"MIT-MAGIC-COOKIE-1");
        assert_eq!(entry[26..28], [0, 16]);
        assert_eq!(entry.len(), 44);
        assert_ne!(entry[28..], [0; 16]);
    }

    #[test]
    fn an_app_is_led_nowhere_near_the_persons_desktop() {
        let set = variables(Path::new("/tmp/hd"), ":7", "unix:path=/tmp/hd/bus");
        for name in ["DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"] {
            assert!(set.contains_key(name), "{name}");
        }
        assert_eq!(set["GDK_BACKEND"], "x11");
        for name in UNSET {
            assert!(!set.contains_key(*name), "{name} is both set and not");
        }
        assert!(UNSET.contains(&"WAYLAND_DISPLAY"));
    }
}
