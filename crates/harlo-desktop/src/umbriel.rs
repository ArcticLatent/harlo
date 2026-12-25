//! What Umbriel, a Wayland compositor, says of its windows.
//!
//! Wayland tells no app where another's windows are, whose they are or which
//! one has the keyboard. A click or a key can't be aimed safely without
//! that, so real input works where the compositor tells it. Umbriel does,
//! over a socket of its own.

// Rust guideline compliant 2026-10-09

use std::ffi::OsStr;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use xa11y::{Point, Rect};

use crate::screen::contains;

/// How long the compositor has to answer. It answers between two frames, so
/// this only ends the wait for one that hangs.
const ANSWER: Duration = Duration::from_secs(2);

/// How far a window's borders and shadow reach past its contents.
const BORDER: i32 = 8;

/// How far the title bar the compositor draws reaches above a window's
/// contents, at most.
const TITLE_BAR: i32 = 64;

/// The compositor, by the socket it answers on.
#[derive(Debug)]
pub(crate) struct Umbriel {
    socket: PathBuf,
}

/// A window, as the compositor lists it.
#[derive(Debug, Clone, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a key of the compositor's own list"
)]
pub(crate) struct Window {
    /// Its name in the compositor's own protocols, too.
    pub(crate) id: String,
    /// The process it is of; negative when that isn't known.
    pid: i64,
    #[serde(default)]
    pub(crate) title: String,
    /// Whether it has the keyboard. No window does while the screen is
    /// locked or a panel has it.
    pub(crate) active: bool,
    /// Whether it shows: on a workspace on screen, not minimized or behind
    /// another tab.
    pub(crate) visible: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    #[serde(default)]
    floating: bool,
    #[serde(default)]
    fullscreen: bool,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    title_bar: bool,
    /// Whether it is an X11 app's, which the compositor may stretch.
    #[serde(default)]
    xwayland: bool,
    /// The scratchpad it is in, if any.
    #[serde(default)]
    scratchpad: String,
    /// The window it is a dialog of, if any.
    #[serde(default)]
    parent: String,
}

/// A panel, dock, launcher or wallpaper.
#[derive(Debug, Clone, Deserialize)]
struct Panel {
    layer: String,
    mapped: bool,
    #[serde(default)]
    focused: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// A monitor.
#[derive(Debug, Clone, Deserialize)]
struct Output {
    enabled: bool,
    position: Position,
    logical_size: Size,
}

#[derive(Debug, Clone, Deserialize)]
struct Position {
    x: i32,
    y: i32,
}

#[derive(Debug, Clone, Deserialize)]
struct Size {
    width: i32,
    height: i32,
}

/// Where an Umbriel whose Wayland display is `display` listens. A display
/// is a name in the folder `runtime`, or the whole path of its socket.
fn socket_of(runtime: &Path, display: &Path) -> Option<PathBuf> {
    let name = display.file_name().and_then(OsStr::to_str)?;
    let beside = runtime.join(display);
    Some(beside.with_file_name(format!("umbriel-{name}.sock")))
}

/// The compositor's answer to a request.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Answer<T> {
    Ok(T),
    Err(String),
}

impl Umbriel {
    /// The compositor of the Wayland display this process is on, when it is
    /// an Umbriel.
    ///
    /// Its socket is found by the display's name alone. `UMBRIEL_SOCKET` may
    /// be another compositor's, around this one, where the same place on the
    /// screen is another app's.
    pub(crate) fn here() -> Option<Self> {
        let display = std::env::var_os("WAYLAND_DISPLAY")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
        let socket = socket_of(Path::new(&runtime), Path::new(&display))?;
        // One that ended without cleaning up leaves its socket behind.
        UnixStream::connect(&socket).ok()?;
        Some(Self { socket })
    }

    /// What the compositor answers to `request`.
    fn ask<T: DeserializeOwned>(&self, request: &Value) -> Result<T, String> {
        let answer = || -> std::io::Result<String> {
            let mut stream = UnixStream::connect(&self.socket)?;
            stream.set_read_timeout(Some(ANSWER))?;
            stream.set_write_timeout(Some(ANSWER))?;
            stream.write_all(format!("{request}\n").as_bytes())?;
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line)?;
            Ok(line)
        };
        let line =
            answer().map_err(|error| format!("The desktop's compositor didn't answer: {error}"))?;
        match serde_json::from_str(&line) {
            Ok(Answer::Ok(answer)) => Ok(answer),
            Ok(Answer::Err(message)) => Err(format!("The desktop's compositor refused: {message}")),
            Err(error) => Err(format!(
                "Harlo couldn't read what the desktop's compositor said: {error}"
            )),
        }
    }

    /// The windows, panels and monitors there are now.
    pub(crate) fn desk(&self) -> Result<Desk, String> {
        let outputs: Vec<Output> = self.ask(&json!({ "cmd": "outputs" }))?;
        Ok(Desk {
            windows: self.windows()?,
            panels: self.ask(&json!({ "cmd": "layers" }))?,
            screens: outputs
                .into_iter()
                .filter(|output| output.enabled)
                .filter_map(|output| {
                    rect(
                        output.position.x,
                        output.position.y,
                        output.logical_size.width,
                        output.logical_size.height,
                    )
                })
                .collect(),
        })
    }

    /// The windows there are now.
    pub(crate) fn windows(&self) -> Result<Vec<Window>, String> {
        self.ask(&json!({ "cmd": "windows" }))
    }

    /// Brings the window `id` to the front with the keyboard, from wherever
    /// it is: another workspace, minimized or behind a tab.
    pub(crate) fn focus(&self, id: &str) -> Result<(), String> {
        self.ask(&json!({ "cmd": "action", "action": "window-focus", "window": id }))
    }
}

