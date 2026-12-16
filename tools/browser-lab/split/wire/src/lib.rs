//! What the host and its browser helper say to each other.
//!
//! They share one `SOCK_SEQPACKET` pair: each packet is one JSON message, and
//! a frame's packet carries the descriptor of the buffer it's drawn in.

// Rust guideline compliant 2026-10-09

use std::fs::{File, TryLockError};
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;

use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketFlags, SocketType, recvmsg,
    sendmsg, socketpair,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The most a message holds; they are all far smaller.
const PACKET: usize = 16 * 1024;

/// What the host asks of the helper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// The helper may reuse the buffer of the frame with this number.
    Done(u64),
    /// The view's size in logical pixels, and the display's scale.
    Size { width: i32, height: i32, scale: f32 },
    /// Whether the view is out of sight and needn't draw.
    Hidden(bool),
    /// The pointer moved.
    Move { x: i32, y: i32 },
    /// The main button went down or up.
    Button { x: i32, y: i32, down: bool },
    /// The wheel turned.
    Wheel { x: i32, y: i32, by: i32 },
    /// A character was typed.
    Char(char),
    /// Goes to an address.
    Go(String),
    /// Forgets all that the site at this origin has stored, its sign-in
    /// included.
    Forget(String),
    /// Ends the page's own process, to see what that looks like.
    CrashPage,
    /// Closes the browser and ends the helper.
    Quit,
}

/// What the helper tells the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Tell {
    /// The browser is there.
    Ready,
    /// A frame was drawn. Its buffer is lent until [`Ask::Done`].
    Frame(Frame),
    /// The browser drew on the CPU: its frames can't be shared.
    NoGpu,
    /// The page's title changed.
    Title(String),
    /// The page's own process ended.
    PageGone(String),
    /// The page wanted a window of its own for this address, and got none.
    Popup(String),
    /// Another browser uses the profile. The helper is about to end.
    Busy,
    /// The browser closed in good order; the helper is about to end.
    Closed,
}

/// A drawn frame: where it lies in the buffer sent along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    /// Counts up from 1.
    pub number: u64,
    /// The buffer's size in pixels.
    pub width: u32,
    pub height: u32,
    /// The part that was drawn, from the top left corner.
    pub visible: (u32, u32),
    pub stride: u32,
    pub offset: u64,
    /// How the GPU laid the pixels out.
    pub modifier: u64,
    /// Whether blue comes first.
    pub bgra: bool,
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Seek as _, Write as _};

    #[test]
    fn a_frame_takes_its_buffer_along_and_the_end_is_seen() {
        let (here, there) = pair().expect("sockets");
        let mut file = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(std::env::temp_dir().join(format!("browser-wire-{}", std::process::id())))
            .expect("file");
        file.write_all(b"pixels").expect("write");
        let frame = Tell::Frame(Frame {
            number: 7,
            width: 720,
            height: 720,
            visible: (700, 700),
            stride: 2880,
            offset: 0,
            modifier: 0x0300_0000_0060_6010,
            bgra: true,
        });
        send(&here, &frame, Some(file.as_fd())).expect("send");
        send(&here, &Tell::Closed, None).expect("send");
        drop(here);
        let (got, buffer) = receive::<Tell>(&there)
            .expect("receive")
            .expect("a message");
        assert_eq!(got, frame);
        let mut same = std::fs::File::from(buffer.expect("a buffer"));
        same.rewind().expect("rewind");
        let mut text = String::new();
        same.read_to_string(&mut text).expect("read");
        assert_eq!(text, "pixels");
        let (got, buffer) = receive::<Tell>(&there)
            .expect("receive")
            .expect("a message");
        assert_eq!((got, buffer.is_none()), (Tell::Closed, true));
        assert!(receive::<Tell>(&there).expect("the end").is_none());
        assert!(send(&there, &Ask::Quit, None).is_err());
    }
}
