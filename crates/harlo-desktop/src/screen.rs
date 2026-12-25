//! The screen of an X11 desktop: an app's windows brought to the front,
//! what is on top at a point and what has the keyboard, pictures, and real
//! clicks and keys through `XTest`.
//!
//! xa11y could also press keys through `/dev/uinput`, which reaches every
//! app on the machine and the user's own session, so it is never used: the
//! window starts the helper with xa11y's backends set to X11, and this
//! module checks that before anything moves. A Wayland desktop has a way of
//! its own.

// Rust guideline compliant 2026-10-09

use std::thread;
use std::time::Duration;

use base64::Engine as _;
use harlo_desktop_wire::Tell;
use x11rb::connection::Connection as _;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, InputFocus,
    MapState, StackMode, Window,
};
use x11rb::rust_connection::RustConnection;
use xa11y::{Key, Point, Rect, Screenshot};

/// How long a window manager has to bring a window to the front.
const RAISE: Duration = Duration::from_millis(300);

/// How deep under a top-level window its app's window is looked for: a
/// window manager puts each in a frame or two of its own.
const FRAMES: u32 = 3;

/// The most keys pressed for one ask.
const MOST_KEYS: usize = 20;

/// The environment variables xa11y picks its input and picture routes by.
const INPUT_ROUTE: &str = "XA11Y_LINUX_INPUT_BACKEND";
const PICTURE_ROUTE: &str = "XA11Y_LINUX_SCREENSHOT_BACKEND";

/// Whether this is an X11 desktop.
pub(crate) fn x11() -> bool {
    let session = match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("x11") => true,
        Ok(_) => false,
        Err(_) => std::env::var_os("WAYLAND_DISPLAY").is_none(),
    };
    session && std::env::var_os("DISPLAY").is_some()
}

/// Whether this is an X11 desktop with xa11y's routes set to X11, so a
/// click or a key can only go through `XTest` and never through
/// `/dev/uinput`.
pub(crate) fn here() -> bool {
    let set = |name: &str| std::env::var(name).as_deref() == Ok("x11");
    x11() && set(INPUT_ROUTE) && set(PICTURE_ROUTE)
}

/// A connection to the X server, to find and raise windows.
pub(crate) struct Screen {
    conn: RustConnection,
    /// Which of the display's screens this is.
    number: usize,
    root: Window,
    /// `_NET_WM_PID`: the process a window belongs to.
    pid_atom: u32,
    /// `_NET_ACTIVE_WINDOW`: how a window manager is asked to raise one.
    active_atom: u32,
    /// `_NET_SUPPORTING_WM_CHECK`: whether a window manager runs.
    manager_atom: u32,
    /// `_NET_WM_NAME`: a window's title, in UTF-8.
    name_atom: u32,
    /// `UTF8_STRING`: the kind of that title.
    utf8_atom: u32,
}

impl Screen {
    /// Connects to the X server `DISPLAY` names.
    pub(crate) fn connect() -> Result<Self, String> {
        let (conn, number) =
            x11rb::connect(None).map_err(|error| format!("Harlo couldn't reach X11: {error}"))?;
        let root = conn
            .setup()
            .roots
            .get(number)
            .ok_or("The X server has no screen.")?
            .root;
        let atom = |name: &[u8]| -> Result<u32, String> {
            Ok(conn
                .intern_atom(false, name)
                .map_err(|error| error.to_string())?
                .reply()
                .map_err(|error| error.to_string())?
                .atom)
        };
        let pid_atom = atom(b"_NET_WM_PID")?;
        let active_atom = atom(b"_NET_ACTIVE_WINDOW")?;
        let manager_atom = atom(b"_NET_SUPPORTING_WM_CHECK")?;
        let name_atom = atom(b"_NET_WM_NAME")?;
        let utf8_atom = atom(b"UTF8_STRING")?;
        Ok(Self {
            conn,
            number,
            root,
            pid_atom,
            active_atom,
            manager_atom,
            name_atom,
            utf8_atom,
        })
    }

    /// The process `window` says it belongs to.
    fn pid_of(&self, window: Window) -> Option<u32> {
        let reply = self
            .conn
            .get_property(false, window, self.pid_atom, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        reply.value32()?.next()
    }

    /// The windows directly under `window`, from the bottom up.
    fn children(&self, window: Window) -> Vec<Window> {
        self.conn
            .query_tree(window)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|tree| tree.children)
            .unwrap_or_default()
    }