/// The windows, panels and monitors of a moment.
#[derive(Debug)]
pub(crate) struct Desk {
    pub(crate) windows: Vec<Window>,
    panels: Vec<Panel>,
    screens: Vec<Rect>,
}

impl Desk {
    /// Whether something has the keyboard, as nothing does while the screen
    /// is locked.
    pub(crate) fn awake(&self) -> bool {
        self.windows.iter().any(|window| window.active)
            || self.panels.iter().any(|panel| panel.focused)
    }

    /// Whether something other than `window` shows, or may, at `point`.
    pub(crate) fn covered(&self, window: &Window, point: Point) -> bool {
        let panel = self
            .panels
            .iter()
            .filter(|panel| panel.mapped && panel.above(window))
            .filter_map(|panel| rect(panel.x, panel.y, panel.w, panel.h))
            .any(|place| contains(place, point));
        panel
            || self
                .windows
                .iter()
                .filter(|other| other.id != window.id && other.visible && other.above(window))
                .filter_map(Window::reach)
                .any(|place| contains(place, point))
    }

    /// The area all monitors span, when `point` is on one of them.
    pub(crate) fn span_at(&self, point: Point) -> Option<Rect> {
        if !self.screens.iter().any(|&screen| contains(screen, point)) {
            return None;
        }
        let left = self.screens.iter().map(|screen| screen.x).min()?;
        let top = self.screens.iter().map(|screen| screen.y).min()?;
        let right = self.screens.iter().map(|&screen| far(screen).0).max()?;
        let bottom = self.screens.iter().map(|&screen| far(screen).1).max()?;
        rect(left, top, right - left, bottom - top)
    }
}

impl Panel {
    /// Whether it is drawn over `window`.
    fn above(&self, window: &Window) -> bool {
        match self.layer.as_str() {
            "background" | "bottom" => false,
            "top" => !window.fullscreen && !window.pinned,
            // The overlay layer, and any this doesn't know.
            _ => true,
        }
    }
}

impl Window {
    /// Whether it is a window of process `pid`.
    pub(crate) fn is_of(&self, pid: u32) -> bool {
        self.pid == i64::from(pid)
    }

    /// Whether the compositor may show it at another size than the app
    /// drew it.
    pub(crate) fn stretched(&self) -> bool {
        self.xwayland
    }

    /// Where its contents are on the desktop.
    pub(crate) fn place(&self) -> Option<Rect> {
        rect(self.x, self.y, self.w, self.h)
    }

    /// Where it may be drawn: its contents with the borders and title bar
    /// the compositor puts around them.
    fn reach(&self) -> Option<Rect> {
        let bar = if self.title_bar { TITLE_BAR } else { 0 };
        rect(
            self.x - BORDER,
            self.y - BORDER - bar,
            self.w + 2 * BORDER,
            self.h + 2 * BORDER + bar,
        )
    }

    /// Whether it is drawn over `window`, which was just brought to the
    /// front.
    fn above(&self, window: &Self) -> bool {
        let loose = |window: &Self| window.floating || !window.scratchpad.is_empty();
        self.parent == window.id
            || self.pinned
            || self.fullscreen
            // (One brought to the front is over the others that float, and
            // tiles that show never overlap.)
            || (loose(self) && !loose(window))
    }
}

/// The rectangle at `x`, `y`, unless it is empty.
fn rect(x: i32, y: i32, width: i32, height: i32) -> Option<Rect> {
    Some(Rect {
        x,
        y,
        width: u32::try_from(width).ok().filter(|&width| width > 0)?,
        height: u32::try_from(height).ok().filter(|&height| height > 0)?,
    })
}

