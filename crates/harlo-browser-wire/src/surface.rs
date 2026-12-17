//! Lends a frame's surface to another process, as a Mach port.
//!
//! The window opens an [`Inbox`] and tells the browser it starts what it's
//! called, which finds it with [`Outbox::find`]. Each message carries a
//! secret the two share, and others are let go.

// Rust guideline compliant 2026-10-09

#![expect(unsafe_code, reason = "Mach messages have no safe interface")]

use std::ffi::CStr;
use std::io;

use mach2::bootstrap::{bootstrap_check_in, bootstrap_look_up, bootstrap_port};
use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_port::{mach_port_deallocate, mach_port_mod_refs};
use mach2::message::{
    MACH_MSG_PORT_DESCRIPTOR, MACH_MSG_SUCCESS, MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MOVE_SEND,
    MACH_MSGH_BITS, MACH_MSGH_BITS_COMPLEX, MACH_RCV_MSG, MACH_RCV_TIMEOUT, MACH_SEND_MSG,
    mach_msg, mach_msg_body_t, mach_msg_destroy, mach_msg_header_t, mach_msg_port_descriptor_t,
    mach_msg_trailer_t,
};
use mach2::port::{MACH_PORT_NULL, MACH_PORT_RIGHT_RECEIVE, mach_port_t};
use mach2::traps::mach_task_self;
use objc2_core_foundation::CFRetained;
use objc2_io_surface::IOSurfaceRef;

/// What frames are known by.
pub(crate) type Secret = [u8; 16];

/// Marks a message as a frame.
const FRAME: i32 = 0x6861_726c;

/// How long to wait for a surface whose message has come already, in
/// milliseconds: it was sent before that.
const PATIENCE: u32 = 250;

/// A frame's message as it's sent.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Message {
    header: mach_msg_header_t,
    body: mach_msg_body_t,
    surface: mach_msg_port_descriptor_t,
    number: u64,
    secret: Secret,
}

/// The same with what the kernel adds at its end.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Received {
    message: Message,
    trailer: mach_msg_trailer_t,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "both are some hundred bytes"
)]
const SENT: u32 = size_of::<Message>() as u32;
#[expect(
    clippy::cast_possible_truncation,
    reason = "both are some hundred bytes"
)]
const ROOM: u32 = size_of::<Received>() as u32;

/// The right to a surface that another process lent. It may go to another
/// thread, as a surface itself may not.
#[derive(Debug)]
pub struct Surface(mach_port_t);

impl Surface {
    /// The surface, unless it's gone or the sender lent something else.
    #[must_use]
    pub fn open(&self) -> Option<CFRetained<IOSurfaceRef>> {
        IOSurfaceRef::lookup_from_mach_port(self.0)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: The message gave this process the right, once, and this is
        // its only owner. A surface that was opened keeps itself alive.
        unsafe { mach_port_deallocate(mach_task_self(), self.0) };
    }
}

/// Where frames come in.
#[derive(Debug)]
pub(crate) struct Inbox {
    port: mach_port_t,
    secret: Secret,
}

impl Inbox {
    /// Opens an inbox that others find by `name`, for frames with `secret`.
    pub(crate) fn open(name: &CStr, secret: Secret) -> io::Result<Self> {
        let mut port = MACH_PORT_NULL;
        // SAFETY: `name` ends in a zero byte and `port` outlives the call.
        let result = unsafe { bootstrap_check_in(bootstrap_port, name.as_ptr(), &raw mut port) };
        if result == KERN_SUCCESS {
            Ok(Self { port, secret })
        } else {
            Err(failed("opening the inbox", result))
        }
    }