    /// The window of process `pid` at or under `window`, within `depth`.
    fn owned_under(&self, window: Window, pid: Option<u32>, depth: u32) -> Option<(Window, u32)> {
        if let Some(found) = self.pid_of(window)
            && pid.is_none_or(|pid| pid == found)
        {
            return Some((window, found));
        }
        if depth == 0 {
            return None;
        }
        self.children(window)
            .into_iter()
            .rev()
            .find_map(|child| self.owned_under(child, pid, depth - 1))
    }

    /// Whether `window` shows.
    fn shown(&self, window: Window) -> bool {
        self.conn
            .get_window_attributes(window)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|attributes| attributes.map_state == MapState::VIEWABLE)
    }

    /// Where `window` is on the screen.
    fn place(&self, window: Window) -> Option<Rect> {
        let geometry = self.conn.get_geometry(window).ok()?.reply().ok()?;
        let at = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some(Rect {
            x: i32::from(at.dst_x),
            y: i32::from(at.dst_y),
            width: u32::from(geometry.width),
            height: u32::from(geometry.height),
        })
    }

    /// The top-level windows of process `pid`, from the top down, each with
    /// its app's own window under it.
    fn tops_of(&self, pid: u32) -> Vec<(Window, Window)> {
        self.children(self.root)
            .into_iter()
            .rev()
            .filter(|&top| self.shown(top))
            .filter_map(|top| Some((top, self.owned_under(top, Some(pid), FRAMES)?.0)))
            .collect()
    }

    /// Which of an app's `windows` is meant: the one titled `title` when one
    /// is, and else the highest one.
    ///
    /// A menu, a tooltip or what is left of a drag isn't, unless the app has
    /// no other.
    fn meant(&self, windows: &[(Window, Window)], title: Option<&str>) -> Option<usize> {
        title
            .and_then(|title| {
                windows
                    .iter()
                    .position(|&(_, own)| self.title(own).as_deref() == Some(title))
            })
            .or_else(|| windows.iter().position(|&(_, own)| !self.passing(own)))
            .or_else(|| (!windows.is_empty()).then_some(0))
    }

    /// Whether `window` is one an app puts up for a moment, past any window
    /// manager.
    fn passing(&self, window: Window) -> bool {
        self.conn
            .get_window_attributes(window)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some_and(|attributes| attributes.override_redirect)
    }

    /// How many windows are above process `pid`'s highest one.
    ///
    /// With a `title`, only its windows titled so count. The largest number
    /// there is when it shows none.
    pub(crate) fn height_of(&self, pid: u32, title: Option<&str>) -> usize {
        self.children(self.root)
            .into_iter()
            .rev()
            .filter(|&top| self.shown(top))
            .position(|top| {
                self.owned_under(top, Some(pid), FRAMES)
                    .is_some_and(|(own, _)| match title {
                        Some(title) => self.title(own).as_deref() == Some(title),
                        None => !self.passing(own),
                    })
            })
            .unwrap_or(usize::MAX)
    }

    /// The title `window` shows.
    fn title(&self, window: Window) -> Option<String> {
        let read = |property: u32, kind: u32| {
            let reply = self
                .conn
                .get_property(false, window, property, kind, 0, 1024)
                .ok()?
                .reply()
                .ok()?;
            (!reply.value.is_empty()).then(|| String::from_utf8_lossy(&reply.value).into_owned())
        };
        read(self.name_atom, self.utf8_atom)
            .or_else(|| read(AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()))
    }

    /// The process whose window is on top at `point`, if one says.
    pub(crate) fn owner_at(&self, point: Point) -> Option<u32> {
        let top = self.children(self.root).into_iter().rev().find(|&top| {
            self.shown(top) && self.place(top).is_some_and(|place| contains(place, point))
        })?;
        self.owned_under(top, None, FRAMES).map(|(_, pid)| pid)
    }

    /// The process whose window has the keyboard, if one says.
    pub(crate) fn focused(&self) -> Option<u32> {
        let mut window = self.conn.get_input_focus().ok()?.reply().ok()?.focus;
        // Up to the top-level window, then down to its app's window.
        loop {
            if let Some(pid) = self.pid_of(window) {
                return Some(pid);
            }
            let tree = self.conn.query_tree(window).ok()?.reply().ok()?;
            if tree.parent == self.root || tree.parent == x11rb::NONE {
                return self.owned_under(window, None, FRAMES).map(|(_, pid)| pid);
            }
            window = tree.parent;
        }
    }

    /// Brings a window of process `pid` to the front with the keyboard:
    /// the one titled `title`, else its highest. Through the window manager
    /// when one runs, else directly. Returns where the app's window is.
    pub(crate) fn raise(&self, pid: u32, title: Option<&str>) -> Result<Rect, String> {
        let windows = self.tops_of(pid);
        let meant = self
            .meant(&windows, title)
            .ok_or("The app has no window showing on this screen.")?;
        let (_, own) = windows[meant];
        if self.managed() {
            let event = ClientMessageEvent::new(
                32,
                own,
                self.active_atom,
                // From a pager-like tool, at no particular time.
                [2, 0, 0, 0, 0],
            );
            self.conn
                .send_event(
                    false,
                    self.root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    event,
                )
                .map_err(|error| error.to_string())?;
        } else {
            let above = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
            for (at, &(top, own)) in windows.iter().enumerate().take(meant + 1).rev() {
                // Its open menus stay over it.
                if at == meant || self.passing(own) {
                    self.conn
                        .configure_window(top, &above)
                        .map_err(|error| error.to_string())?;
                }
            }
            self.conn
                .set_input_focus(InputFocus::PARENT, own, x11rb::CURRENT_TIME)
                .map_err(|error| error.to_string())?;
        }
        self.conn.flush().map_err(|error| error.to_string())?;
        thread::sleep(RAISE);
        self.place(own)
            .ok_or_else(|| "The app's window went away.".to_owned())
    }

    /// How many times process `pid`'s app draws itself scaled up: from its
    /// own `GDK_SCALE`, else the desktop's `Gdk/WindowScalingFactor` setting.
    pub(crate) fn scale(&self, pid: u32) -> u32 {
        let own = std::fs::read(format!("/proc/{pid}/environ"))
            .ok()
            .and_then(|environ| {
                environ
                    .split(|&byte| byte == 0)
                    .find_map(|entry| entry.strip_prefix(b"GDK_SCALE="))
                    .and_then(|value| std::str::from_utf8(value).ok()?.trim().parse().ok())
            });
        own.or_else(|| self.desktop_scale())
            .filter(|&scale| (1..=8).contains(&scale))
            .unwrap_or(1)
    }

    /// The desktop's `Gdk/WindowScalingFactor`, from its settings manager.
    fn desktop_scale(&self) -> Option<u32> {
        let atom = |name: &[u8]| {
            self.conn
                .intern_atom(false, name)
                .ok()?
                .reply()
                .ok()
                .map(|reply| reply.atom)
        };
        let selection = atom(format!("_XSETTINGS_S{}", self.number).as_bytes())?;
        let settings = atom(b"_XSETTINGS_SETTINGS")?;
        let owner = self
            .conn
            .get_selection_owner(selection)
            .ok()?
            .reply()
            .ok()?
            .owner;
        if owner == x11rb::NONE {
            return None;
        }
        let reply = self
            .conn
            .get_property(false, owner, settings, settings, 0, 1 << 16)
            .ok()?
            .reply()
            .ok()?;
        setting_int(&reply.value, "Gdk/WindowScalingFactor")
            .and_then(|scale| u32::try_from(scale).ok())
    }

    /// The part of `rect` on the screen, if any.
    pub(crate) fn on_screen(&self, rect: Rect) -> Option<Rect> {
        let screen = self.conn.setup().roots.get(self.number)?;
        let left = rect.x.max(0);
        let top = rect.y.max(0);
        let right = rect
            .x
            .saturating_add(i32::try_from(rect.width).ok()?)
            .min(i32::from(screen.width_in_pixels));
        let bottom = rect
            .y
            .saturating_add(i32::try_from(rect.height).ok()?)
            .min(i32::from(screen.height_in_pixels));
        Some(Rect {
            x: left,
            y: top,
            width: u32::try_from(right - left)
                .ok()
                .filter(|&width| width > 0)?,
            height: u32::try_from(bottom - top)
                .ok()
                .filter(|&height| height > 0)?,
        })
    }

    /// Whether `point` is on the screen, where the pointer can go.
    pub(crate) fn reaches(&self, point: Point) -> bool {
        let spot = Rect {
            x: point.x,
            y: point.y,
            width: 1,
            height: 1,
        };
        self.on_screen(spot).is_some()
    }

    /// The apps' windows showing on a screen without a window manager, from
    /// the top down: each with the process it is of and its title.
    pub(crate) fn windows(&self) -> Vec<(Option<u32>, String)> {
        self.unmanaged()
            .map(|window| {
                let title = self.title(window).unwrap_or_default();
                (self.client_of(window), title)
            })
            .collect()
    }

    /// The apps' windows on a screen without a window manager, from the top
    /// down.
    ///
    /// Menus and tooltips, which apps put up past any window manager, are
    /// left out.
    fn unmanaged(&self) -> impl Iterator<Item = Window> {
        self.children(self.root)
            .into_iter()
            .rev()
            .filter(|&window| {
                self.conn
                    .get_window_attributes(window)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .is_some_and(|attributes| {
                        attributes.map_state == MapState::VIEWABLE && !attributes.override_redirect
                    })
            })
    }

    /// Has every window fit a screen without a window manager, which would
    /// have seen to that: none reaches past its edges, where nothing can be
    /// clicked or seen.
    pub(crate) fn fit_windows(&self) -> Result<(), String> {
        let Some(screen) = self.conn.setup().roots.get(self.number) else {
            return Ok(());
        };
        let room = (screen.width_in_pixels, screen.height_in_pixels);
        for window in self.unmanaged() {
            if let Some(place) = self.place(window)
                && let Some(fitting) = fitted(place, room)
            {
                let there = ConfigureWindowAux::new()
                    .x(fitting.x)
                    .y(fitting.y)
                    .width(fitting.width)
                    .height(fitting.height);
                self.conn
                    .configure_window(window, &there)
                    .map_err(|error| error.to_string())?;
            }
        }
        self.conn.flush().map_err(|error| error.to_string())
    }

    /// The process that made `window`, as the X server knows it: an app
    /// can't say otherwise, and one that says nothing is known too.
    fn client_of(&self, window: Window) -> Option<u32> {
        let whose = ClientIdSpec {
            client: window,
            mask: ClientIdMask::LOCAL_CLIENT_PID,
        };
        let reply = self
            .conn
            .res_query_client_ids(&[whose])
            .ok()?
            .reply()
            .ok()?;
        reply.ids.first()?.value.first().copied()
    }

    /// The top-level window at `point`, on a screen without a window
    /// manager.
    fn window_at(&self, point: Point) -> Option<Window> {
        self.children(self.root).into_iter().rev().find(|&window| {
            self.shown(window)
                && self
                    .place(window)
                    .is_some_and(|place| contains(place, point))
        })
    }

    /// Brings the window at `point` to the front and gives it the keyboard,
    /// on a screen without a window manager. Returns the process it is of,
    /// when the X server knows.
    pub(crate) fn raise_at(&self, point: Point) -> Result<Option<u32>, String> {
        let window = self
            .window_at(point)
            .ok_or("There's no window at that point.")?;
        let above = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        self.conn
            .configure_window(window, &above)
            .map_err(|error| error.to_string())?;
        self.conn
            .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
            .map_err(|error| error.to_string())?;
        self.conn.flush().map_err(|error| error.to_string())?;
        Ok(self.client_of(window))
    }

    /// The process that gets the keys pressed now, on a screen without a
    /// window manager; `None` when no window would get them.
    ///
    /// A window that has the keyboard gets them; until one does, the window
    /// under the pointer.
    pub(crate) fn typing_into(&self) -> Option<u32> {
        let focus = self.conn.get_input_focus().ok()?.reply().ok()?.focus;
        if focus != x11rb::NONE && focus != u32::from(InputFocus::POINTER_ROOT) {
            return self.client_of(focus);
        }
        let pointer = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        let point = Point::new(i32::from(pointer.root_x), i32::from(pointer.root_y));
        self.client_of(self.window_at(point)?)
    }

    /// The whole screen.
    pub(crate) fn whole(&self) -> Option<Rect> {
        let screen = self.conn.setup().roots.get(self.number)?;
        Some(Rect {
            x: 0,
            y: 0,
            width: u32::from(screen.width_in_pixels),
            height: u32::from(screen.height_in_pixels),
        })
    }

    /// Whether a window manager runs.
    fn managed(&self) -> bool {
        self.conn
            .get_property(false, self.root, self.manager_atom, AtomEnum::WINDOW, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32()?.next())
            .is_some_and(|window| window != x11rb::NONE)
    }

    /// Whether the window of process `pid` is on top across `rect`: at its
    /// middle and near each corner.
    pub(crate) fn on_top(&self, pid: u32, rect: Rect) -> bool {
        let width = i32::try_from(rect.width).unwrap_or(i32::MAX);
        let height = i32::try_from(rect.height).unwrap_or(i32::MAX);
        let (dx, dy) = (width / 20 + 1, height / 20 + 1);
        let (left, right) = (rect.x.saturating_add(dx), rect.x.saturating_add(width - dx));
        let (top, bottom) = (
            rect.y.saturating_add(dy),
            rect.y.saturating_add(height - dy),
        );
        let middle = Point::new(
            rect.x.saturating_add(width / 2),
            rect.y.saturating_add(height / 2),
        );
        [
            middle,
            Point::new(left, top),
            Point::new(right, top),
            Point::new(left, bottom),
            Point::new(right, bottom),
        ]
        .into_iter()
        .all(|point| self.owner_at(point) == Some(pid))
    }
}