/// The corner of `rect` away from its origin.
fn far(rect: Rect) -> (i32, i32) {
    (
        rect.x.saturating_add_unsigned(rect.width),
        rect.y.saturating_add_unsigned(rect.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_is_the_one_of_the_display_in_use() {
        let of = |display: &str| socket_of(Path::new("/run/user/1000"), Path::new(display));
        let found = |path: &str| Some(PathBuf::from(path));
        assert_eq!(
            of("wayland-1"),
            found("/run/user/1000/umbriel-wayland-1.sock")
        );
        assert_eq!(
            of("/tmp/inner/wayland-1"),
            found("/tmp/inner/umbriel-wayland-1.sock")
        );
        assert_eq!(of(""), None);
    }

    /// A window as the compositor lists one, with `more` said of it.
    fn window(id: &str, place: [i32; 4], more: &Value) -> Window {
        let [x, y, w, h] = place;
        let mut said = json!({
            "id": id, "pid": 7, "title": id, "active": false, "visible": true,
            "x": x, "y": y, "w": w, "h": h, "workspace": "1", "region": null,
        });
        for (key, value) in more.as_object().expect("an object") {
            said[key] = value.clone();
        }
        serde_json::from_value(said).expect("a window")
    }

    fn panel(layer: &str, place: [i32; 4]) -> Panel {
        let [x, y, w, h] = place;
        Panel {
            layer: layer.to_owned(),
            mapped: true,
            focused: false,
            x,
            y,
            w,
            h,
        }
    }

    fn desk(windows: Vec<Window>, panels: Vec<Panel>) -> Desk {
        let screen = |x| rect(x, 0, 1000, 800).expect("a screen");
        Desk {
            windows,
            panels,
            screens: vec![screen(-1000), screen(0)],
        }
    }

    #[test]
    fn a_point_is_covered_by_what_is_drawn_over_it() {
        let tile = window("tile", [0, 40, 500, 760], &json!({}));
        let middle = Point::new(250, 400);
        let over = |other: Window| desk(vec![tile.clone(), other], vec![]).covered(&tile, middle);
        let floating = json!({ "floating": true });
        assert!(!over(window("beside", [500, 40, 500, 760], &json!({}))));
        assert!(over(window("float", [200, 300, 300, 300], &floating)));
        assert!(!over(window("float", [600, 300, 300, 300], &floating)));
        let hidden = json!({ "floating": true, "visible": false });
        assert!(!over(window("hidden", [200, 300, 300, 300], &hidden)));
        // A title bar the compositor draws is above the window's contents.
        let barred = json!({ "floating": true, "title_bar": true });
        assert!(over(window("bar", [200, 420, 300, 300], &barred)));

        // Panels cover it, wallpapers don't.
        let under = |panel: Panel| desk(vec![tile.clone()], vec![panel]).covered(&tile, middle);
        let whole = [0, 0, 1000, 800];
        assert!(!under(panel("background", whole)));
        assert!(under(panel("top", whole)));
        assert!(under(panel("overlay", whole)));
        assert!(!under(panel("top", [0, 0, 1000, 40])));
    }

    #[test]
    fn a_window_brought_to_the_front_is_over_other_floating_ones() {
        let float = window("float", [0, 0, 500, 500], &json!({ "floating": true }));
        let at = Point::new(100, 100);
        let over = |more: &Value| {
            let other = window("other", [0, 0, 500, 500], more);
            desk(vec![float.clone(), other], vec![]).covered(&float, at)
        };
        assert!(!over(&json!({ "floating": true })));
        assert!(!over(&json!({})));
        assert!(over(&json!({ "floating": true, "pinned": true })));
        assert!(over(&json!({ "fullscreen": true })));
        // Its own dialog is over it.
        assert!(over(&json!({ "floating": true, "parent": "float" })));
    }

    #[test]
    fn a_point_off_every_monitor_is_nowhere() {
        let desk = desk(vec![], vec![]);
        assert_eq!(
            desk.span_at(Point::new(10, 10)),
            rect(-1000, 0, 2000, 800),
            "the whole desktop, which starts left of the first monitor"
        );
        assert_eq!(desk.span_at(Point::new(10, 900)), None);
    }

    #[test]
    fn nothing_is_awake_while_the_screen_is_locked() {
        let window_with = |active| window("w", [0, 0, 9, 9], &json!({ "active": active }));
        assert!(!desk(vec![window_with(false)], vec![]).awake());
        assert!(desk(vec![window_with(true)], vec![]).awake());
        let mut launcher = panel("top", [0, 0, 9, 9]);
        launcher.focused = true;
        assert!(desk(vec![window_with(false)], vec![launcher]).awake());
    }

    #[test]
    fn a_refusal_is_told_as_one() {
        let read = |line: &str| match serde_json::from_str::<Answer<()>>(line) {
            Ok(Answer::Ok(())) => "ok".to_owned(),
            Ok(Answer::Err(message)) => message,
            Err(error) => panic!("{error}"),
        };
        assert_eq!(read(r#"{"ok":null}"#), "ok");
        assert_eq!(read(r#"{"err":"no such window"}"#), "no such window");
    }
}
