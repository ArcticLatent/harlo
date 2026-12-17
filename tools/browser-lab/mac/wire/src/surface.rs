//! Lends a frame's surface to another process, as a Mach port.
//!
//! The window opens an [`Inbox`] under a name nobody can guess and tells it
//! to the browser it starts, which finds it with [`Outbox::find`]. Each
//! message says which process sent it, as the kernel knows it, so the window
//! can ignore any other.

// Rust guideline compliant 2026-10-09

#![expect(unsafe_code, reason = "Mach messages have no safe interface")]

use std::ffi::CStr;
use std::io;
use std::mem::size_of;

use mach2::bootstrap::{bootstrap_check_in, bootstrap_look_up, bootstrap_port};
use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_port::{mach_port_deallocate, mach_port_mod_refs};
use mach2::message::{
    MACH_MSG_PORT_DESCRIPTOR, MACH_MSG_SUCCESS, MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MOVE_SEND,
    MACH_MSGH_BITS, MACH_MSGH_BITS_COMPLEX, MACH_RCV_MSG, MACH_RCV_TRAILER_AUDIT, MACH_SEND_MSG,
    MACH_SEND_TIMEOUT, mach_msg, mach_msg_audit_trailer_t, mach_msg_body_t, mach_msg_destroy,
    mach_msg_header_t, mach_msg_port_descriptor_t,
};
use mach2::port::{MACH_PORT_NULL, MACH_PORT_RIGHT_RECEIVE, mach_port_t};
use mach2::traps::mach_task_self;
use objc2_core_foundation::CFRetained;
use objc2_io_surface::IOSurfaceRef;

/// Marks a message as a frame.
const FRAME: i32 = 0x6861_726c;

/// How long a full inbox may hold the browser up, in milliseconds.
const PATIENCE: u32 = 250;

/// Has the kernel add who sent a message.
const WITH_SENDER: i32 = (MACH_RCV_TRAILER_AUDIT << 24).cast_signed();

/// A frame's message as it's sent.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Message {
    header: mach_msg_header_t,
    body: mach_msg_body_t,
    surface: mach_msg_port_descriptor_t,
    number: u64,
    visible: [u32; 2],
}

/// The same with what the kernel adds at its end.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Received {
    message: Message,
    trailer: mach_msg_audit_trailer_t,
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

/// The right to a surface. It may go to another thread, as a surface itself
/// may not.
#[derive(Debug)]
pub struct Lent(mach_port_t);

impl Lent {
    /// The surface, unless it's gone or the sender lent something else.
    #[must_use]
    pub fn surface(&self) -> Option<CFRetained<IOSurfaceRef>> {
        IOSurfaceRef::lookup_from_mach_port(self.0)
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        // SAFETY: The message gave this process the right, once, and this is
        // its only owner. A surface that was opened keeps itself alive.
        unsafe { mach_port_deallocate(mach_task_self(), self.0) };
    }
}

/// A frame that came.
#[derive(Debug)]
pub struct Frame {
    /// Counts up from 1.
    pub number: u64,
    /// The part that was drawn, from the top left corner.
    pub visible: (u32, u32),
    /// Where it was drawn.
    pub lent: Lent,
    /// The process that sent it.
    pub from: u32,
}

/// Where frames come in.
#[derive(Debug)]
pub struct Inbox(mach_port_t);

impl Inbox {
    /// Opens an inbox that others find by `name`.
    ///
    /// # Errors
    ///
    /// Returns an error when the system refuses the name.
    pub fn open(name: &CStr) -> io::Result<Self> {
        let mut port = MACH_PORT_NULL;
        // SAFETY: `name` ends in a zero byte and `port` outlives the call.
        let result = unsafe { bootstrap_check_in(bootstrap_port, name.as_ptr(), &raw mut port) };
        if result == KERN_SUCCESS {
            Ok(Self(port))
        } else {
            Err(failed("opening the inbox", result))
        }
    }

