//! What this computer says about a running process, by its number: the
//! program it runs, when it started, and whether it still runs.
//!
//! Linux answers from `/proc`. Other systems have no such folder and ask
//! the system itself, through `sysinfo`.

// Rust guideline compliant 2026-10-09

use std::path::PathBuf;

/// The program the process `pid` runs; `None` when there's no such process
/// or it isn't this user's to ask about.
///
/// On Linux a program replaced on disk since it started is named with
/// ` (deleted)` after it.
#[must_use]
pub fn program(pid: u32) -> Option<PathBuf> {
    system::program(pid)
}

/// When the process `pid` started, as the system counts it; `None` when
/// there's no such process.
///
/// The count only tells one process from a later one with the same number:
/// its unit differs between systems.
#[must_use]
pub fn born(pid: u32) -> Option<u64> {
    system::born(pid)
}

/// Whether the process `pid` still runs: one that ended and waits for
/// whoever started it to notice doesn't.
#[must_use]
pub fn running(pid: u32) -> bool {
    system::running(pid)
}

#[cfg(target_os = "linux")]
mod system {
    //! From `/proc`.

    use std::path::PathBuf;

    pub(super) fn program(pid: u32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok()
    }

    pub(super) fn born(pid: u32) -> Option<u64> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The command, in brackets, may hold spaces: the count is the 20th
        // field after it.
        stat.rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(19)?
            .parse()
            .ok()
    }

    pub(super) fn running(pid: u32) -> bool {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        // The state follows the command, which is in brackets.
        let state = stat.rsplit_once(')').map(|(_, rest)| rest.trim_start());
        !state.is_some_and(|rest| rest.starts_with('Z'))
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    //! From the system, through `sysinfo`.

    use std::path::PathBuf;

    use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

    /// What the system says about the process `pid` now, read by `read`.
    fn ask<T>(pid: u32, read: impl FnOnce(&sysinfo::Process) -> T) -> Option<T> {
        let pid = Pid::from_u32(pid);
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        system.process(pid).map(read)
    }

    pub(super) fn program(pid: u32) -> Option<PathBuf> {
        ask(pid, |process| process.exe().map(PathBuf::from)).flatten()
    }

    pub(super) fn born(pid: u32) -> Option<u64> {
        ask(pid, sysinfo::Process::start_time)
    }

    pub(super) fn running(pid: u32) -> bool {
        ask(pid, sysinfo::Process::status).is_some_and(|status| status != ProcessStatus::Zombie)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_known_by_its_program_and_its_start() {
        let own = std::process::id();
        let program = program(own).expect("this test's program");
        assert_eq!(
            program.file_name(),
            std::env::current_exe().expect("this test").file_name()
        );
        assert!(born(own).is_some_and(|at| at > 0));
        assert_eq!(born(own), born(own));
        assert!(running(own));
    }

    #[test]
    fn a_number_no_process_has_is_nothing() {
        assert_eq!(program(u32::MAX), None);
        assert_eq!(born(u32::MAX), None);
        assert!(!running(u32::MAX));
    }

    #[test]
    fn a_process_that_ended_unnoticed_no_longer_runs() {
        let mut child = std::process::Command::new("true")
            .spawn()
            .expect("a short program");
        let pid = child.id();
        // (Not waited for yet: it ends and stays as it was.)
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while running(pid) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!running(pid));
        child.wait().expect("it ended");
        assert!(!running(pid));
    }
}
