//! What starting the browser takes on Linux.

// Rust guideline compliant 2026-10-09

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::{Options, Why};

/// The browser's program as `options` say, with what only this system needs.
pub(crate) fn command(options: &Options) -> io::Result<Command> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
    // Run from where it was installed: systems that let only known
    // programs shut their pages in know it by that place.
    let mut command = Command::new(&options.program);
    command
        .env(LIBRARIES, libraries(&options.runtime)?)
        // It opens no window, but only a real platform gives it buffers
        // to share: the headless one has none.
        .arg(if wayland {
            "--ozone-platform=wayland"
        } else {
            "--ozone-platform=x11"
        })
        .arg(if options.profile.is_some() {
            // Named, so the same one is asked each time: a profile sealed
            // with one key can't be opened with another's.
            "--password-store=gnome-libsecret"
        } else {
            "--password-store=basic"
        });
    Ok(command)
}

/// The variable that names folders with libraries.
const LIBRARIES: &str = "LD_LIBRARY_PATH";

/// Where the browser's program looks for libraries: `runtime`, with
/// Chromium, and then wherever this one does.
fn libraries(runtime: &Path) -> io::Result<OsString> {
    let others = std::env::var_os(LIBRARIES).unwrap_or_default();
    let others = std::env::split_paths(&others).filter(|path| !path.as_os_str().is_empty());
    std::env::join_paths(std::iter::once(runtime.to_owned()).chain(others))
        .map_err(|why| io::Error::new(io::ErrorKind::InvalidInput, why))
}

/// Why a browser can't start here, if `line`, which it wrote, says so.
pub(crate) fn why(line: &str) -> Option<Why> {
    // The system's loader: "…: error while loading shared libraries:
    // libnss3.so: cannot open shared object file: No such file or directory".
    if let Some((_, rest)) = line.split_once("error while loading shared libraries: ") {
        let (library, _) = rest.split_once(':')?;
        return Some(Why::Library(library.to_owned()));
    }
    // Chromium, where programs may not make namespaces of their own.
    line.contains("No usable sandbox!").then_some(Why::Sandbox)
}

/// Whether the desktop keeps keys to seal sign-ins with: a Secret Service
/// on the session's bus, running or ready to be started.
///
/// Asks over D-Bus, and waits for the answer.
#[must_use]
pub fn keeps_keys() -> bool {
    const SERVICE: &str = "org.freedesktop.secrets";
    let ask = async || -> zbus::Result<bool> {
        let bus = zbus::connection::Builder::session()
            .method_timeout(Duration::from_secs(2))
            .build()
            .await?;
        let bus = zbus::fdo::DBusProxy::new(&bus).await?;
        Ok(bus.name_has_owner(SERVICE.try_into()?).await?
            || bus
                .list_activatable_names()
                .await?
                .iter()
                .any(|name| name.as_str() == SERVICE))
    };
    zbus::block_on(ask()).unwrap_or(false)
}
