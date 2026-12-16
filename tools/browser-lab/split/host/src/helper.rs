//! The browser's process: starting it, hearing it and ending it.

// Rust guideline compliant 2026-10-09

use std::cell::{OnceCell, RefCell};
use std::error::Error;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use browser_wire::{Ask, Tell, end, pair, receive, send};

use super::Lab;

/// How long a browser that was asked to close may take before it's killed.
const PATIENCE: Duration = Duration::from_secs(5);

thread_local! {
    /// The lab, for what comes in from other threads.
    static HOME: OnceCell<Rc<RefCell<Lab>>> = const { OnceCell::new() };
}

/// The helpers that are on their way out.
static LEAVING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Makes `lab` the one that messages go to.
pub(super) fn home(lab: &Rc<RefCell<Lab>>) {
    HOME.with(|home| {
        let _ = home.set(Rc::clone(lab));
    });
}

pub(super) fn with_home(act: impl FnOnce(&Rc<RefCell<Lab>>)) {
    HOME.with(|home| home.get().map(act));
}

/// Waits until every closed helper has ended.
pub(super) fn wait_all() {
    let leaving = std::mem::take(&mut *LEAVING.lock().unwrap_or_else(PoisonError::into_inner));
    for thread in leaving {
        let _ = thread.join();
    }
}

/// The profile that stays, if there is one.
fn profile() -> Option<PathBuf> {
    std::env::var_os("BROWSER_LAB_PROFILE").map(PathBuf::from)
}

/// Removes all that the kept profile holds, once its browser has ended and
/// if no other uses it.
pub(super) fn clear() {
    std::thread::spawn(|| {
        wait_all();
        let Some(profile) = profile() else { return };
        let cleared = browser_wire::lock(&profile).and_then(|held| {
            let Some(_held) = held else { return Ok(false) };
            match std::fs::remove_dir_all(&profile) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(true),
            }
        });
        super::say(&match cleared {
            Ok(done) => serde_json::json!({"event": "cleared", "done": done}),
            Err(error) => serde_json::json!({"event": "error", "why": error.to_string()}),
        });
    });
}

/// A running browser.
pub(super) struct Helper {
    child: Child,
    socket: Arc<OwnedFd>,
    /// All that the browser writes.
    scratch: TempDir,
}

impl Helper {
    pub(super) fn start(turn: u64, _lab: &Rc<RefCell<Lab>>) -> Result<Self, Box<dyn Error>> {
        let program =
            std::env::var_os("BROWSER_LAB_HELPER").ok_or("BROWSER_LAB_HELPER isn't set")?;
        let (here, there) = pair()?;
        let scratch = TempDir::with_prefix("harlo-browser-")?;
        let child = Command::new(program)
            // It opens no window, but only a real platform gives it buffers
            // to share: the headless one has none.
            .args([
                "--ozone-platform=wayland",
                "--disable-background-networking",
                "--disable-component-update",
                "--no-first-run",
                "--mute-audio",
            ])
            // Measured options of the browser's own.
            .args(
                std::env::var("BROWSER_LAB_OPTIONS")
                    .unwrap_or_default()
                    .split_whitespace(),
            )
            .env("TMPDIR", scratch.path())
            .stdin(Stdio::from(there))
            .stdout(Stdio::null())
            .spawn()?;
        let socket = Arc::new(here);
        let from = Arc::clone(&socket);
        std::thread::spawn(move || {
            loop {
                let (tell, buffer) = match receive::<Tell>(from.as_fd()) {
                    Ok(Some((tell, buffer))) => (Some(tell), buffer),
                    Ok(None) | Err(_) => (None, None),
                };
                let over = tell.is_none();
                let passed = slint::invoke_from_event_loop(move || {
                    with_home(|lab| lab.borrow_mut().tell(turn, tell, buffer));
                });
                if over || passed.is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            child,
            socket,
            scratch,
        })
    }

    pub(super) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Sends what the browser should do. One that's gone is noticed by the
    /// thread that listens to it.
    pub(super) fn ask(&self, ask: &Ask) {
        let _ = send(self.socket.as_fd(), ask, None);
    }

    /// Asks the browser to close, and sees to it that it ends.
    pub(super) fn close(self) {
        let Self {
            mut child,
            socket,
            scratch,
        } = self;
        let _ = send(socket.as_fd(), &Ask::Quit, None);
        let asked = Instant::now();
        let thread = std::thread::spawn(move || {
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status.to_string(),
                    Ok(None) if asked.elapsed() < PATIENCE => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break "killed".to_owned();
                    }
                }
            };
            end(socket.as_fd());
            // A killed browser's other processes may write for a moment yet.
            let folder = scratch.keep();
            for _ in 0..100 {
                match std::fs::remove_dir_all(&folder) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    _ => break,
                }
            }
            super::say(&serde_json::json!({"event": "ended", "status": status,
                "ms": asked.elapsed().as_millis()}));
        });
        let mut leaving = LEAVING.lock().unwrap_or_else(PoisonError::into_inner);
        leaving.retain(|thread| !thread.is_finished());
        leaving.push(thread);
    }
}