    /// Takes the surface of frame `number` out, which was sent already.
    ///
    /// What was sent before it, and what isn't a frame, is let go.
    pub(crate) fn take(&self, number: u64) -> Option<Surface> {
        loop {
            let mut got = Received::default();
            // SAFETY: `got` has room for `ROOM` bytes, which is what the
            // kernel is told it may write.
            let result = unsafe {
                mach_msg(
                    &raw mut got.message.header,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                    0,
                    ROOM,
                    self.port,
                    PATIENCE,
                    MACH_PORT_NULL,
                )
            };
            if result != MACH_MSG_SUCCESS {
                return None;
            }
            let message = got.message;
            if message.header.msgh_id != FRAME
                || message.header.msgh_size != SENT
                || message.header.msgh_bits & MACH_MSGH_BITS_COMPLEX == 0
                || message.body.msgh_descriptor_count != 1
                || u32::from(message.surface.type_) != MACH_MSG_PORT_DESCRIPTOR
                || message.secret != self.secret
            {
                // SAFETY: The kernel filled the message in, and nothing in
                // it was taken out.
                unsafe { mach_msg_destroy(&raw mut got.message.header) };
                continue;
            }
            // Dropped, when it's another frame's.
            let surface = Surface(message.surface.name);
            if message.number == number {
                return Some(surface);
            }
        }
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        // SAFETY: The right to receive is this one's alone. With it the
        // kernel lets go of what wasn't taken out.
        unsafe { mach_port_mod_refs(mach_task_self(), self.port, MACH_PORT_RIGHT_RECEIVE, -1) };
    }
}

/// Where the browser sends its frames.
#[derive(Debug)]
pub(crate) struct Outbox {
    port: mach_port_t,
    secret: Secret,
}

impl Outbox {
    /// Finds the inbox called `name`, which knows frames by `secret`.
    pub(crate) fn find(name: &CStr, secret: Secret) -> io::Result<Self> {
        let mut port = MACH_PORT_NULL;
        // SAFETY: `name` ends in a zero byte and `port` outlives the call.
        let result = unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &raw mut port) };
        if result == KERN_SUCCESS {
            Ok(Self { port, secret })
        } else {
            Err(failed("finding the window's inbox", result))
        }
    }

    /// Sends the surface of frame `number`. Waits while the inbox is full,
    /// and fails once the window is gone.
    pub(crate) fn send(&self, surface: &IOSurfaceRef, number: u64) -> io::Result<()> {
        let port = surface.create_mach_port();
        let mut message = Message {
            header: mach_msg_header_t {
                msgh_bits: MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0) | MACH_MSGH_BITS_COMPLEX,
                msgh_size: SENT,
                msgh_remote_port: self.port,
                msgh_id: FRAME,
                ..mach_msg_header_t::default()
            },
            body: mach_msg_body_t {
                msgh_descriptor_count: 1,
            },
            surface: mach_msg_port_descriptor_t::new(port, MACH_MSG_TYPE_MOVE_SEND),
            number,
            secret: self.secret,
        };
        // SAFETY: `message` is `SENT` bytes long and laid out as its header
        // says; the kernel only reads it.
        let result = unsafe {
            mach_msg(
                &raw mut message.header,
                MACH_SEND_MSG,
                SENT,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL,
            )
        };
        if result == MACH_MSG_SUCCESS {
            return Ok(());
        }
        // SAFETY: A message that wasn't sent leaves the right here.
        unsafe { mach_port_deallocate(mach_task_self(), port) };
        Err(failed("sending a frame", result))
    }

    /// The same inbox, for somebody who doesn't know the secret.
    #[cfg(test)]
    pub(crate) fn disguised(&self) -> std::mem::ManuallyDrop<Self> {
        std::mem::ManuallyDrop::new(Self {
            port: self.port,
            secret: Secret::default(),
        })
    }
}

impl Drop for Outbox {
    fn drop(&mut self) {
        // SAFETY: The right to send came from looking the inbox up, once.
        unsafe { mach_port_deallocate(mach_task_self(), self.port) };
    }
}

fn failed(what: &str, code: i32) -> io::Error {
    io::Error::other(format!("{what} failed ({code:#x})"))
}
