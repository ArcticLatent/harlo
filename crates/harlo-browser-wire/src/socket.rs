//! The socket between the two, and what goes along in descriptors.

// Rust guideline compliant 2026-10-09

use std::fs::{File, TryLockError};
use std::io::{self, IoSlice, IoSliceMut, Read as _, Seek as _, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;

use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketFlags, SocketType, recvmsg,
    sendmsg, socketpair,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The most a message holds. A page names itself, so its title and address
/// are cut well below this before they're sent.
const PACKET: usize = 64 * 1024;

/// The longest text taken from the other side: far more than anyone copies
/// or pastes, and little enough to hold in memory.
const LONGEST: u64 = 32 * 1024 * 1024;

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

/// The two ends of a new connection.
///
/// # Errors
///
/// Returns an error when the system has no more descriptors.
pub fn pair() -> io::Result<(OwnedFd, OwnedFd)> {
    Ok(socketpair(
        AddressFamily::UNIX,
        SocketType::SEQPACKET,
        SocketFlags::CLOEXEC,
        None,
    )?)
}

/// Takes the connection the host passed on standard input, and leaves
/// `/dev/null` there: processes started later must not hold the connection.
///
/// # Errors
///
/// Returns an error when the system has no more descriptors.
pub fn inherited() -> io::Result<OwnedFd> {
    let socket = io::stdin().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdin(std::fs::File::open("/dev/null")?)?;
    Ok(socket)
}

/// Ends the connection for both sides, also for a [`receive`] that waits.
pub fn end(socket: impl AsFd) {
    // Failing means that it had ended already.
    let _ = rustix::net::shutdown(socket, rustix::net::Shutdown::Both);
}

/// Sends `message`, with `buffer` if it has one.
///
/// # Errors
///
/// Returns an error when the other end is gone.
pub fn send(
    to: impl AsFd,
    message: &impl Serialize,
    buffer: Option<BorrowedFd<'_>>,
) -> io::Result<()> {
    let bytes = serde_json::to_vec(message)?;
    let fds: Vec<BorrowedFd<'_>> = buffer.into_iter().collect();
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !fds.is_empty() {
        control.push(SendAncillaryMessage::ScmRights(&fds));
    }
    let slices = [IoSlice::new(&bytes)];
    rustix::io::retry_on_intr(|| sendmsg(&to, &slices, &mut control, SendFlags::NOSIGNAL))?;
    Ok(())
}

/// Waits for the next message; `None` once the other end is gone.
///
/// # Errors
///
/// Returns an error for a message that isn't one of `T`'s.
pub fn receive<T: DeserializeOwned>(from: impl AsFd) -> io::Result<Option<(T, Option<OwnedFd>)>> {
    let mut bytes = vec![0; PACKET];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let got = loop {
        match recvmsg(
            &from,
            &mut [IoSliceMut::new(&mut bytes)],
            &mut control,
            RecvFlags::CMSG_CLOEXEC,
        ) {
            Err(rustix::io::Errno::INTR) => {}
            Err(rustix::io::Errno::CONNRESET) => return Ok(None),
            other => break other?,
        }
    };
    if got.bytes == 0 {
        return Ok(None);
    }
    if got
        .flags
        .intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC)
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "cut short"));
    }
    let buffer = control.drain().find_map(|message| match message {
        RecvAncillaryMessage::ScmRights(mut fds) => fds.next(),
        _ => None,
    });
    Ok(Some((serde_json::from_slice(&bytes[..got.bytes])?, buffer)))
}

/// `text` in a descriptor, to send along.
///
/// # Errors
///
/// Returns an error when the system has no memory for it.
pub fn attach(text: &str) -> io::Result<OwnedFd> {
    let memory = rustix::fs::memfd_create("harlo-text", rustix::fs::MemfdFlags::CLOEXEC)?;
    let mut file = File::from(memory);
    file.write_all(text.as_bytes())?;
    file.rewind()?;
    Ok(file.into())
}

/// The text that came along in `memory`.
///
/// # Errors
///
/// Returns an error when it isn't text, or is too long.
pub fn attached(memory: OwnedFd) -> io::Result<String> {
    let mut text = String::new();
    let mut file = File::from(memory);
    file.rewind()?;
    file.take(LONGEST + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LONGEST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too long"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ask, Tell};

    #[test]
    fn a_text_goes_along_and_the_end_is_seen() {
        let (here, there) = pair().expect("sockets");
        let long = "héllo ".repeat(50_000);
        let text = attach(&long).expect("memory");
        send(&here, &Ask::Paste, Some(text.as_fd())).expect("send");
        send(&here, &Ask::Quit, None).expect("send");
        drop(here);
        let (ask, text) = receive::<Ask>(&there).expect("receive").expect("one");
        assert_eq!(ask, Ask::Paste);
        assert_eq!(attached(text.expect("text")).expect("read"), long);
        let (ask, text) = receive::<Ask>(&there).expect("receive").expect("one");
        assert!(ask == Ask::Quit && text.is_none());
        assert!(receive::<Ask>(&there).expect("the end").is_none());
        assert!(send(&there, &Tell::Ready, None).is_err());
    }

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
