//! The socket between the two on a Mac, and what goes along beside it.
//!
//! A Mac's sockets keep no packets apart and carry no surfaces. So each
//! message starts with how long it is, a text follows its message, and a
//! frame's surface goes through a Mach port of the window's, before the
//! message that says so.

// Rust guideline compliant 2026-10-09

use std::ffi::CString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::net::Shutdown;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Mutex, PoisonError};

use objc2_io_surface::IOSurfaceRef;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::surface::{Inbox, Outbox, Secret, Surface};
use crate::{Frame, Tell};

/// The longest message or text taken from the other side: far more than
/// anyone copies or pastes, and little enough to hold in memory.
const LONGEST: u64 = 32 * 1024 * 1024;

/// What comes before a message: what goes along, the message's length, and
/// the text's length or the surface's number.
const HEAD: usize = 1 + 8 + 8;

/// Nothing goes along.
const ALONE: u8 = 0;
/// A text follows.
const TEXT: u8 = 1;
/// A surface is in the window's inbox.
const SURFACE: u8 = 2;

/// The window's end of a connection, or the browser's.
#[derive(Debug)]
pub struct Socket {
    stream: UnixStream,
    /// Held while a message is written, so those of two threads don't mix.
    sending: Mutex<()>,
    frames: Frames,
}

/// Which way frames go.
#[derive(Debug)]
enum Frames {
    /// They come in, at the window.
    In(Inbox),
    /// They go out, from the browser.
    Out(Outbox),
}

/// The first message: where the browser's frames go.
#[derive(Serialize, Deserialize)]
struct Place {
    /// What the window's inbox is called.
    name: String,
    /// What frames are known by there.
    secret: Secret,
}

/// What came along with a message.
#[derive(Debug)]
pub enum Along {
    /// A text.
    Text(String),
    /// A frame's surface.
    Surface(Surface),
}

/// A frame's buffer, as the browser has it.
pub type Buffer<'a> = &'a IOSurfaceRef;

/// The two ends of a new connection: the window's, and one to start the
/// browser with, which takes it up with [`inherited`].
///
/// # Errors
///
/// Returns an error when the system has no more descriptors or ports.
pub fn pair() -> io::Result<(Socket, OwnedFd)> {
    let (here, there) = UnixStream::pair()?;
    // Nobody can guess the name, nor what frames are known by: a program
    // that finds the inbox can't put anything in it.
    let mut random = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let (name, secret) = random.split_at(16);
    let mut place = Place {
        name: "com.arcticlatent.harlo.browser.".to_owned(),
        secret: Secret::default(),
    };
    for byte in name {
        // Writing to a string doesn't fail.
        let _ = write!(place.name, "{byte:02x}");
    }
    place.secret.copy_from_slice(secret);
    let inbox = Inbox::open(&CString::new(place.name.as_str())?, place.secret)?;
    write(&here, ALONE, &serde_json::to_vec(&place)?, 0, &[])?;
    Ok((
        Socket {
            stream: here,
            sending: Mutex::default(),
            frames: Frames::In(inbox),
        },
        there.into(),
    ))
}

/// Takes the connection the host passed on standard input, and leaves
/// `/dev/null` there: processes started later must not hold the connection.
///
/// # Errors
///
/// Returns an error when the system has no more descriptors, or standard
/// input isn't the window's.
pub fn inherited() -> io::Result<Socket> {
    let socket = io::stdin().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
    joined(socket)
}

/// The browser's end of the connection that came as `socket`.
fn joined(socket: OwnedFd) -> io::Result<Socket> {
    let stream = UnixStream::from(socket);
    let Some((_, place, _)) = read(&stream)? else {
        return Err(io::ErrorKind::UnexpectedEof.into());
    };
    let place: Place = serde_json::from_slice(&place)?;
    let outbox = Outbox::find(&CString::new(place.name)?, place.secret)?;
    Ok(Socket {
        stream,
        sending: Mutex::default(),
        frames: Frames::Out(outbox),
    })
}

