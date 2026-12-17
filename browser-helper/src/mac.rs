//! What Chromium needs of its program on a Mac.
//!
//! Its files aren't linked with the program but loaded by it, from the folder
//! the program lies in: Chromium's sandbox lets its processes read only that
//! one. Each process shuts itself in before it loads them.

// Rust guideline compliant 2026-10-09

#![expect(unsafe_code, reason = "loading Chromium's libraries")]

mod app;
mod keys;

use std::error::Error;
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};

use cef::{CefString, Settings, args::Args};

pub(crate) use app::start;
pub(crate) use keys::{command, complete, send};

/// What the key that seals sign-ins is called in the person's keychain.
/// Another name would lose those sealed with it.
const SERVICE: &str = "Harlo Safe Storage";
const ACCOUNT: &str = "Harlo";

/// Where Chromium lies: beside this program.
fn framework() -> Result<PathBuf, Box<dyn Error>> {
    let program = std::env::current_exe()?.canonicalize()?;
    let folder = program.parent().ok_or("The program is nowhere")?;
    Ok(folder.join("Chromium Embedded Framework.framework"))
}

/// Loads Chromium, which stays for as long as the process does. One that
/// Chromium started is shut in first.
///
/// # Errors
///
/// Returns an error when Chromium isn't there, or the sandbox refuses.
pub(crate) fn load(args: &Args) -> Result<(), Box<dyn Error>> {
    let framework = framework()?;
    if std::env::args().any(|arg| arg.starts_with("--type=")) {
        confine(&framework, args)?;
    }
    let library = framework.join("Chromium Embedded Framework");
    let path = CString::new(text(&library)?)?;
    // SAFETY: The path ends in a zero byte and outlives the call.
    if cef::load_library(Some(unsafe { &*path.as_ptr() })) == 1 {
        Ok(())
    } else {
        Err(format!("Chromium didn't load from {}", library.display()).into())
    }
}

/// Puts this process in its sandbox.
fn confine(framework: &Path, args: &Args) -> Result<(), Box<dyn Error>> {
    let args = args.as_main_args();
    // SAFETY: The library is Chromium's own, the signature is the one in its
    // `cef_sandbox_mac.h`, and the arguments live as long as the process.
    let held = unsafe {
        let library = libloading::Library::new(framework.join("Libraries/libcef_sandbox.dylib"))?;
        let held = library.get::<unsafe extern "C" fn(c_int, *mut *mut c_char) -> *mut c_void>(
            b"cef_sandbox_initialize\0",
        )?(args.argc, args.argv);
        // The sandbox stays for as long as the process does.
        std::mem::forget(library);
        held
    };
    if held.is_null() {
        return Err("The sandbox refused".into());
    }
    Ok(())
}

/// The settings Chromium needs here: where it lies, what its processes run,
/// where it writes, in `scratch`, and what its key is called.
///
/// # Errors
///
/// Returns an error when a path isn't UTF-8.
pub(crate) fn settings(scratch: &Path) -> Result<Settings, Box<dyn Error>> {
    let path = |path: &Path| text(path).map(CefString::from);
    Ok(Settings {
        framework_dir_path: path(&framework()?)?,
        browser_subprocess_path: path(&std::env::current_exe()?.canonicalize()?)?,
        log_file: path(&scratch.join("log"))?,
        keychain_service_name: SERVICE.into(),
        keychain_account_name: ACCOUNT.into(),
        ..Settings::default()
    })
}

fn text(path: &Path) -> Result<&str, Box<dyn Error>> {
    path.to_str().ok_or_else(|| "A path isn't UTF-8".into())
}
