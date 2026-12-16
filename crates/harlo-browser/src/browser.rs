//! The browser's process: starting it, hearing it and ending it.

// Rust guideline compliant 2026-10-09

use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use harlo_browser_wire::{
    Ask, Frame, Outcome, Picked, Tab, Tell, attach, attached, end, lock, pair, receive, send,
};
use tempfile::TempDir;

use crate::{Heard, Options, PROGRAM};

/// Lets what Chromium writes reach the terminal, when it's set.
const LOG: &str = "HARLO_BROWSER_LOG";

/// Turns off what pages could ask of a language model in the browser: it
/// has none, and looking for one starts processes.
const NO_MODELS: &str = "--disable-features=AIPromptAPI,AISummarizationAPI,AIWriterAPI,\
    AIRewriterAPI,AIProofreadingAPI,TranslationAPI,LanguageDetectionAPI";

/// How long a browser that was asked to close may take before it's killed.
const PATIENCE: Duration = Duration::from_secs(5);

/// A running browser. Dropping it closes it.
#[derive(Debug)]
pub struct Browser {
    running: Option<Running>,
}

#[derive(Debug)]
struct Running {
    child: Child,
    socket: Arc<OwnedFd>,
    /// All that the browser writes, but for the profile that stays and the
    /// downloads.
    scratch: TempDir,
}

/// A frame lent by the browser, which waits for it. Dropping it gives it
/// back.
#[derive(Debug)]
pub struct Lent {
    /// Where the picture lies in the buffer.
    pub frame: Frame,
    pub(crate) buffer: OwnedFd,
    socket: Arc<OwnedFd>,
}

impl Drop for Lent {
    fn drop(&mut self) {
        // Fails only once the browser is gone.
        let _ = send(self.socket.as_fd(), &Ask::Done(self.frame.number), None);
    }
}

/// Puts the browser's program beside Chromium's files, where it finds them:
/// it's installed with Harlo, and those are downloaded later.
fn settle(program: &Path, runtime: &Path) -> io::Result<PathBuf> {
    let here = runtime.join(PROGRAM);
    let described = |path: &Path| {
        let about = std::fs::metadata(path)?;
        io::Result::Ok((about.len(), about.modified()?))
    };
    let (size, changed) = described(program)?;
    let same = described(&here).is_ok_and(|(s, when)| s == size && when >= changed);
    if !same {
        // Under another name first: a browser that another window has open
        // goes on running the old one.
        let new = runtime.join(format!("{PROGRAM}.{}", std::process::id()));
        std::fs::copy(program, &new)?;
        std::fs::rename(&new, &here)?;
    }
    Ok(here)
}

impl Browser {
    /// Starts a browser as `options` say.
    ///
    /// What it says goes to `hear` and its frames to `see`, both on a thread
    /// of their own. [`Heard::Gone`] is the last.
    ///
    /// # Errors
    ///
    /// Returns an error when its program or files aren't there, or can't be
    /// started.
    pub fn start(
        options: &Options,
        mut hear: impl FnMut(Heard) + Send + 'static,
        mut see: impl FnMut(Lent) + Send + 'static,
    ) -> io::Result<Self> {
        let program = settle(&options.program, &options.runtime)?;
        let (here, there) = pair()?;
        let scratch = TempDir::with_prefix("harlo-browser-")?;
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
        let mut command = Command::new(program);
        command
            // It opens no window, but only a real platform gives it buffers
            // to share: the headless one has none.
            .arg(if wayland {
                "--ozone-platform=wayland"
            } else {
                "--ozone-platform=x11"
            })
            .args([
                "--disable-background-networking",
                "--disable-component-update",
                "--no-first-run",
                NO_MODELS,
            ])
            .arg(format!("--downloads={}", options.downloads.display()))
            .env("TMPDIR", scratch.path())
            .stdin(Stdio::from(there))
            .stdout(Stdio::null());
        if std::env::var_os(LOG).is_none() {
            // Chromium writes about itself even when all is well.
            command.stderr(Stdio::null());
        }
        if let Some(profile) = &options.profile {
            std::fs::create_dir_all(profile)?;
            command
                // Named, so the same one is asked each time: a profile
                // sealed with one key can't be opened with another's.
                .arg("--password-store=gnome-libsecret")
                .arg(format!("--profile={}", profile.display()));
        } else {
            command.arg("--password-store=basic");
        }
        let child = command.spawn()?;
        // The command holds the browser's end until it's dropped.
        drop(command);
        let socket = Arc::new(here);
        let from = Arc::clone(&socket);
        std::thread::Builder::new()
            .name("harlo-browser".to_owned())
            .spawn(move || {
                while let Ok(Some((tell, along))) = receive::<Tell>(from.as_fd()) {
                    match (tell, along) {
                        (Tell::Frame(frame), Some(buffer)) => see(Lent {
                            frame,
                            buffer,
                            socket: Arc::clone(&from),
                        }),
                        (Tell::Selected, Some(text)) => {
                            hear(Heard::Selected(attached(text).unwrap_or_default()));
                        }
                        (Tell::Acted(call), Some(outcome)) => {
                            let outcome = attached(outcome)
                                .and_then(|text| Ok(serde_json::from_str(&text)?))
                                .unwrap_or_else(|why: io::Error| {
                                    Outcome::Failed(format!("The answer was lost: {why}"))
                                });
                            hear(Heard::Acted(call, outcome));
                        }
                        (Tell::Picked(id), picked) => {
                            let picked = picked
                                .and_then(|text| attached(text).ok())
                                .and_then(|text| serde_json::from_str(&text).ok())
                                .unwrap_or_else(|| Picked {
                                    why: "The answer was lost.".to_owned(),
                                    ..Picked::default()
                                });
                            hear(Heard::Picked(id, Box::new(picked)));
                        }
                        (tell, _) => hear(Heard::Told(tell)),
                    }
                }
                hear(Heard::Gone);
            })?;
        Ok(Self {
            running: Some(Running {
                child,
                socket,
                scratch,
            }),
        })
    }