/// Ends the connection for both sides, also for a [`receive`] that waits.
pub fn end(socket: &Socket) {
    // Failing means that it had ended already.
    let _ = socket.stream.shutdown(Shutdown::Both);
}

/// Writes one message and what follows it.
fn write(to: &UnixStream, along: u8, message: &[u8], extra: u64, text: &[u8]) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(HEAD + message.len() + text.len());
    bytes.push(along);
    bytes.extend((message.len() as u64).to_le_bytes());
    bytes.extend(extra.to_le_bytes());
    bytes.extend(message);
    bytes.extend(text);
    let mut to = to;
    to.write_all(&bytes)
}

/// Reads one message: what goes along, the message, and the text's length or
/// the surface's number; `None` once the other end is gone.
fn read(from: &UnixStream) -> io::Result<Option<(u8, Vec<u8>, u64)>> {
    let mut head = [0; HEAD];
    let mut reader = from;
    match reader.read_exact(&mut head) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
            ) =>
        {
            return Ok(None);
        }
        other => other?,
    }
    let [along, lengths @ ..] = head;
    let (message, extra) = lengths.split_at(8);
    let number = |bytes: &[u8]| {
        bytes
            .iter()
            .rev()
            .fold(0, |all, byte| all << 8 | u64::from(*byte))
    };
    Ok(Some((along, take(from, number(message))?, number(extra))))
}

/// Reads the next `length` bytes.
fn take(from: &UnixStream, length: u64) -> io::Result<Vec<u8>> {
    if length > LONGEST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too long"));
    }
    let mut bytes = Vec::new();
    let got = from.take(length).read_to_end(&mut bytes)?;
    if got as u64 == length {
        Ok(bytes)
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

impl Socket {
    fn pass(&self, along: u8, message: &impl Serialize, extra: u64, text: &[u8]) -> io::Result<()> {
        let message = serde_json::to_vec(message)?;
        let _turn = self.sending.lock().unwrap_or_else(PoisonError::into_inner);
        write(&self.stream, along, &message, extra, text)
    }
}

/// Sends `message`.
///
/// # Errors
///
/// Returns an error when the other end is gone.
pub fn send(to: &Socket, message: &impl Serialize) -> io::Result<()> {
    to.pass(ALONE, message, 0, &[])
}

/// Sends `message` with a long text, which [`attached`] reads.
///
/// # Errors
///
/// Returns an error when the other end is gone, or the text is too long for
/// it.
pub fn send_with(to: &Socket, message: &impl Serialize, text: &str) -> io::Result<()> {
    let length = text.len() as u64;
    if length > LONGEST {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too long"));
    }
    to.pass(TEXT, message, length, text.as_bytes())
}

/// Sends `frame` with its surface, which the other side may read until it
/// says that it's done.
///
/// # Errors
///
/// Returns an error when the other end is gone.
pub fn lend(to: &Socket, frame: Frame, surface: Buffer<'_>) -> io::Result<()> {
    let Frames::Out(outbox) = &to.frames else {
        return Err(io::ErrorKind::Unsupported.into());
    };
    outbox.send(surface, frame.number)?;
    to.pass(SURFACE, &Tell::Frame(frame), frame.number, &[])
}

/// Waits for the next message; `None` once the other end is gone.
///
/// Only one thread may wait at a time.
///
/// # Errors
///
/// Returns an error for a message that isn't one of `T`'s.
pub fn receive<T: DeserializeOwned>(from: &Socket) -> io::Result<Option<(T, Option<Along>)>> {
    let Some((along, message, extra)) = read(&from.stream)? else {
        return Ok(None);
    };
    let along = match (along, &from.frames) {
        (ALONE, _) => None,
        (TEXT, _) => {
            let text = String::from_utf8(take(&from.stream, extra)?)
                .map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))?;
            Some(Along::Text(text))
        }
        (SURFACE, Frames::In(inbox)) => inbox.take(extra).map(Along::Surface),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "out of place")),
    };
    Ok(Some((serde_json::from_slice(&message)?, along)))
}