/// Where a window at `place` goes to be wholly on a screen of `room`, its
/// width and height; `None` when it is.
fn fitted(place: Rect, room: (u16, u16)) -> Option<Rect> {
    // (A window stays as large as it is where there is room for it.)
    let along = |at: i32, long: u32, room: u16| {
        let long = long.min(u32::from(room));
        let last = i32::from(room).saturating_sub_unsigned(long);
        (at.clamp(0, last), long)
    };
    let (x, width) = along(place.x, place.width, room.0);
    let (y, height) = along(place.y, place.height, room.1);
    let fitting = Rect {
        x,
        y,
        width,
        height,
    };
    (fitting != place).then_some(fitting)
}

/// The point in the middle of `place`.
pub(crate) fn middle(place: Rect) -> Point {
    let half = |long: u32| i32::try_from(long / 2).unwrap_or(i32::MAX);
    Point::new(
        place.x.saturating_add(half(place.width)),
        place.y.saturating_add(half(place.height)),
    )
}

/// Whether `point` is inside `rect`.
pub(crate) fn contains(rect: Rect, point: Point) -> bool {
    let (x, y) = (i64::from(point.x), i64::from(point.y));
    x >= i64::from(rect.x)
        && y >= i64::from(rect.y)
        && x < i64::from(rect.x) + i64::from(rect.width)
        && y < i64::from(rect.y) + i64::from(rect.height)
}

