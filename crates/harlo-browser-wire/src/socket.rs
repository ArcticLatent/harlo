//! The socket between the two, and what goes along in descriptors.

// Rust guideline compliant 2026-10-09

use std::fs::File;
use std::io::{self, IoSlice, IoSliceMut, Read as _, Seek as _, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketFlags, SocketType, recvmsg,
    sendmsg, socketpair,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Frame, Tell};

/// The most a message holds. A page names itself, so its title and address
/// are cut well below this before they're sent.
const PACKET: usize = 64 * 1024;

/// The longest text taken from the other side: far more than anyone copies
/// or pastes, and little enough to hold in memory.
const LONGEST: u64 = 32 * 1024 * 1024;

/// The window's end of a connection, or the browser's.
pub type Socket = OwnedFd;

/// What came along with a message: a frame's buffer, or a text.
pub type Along = OwnedFd;

/// A frame's buffer, as the browser has it.
pub type Buffer<'a> = BorrowedFd<'a>;

/// The two ends of a new connection.
///
/// # Errors
///
/// Returns an error when the system has no more descriptors.
pub fn pair() -> io::Result<(Socket, OwnedFd)> {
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
pub fn inherited() -> io::Result<Socket> {
    let socket = io::stdin().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdin(std::fs::File::open("/dev/null")?)?;
    Ok(socket)
}

/// Ends the connection for both sides, also for a [`receive`] that waits.
pub fn end(socket: impl AsFd) {
    // Failing means that it had ended already.
    let _ = rustix::net::shutdown(socket, rustix::net::Shutdown::Both);
}

/// Sends `message`.
///
/// # Errors
///
/// Returns an error when the other end is gone.
pub fn send(to: impl AsFd, message: &impl Serialize) -> io::Result<()> {
    pass(to, message, None)
}

/// Sends `message` with a text of any length, which [`attached`] reads.
///
/// # Errors
///
/// Returns an error when the other end is gone, or the system has no memory
/// for the text.
pub fn send_with(to: impl AsFd, message: &impl Serialize, text: &str) -> io::Result<()> {
    let text = attach(text)?;
    pass(to, message, Some(text.as_fd()))
}

/// Sends `frame` with its buffer, which the other side may read until it
/// says that it's done.
///
/// # Errors
///
/// Returns an error when the other end is gone.
pub fn lend(to: impl AsFd, frame: Frame, buffer: Buffer<'_>) -> io::Result<()> {
    pass(to, &Tell::Frame(frame), Some(buffer))
}

/// Sends `message`, with `buffer` if it has one.
fn pass(to: impl AsFd, message: &impl Serialize, buffer: Option<BorrowedFd<'_>>) -> io::Result<()> {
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
pub fn receive<T: DeserializeOwned>(from: impl AsFd) -> io::Result<Option<(T, Option<Along>)>> {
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
fn attach(text: &str) -> io::Result<OwnedFd> {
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
pub fn attached(memory: Along) -> io::Result<String> {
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
    use crate::Ask;

    #[test]
    fn a_text_goes_along_and_the_end_is_seen() {
        let (here, there) = pair().expect("sockets");
        let long = "héllo ".repeat(50_000);
        send_with(&here, &Ask::Paste, &long).expect("send");
        send(&here, &Ask::Quit).expect("send");
        drop(here);
        let (ask, text) = receive::<Ask>(&there).expect("receive").expect("one");
        assert_eq!(ask, Ask::Paste);
        assert_eq!(attached(text.expect("text")).expect("read"), long);
        let (ask, text) = receive::<Ask>(&there).expect("receive").expect("one");
        assert!(ask == Ask::Quit && text.is_none());
        assert!(receive::<Ask>(&there).expect("the end").is_none());
        assert!(send(&there, &Tell::Ready).is_err());
    }
}