    /// Waits for the next frame; `None` once the inbox is closed.
    ///
    /// Messages that aren't frames are let go.
    #[must_use]
    pub fn receive(&self) -> Option<Frame> {
        loop {
            let mut got = Received::default();
            // SAFETY: `got` has room for `ROOM` bytes, which is what the
            // kernel is told it may write.
            let result = unsafe {
                mach_msg(
                    &raw mut got.message.header,
                    MACH_RCV_MSG | WITH_SENDER,
                    0,
                    ROOM,
                    self.0,
                    0,
                    MACH_PORT_NULL,
                )
            };
            if result != MACH_MSG_SUCCESS {
                return None;
            }
            let Message {
                header,
                body,
                surface,
                number,
                visible,
            } = got.message;
            if header.msgh_id != FRAME
                || header.msgh_size != SENT
                || header.msgh_bits & MACH_MSGH_BITS_COMPLEX == 0
                || body.msgh_descriptor_count != 1
                || u32::from(surface.type_) != MACH_MSG_PORT_DESCRIPTOR
            {
                // SAFETY: The kernel filled the message in, and nothing in
                // it was taken out.
                unsafe { mach_msg_destroy(&raw mut got.message.header) };
                continue;
            }
            return Some(Frame {
                number,
                visible: (visible[0], visible[1]),
                lent: Lent(surface.name),
                // Where the kernel keeps the sender's process number.
                from: got.trailer.msgh_audit.val[5],
            });
        }
    }

    /// Closes the inbox, which ends a [`receive`](Self::receive) that waits.
    pub fn close(&self) {
        // SAFETY: Giving up a right by name touches no memory. A second time
        // finds none and fails.
        unsafe { mach_port_mod_refs(mach_task_self(), self.0, MACH_PORT_RIGHT_RECEIVE, -1) };
    }
}

/// Where the browser sends its frames.
#[derive(Debug)]
pub struct Outbox(mach_port_t);

impl Outbox {
    /// Finds the inbox called `name`.
    ///
    /// # Errors
    ///
    /// Returns an error when there is none.
    pub fn find(name: &CStr) -> io::Result<Self> {
        let mut port = MACH_PORT_NULL;
        // SAFETY: `name` ends in a zero byte and `port` outlives the call.
        let result = unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &raw mut port) };
        if result == KERN_SUCCESS {
            Ok(Self(port))
        } else {
            Err(failed("finding the window's inbox", result))
        }
    }

    /// Sends `surface`, whose first `visible` pixels were drawn.
    ///
    /// # Errors
    ///
    /// Returns an error when the window is gone or takes nothing.
    pub fn send(&self, surface: &IOSurfaceRef, number: u64, visible: (u32, u32)) -> io::Result<()> {
        let port = surface.create_mach_port();
        let mut message = Message {
            header: mach_msg_header_t {
                msgh_bits: MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0) | MACH_MSGH_BITS_COMPLEX,
                msgh_size: SENT,
                msgh_remote_port: self.0,
                msgh_id: FRAME,
                ..mach_msg_header_t::default()
            },
            body: mach_msg_body_t {
                msgh_descriptor_count: 1,
            },
            surface: mach_msg_port_descriptor_t::new(port, MACH_MSG_TYPE_MOVE_SEND),
            number,
            visible: [visible.0, visible.1],
        };
        // SAFETY: `message` is `SENT` bytes long and laid out as its header
        // says; the kernel only reads it.
        let result = unsafe {
            mach_msg(
                &raw mut message.header,
                MACH_SEND_MSG | MACH_SEND_TIMEOUT,
                SENT,
                0,
                MACH_PORT_NULL,
                PATIENCE,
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
}

fn failed(what: &str, code: i32) -> io::Error {
    io::Error::other(format!("{what} failed ({code:#x})"))
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    #[test]
    fn strangers_find_no_inbox() {
        let name = CString::new(format!("harlo.lab.none.{}", std::process::id())).unwrap();
        assert!(Outbox::find(&name).is_err());
    }

    #[test]
    fn closing_ends_a_wait() {
        let name = CString::new(format!("harlo.lab.close.{}", std::process::id())).unwrap();
        let inbox = Inbox::open(&name).unwrap();
        std::thread::scope(|threads| {
            let waits = threads.spawn(|| inbox.receive().is_none());
            std::thread::sleep(std::time::Duration::from_millis(50));
            inbox.close();
            assert!(waits.join().unwrap());
        });
    }
}