/// The whole-number setting `name` in an XSETTINGS block.
fn setting_int(block: &[u8], name: &str) -> Option<i32> {
    let big = *block.first()? == 1;
    let u16_at = |at: usize| {
        let bytes: [u8; 2] = block.get(at..at + 2)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    };
    let u32_at = |at: usize| {
        let bytes: [u8; 4] = block.get(at..at + 4)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    let padded = |length: usize| length.div_ceil(4) * 4;
    let count = u32_at(8)?;
    let mut at = 12;
    for _ in 0..count {
        let kind = *block.get(at)?;
        let length = usize::from(u16_at(at + 2)?);
        let found = block.get(at + 4..at + 4 + length)? == name.as_bytes();
        // The name, then when it last changed.
        at += 4 + padded(length) + 4;
        match kind {
            0 if found => return Some(u32_at(at)?.cast_signed()),
            0 => at += 4,
            1 => at += 4 + padded(usize::try_from(u32_at(at)?).ok()?),
            2 => at += 8,
            _ => return None,
        }
    }
    None
}

/// A picture of `rect` on the screen.
pub(crate) fn picture(rect: Rect) -> Result<Tell, String> {
    let shot = xa11y::screenshot_region(rect).map_err(|error| error.to_string())?;
    pictured(&shot)
}

/// The reply that shows `shot`: a PNG in base64, its width and height.
pub(crate) fn pictured(shot: &Screenshot) -> Result<Tell, String> {
    let png = shot.to_png().map_err(|error| error.to_string())?;
    Ok(Tell::Picture {
        png: base64::engine::general_purpose::STANDARD.encode(png),
        width: shot.width,
        height: shot.height,
    })
}

/// A combination of keys: those held, and the one pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Combo {
    pub(crate) held: Vec<Key>,
    pub(crate) key: Key,
}

