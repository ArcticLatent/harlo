//! The browser's process: starting it, hearing it and ending it.

// Rust guideline compliant 2026-10-09

use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use harlo_browser_wire::{
    Along, Ask, Frame, Outcome, Picked, Socket, Tab, Tell, attached, end, lock, pair, receive,
    send, send_with,
};
use tempfile::TempDir;

use crate::{Heard, Options, Why, system};

/// Lets what Chromium writes reach the terminal, when it's set.
const LOG: &str = "HARLO_BROWSER_LOG";

/// Turns off what pages could ask of a language model in the browser: it
/// has none, and looking for one starts processes.
const NO_MODELS: &str = "--disable-features=AIPromptAPI,AISummarizationAPI,AIWriterAPI,\
    AIRewriterAPI,AIProofreadingAPI,TranslationAPI,LanguageDetectionAPI";

/// How long to wait for what a browser that never got ready wrote last: its
/// process can end a moment before that's read.
const LAST_WORDS: Duration = Duration::from_millis(500);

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
    socket: Arc<Socket>,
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
    pub(crate) buffer: Along,
    socket: Arc<Socket>,
}

impl Drop for Lent {
    fn drop(&mut self) {
        // Fails only once the browser is gone.
        let _ = send(&self.socket, &Ask::Done(self.frame.number));
    }
}

/// Reads what a browser writes about itself until it ends, and tells `said`
/// why it can't start. With `aloud`, all of it reaches the terminal.
fn overhear(from: impl Read, aloud: bool, said: &mpsc::Sender<Why>) {
    let mut lines = BufReader::new(from);
    let mut line = Vec::new();
    while lines.read_until(b'\n', &mut line).is_ok_and(|got| got > 0) {
        if aloud {
            let _ = io::stderr().write_all(&line);
        }
        if let Some(why) = system::why(&String::from_utf8_lossy(&line)) {
            let _ = said.send(why);
        }
        line.clear();
    }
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
        let (here, there) = pair()?;
        let scratch = TempDir::with_prefix("harlo-browser-")?;
        let mut command = system::command(options)?;
        command
            .args([
                "--disable-background-networking",
                "--disable-component-update",
                "--no-first-run",
                NO_MODELS,
            ])
            .arg(format!("--downloads={}", options.downloads.display()))
            .env("TMPDIR", scratch.path())
            .stdin(Stdio::from(there))
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(profile) = &options.profile {
            std::fs::create_dir_all(profile)?;
            command.arg(format!("--profile={}", profile.display()));
        }
        let mut child = command.spawn()?;
        // The command holds the browser's end until it's dropped.
        drop(command);
        let (said, last) = mpsc::channel();
        if let Some(written) = child.stderr.take() {
            // Chromium writes about itself even when all is well.
            let aloud = std::env::var_os(LOG).is_some();
            std::thread::Builder::new()
                .name("harlo-browser-log".to_owned())
                .spawn(move || overhear(written, aloud, &said))?;
        }
        let socket = Arc::new(here);
        let from = Arc::clone(&socket);
        std::thread::Builder::new()
            .name("harlo-browser".to_owned())
            .spawn(move || {
                let mut ready = false;
                while let Ok(Some((tell, along))) = receive::<Tell>(&from) {
                    ready |= matches!(tell, Tell::Ready);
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
                let why = (!ready)
                    .then(|| last.recv_timeout(LAST_WORDS).ok())
                    .flatten();
                hear(Heard::Gone(why));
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
            let _ = send(&running.socket, ask);
        }
    }

    /// Puts `text` in the field of the shown page that has the keyboard.
    pub fn paste(&self, text: &str) {
        if let Some(running) = &self.running {
            let _ = send_with(&running.socket, &Ask::Paste, text);
        }
    }

    /// Gives the page in `tab` the files at `paths`, or none.
    pub fn choose(&self, tab: Tab, paths: &[String]) {
        if let Some(running) = &self.running
            && let Ok(paths) = serde_json::to_string(paths)
        {
            let _ = send_with(&running.socket, &Ask::Chosen(tab), &paths);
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
        let _ = send(&socket, &Ask::Quit);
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
        end(&socket);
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
        // A program another test starts holds a copy of the lock for a
        // moment, until it runs.
        let asked = Instant::now();
        while let Err(error) = clear(&profile) {
            assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
            assert!(asked.elapsed() < PATIENCE, "still in use");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!profile.exists());
    }

    /// What's heard of a program that only writes `line` and ends.
    fn heard(line: &str) -> Heard {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = TempDir::new().expect("folder");
        let program = folder.path().join("program");
        let script =
            format!("#!/bin/sh\necho 'Chromium started.' >&2\necho '{line}' >&2\nexit 1\n");
        std::fs::write(&program, script).expect("write");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let options = Options {
            runtime: folder.path().to_owned(),
            program,
            profile: None,
            downloads: folder.path().to_owned(),
        };
        let (hear, said) = mpsc::channel();
        let browser = Browser::start(
            &options,
            move |heard| {
                let _ = hear.send(heard);
            },
            |_| {},
        );
        let browser = browser.expect("started");
        let heard = said.recv_timeout(Duration::from_secs(10)).expect("heard");
        browser.close().join().expect("closed");
        heard
    }

    #[test]
    fn a_browser_that_cannot_start_is_gone() {
        assert_eq!(heard("Trace/breakpoint trap"), Heard::Gone(None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn what_this_system_lacks_is_said() {
        let missing = "harlo-browser-helper: error while loading shared libraries: \
                       libnss3.so: cannot open shared object file: No such file or directory";
        let library = Why::Library("libnss3.so".to_owned());
        assert_eq!(heard(missing), Heard::Gone(Some(library)));
        let closed = "[1:1:FATAL:zygote_host_impl_linux.cc(128)] No usable sandbox! If you are";
        assert_eq!(heard(closed), Heard::Gone(Some(Why::Sandbox)));
    }
}
