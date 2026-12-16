//! A browser in a process of its own, for one page.
//!
//! It draws nothing itself: each frame's GPU buffer is lent to the host over
//! the socket on standard input, and the browser waits until the host is done
//! with it. The browser's own message loop runs, so nothing polls. The helper
//! ends when the host asks it to or goes away.

// Rust guideline compliant 2026-10-09

mod callbacks;

use std::error::Error;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use browser_wire::{Ask, Frame, Tell, receive, send};
use callbacks::{Asked, Life, Load, Loaded, Page, Paint, Title};
use cef::{
    Browser, BrowserSettings, CefString, ImplBrowser as _, ImplBrowserHost as _,
    ImplDictionaryValue as _, ImplFrame as _, KeyEvent, KeyEventType, MouseButtonType, MouseEvent,
    Settings, ThreadId, WindowInfo, api_hash, args::Args, browser_host_create_browser_sync,
    dictionary_value_create, execute_process, initialize, post_task, run_message_loop, shutdown,
    sys,
};

/// How long the host may keep a frame. Past it the browser draws on, and the
/// host may see a frame torn; the buffer itself stays valid while it's open.
const LENT: Duration = Duration::from_millis(250);

/// How often the page may draw, a second.
const RATE: i32 = 60;

/// The view, as the host last said.
#[derive(Debug, Clone, Copy)]
struct View {
    width: i32,
    height: i32,
    scale: f32,
}

impl View {
    /// `at` of the view in pixels.
    ///
    /// The browser is told of pixels only, and zooms its page by the scale:
    /// in the windowless mode that shares its buffers, CEF 156 draws at 1×
    /// whatever scale the screen is said to have.
    #[expect(clippy::cast_possible_truncation, reason = "a view is far smaller")]
    fn scaled(&self, at: i32) -> i32 {
        (f64::from(at) * f64::from(self.scale)).round() as i32
    }

    fn pixels(&self) -> (i32, i32) {
        (
            self.scaled(self.width).max(1),
            self.scaled(self.height).max(1),
        )
    }
}

/// What the browser's thread and the one that listens to the host share.
#[derive(Debug)]
struct Link {
    socket: OwnedFd,
    view: Mutex<View>,
    /// The last frame the host is done with.
    done: Mutex<u64>,
    came: Condvar,
    sent: AtomicU64,
    late: AtomicU64,
    gone: AtomicBool,
}

impl Link {
    fn tell(&self, message: &Tell) {
        if send(&self.socket, message, None).is_err() {
            self.gone.store(true, Ordering::Release);
        }
    }