/// The combinations `keys` names, such as `ctrl+s enter`.
pub(crate) fn combos(keys: &str) -> Result<Vec<Combo>, String> {
    let combos: Vec<Combo> = keys
        .split_whitespace()
        .map(combo)
        .collect::<Result<_, _>>()?;
    if combos.is_empty() {
        return Err("No keys were given.".to_owned());
    }
    if combos.len() > MOST_KEYS {
        return Err(format!(
            "At most {MOST_KEYS} keys at once; put text in a field with act set_text."
        ));
    }
    Ok(combos)
}

/// The combination `text` names, such as `ctrl+shift+t`.
fn combo(text: &str) -> Result<Combo, String> {
    let mut parts: Vec<&str> = text.split('+').collect();
    let last = parts
        .pop()
        .filter(|last| !last.is_empty())
        .ok_or_else(|| format!("{text} isn't a key: write keys as ctrl+s, enter or shift+tab."))?;
    let mut held = parts
        .into_iter()
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Ok(Key::Ctrl),
            "shift" => Ok(Key::Shift),
            "alt" => Ok(Key::Alt),
            "super" | "meta" | "cmd" => Ok(Key::Meta),
            other => Err(format!(
                "{other} isn't a key to hold: ctrl, shift, alt or super."
            )),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut chars = last.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_uppercase() => {
            if !held.contains(&Key::Shift) {
                held.push(Key::Shift);
            }
            Key::Char(c.to_ascii_lowercase())
        }
        (Some(c), None) if c.is_ascii_graphic() => Key::Char(c),
        _ => named(last).ok_or_else(|| format!("{last} isn't a key this tool knows."))?,
    };
    Ok(Combo { held, key })
}

