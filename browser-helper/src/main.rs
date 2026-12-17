//! The browser beside Harlo's chat, in a process of its own.
//!
//! It draws nothing on the screen itself: each frame's GPU buffer is lent to
//! the window over the socket on standard input, and the browser waits until
//! the window is done with it. Chromium's own message loop runs, so nothing
//! polls. The program ends when the window asks it to or goes away.
//!
//! Its folder for temporary files is the window's to remove. `--profile=`
//! names the folder of a profile that stays; without it, the profile is in
//! the temporary folder. `--downloads=` names where downloads are saved.

// Rust guideline compliant 2026-10-09

mod agent;
mod callbacks;
#[cfg(target_os = "macos")]
mod mac;
mod point;
mod tabs;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use callbacks::Asked;
use cef::{
    CefString, Settings, ThreadId, api_hash, args::Args, execute_process, initialize, post_task,
    run_message_loop, shutdown, sys,
};
use harlo_browser_wire::{Ask, Tell, inherited, lock, receive, send};
use tabs::Browsing;

/// The folder an option like `--profile=` names.
fn folder(option: &str) -> Option<PathBuf> {
    std::env::args_os()
        .skip(1)
        .find_map(|word| word.to_str()?.strip_prefix(option).map(PathBuf::from))
}

/// Takes the window's messages until it goes away. The browser's thread may
/// be waiting for a frame to come back, so that answer is taken here.
fn listen(browsing: &Arc<Browsing>) {
    while let Ok(Some((ask, along))) = receive::<Ask>(browsing.socket()) {
        if let Ask::Done(number) = ask {
            browsing.returned(number);
        } else {
            let text = along.and_then(|text| harlo_browser_wire::attached(text).ok());
            let mut task = Asked::new(Arc::clone(browsing), ask, text.unwrap_or_default());
            post_task(ThreadId::UI, Some(&mut task));
        }
    }
    browsing.abandoned();
    let mut task = Asked::new(Arc::clone(browsing), Ask::Quit, String::new());
    post_task(ThreadId::UI, Some(&mut task));
}

/// Starts Chromium with `profile`, and `settings` for the rest.
fn start(args: &Args, profile: &Path, settings: Settings) -> Result<(), Box<dyn Error>> {
    let path = CefString::from(profile.to_str().ok_or("The profile's path isn't UTF-8")?);
    let settings = Settings {
        windowless_rendering_enabled: 1,
        root_cache_path: path.clone(),
        cache_path: path,
        // The browser ends whenever it isn't needed, which isn't when the
        // person means to sign out. A temporary profile goes all the same.
        persist_session_cookies: 1,
        ..settings
    };
    let started = initialize(
        Some(args.as_main_args()),
        Some(&settings),
        None,
        std::ptr::null_mut(),
    );
    if started == 1 {
        Ok(())
    } else {
        Err("The browser didn't start".into())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::new();
    #[cfg(target_os = "macos")]
    mac::load(&args)?;
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    // Chromium starts its other processes from this program too; they end
    // here.
    let status = execute_process(Some(args.as_main_args()), None, std::ptr::null_mut());
    if status >= 0 {
        std::process::exit(status);
    }
    #[cfg(target_os = "macos")]
    mac::start()?;
    let socket = inherited()?;
    let scratch = std::env::temp_dir().canonicalize()?;
    let profile = folder("--profile=").unwrap_or_else(|| scratch.join("profile"));
    let Some(_held) = lock(&profile)? else {
        send(&socket, &Tell::Busy)?;
        // Ending with messages unread would take that one back.
        while let Ok(Some((ask, _))) = receive::<Ask>(&socket) {
            if ask == Ask::Quit {
                break;
            }
        }
        return Ok(());
    };
    #[cfg(target_os = "macos")]
    let settings = mac::settings(&scratch)?;
    #[cfg(not(target_os = "macos"))]
    let settings = Settings::default();
    start(&args, &profile, settings)?;

    let downloads = folder("--downloads=").unwrap_or_else(|| scratch.join("downloads"));
    let browsing = Arc::new(Browsing::new(socket, downloads));
    browsing.tell(&Tell::Ready);
    let listener = Arc::clone(&browsing);
    let ears = std::thread::spawn(move || listen(&listener));
    run_message_loop();
    browsing.tell(&Tell::Over);
    // Ends the listener's wait.
    harlo_browser_wire::end(browsing.socket());
    let _ = ears.join();
    drop(browsing);
    shutdown();
    Ok(())
}
