//! What starting the browser takes on a Mac.

// Rust guideline compliant 2026-10-09

use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use security_framework::os::macos::code_signing::{Flags, SecCode, SecRequirement};

use crate::{Options, PROGRAM, Why};

/// The browser's program as `options` say, with what only this system needs.
pub(crate) fn command(options: &Options) -> io::Result<Command> {
    let mut command = Command::new(beside(&options.program, &options.runtime)?);
    if options.profile.is_none() {
        // What's gone when the browser closes needs no key in the person's
        // keychain.
        command.arg("--use-mock-keychain");
    }
    Ok(command)
}

/// Puts a copy of `program` beside Chromium in `runtime`, if it isn't there.
///
/// Chromium shuts its processes in so that they read only the folder their
/// program lies in, and that's where they must find Chromium itself.
fn beside(program: &Path, runtime: &Path) -> io::Result<PathBuf> {
    let copy = runtime.join(PROGRAM);
    let wanted = std::fs::read(program)?;
    if std::fs::read(&copy).is_ok_and(|there| there == wanted) {
        return Ok(copy);
    }
    // Under another name first: a browser of another window's may run the
    // one that's there, and the system remembers a program's signature by
    // its file. Written anew, as a copy would keep the mark of a download.
    let part = runtime.join(format!("{PROGRAM}.{}", std::process::id()));
    std::fs::write(&part, wanted)?;
    std::fs::set_permissions(&part, Permissions::from_mode(0o755))?;
    std::fs::rename(&part, &copy)?;
    Ok(copy)
}

/// Why a browser can't start here, if `line`, which it wrote, says so. A Mac
/// has all it needs.
pub(crate) fn why(_line: &str) -> Option<Why> {
    None
}

/// Whether the person's keychain keeps a key to seal sign-ins with.
///
/// It gives it only to the program that made it, which it knows by its
/// signature. A copy of Harlo signed by no one is another program after each
/// build, and the person would be asked for their password every time.
#[must_use]
pub fn keeps_keys() -> bool {
    "anchor apple generic"
        .parse::<SecRequirement>()
        .and_then(|signed| SecCode::for_self(Flags::NONE)?.check_validity(Flags::NONE, &signed))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_put_beside_chromium_once() {
        let folder = tempfile::tempdir().expect("folder");
        let program = folder.path().join("installed");
        let runtime = folder.path().join("runtime");
        std::fs::create_dir(&runtime).expect("runtime");
        let made = |path: &Path| {
            let about = std::fs::metadata(path).expect("there");
            assert_eq!(about.permissions().mode() & 0o777, 0o755);
            about.modified().expect("when")
        };

        std::fs::write(&program, "one").expect("write");
        let copy = beside(&program, &runtime).expect("copied");
        let first = made(&copy);
        assert_eq!(beside(&program, &runtime).expect("kept"), copy);
        assert_eq!(made(&copy), first);

        std::fs::write(&program, "another").expect("write");
        beside(&program, &runtime).expect("replaced");
        assert_eq!(std::fs::read(&copy).expect("read"), b"another");
        // Nothing but the copy is left there.
        assert_eq!(std::fs::read_dir(&runtime).expect("list").count(), 1);
    }

    #[test]
    fn a_build_signed_by_no_one_keeps_no_keys() {
        assert!(!keeps_keys());
    }
}
