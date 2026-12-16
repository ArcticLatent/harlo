//! Unpacks Chromium's archive as Harlo does, for building and testing
//! without the download: `unpack <folder>`, with the archive in it.

// Rust guideline compliant 2026-10-09

use std::io;

use harlo_browser::Runtime;

fn main() -> io::Result<()> {
    let folder = std::env::args_os()
        .nth(1)
        .ok_or_else(|| io::Error::other("Usage: unpack <folder>"))?;
    let runtime = Runtime::new(folder);
    if !runtime.ready() {
        runtime.unpack(|_| {})?;
    }
    println!("{}", runtime.folder().display());
    Ok(())
}
