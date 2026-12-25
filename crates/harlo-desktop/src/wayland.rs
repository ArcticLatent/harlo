//! A Wayland desktop's pictures, clicks and keys, by the compositor's own
//! protocols.
//!
//! A picture is of one window, whatever covers it. Clicks and keys go
//! through a pointer and a keyboard the compositor makes for Harlo's
//! connection alone and takes away with it. No input device is made: one
//! would reach the whole machine, not this session.

// Rust guideline compliant 2026-10-09

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::thread;
use std::time::{Duration, Instant};

use harlo_desktop_wire::How;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::globals::{BindError, GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    event_created_child,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::{
    self, ExtForeignToplevelHandleV1,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_list_v1::{
    self, ExtForeignToplevelListV1,
};
use wayland_protocols::ext::image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::{
    self, ExtImageCopyCaptureFrameV1, FailureReason,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::{
    ExtImageCopyCaptureManagerV1, Options,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_session_v1::{
    self, ExtImageCopyCaptureSessionV1,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;
use xa11y::{Key, Point, Rect, Screenshot};

use crate::keymap::{Keymap, Stroke};
use crate::kwin;
use crate::screen::Combo;

/// How long the compositor has to answer: many frames, so this only ends
/// the wait for one that hangs.
const ANSWER: Duration = Duration::from_secs(3);

/// How long the pointer rests on a control before it is pressed, so the app
/// has seen it come.
const HOVER: Duration = Duration::from_millis(80);

/// How long a button or key stays down: longer than a frame, shorter than
/// it takes a key to repeat.
const DOWN: Duration = Duration::from_millis(25);

/// The kernel's codes of the left and the right mouse button.
const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;

/// How long after a click the second of a double click comes: longer than a
/// frame, much shorter than the quickest setting people choose.
const AGAIN: Duration = Duration::from_millis(60);

/// How long a drag is on its way, and how often it moves on. Apps take the
/// first moves for the start of a drag and follow the rest.
const CARRY: Duration = Duration::from_millis(320);
const STEP: Duration = Duration::from_millis(16);

/// How long a drag rests over its end before it is let go, for the app to
/// say it takes what is dropped.
const REST: Duration = Duration::from_millis(200);

/// How long apps go on scrolling after the wheel stops. The pointer stays
/// until then: where there is no other, some crash when it goes meanwhile.
const GLIDE: Duration = Duration::from_millis(300);

/// How far a wheel turns with one notch, as compositors tell apps.
const NOTCH: f64 = 15.0;

/// The version of KDE's input that presses keys and can be taken away. Any
/// Plasma 6 has it.
const FAKE_INPUT: u32 = 5;

/// The version of a monitor that tells its name.
const NAMED: u32 = 4;

/// How often a picture is tried when the window's size changes meanwhile.
const TRIES: usize = 3;

/// What a row of a picture's bytes comes in whole numbers of: a word.
const WORD: u32 = 4;

/// A connection to the session's compositor.
pub(crate) struct Wayland {
    globals: GlobalList,
    queue: EventQueue<Seen>,
    seen: Seen,
    /// When it connected, which its events' times are counted from.
    since: Instant,
}

/// What the compositor told this connection.
#[derive(Default)]
struct Seen {
    /// The open windows, each with its name once that is told.
    windows: Vec<(ExtForeignToplevelHandleV1, Option<String>)>,
    /// The monitors, each with its name.
    outputs: Vec<(WlOutput, String)>,
    /// What a picture's buffer must be like.
    size: Option<(u32, u32)>,
    formats: Vec<wl_shm::Format>,
    /// Whether all of that was told.
    ready: bool,
    /// Whether the compositor won't take pictures of the window, or no more.
    stopped: bool,
    /// How taking the picture went.
    shot: Option<Result<(), Option<FailureReason>>>,
    /// Whether there is a keyboard, and its keymap: a file and its length.
    keyboard: Option<bool>,
    keymap: Option<(OwnedFd, u32)>,
}

/// Why there is no picture of a window.
#[derive(Debug)]
pub(crate) enum Unseen {
    /// The person keeps the window out of pictures, or it is gone.
    Withheld,
    /// Something went wrong.
    Failed(String),
}

impl From<String> for Unseen {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl Wayland {
    /// Connects to the compositor `WAYLAND_DISPLAY` names.
    pub(crate) fn connect() -> Result<Self, String> {
        let failed = |error: &dyn std::fmt::Display| {
            format!("Harlo couldn't reach the desktop's compositor: {error}")
        };
        let connection = Connection::connect_to_env().map_err(|error| failed(&error))?;
        let (globals, queue) = registry_queue_init(&connection).map_err(|error| failed(&error))?;
        Ok(Self {
            globals,
            queue,
            seen: Seen::default(),
            since: Instant::now(),
        })
    }

    /// Whether the compositor has all that pictures, clicks and keys take.
    pub(crate) fn able(&self) -> bool {
        self.offers(&[
            WlShm::interface().name,
            WlSeat::interface().name,
            ExtForeignToplevelListV1::interface().name,
            ExtForeignToplevelImageCaptureSourceManagerV1::interface().name,
            ExtImageCopyCaptureManagerV1::interface().name,
            ZwlrVirtualPointerManagerV1::interface().name,
            ZwpVirtualKeyboardManagerV1::interface().name,
        ])
    }

    /// Whether the compositor gives pictures of a whole monitor.
    pub(crate) fn shows_screens(&self) -> bool {
        self.offers(&[ExtOutputImageCaptureSourceManagerV1::interface().name])
    }

    /// Whether the compositor is KDE's and lets Harlo move the pointer and
    /// press keys.
    pub(crate) fn has_fake_input(&self) -> bool {
        self.offers(&[OrgKdeKwinFakeInput::interface().name])
    }

    /// Whether the compositor has all of `needed`.
    fn offers(&self, needed: &[&str]) -> bool {
        self.globals.contents().with_list(|offered| {
            needed
                .iter()
                .all(|name| offered.iter().any(|global| global.interface == *name))
        })
    }

    /// The compositor's `I`, at version 1: all this needs of most.
    fn bind<I>(&self) -> Result<I, String>
    where
        I: Proxy + 'static,
        Seen: Dispatch<I, ()>,
    {
        self.bind_at(1)
    }

    /// The compositor's `I`, at `version`.
    fn bind_at<I>(&self, version: u32) -> Result<I, String>
    where
        I: Proxy + 'static,
        Seen: Dispatch<I, ()>,
    {
        self.globals
            .bind(&self.queue.handle(), version..=version, ())
            .map_err(|error: BindError| lacking(I::interface().name, &error))
    }

    /// Waits until `told` holds of what the compositor said, and says
    /// whether it did in time.
    fn wait(&mut self, told: impl Fn(&Seen) -> bool) -> Result<bool, String> {
        let end = Instant::now() + ANSWER;
        loop {
            self.queue
                .dispatch_pending(&mut self.seen)
                .map_err(|error| broken(&error))?;
            if told(&self.seen) {
                return Ok(true);
            }
            self.queue.flush().map_err(|error| broken(&error))?;
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            let came = {
                let socket = guard.connection_fd();
                let mut waiting = [PollFd::new(&socket, PollFlags::IN)];
                let left = Timespec::try_from(left).map_err(|error| broken(&error))?;
                match poll(&mut waiting, Some(&left)) {
                    Ok(came) => came > 0,
                    Err(rustix::io::Errno::INTR) => false,
                    Err(error) => return Err(broken(&error)),
                }
            };
            if came {
                guard.read().map_err(|error| broken(&error))?;
            }
        }
    }

    /// Has the compositor take in all that was asked of it, and hears what
    /// it says to it.
    fn settle(&mut self) -> Result<(), String> {
        self.queue
            .roundtrip(&mut self.seen)
            .map(drop)
            .map_err(|error| broken(&error))
    }

    /// The milliseconds an event is stamped with.
    fn time(&self) -> u32 {
        // (It wraps around, as the protocol's times do.)
        u32::try_from(self.since.elapsed().as_millis() & u128::from(u32::MAX)).unwrap_or(0)
    }

    /// A picture of the window the compositor calls `id`, wherever it is
    /// and whatever covers it.
    pub(crate) fn picture(&mut self, id: &str) -> Result<Screenshot, Unseen> {
        let _list: ExtForeignToplevelListV1 = self.bind()?;
        let sources: ExtForeignToplevelImageCaptureSourceManagerV1 = self.bind()?;
        // The windows come in one answer, their names in the next.
        self.settle()?;
        self.settle()?;
        let window = self
            .seen
            .windows
            .iter()
            .find(|(_, name)| name.as_deref() == Some(id))
            .map(|(window, _)| window.clone())
            .ok_or(Unseen::Withheld)?;
        let source = sources.create_source(&window, &self.queue.handle(), ());
        self.capture(&source)
    }

    /// A picture of all that shows on the monitor `name`.
    pub(crate) fn screen(&mut self, name: &str) -> Result<Screenshot, String> {
        let sources: ExtOutputImageCaptureSourceManagerV1 = self.bind()?;
        let numbers: Vec<u32> = self.globals.contents().with_list(|offered| {
            offered
                .iter()
                .filter(|global| {
                    global.interface == WlOutput::interface().name && global.version >= NAMED
                })
                .map(|global| global.name)
                .collect()
        });
        let handle = self.queue.handle();
        for number in numbers {
            let _output: WlOutput = self.globals.registry().bind(number, NAMED, &handle, ());
        }
        self.settle()?;
        let output = self
            .seen
            .outputs
            .iter()
            .find(|(_, told)| told == name)
            .map(|(output, _)| output.clone())
            .ok_or("The desktop's compositor doesn't show that monitor.")?;
        let source = sources.create_source(&output, &handle, ());
        self.capture(&source).map_err(|unseen| match unseen {
            Unseen::Withheld => "The desktop's compositor shows no pictures of it.".to_owned(),
            Unseen::Failed(message) => message,
        })
    }

    /// A picture of `source`.
    fn capture(&mut self, source: &ExtImageCaptureSourceV1) -> Result<Screenshot, Unseen> {
        let shm: WlShm = self.bind()?;
        let captures: ExtImageCopyCaptureManagerV1 = self.bind()?;
        let session = captures.create_session(source, Options::empty(), &self.queue.handle(), ());
        for _ in 0..TRIES {
            if !self.wait(|seen| seen.ready || seen.stopped)? {
                break;
            }
            if self.seen.stopped {
                return Err(Unseen::Withheld);
            }
            if let Some(picture) = self.take(&shm, &session)? {
                return Ok(picture);
            }
        }
        Err(Unseen::Failed(
            "The desktop's compositor gave no picture of the window.".to_owned(),
        ))
    }

    /// One picture of what `session` shows; `None` when the window's size
    /// changed meanwhile, or it wasn't taken in time.
    fn take(
        &mut self,
        shm: &WlShm,
        session: &ExtImageCopyCaptureSessionV1,
    ) -> Result<Option<Screenshot>, Unseen> {
        let (width, height) = self
            .seen
            .size
            .ok_or_else(|| "The compositor didn't say how large the window is.".to_owned())?;
        let (format, pixel) = self
            .seen
            .formats
            .iter()
            .find_map(|&format| Some((format, Pixel::of(format)?)))
            .ok_or_else(|| "The compositor gives pictures in no form Harlo reads.".to_owned())?;
        let too_large = || "The window is too large for a picture.".to_owned();
        let row = width
            .checked_mul(pixel.bytes)
            .and_then(|row| row.checked_next_multiple_of(WORD))
            .ok_or_else(too_large)?;
        let bytes = row.checked_mul(height).ok_or_else(too_large)?;
        let number = |value: u32| i32::try_from(value).map_err(|_error| too_large());

        let memory = memory("harlo-picture").map_err(|error| error.to_string())?;
        memory
            .set_len(u64::from(bytes))
            .map_err(|error| error.to_string())?;
        let handle = self.queue.handle();
        let pool = shm.create_pool(memory.as_fd(), number(bytes)?, &handle, ());
        let buffer = pool.create_buffer(
            0,
            number(width)?,
            number(height)?,
            number(row)?,
            format,
            &handle,
            (),
        );
        let frame = session.create_frame(&handle, ());
        frame.attach_buffer(&buffer);
        frame.damage_buffer(0, 0, number(width)?, number(height)?);
        // What the buffer must be like is told again if it changes.
        self.seen.shot = None;
        frame.capture();
        let taken = self.wait(|seen| seen.shot.is_some())?;
        frame.destroy();
        buffer.destroy();
        pool.destroy();
        match self.seen.shot.take() {
            Some(Ok(())) if taken => {}
            Some(Err(Some(FailureReason::Stopped))) => return Err(Unseen::Withheld),
            _ => return Ok(None),
        }
        let size = usize::try_from(bytes).map_err(|_error| too_large())?;
        let mut pixels = vec![0; size];
        memory
            .read_exact_at(&mut pixels, 0)
            .map_err(|error| error.to_string())?;
        let pixels = pixel.rgba(&pixels, width, row).ok_or_else(too_large)?;
        Ok(Some(Screenshot::new(width, height, pixels, 1.0)))
    }

    /// A pointer of Harlo's own, on a desktop that spans `span`.
    pub(crate) fn pointer(self, span: Rect) -> Result<Pointer, String> {
        let device = if self.has_fake_input() {
            let input: OrgKdeKwinFakeInput = self.bind_at(FAKE_INPUT)?;
            input.authenticate(
                "Harlo".to_owned(),
                "An agent clicks in an app you allowed".to_owned(),
            );
            Device::Plasma(input)
        } else {
            let manager: ZwlrVirtualPointerManagerV1 = self.bind()?;
            Device::Wlr(manager.create_virtual_pointer(None, &self.queue.handle(), ()))
        };
        Ok(Pointer {
            wayland: self,
            device,
            span,
        })
    }

    /// A keyboard to press keys with, laid out as the person's.
    pub(crate) fn keyboard(mut self) -> Result<Keyboard, String> {
        let seat: WlSeat = self.bind()?;
        self.wait(|seen| seen.keyboard.is_some())?;
        let mut text = None;
        if self.seen.keyboard == Some(true) {
            let _keyboard = seat.get_keyboard(&self.queue.handle(), ());
            self.wait(|seen| seen.keymap.is_some())?;
            if let Some((file, length)) = self.seen.keymap.take() {
                text = Some(keymap_text(file, length).map_err(|error| error.to_string())?);
            }
        }
        let keymap = Keymap::new(text)?;
        if self.has_fake_input() {
            let input: OrgKdeKwinFakeInput = self.bind_at(FAKE_INPUT)?;
            input.authenticate(
                "Harlo".to_owned(),
                "An agent types in an app you allowed".to_owned(),
            );
            return Ok(Keyboard {
                wayland: self,
                keys: Keys::Plasma(input, kwin::layout()),
                keymap,
            });
        }
        self.keyboard_with(&seat, keymap)
    }

    /// A keyboard of `seat` laid out as `keymap` says.
    fn keyboard_with(mut self, seat: &WlSeat, keymap: Keymap) -> Result<Keyboard, String> {
        let manager: ZwpVirtualKeyboardManagerV1 = self.bind()?;
        let device = manager.create_virtual_keyboard(seat, &self.queue.handle(), ());
        let mut file = memory("harlo-keymap").map_err(|error| error.to_string())?;
        // Ended by a zero, as the protocol has it.
        let text = [keymap.text().as_bytes(), &[0]].concat();
        file.write_all(&text).map_err(|error| error.to_string())?;
        let length = u32::try_from(text.len())
            .map_err(|_error| "The keyboard's layout is too long.".to_owned())?;
        device.keymap(
            wl_keyboard::KeymapFormat::XkbV1.into(),
            file.as_fd(),
            length,
        );
        self.settle()?;
        Ok(Keyboard {
            wayland: self,
            keys: Keys::Virtual(device),
            keymap,
        })
    }
}

/// How a compositor takes the moves of a pointer.
enum Device {
    /// A pointer that is a device of its own.
    Wlr(ZwlrVirtualPointerV1),
    /// The person's pointer, moved for them.
    Plasma(OrgKdeKwinFakeInput),
}

/// A pointer of Harlo's own, which the compositor takes away when dropped.
///
/// Each of its uses says whether it was done: not when `clear` says, once
/// the pointer is there, that it would go to something else.
pub(crate) struct Pointer {
    wayland: Wayland,
    device: Device,
    span: Rect,
}

impl Pointer {
    /// A click at `point`.
    pub(crate) fn click(
        &mut self,
        point: Point,
        how: How,
        clear: impl Fn() -> Result<bool, String>,
    ) -> Result<bool, String> {
        if !self.ready(point, clear)? {
            return Ok(false);
        }
        let (button, times) = match how {
            How::Once => (LEFT, 1),
            How::Twice => (LEFT, 2),
            How::Right => (RIGHT, 1),
        };
        for time in 0..times {
            if time > 0 {
                thread::sleep(AGAIN);
            }
            // The person may have moved the mouse meanwhile. The compositor
            // takes these in one go, so the press is where the aim is.
            self.aim(point)?;
            self.button(button, ButtonState::Pressed);
            self.wayland.settle()?;
            thread::sleep(DOWN);
            self.button(button, ButtonState::Released);
            self.wayland.settle()?;
        }
        Ok(true)
    }

    /// Drags what is at `from` to `to` and drops it there, if it is `clear`
    /// before and `still` is at the end.
    pub(crate) fn drag(
        &mut self,
        from: Point,
        to: Point,
        clear: impl Fn() -> Result<bool, String>,
        still: impl Fn() -> Result<bool, String>,
    ) -> Result<bool, String> {
        if !self.ready(from, clear)? {
            return Ok(false);
        }
        self.aim(from)?;
        self.button(LEFT, ButtonState::Pressed);
        let carried = self.carry(from, to, still);
        if !matches!(carried, Ok(true)) {
            // Back to where it was, not dropped on something else.
            drop(self.aim(from));
            drop(self.wayland.settle());
            thread::sleep(HOVER);
        }
        // In any case no button stays down.
        self.button(LEFT, ButtonState::Released);
        self.wayland.settle()?;
        carried
    }

    /// Moves from `from` to `to` with the button down, and says whether what
    /// it holds can be dropped there.
    fn carry(
        &mut self,
        from: Point,
        to: Point,
        clear: impl Fn() -> Result<bool, String>,
    ) -> Result<bool, String> {
        self.wayland.settle()?;
        thread::sleep(DOWN);
        let steps = i64::try_from(CARRY.as_millis() / STEP.as_millis()).unwrap_or(1);
        for step in 1..=steps {
            let along = |from: i32, to: i32| {
                let way = (i64::from(to) - i64::from(from)) * step / steps;
                i32::try_from(i64::from(from) + way).unwrap_or(to)
            };
            self.aim(Point::new(along(from.x, to.x), along(from.y, to.y)))?;
            self.wayland.settle()?;
            thread::sleep(STEP);
        }
        thread::sleep(REST);
        let clear = clear()?;
        self.aim(to)?;
        self.wayland.settle()?;
        Ok(clear)
    }

    /// Turns the wheel at `point`: `notches` down, or up when negative.
    pub(crate) fn turn(
        &mut self,
        point: Point,
        notches: i32,
        clear: impl Fn() -> Result<bool, String>,
    ) -> Result<bool, String> {
        if !self.ready(point, clear)? {
            return Ok(false);
        }
        self.aim(point)?;
        for _ in 0..notches.unsigned_abs() {
            self.notch(notches.signum());
            self.wayland.settle()?;
            // One turn, not one jump.
            thread::sleep(STEP);
        }
        thread::sleep(GLIDE);
        Ok(true)
    }

    /// Rests beside `point`, so the app has seen the pointer come, and says
    /// whether it is still `clear`.
    fn ready(
        &mut self,
        point: Point,
        clear: impl Fn() -> Result<bool, String>,
    ) -> Result<bool, String> {
        // One to the side, so that what comes next moves the pointer: where
        // there was none before, an app learns only by a move where it is.
        let aside = if point.x > self.span.x { -1 } else { 1 };
        self.aim(Point::new(point.x.saturating_add(aside), point.y))?;
        self.wayland.settle()?;
        thread::sleep(HOVER);
        clear()
    }

    /// Moves to `point`.
    fn aim(&self, point: Point) -> Result<(), String> {
        let span = self.span;
        let along = |at: i32, start: i32, length: u32| {
            // Halves of a pixel, for the middle of one and not its edge.
            u32::try_from((i64::from(at) - i64::from(start)) * 2 + 1)
                .ok()
                .filter(|&at| length.checked_mul(2).is_some_and(|end| at < end))
                .ok_or("That point isn't on the desktop.")
        };
        let x = along(point.x, span.x, span.width)?;
        let y = along(point.y, span.y, span.height)?;
        match &self.device {
            Device::Wlr(pointer) => {
                let time = self.wayland.time();
                pointer.motion_absolute(time, x, y, span.width * 2, span.height * 2);
                pointer.frame();
            }
            Device::Plasma(input) => {
                input.pointer_motion_absolute(f64::from(point.x) + 0.5, f64::from(point.y) + 0.5);
            }
        }
        Ok(())
    }

    /// Presses or lets go of the button `code`.
    fn button(&self, code: u32, state: ButtonState) {
        match &self.device {
            Device::Wlr(pointer) => {
                pointer.button(self.wayland.time(), code, state);
                pointer.frame();
            }
            Device::Plasma(input) => input.button(code, state.into()),
        }
    }

    /// Turns the wheel by one notch: down for 1, up for -1.
    fn notch(&self, way: i32) {
        let axis = Axis::VerticalScroll;
        let far = NOTCH * f64::from(way);
        match &self.device {
            Device::Wlr(pointer) => {
                pointer.axis_source(AxisSource::Wheel);
                pointer.axis_discrete(self.wayland.time(), axis, far, way);
                pointer.frame();
            }
            Device::Plasma(input) => input.axis(axis.into(), far),
        }
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        match &self.device {
            Device::Wlr(pointer) => pointer.destroy(),
            Device::Plasma(input) => input.destroy(),
        }
        // The compositor takes it away with the connection in any case.
        drop(self.wayland.settle());
    }
}

/// How a compositor takes key presses.
enum Keys {
    /// A keyboard that is a device of its own.
    Virtual(ZwpVirtualKeyboardV1),
    /// The person's keyboard, pressed for them, with this layout in use.
    Plasma(OrgKdeKwinFakeInput, u32),
}

/// A keyboard of Harlo's own, which the compositor takes away when dropped.
pub(crate) struct Keyboard {
    wayland: Wayland,
    keys: Keys,
    keymap: Keymap,
}

impl Keyboard {
    /// How `combo` is pressed: the keys held down first, then the key.
    fn strokes(&self, combo: &Combo) -> Result<(Vec<(Stroke, u32)>, Stroke), String> {
        let find = |key: &Key| {
            match &self.keys {
                Keys::Virtual(_) => self.keymap.stroke(key),
                Keys::Plasma(_, layout) => self.keymap.stroke_on(key, *layout),
            }
            .ok_or_else(|| format!("The person's keyboard has no key for {key:?}."))
        };
        let key = find(&combo.key)?;
        let mut held: Vec<Key> = combo.held.clone();
        // A symbol above another on its key takes shift.
        if key.held & self.keymap.holding(&Key::Shift) != 0 && !held.contains(&Key::Shift) {
            held.push(Key::Shift);
        }
        let mut held = held
            .iter()
            .map(|held| Ok((find(held)?, self.keymap.holding(held))))
            .collect::<Result<Vec<_>, String>>()?;
        if let Keys::Plasma(_, layout) = &self.keys {
            // A real keyboard has no way to tell of what isn't pressed.
            let down = held.iter().fold(0, |down, &(_, bit)| down | bit);
            held.extend(
                self.keymap
                    .holders(key.held & !down, *layout)
                    .ok_or_else(|| {
                        format!("The person's keyboard has no key for {:?}.", combo.key)
                    })?,
            );
        }
        Ok((held, key))
    }

    /// Whether the keyboard has every key of `combos`, so that none is
    /// pressed when one is missing.
    pub(crate) fn has(&self, combos: &[Combo]) -> Result<(), String> {
        combos
            .iter()
            .try_for_each(|combo| self.strokes(combo).map(drop))
    }

    /// Presses `combo` once.
    pub(crate) fn strike(&mut self, combo: &Combo) -> Result<(), String> {
        let (held, key) = self.strokes(combo)?;
        let mut down = 0;
        for &(stroke, bit) in &held {
            self.key(stroke, true);
            down |= bit;
            self.holding(down, key.layout);
        }
        // (AltGr and its like are only told of, not pressed: which key they
        // are differs, and apps go by what is held.)
        self.holding(down | key.held, key.layout);
        self.key(key, true);
        self.wayland.settle()?;
        thread::sleep(DOWN);
        self.key(key, false);
        for &(stroke, bit) in held.iter().rev() {
            self.key(stroke, false);
            down &= !bit;
            self.holding(down, key.layout);
        }
        self.holding(0, 0);
        self.wayland.settle()
    }

    /// Presses or lets go of the key of `stroke`.
    fn key(&self, stroke: Stroke, down: bool) {
        let state = if down {
            wl_keyboard::KeyState::Pressed
        } else {
            wl_keyboard::KeyState::Released
        };
        match &self.keys {
            Keys::Virtual(device) => device.key(self.wayland.time(), stroke.code, state.into()),
            Keys::Plasma(input, _) => input.keyboard_key(stroke.code, state.into()),
        }
    }

    /// Tells what is `held` and which layout is meant, where that isn't
    /// told by the keys pressed.
    fn holding(&self, held: u32, layout: u32) {
        if let Keys::Virtual(device) = &self.keys {
            device.modifiers(held, 0, 0, layout);
        }
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        match &self.keys {
            Keys::Virtual(device) => device.destroy(),
            Keys::Plasma(input, _) => input.destroy(),
        }
        // The compositor takes it away with the connection in any case.
        drop(self.wayland.settle());
    }
}

/// What is said when the compositor lacks `name`.
fn lacking(name: &str, error: &BindError) -> String {
    format!("The desktop's compositor doesn't offer {name}: {error}")
}

/// What is said when the connection to the compositor ends or misbehaves.
fn broken(error: &dyn std::fmt::Display) -> String {
    format!("The desktop's compositor stopped answering: {error}")
}

/// Memory to share with the compositor, called `name`.
fn memory(name: &str) -> std::io::Result<File> {
    Ok(File::from(memfd_create(name, MemfdFlags::CLOEXEC)?))
}

/// The keymap in `file`, `length` bytes with the zero that ends it.
fn keymap_text(file: OwnedFd, length: u32) -> std::io::Result<String> {
    let mut file = File::from(file);
    // The compositor may have handed the same file to others.
    file.seek(SeekFrom::Start(0))?;
    let mut text = Vec::new();
    file.take(u64::from(length)).read_to_end(&mut text)?;
    while text.pop_if(|byte| *byte == 0).is_some() {}
    String::from_utf8(text).map_err(std::io::Error::other)
}

/// How a pixel's colors are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pixel {
    /// Where its red, green and blue are.
    pub(crate) order: [usize; 3],
    /// How many bytes it takes.
    pub(crate) bytes: u32,
}

impl Pixel {
    /// How `format` stores one, if it has a byte for each color.
    fn of(format: wl_shm::Format) -> Option<Self> {
        // (The names give a little-endian number's bytes from the last.)
        let (order, bytes) = match format {
            wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888 => ([2, 1, 0], 4),
            wl_shm::Format::Xbgr8888 | wl_shm::Format::Abgr8888 => ([0, 1, 2], 4),
            // What some graphics cards read back quickest.
            wl_shm::Format::Rgb888 => ([2, 1, 0], 3),
            wl_shm::Format::Bgr888 => ([0, 1, 2], 3),
            _ => return None,
        };
        Some(Self { order, bytes })
    }

    /// The red, green, blue and alpha of the picture `raw`, `width` such
    /// pixels wide with `row` bytes a row; `None` when they don't fit.
    pub(crate) fn rgba(self, raw: &[u8], width: u32, row: u32) -> Option<Vec<u8>> {
        let row = usize::try_from(row).ok()?;
        let bytes = usize::try_from(self.bytes).ok()?;
        let used = usize::try_from(width).ok()?.checked_mul(bytes)?;
        if used == 0 || row < used {
            return None;
        }
        let [red, green, blue] = self.order;
        Some(
            raw.chunks_exact(row)
                .flat_map(|line| line[..used].chunks_exact(bytes))
                .flat_map(|pixel| [pixel[red], pixel[green], pixel[blue], u8::MAX])
                .collect(),
        )
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
    fn event(
        _seen: &mut Self,
        _registry: &WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        // (The connection is over before what is offered changes.)
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for Seen {
    fn event(
        state: &mut Self,
        _list: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            state.windows.push((toplevel, None));
        }
    }

    event_created_child!(Self, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for Seen {
    fn event(
        state: &mut Self,
        proxy: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        match event {
            ext_foreign_toplevel_handle_v1::Event::Identifier { identifier } => {
                if let Some(known) = state.windows.iter_mut().find(|(known, _)| known == proxy) {
                    known.1 = Some(identifier);
                }
            }
            ext_foreign_toplevel_handle_v1::Event::Closed => {
                state.windows.retain(|(known, _)| known != proxy);
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Seen {
    fn event(
        state: &mut Self,
        _session: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_session_v1::Event;
        // What a buffer must be like comes whole each time, `Done` last.
        if state.ready && matches!(event, Event::BufferSize { .. } | Event::ShmFormat { .. }) {
            state.ready = false;
            state.formats.clear();
        }
        match event {
            Event::BufferSize { width, height } => state.size = Some((width, height)),
            Event::ShmFormat {
                format: WEnum::Value(format),
            } => state.formats.push(format),
            Event::Done => state.ready = true,
            Event::Stopped => state.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Seen {
    fn event(
        state: &mut Self,
        _frame: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_frame_v1::Event;
        match event {
            Event::Ready => state.shot = Some(Ok(())),
            Event::Failed { reason } => state.shot = Some(Err(reason.into_result().ok())),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, ()> for Seen {
    fn event(
        state: &mut Self,
        proxy: &WlOutput,
        event: wl_output::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            state.outputs.push((proxy.clone(), name));
        }
    }
}

impl Dispatch<WlSeat, ()> for Seen {
    fn event(
        state: &mut Self,
        _seat: &WlSeat,
        event: wl_seat::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        {
            state.keyboard = Some(has.contains(wl_seat::Capability::Keyboard));
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Seen {
    fn event(
        state: &mut Self,
        _keyboard: &WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap {
            format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
            fd,
            size,
        } = event
        {
            state.keymap = Some((fd, size));
        }
    }
}

delegate_noop!(Seen: ignore WlShm);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: WlShmPool);
delegate_noop!(Seen: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(Seen: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Seen: ExtImageCaptureSourceV1);
delegate_noop!(Seen: ExtImageCopyCaptureManagerV1);
delegate_noop!(Seen: ZwlrVirtualPointerManagerV1);
delegate_noop!(Seen: ZwlrVirtualPointerV1);
delegate_noop!(Seen: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Seen: ZwpVirtualKeyboardV1);
delegate_noop!(Seen: OrgKdeKwinFakeInput);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keymap_is_read_without_the_zero_that_ends_it() {
        let mut file = memory("test").expect("memory");
        file.write_all(b"xkb_keymap {}\0").expect("written");
        assert_eq!(
            keymap_text(OwnedFd::from(file), 14).ok().as_deref(),
            Some("xkb_keymap {}")
        );
    }

    /// Runs on the desktop `tools/desktop/private.sh umbriel` makes, with
    /// `HARLO_DESKTOP_LIVE=1`; anywhere else it passes without looking.
    #[test]
    fn keys_are_pressed_on_the_persons_own_layout() {
        if std::env::var_os("HARLO_DESKTOP_LIVE").is_none()
            || std::env::var("MODE").as_deref() != Ok("umbriel")
        {
            return;
        }
        let a = Combo {
            held: Vec::new(),
            key: Key::Char('a'),
        };
        let connect = || Wayland::connect().expect("the private compositor");
        // The person's keyboard: a French one, just used.
        let person = connect();
        let seat = person.bind().expect("a seat");
        let mut person = person
            .keyboard_with(&seat, Keymap::named("fr"))
            .expect("a keyboard");
        person.strike(&a).expect("pressed");

        let mut ours = connect().keyboard().expect("a keyboard");
        let (_, stroke) = ours.strokes(&a).expect("an a");
        assert_eq!(stroke.code, 16, "where a US keyboard has its q");
        ours.strike(&a).expect("pressed");
        // Without the person's keyboard there is no layout to go by but the
        // system's own.
        drop((person, ours));
        connect().keyboard().expect("a keyboard");
    }

    #[test]
    fn colors_are_found_in_the_formats_compositors_give() {
        let order = |format| Pixel::of(format).map(|pixel| pixel.order);
        assert_eq!(order(wl_shm::Format::Xrgb8888), Some([2, 1, 0]));
        assert_eq!(order(wl_shm::Format::Abgr8888), Some([0, 1, 2]));
        assert_eq!(order(wl_shm::Format::Rgb565), None);
    }

    #[test]
    fn a_picture_is_read_whatever_its_rows() {
        // Two pixels a row, and two bytes nobody uses.
        let raw = [1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0];
        let small = Pixel::of(wl_shm::Format::Bgr888).expect("a known format");
        let red_first = [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255];
        assert_eq!(small.rgba(&raw, 2, 8).as_deref(), Some(&red_first[..]));
        let whole = Pixel::of(wl_shm::Format::Xrgb8888).expect("a known format");
        assert_eq!(
            whole.rgba(&raw[..8], 2, 8).as_deref(),
            Some(&[3, 2, 1, 255, 0, 6, 5, 255][..])
        );
        assert_eq!(whole.rgba(&raw, 3, 8), None);
    }
}
