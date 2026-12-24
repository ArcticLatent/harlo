//! Harlo: a desktop app for coding agents run by the server.

// Rust guideline compliant 2026-10-09

use std::process::ExitCode;

use harlo::options::{ArgsError, Options, PASSWORD_VAR, USAGE};
use mimalloc::MiMalloc;

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

/// Points GStreamer at the one inside Harlo's app bundle, when Harlo runs
/// from a bundle that has one.
#[cfg(target_os = "macos")]
fn use_bundled_gstreamer() {
    let Some(bundled) = std::env::current_exe()
        .ok()
        .and_then(|program| harlo_video::Bundled::beside(&program))
    else {
        return;
    };
    let cache = harlo_core::paths::cache().unwrap_or_else(std::env::temp_dir);
    for (name, value) in bundled.variables(&cache) {
        // SAFETY: called first thing in `main`, before any thread starts.
        unsafe { std::env::set_var(name, value) };
    }
}

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some(harlo::options::DESKTOP_HELPER) {
        return match harlo_desktop::run(std::env::args_os().skip(2)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("harlo desktop-helper: {e}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(target_os = "macos")]
    use_bundled_gstreamer();
    let password = std::env::var(PASSWORD_VAR).ok();
    match Options::parse(std::env::args().skip(1), password) {
        Ok(options) => match harlo::run(&options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("harlo: {e}");
                ExitCode::FAILURE
            }
        },
        Err(ArgsError::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(ArgsError::Version) => {
            println!("harlo {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Err(ArgsError::Invalid(message)) => {
            eprintln!("harlo: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
