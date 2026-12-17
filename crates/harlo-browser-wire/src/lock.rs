//! One browser at a time has a profile.

// Rust guideline compliant 2026-10-09

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

/// Takes the profile at `profile` for as long as the file it gives is open;
/// `None` while another process has it.
///
/// The system lets go of it however its holder ends. The file lies beside
/// the profile, so it's still there when the profile is cleared.
///
/// # Errors
///
/// Returns an error when the file can't be made.
pub fn lock(profile: &Path) -> io::Result<Option<File>> {
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.with_added_extension("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_at_a_time_has_a_profile() {
        let profile = std::env::temp_dir().join(format!("harlo-wire-{}", std::process::id()));
        let held = lock(&profile).expect("lock").expect("free");
        assert!(lock(&profile).expect("lock").is_none());
        drop(held);
        assert!(lock(&profile).expect("lock").is_some());
        std::fs::remove_file(profile.with_added_extension("lock")).expect("remove");
    }
}
