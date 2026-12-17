//! The browser's process: starting it, hearing it and ending it.

// Rust guideline compliant 2026-10-09

use std::cell::{OnceCell, RefCell};
use std::error::Error;
use std::ffi::CString;
use std::io::BufReader;
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use browser_mac_wire::surface::Inbox;
use browser_mac_wire::{Ask, Tell, receive, send};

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

/// A running browser.
pub(super) struct Helper {
    child: Child,
    socket: Arc<UnixStream>,
    inbox: Arc<Inbox>,
    /// All that the browser writes.
    scratch: TempDir,
}

impl Helper {
    pub(super) fn start(turn: u64) -> Result<Self, Box<dyn Error>> {
        let wanted = |name| std::env::var_os(name).ok_or(format!("{name} isn't set"));
        let (here, there) = UnixStream::pair()?;
        let scratch = TempDir::with_prefix("harlo-browser-")?;
        // The folder's name has random letters in it.
        let unique = scratch.path().file_name().and_then(|name| name.to_str());
        let name = format!(
            "com.arcticlatent.harlo.lab.{}.{}",
            std::process::id(),
            unique.unwrap_or_default()
        );
        let inbox = Arc::new(Inbox::open(&CString::new(name.as_str())?)?);
        let mut framework = std::ffi::OsString::from("--framework-dir-path=");
        framework.push(wanted("BROWSER_LAB_FRAMEWORK")?);
        let child = Command::new(wanted("BROWSER_LAB_HELPER")?)
            .arg(framework)
            .args([
                // Cookies in a lab's profile aren't worth an item in the
                // person's keychain.
                "--use-mock-keychain",
                "--disable-background-networking",
                "--disable-component-update",
                "--no-first-run",
                "--mute-audio",
            ])
            .env("TMPDIR", scratch.path())
            .env("BROWSER_LAB_INBOX", &name)
            .stdin(Stdio::from(OwnedFd::from(there)))
            .stdout(Stdio::null())
            .spawn()?;
        let pid = child.id();
        let frames = Arc::clone(&inbox);
        std::thread::spawn(move || {
            while let Some(frame) = frames.receive() {
                // Only the browser's own frames count.
                if frame.from != pid {
                    super::say(&serde_json::json!({"event": "stranger", "pid": frame.from}));
                    continue;
                }
                let passed = slint::invoke_from_event_loop(move || {
                    with_home(|lab| lab.borrow_mut().frame(turn, &frame));
                });
                if passed.is_err() {
                    return;
                }
            }
        });
        let socket = Arc::new(here);
        let mut from = BufReader::new(socket.try_clone()?);
        std::thread::spawn(move || {
            loop {
                let tell = receive::<Tell>(&mut from).unwrap_or_default();
                let over = tell.is_none();
                let passed = slint::invoke_from_event_loop(move || {
                    with_home(|lab| lab.borrow_mut().tell(turn, tell));
                });
                if over || passed.is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            child,
            socket,
            inbox,
            scratch,
        })
    }

    pub(super) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Sends what the browser should do. One that's gone is noticed by the
    /// thread that listens to it.
    pub(super) fn ask(&self, ask: &Ask) {
        let _ = send(&self.socket, ask);
    }

    /// Asks the browser to close, and sees to it that it ends.
    pub(super) fn close(self) {
        let Self {
            mut child,
            socket,
            inbox,
            scratch,
        } = self;
        let _ = send(&socket, &Ask::Quit);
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
            let _ = socket.shutdown(Shutdown::Both);
            inbox.close();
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