    /// Asks the browser for something. One that's gone says so to `hear`.
    pub fn ask(&self, ask: &Ask) {
        if let Some(running) = &self.running {
            let _ = send(running.socket.as_fd(), ask, None);
        }
    }

    /// Puts `text` in the field of the shown page that has the keyboard.
    pub fn paste(&self, text: &str) {
        if let Some(running) = &self.running
            && let Ok(text) = attach(text)
        {
            let _ = send(running.socket.as_fd(), &Ask::Paste, Some(text.as_fd()));
        }
    }

    /// Gives the page in `tab` the files at `paths`, or none.
    pub fn choose(&self, tab: Tab, paths: &[String]) {
        if let Some(running) = &self.running
            && let Ok(paths) = serde_json::to_string(paths)
            && let Ok(paths) = attach(&paths)
        {
            let _ = send(
                running.socket.as_fd(),
                &Ask::Chosen(tab),
                Some(paths.as_fd()),
            );
        }
    }

    /// Asks the browser to close, and sees to it that it ends; the thread
    /// returned is over once it has.
    #[must_use]
    pub fn close(mut self) -> JoinHandle<()> {
        let running = self.running.take();
        std::thread::spawn(move || {
            if let Some(running) = running {
                running.finish();
            }
        })
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            std::thread::spawn(move || running.finish());
        }
    }
}

impl Running {
    /// Ends the browser and removes what it wrote for itself.
    fn finish(self) {
        let Self {
            mut child,
            socket,
            scratch,
        } = self;
        let _ = send(socket.as_fd(), &Ask::Quit, None);
        let asked = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if asked.elapsed() < PATIENCE => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
        end(socket.as_fd());
        // A killed browser's other processes may write for a moment yet.
        let folder = scratch.keep();
        for _ in 0..100 {
            if remove(&folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Removes `folder`, if it's there.
fn remove(folder: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether the desktop keeps keys to seal sign-ins with: a Secret Service
/// on the session's bus, running or ready to be started.
///
/// Asks over D-Bus, and waits for the answer.
#[must_use]
pub fn keeps_keys() -> bool {
    const SERVICE: &str = "org.freedesktop.secrets";
    let ask = || -> zbus::Result<bool> {
        let bus = zbus::blocking::connection::Builder::session()?
            .method_timeout(Duration::from_secs(2))
            .build()?;
        let bus = zbus::blocking::fdo::DBusProxy::new(&bus)?;
        Ok(bus.name_has_owner(SERVICE.try_into()?)?
            || bus
                .list_activatable_names()?
                .iter()
                .any(|name| name.as_str() == SERVICE))
    };
    ask().unwrap_or(false)
}

/// Removes all that the profile at `profile` holds: sign-ins, cookies,
/// history and what sites saved.
///
/// # Errors
///
/// Returns an error when a browser has it open, or it can't be removed.
pub fn clear(profile: &Path) -> io::Result<()> {
    if !profile.exists() {
        return Ok(());
    }
    let Some(_held) = lock(profile)? else {
        return Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            "another Harlo window has the browser open",
        ));
    };
    remove(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_profile_is_not_cleared() {
        let folder = TempDir::new().expect("folder");
        let profile = folder.path().join("profile");
        clear(&profile).expect("nothing to clear");
        std::fs::create_dir(&profile).expect("profile");
        std::fs::write(profile.join("Cookies"), "x").expect("cookies");
        let held = lock(&profile).expect("lock").expect("free");
        let error = clear(&profile).expect_err("in use");
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        assert!(profile.join("Cookies").exists());
        drop(held);
        clear(&profile).expect("cleared");
        assert!(!profile.exists());
    }

    #[test]
    fn a_newer_program_takes_the_place_of_the_old() {
        let folder = TempDir::new().expect("folder");
        let runtime = folder.path().join("runtime");
        std::fs::create_dir(&runtime).expect("runtime");
        let program = folder.path().join("installed");
        std::fs::write(&program, "one").expect("write");
        let placed = settle(&program, &runtime).expect("settle");
        assert_eq!(std::fs::read(&placed).expect("read"), b"one");
        std::fs::write(&program, "another").expect("write");
        settle(&program, &runtime).expect("settle");
        assert_eq!(std::fs::read(&placed).expect("read"), b"another");
        assert_eq!(std::fs::read_dir(&runtime).expect("list").count(), 1);
    }
}
