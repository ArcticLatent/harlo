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

/// The most a message holds by itself; a longer one goes along in a
/// descriptor, as a text does.
const PACKET: usize = 64 * 1024;

/// What's sent for a message that goes along. No message reads like it.
const LONG: &[u8] = b"#";

/// The most that goes along with a message: its own words, when they're too
/// long for it, and a frame's buffer or a text.
const MOST_ALONG: usize = 2;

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
    let text = attach(text.as_bytes())?;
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
    let long = (bytes.len() > PACKET).then(|| attach(&bytes)).transpose()?;
    let bytes = if long.is_some() { LONG } else { &bytes };
    let fds: Vec<BorrowedFd<'_>> = (long.as_ref().map(OwnedFd::as_fd).into_iter())
        .chain(buffer)
        .collect();
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST_ALONG))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !fds.is_empty() {
        control.push(SendAncillaryMessage::ScmRights(&fds));
    }
    let slices = [IoSlice::new(bytes)];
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
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST_ALONG))];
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
    let mut along = control
        .drain()
        .filter_map(|message| match message {
            RecvAncillaryMessage::ScmRights(fds) => Some(fds),
            _ => None,
        })
        .flatten();
    let bytes = &bytes[..got.bytes];
    if bytes == LONG {
        let long = along
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a message is missing"))?;
        let message = serde_json::from_str(&attached(long)?)?;
        return Ok(Some((message, along.next())));
    }
    Ok(Some((serde_json::from_slice(bytes)?, along.next())))
}

/// `text` in a descriptor, to send along.
fn attach(text: &[u8]) -> io::Result<OwnedFd> {
    let memory = rustix::fs::memfd_create("harlo-text", rustix::fs::MemfdFlags::CLOEXEC)?;
    let mut file = File::from(memory);
    file.write_all(text)?;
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
    use crate::{Ask, Question};

    #[test]
    fn a_message_of_any_length_arrives_with_what_goes_along() {
        let (here, there) = pair().expect("sockets");
        // As a page can ask with, thousands of lines long.
        let long = Tell::Question {
            tab: 1,
            kind: Question::Alert,
            text: "\u{1}é\n".repeat(40_000),
            default: String::new(),
        };
        send(&here, &long).expect("send");
        send_with(&here, &long, "copied").expect("send");
        send(&here, &Tell::Ready).expect("send");
        let (tell, along) = receive::<Tell>(&there).expect("receive").expect("one");
        assert!(tell == long && along.is_none());
        let (tell, along) = receive::<Tell>(&there).expect("receive").expect("one");
        assert_eq!(tell, long);
        assert_eq!(attached(along.expect("text")).expect("read"), "copied");
        let (tell, along) = receive::<Tell>(&there).expect("receive").expect("one");
        assert!(tell == Tell::Ready && along.is_none());
    }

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