/// The text that came `along`.
///
/// # Errors
///
/// Returns an error when a surface did.
pub fn attached(along: Along) -> io::Result<String> {
    match along {
        Along::Text(text) => Ok(text),
        Along::Surface(_) => Err(io::Error::new(io::ErrorKind::InvalidData, "not a text")),
    }
}

#[cfg(test)]
mod tests {
    use objc2_core_foundation::{
        CFDictionary, CFNumber, CFRetained, CFString, kCFTypeDictionaryKeyCallBacks,
        kCFTypeDictionaryValueCallBacks,
    };
    use objc2_io_surface::{kIOSurfaceBytesPerElement, kIOSurfaceHeight, kIOSurfaceWidth};

    use super::*;
    use crate::Ask;

    /// The two ends, as the window and the browser have them.
    fn ends() -> (Socket, Socket) {
        let (here, there) = pair().expect("sockets");
        (here, joined(there).expect("the other end"))
    }

    /// A surface of 8 by `height` pixels.
    #[expect(unsafe_code, reason = "a surface is made from a dictionary")]
    fn surface(height: i32) -> CFRetained<IOSurfaceRef> {
        // SAFETY: The keys are the system's own names, each with a number,
        // which is what they take.
        unsafe {
            let keys: [&CFString; 3] =
                [kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement];
            let values = [8, height, 4].map(CFNumber::new_i32);
            let mut names = keys.map(|key| std::ptr::from_ref(key).cast());
            let mut numbers = values
                .each_ref()
                .map(|value| std::ptr::from_ref(&**value).cast());
            let what = CFDictionary::new(
                None,
                names.as_mut_ptr(),
                numbers.as_mut_ptr(),
                3,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            )
            .expect("a dictionary");
            IOSurfaceRef::new(&what).expect("a surface")
        }
    }

    #[test]
    fn a_text_goes_along_and_the_end_is_seen() {
        let (here, there) = ends();
        let long = "héllo ".repeat(50_000);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                send_with(&here, &Ask::Paste, &long).expect("send");
                send(&here, &Ask::Quit).expect("send");
                end(&here);
            });
            let (ask, text) = receive::<Ask>(&there).expect("receive").expect("one");
            assert_eq!(ask, Ask::Paste);
            assert_eq!(attached(text.expect("text")).expect("read"), long);
            let (ask, text) = receive::<Ask>(&there).expect("receive").expect("one");
            assert!(ask == Ask::Quit && text.is_none());
            assert!(receive::<Ask>(&there).expect("the end").is_none());
        });
        drop(here);
        assert!(send(&there, &Tell::Ready).is_err());
    }

    #[test]
    fn a_frame_brings_the_surface_with_its_number() {
        let (window, browser) = ends();
        let Frames::Out(outbox) = &browser.frames else {
            panic!("the browser's end sends frames");
        };
        // One whose message never came is passed over.
        outbox.send(&surface(2), 1).expect("send");
        let frame = Frame {
            number: 2,
            tab: 1,
            list: None,
            width: 8,
            height: 4,
            visible: (8, 4),
            stride: 0,
            offset: 0,
            modifier: 0,
            bgra: true,
        };
        lend(&browser, frame, &surface(4)).expect("send");
        let (tell, along) = receive::<Tell>(&window).expect("receive").expect("one");
        assert_eq!(tell, Tell::Frame(frame));
        let Some(Along::Surface(lent)) = along else {
            panic!("no surface came along");
        };
        assert_eq!(lent.open().expect("the surface").height(), 4);
    }

    #[test]
    fn a_stranger_puts_nothing_in_the_inbox() {
        let (window, browser) = ends();
        let Frames::Out(outbox) = &browser.frames else {
            panic!("the browser's end sends frames");
        };
        outbox.disguised().send(&surface(2), 1).expect("send");
        let Frames::In(inbox) = &window.frames else {
            panic!("the window's end takes frames");
        };
        assert!(inbox.take(1).is_none());
    }
}
