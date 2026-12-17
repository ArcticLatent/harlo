//! Chromium, loaded from wherever its files are.

// Rust guideline compliant 2026-10-09

#![expect(unsafe_code, reason = "loading Chromium's libraries")]

use std::error::Error;
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};

use cef::args::Args;

/// The browser's own switch for where its files are. It hands it on to the
/// processes it starts.
const SWITCH: &str = "--framework-dir-path=";

/// Where the command line says Chromium is.
pub(super) fn place() -> Result<PathBuf, Box<dyn Error>> {
    std::env::args()
        .find_map(|arg| arg.strip_prefix(SWITCH).map(PathBuf::from))
        .ok_or_else(|| format!("{SWITCH} is missing").into())
}

/// Puts this process in its sandbox. Comes before [`load`].
pub(super) fn confine(framework: &Path, args: &Args) -> Result<(), Box<dyn Error>> {
    let args = args.as_main_args();
    // SAFETY: The library is Chromium's own, the signature is the one in its
    // `cef_sandbox_mac.h`, and the arguments live as long as the process.
    unsafe {
        let library = libloading::Library::new(framework.join("Libraries/libcef_sandbox.dylib"))?;
        let held = library.get::<unsafe extern "C" fn(c_int, *mut *mut c_char) -> *mut c_void>(
            b"cef_sandbox_initialize\0",
        )?(args.argc, args.argv);
        // The sandbox stays for as long as the process does.
        std::mem::forget(library);
        if held.is_null() {
            return Err("The sandbox refused".into());
        }
    }
    Ok(())
}

/// Loads Chromium, which stays for as long as the process does.
pub(super) fn load(framework: &Path) -> Result<(), Box<dyn Error>> {
    let library = framework.join("Chromium Embedded Framework");
    let path = CString::new(library.to_str().ok_or("The path isn't UTF-8")?)?;
    // SAFETY: The path ends in a zero byte and outlives the call.
    if cef::load_library(Some(unsafe { &*path.as_ptr() })) == 1 {
        Ok(())
    } else {
        Err(format!("Chromium didn't load from {}", library.display()).into())
    }
}