    fn view(&self) -> View {
        *self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lends a frame's buffer to the host until it's done with it.
    fn lend(&self, mut frame: Frame, buffer: std::os::fd::BorrowedFd<'_>) {
        if self.gone.load(Ordering::Acquire) {
            return;
        }
        frame.number = self.sent.fetch_add(1, Ordering::Relaxed) + 1;
        if send(&self.socket, &Tell::Frame(frame), Some(buffer)).is_err() {
            self.gone.store(true, Ordering::Release);
            return;
        }
        let done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        let (_done, wait) = self
            .came
            .wait_timeout_while(done, LENT, |done| {
                *done < frame.number && !self.gone.load(Ordering::Acquire)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if wait.timed_out() {
            let late = self.late.fetch_add(1, Ordering::Relaxed) + 1;
            eprintln!(
                "helper: frame {} kept too long ({late} so far)",
                frame.number
            );
        }
    }

    /// Takes the host's messages until it goes away. The browser's thread
    /// may be waiting in [`Link::lend`], so that answer is taken here.
    fn listen(self: &Arc<Self>, browser: &Browser) {
        while let Ok(Some((ask, _))) = receive::<Ask>(self.socket.as_fd()) {
            if let Ask::Done(number) = ask {
                let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
                *done = number.max(*done);
                self.came.notify_all();
            } else {
                let mut task = Asked::new(Arc::clone(self), browser.clone(), ask);
                post_task(ThreadId::UI, Some(&mut task));
            }
        }
        self.gone.store(true, Ordering::Release);
        // Under the lock, so a frame about to wait sees it.
        drop(self.done.lock().unwrap_or_else(PoisonError::into_inner));
        self.came.notify_all();
        let mut task = Asked::new(Arc::clone(self), browser.clone(), Ask::Quit);
        post_task(ThreadId::UI, Some(&mut task));
    }

    /// Zooms the page by the display's scale. The browser keeps zoom by site,
    /// so each new one needs it again.
    fn zoom(&self, browser: &Browser) {
        if let Some(host) = browser.host() {
            // A step of the browser's zoom is a fifth larger.
            host.set_zoom_level(f64::from(self.view().scale).log(1.2));
        }
    }

    /// Does what the host asked, on the browser's thread.
    fn act(&self, browser: &Browser, ask: &Ask) {
        let Some(host) = browser.host() else { return };
        let view = self.view();
        let at = |x, y| MouseEvent {
            x: view.scaled(x),
            y: view.scaled(y),
            ..MouseEvent::default()
        };
        match *ask {
            Ask::Done(_) => {}
            Ask::Size {
                width,
                height,
                scale,
            } => {
                *self.view.lock().unwrap_or_else(PoisonError::into_inner) = View {
                    width,
                    height,
                    scale,
                };
                self.zoom(browser);
                host.was_resized();
            }
            Ask::Hidden(hidden) => host.was_hidden(hidden.into()),
            Ask::Move { x, y } => host.send_mouse_move_event(Some(&at(x, y)), 0),
            Ask::Button { x, y, down } => {
                host.set_focus(1);
                host.send_mouse_click_event(
                    Some(&at(x, y)),
                    MouseButtonType::LEFT,
                    (!down).into(),
                    1,
                );
            }
            Ask::Wheel { x, y, by } => {
                host.send_mouse_wheel_event(Some(&at(x, y)), 0, view.scaled(by));
            }
            Ask::Char(letter) => {
                let mut units = [0; 2];
                for unit in letter.encode_utf16(&mut units) {
                    host.send_key_event(Some(&KeyEvent {
                        type_: KeyEventType::CHAR,
                        character: *unit,
                        unmodified_character: *unit,
                        windows_key_code: i32::from(*unit),
                        ..KeyEvent::default()
                    }));
                }
            }
            Ask::Go(ref address) => {
                if let Some(frame) = browser.main_frame() {
                    frame.load_url(Some(&CefString::from(address.as_str())));
                }
            }
            Ask::Forget(ref origin) => {
                let mut what = dictionary_value_create();
                if let Some(what) = &what {
                    what.set_string(Some(&"origin".into()), Some(&origin.as_str().into()));
                    what.set_string(Some(&"storageTypes".into()), Some(&"all".into()));
                }
                let method = "Storage.clearDataForOrigin".into();
                host.execute_dev_tools_method(0, Some(&method), what.as_mut());
            }
            Ask::CrashPage => {
                if let Some(frame) = browser.main_frame() {
                    frame.load_url(Some(&CefString::from("chrome://crash")));
                }
            }
            Ask::Quit => host.close_browser(1),
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let status = execute_process(Some(args.as_main_args()), None, std::ptr::null_mut());
    if status >= 0 {
        std::process::exit(status);
    }
    let page = std::env::var("BROWSER_LAB_PAGE")?;
    let socket = browser_wire::inherited()?;

    // The host's folder for all this browser writes. Both remove it at the
    // end, so it goes whichever of them is killed.
    let scratch = std::env::temp_dir().canonicalize()?;
    // One that stays, or else one that goes with the rest.
    let kept = std::env::var_os("BROWSER_LAB_PROFILE").map(PathBuf::from);
    let profile = kept.unwrap_or_else(|| scratch.join("profile"));
    let Some(_held) = browser_wire::lock(&profile)? else {
        send(&socket, &Tell::Busy, None)?;
        // Ending with messages unread would take that one back.
        while let Ok(Some((ask, _))) = receive::<Ask>(&socket) {
            if ask == Ask::Quit {
                break;
            }
        }
        return Ok(());
    };
    let path = CefString::from(profile.to_str().ok_or("The profile's path isn't UTF-8")?);
    let settings = Settings {
        windowless_rendering_enabled: 1,
        root_cache_path: path.clone(),
        cache_path: path,
        // The browser ends whenever its view is closed, which isn't when the
        // person means to sign out. A temporary profile goes all the same.
        persist_session_cookies: 1,
        ..Settings::default()
    };
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        None,
        std::ptr::null_mut(),
    ) != 1
    {
        return Err("The browser didn't start".into());
    }

    let link = Arc::new(Link {
        socket,
        view: Mutex::new(View {
            width: 720,
            height: 720,
            scale: 1.0,
        }),
        done: Mutex::new(0),
        came: Condvar::new(),
        sent: AtomicU64::new(0),
        late: AtomicU64::new(0),
        gone: AtomicBool::new(false),
    });
    let mut client = Page::new(
        Paint::new(Arc::clone(&link)),
        Life::new(Arc::clone(&link)),
        Title::new(Arc::clone(&link)),
        Load::new(Arc::clone(&link)),
        Loaded::new(Arc::clone(&link)),
    );
    let browser = browser_host_create_browser_sync(
        Some(&WindowInfo {
            shared_texture_enabled: 1,
            ..WindowInfo::default().set_as_windowless(0)
        }),
        Some(&mut client),
        Some(&CefString::from(page.as_str())),
        Some(&BrowserSettings {
            windowless_frame_rate: RATE,
            ..BrowserSettings::default()
        }),
        None,
        None,
    )
    .ok_or("The browser has no view")?;
    link.tell(&Tell::Ready);
    let listener = Arc::clone(&link);
    let ears = std::thread::spawn(move || listener.listen(&browser));
    run_message_loop();
    link.tell(&Tell::Closed);
    drop(client);
    // Ends the listener's wait, whose hold on the browser must go first.
    browser_wire::end(&link.socket);
    let _ = ears.join();
    shutdown();
    let _ = std::fs::remove_dir_all(scratch);
    Ok(())
}
