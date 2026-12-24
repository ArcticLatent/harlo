//! The desktop helper process: what it runs as, and its loop, which reads
//! asks and writes tells.

// Rust guideline compliant 2026-10-09

use std::ffi::OsString;
use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::path::PathBuf;

use harlo_desktop_wire::{Ask, Tell};

use crate::desktop::Desktop;
use crate::hidden::{INSIDE, open_hidden, serve_hidden};

/// Runs this process as a desktop helper, on its standard input and output.
///
/// Without `args`, for the desktop it was started on. With `hidden` and a
/// folder, for a hidden desktop of its own that keeps its files there; the
/// folder is there already, empty, open to the user alone, and its path is
/// short, as sockets go in it. The program calls this first thing, before
/// it has other threads.
///
/// # Errors
///
/// When standard input can't be read or standard output written.
pub fn run(args: impl IntoIterator<Item = OsString>) -> io::Result<()> {
    let mut args = args.into_iter();
    let (mode, folder) = (args.next(), args.next().map(PathBuf::from));
    match (mode.as_ref().and_then(|mode| mode.to_str()), folder) {
        (Some("hidden"), Some(folder)) => {
            // (It comes back only when the desktop couldn't be opened.)
            let message = open_hidden(&folder);
            say(&mut io::stdout().lock(), &Tell::Failed { message })
        }
        (Some(INSIDE), Some(folder)) => serve_hidden(&folder),
        _ => serve_stdio(),
    }
}

/// Answers each [`Ask`] line read from `input` with a [`Tell`] line on
/// `output`, until `input` ends.
///
/// # Errors
///
/// When `input` can't be read or `output` written.
pub fn serve(input: impl Read, mut output: impl Write, desktop: &mut Desktop) -> io::Result<()> {
    for line in BufReader::new(input).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let tell = match serde_json::from_str::<Ask>(&line) {
            Ok(ask) => desktop.answer(ask),
            Err(error) => Tell::Failed {
                message: format!("Harlo's desktop helper did not understand that: {error}"),
            },
        };
        say(&mut output, &tell)?;
    }
    Ok(())
}

/// Writes `tell` to `output`, a line of its own.
pub(crate) fn say(output: &mut impl Write, tell: &Tell) -> io::Result<()> {
    serde_json::to_writer(&mut *output, tell)?;
    output.write_all(b"\n")?;
    output.flush()
}

/// Serves the window on this process's standard input and output, as the
/// desktop helper process does. The process that started it (Harlo's
/// window) and this one are never read.
///
/// # Errors
///
/// When standard input can't be read or standard output written.
fn serve_stdio() -> io::Result<()> {
    let owners = [std::process::id(), std::os::unix::process::parent_id()];
    let mut desktop = Desktop::new(owners);
    serve(io::stdin().lock(), io::stdout().lock(), &mut desktop)
}