/// The key named `name`, such as `enter` or `f5`.
fn named(name: &str) -> Option<Key> {
    let name = name.to_ascii_lowercase();
    Some(match name.as_str() {
        "enter" | "return" => Key::Enter,
        "escape" | "esc" => Key::Escape,
        "backspace" => Key::Backspace,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "delete" | "del" => Key::Delete,
        "insert" => Key::Insert,
        "up" => Key::ArrowUp,
        "down" => Key::ArrowDown,
        "left" => Key::ArrowLeft,
        "right" => Key::ArrowRight,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        function => {
            let number: u8 = function.strip_prefix('f')?.parse().ok()?;
            (1..=24).contains(&number).then_some(Key::F(number))?
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_past_the_edges_is_brought_onto_the_screen() {
        let place = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        let room = (1280, 800);
        assert_eq!(fitted(place(0, 0, 1280, 800), room), None);
        assert_eq!(fitted(place(700, 400, 300, 200), room), None);
        let larger = fitted(place(0, 0, 1588, 947), room);
        assert_eq!(larger, Some(place(0, 0, 1280, 800)));
        let outside = fitted(place(1200, -40, 300, 200), room);
        assert_eq!(outside, Some(place(980, 0, 300, 200)));
    }

    #[test]
    fn keys_are_read_as_people_write_them() {
        assert_eq!(
            combos("ctrl+s Enter").ok(),
            Some(vec![
                Combo {
                    held: vec![Key::Ctrl],
                    key: Key::Char('s')
                },
                Combo {
                    held: Vec::new(),
                    key: Key::Enter
                },
            ])
        );
        assert_eq!(
            combos("ctrl+T").ok(),
            Some(vec![Combo {
                held: vec![Key::Ctrl, Key::Shift],
                key: Key::Char('t')
            }])
        );
        assert_eq!(combos("f5").ok().map(|c| c[0].key.clone()), Some(Key::F(5)));
        combos("").unwrap_err();
        combos("hyper+a").unwrap_err();
        combos("ctrl+").unwrap_err();
        combos("f99").unwrap_err();
        combos(&"a ".repeat(MOST_KEYS + 1)).unwrap_err();
    }

    #[test]
    fn the_desktop_scale_is_read_from_its_settings() {
        // Little-endian: a string setting first, then the scale.
        let mut block = vec![0, 0, 0, 0];
        block.extend(7_u32.to_le_bytes());
        block.extend(2_u32.to_le_bytes());
        block.extend([1, 0]);
        block.extend(13_u16.to_le_bytes());
        block.extend(b"Net/ThemeName\0\0\0");
        block.extend(0_u32.to_le_bytes());
        block.extend(7_u32.to_le_bytes());
        block.extend(b"Adwaita\0");
        block.extend([0, 0]);
        block.extend(23_u16.to_le_bytes());
        block.extend(b"Gdk/WindowScalingFactor\0");
        block.extend(0_u32.to_le_bytes());
        block.extend(2_i32.to_le_bytes());
        assert_eq!(setting_int(&block, "Gdk/WindowScalingFactor"), Some(2));
        assert_eq!(setting_int(&block, "Xft/DPI"), None);
        assert_eq!(setting_int(&block[..20], "Gdk/WindowScalingFactor"), None);
    }

    #[test]
    fn input_needs_x11_and_both_routes_set() {
        // Read from this process's environment, which tests don't set: no
        // route set means no input, whatever the desktop.
        if std::env::var(INPUT_ROUTE).is_err() {
            assert!(!here());
        }
    }
}
