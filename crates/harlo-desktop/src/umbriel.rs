//! What Umbriel, a Wayland compositor, says of its windows.
//!
//! Wayland tells no app where another's windows are, whose they are or which
//! one has the keyboard. A click or a key can't be aimed safely without
//! that, so real input works where the compositor tells it. Umbriel does,
//! over a socket of its own.

// Rust guideline compliant 2026-10-09

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use xa11y::Rect;

use crate::desk::{self, EVERYWHERE, View, Window, rect};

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
struct Listed {
    /// Its name in the compositor's own protocols, too.
    id: String,
    /// The process it is of; negative when that isn't known.
    pid: i64,
    #[serde(default)]
    title: String,
    /// Whether it has the keyboard. No window does while the screen is
    /// locked or a panel has it.
    active: bool,
    /// Whether it shows: on a workspace on screen, not minimized or behind
    /// another tab.
    visible: bool,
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

/// Where an Umbriel whose Wayland display is the socket `display` listens.
fn socket_of(display: &Path) -> Option<PathBuf> {
    let name = desk::name_of(display)?;
    Some(display.with_file_name(format!("umbriel-{name}.sock")))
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
        let socket = socket_of(&desk::display()?)?;
        // One that ended without cleaning up leaves its socket behind.
        desk::connect(&socket).ok()?;
        Some(Self { socket })
    }

    /// What the compositor answers to `request`.
    fn ask<T: DeserializeOwned>(&self, request: &Value) -> Result<T, String> {
        let answer = || -> std::io::Result<String> {
            let mut stream = desk::connect(&self.socket)?;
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

    /// The desktop now, as seen from the window `id`.
    pub(crate) fn view(&self, id: &str) -> Result<View, String> {
        let outputs: Vec<Output> = self.ask(&json!({ "cmd": "outputs" }))?;
        let (listed, panels) = (self.listed()?, self.panels()?);
        Ok(View {
            over: over(&listed, &panels, id),
            windows: listed.into_iter().map(Window::from).collect(),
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
        Ok(self.listed()?.into_iter().map(Window::from).collect())
    }

    fn listed(&self) -> Result<Vec<Listed>, String> {
        self.ask(&json!({ "cmd": "windows" }))
    }

    fn panels(&self) -> Result<Vec<Panel>, String> {
        self.ask(&json!({ "cmd": "layers" }))
    }

    /// Whether something has the keyboard, as nothing does while the screen
    /// is locked.
    pub(crate) fn awake(&self) -> Result<bool, String> {
        Ok(awake(&self.listed()?, &self.panels()?))
    }

    /// Brings the window `id` to the front with the keyboard, from wherever
    /// it is: another workspace, minimized or behind a tab.
    pub(crate) fn focus(&self, id: &str) -> Result<(), String> {
        self.ask(&json!({ "cmd": "action", "action": "window-focus", "window": id }))
    }
}

/// Whether one of `windows` or `panels` has the keyboard.
fn awake(windows: &[Listed], panels: &[Panel]) -> bool {
    windows.iter().any(|window| window.active) || panels.iter().any(|panel| panel.focused)
}

/// Where something shows, or may, over the window `id`: everywhere when
/// that window is gone.
fn over(windows: &[Listed], panels: &[Panel], id: &str) -> Vec<Rect> {
    let Some(window) = windows.iter().find(|window| window.id == id) else {
        return vec![EVERYWHERE];
    };
    let panels = panels
        .iter()
        .filter(|panel| panel.mapped && panel.above(window))
        .filter_map(|panel| rect(panel.x, panel.y, panel.w, panel.h));
    let others = windows
        .iter()
        .filter(|other| other.id != window.id && other.visible && other.above(window))
        .filter_map(Listed::reach);
    panels.chain(others).collect()
}

impl Panel {
    /// Whether it is drawn over `window`.
    fn above(&self, window: &Listed) -> bool {
        match self.layer.as_str() {
            "background" | "bottom" => false,
            "top" => !window.fullscreen && !window.pinned,
            // The overlay layer, and any this doesn't know.
            _ => true,
        }
    }
}

impl From<Listed> for Window {
    fn from(listed: Listed) -> Self {
        Self {
            capture: listed.id.clone(),
            pid: u32::try_from(listed.pid).ok(),
            active: listed.active,
            visible: listed.visible,
            place: rect(listed.x, listed.y, listed.w, listed.h),
            stretched: listed.xwayland,
            title: listed.title,
            id: listed.id,
        }
    }
}

impl Listed {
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

#[cfg(test)]
mod tests {
    use xa11y::Point;

    use super::*;
    use crate::screen::contains;

    #[test]
    fn the_socket_is_the_one_of_the_display_in_use() {
        let of = |display: &str| socket_of(&Path::new("/run/user/1000").join(display));
        let found = |path: &str| Some(PathBuf::from(path));
        assert_eq!(
            of("wayland-1"),
            found("/run/user/1000/umbriel-wayland-1.sock")
        );
        assert_eq!(
            of("/tmp/inner/wayland-1"),
            found("/tmp/inner/umbriel-wayland-1.sock")
        );
    }

    /// A window as the compositor lists one, with `more` said of it.
    fn window(id: &str, place: [i32; 4], more: &Value) -> Listed {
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

    /// Whether `other` or `panels` are over `window` at `point`.
    fn covered(window: &Listed, other: Option<Listed>, panels: &[Panel], point: Point) -> bool {
        let windows: Vec<Listed> = [window.clone()].into_iter().chain(other).collect();
        over(&windows, panels, &window.id)
            .into_iter()
            .any(|place| contains(place, point))
    }

    #[test]
    fn a_point_is_covered_by_what_is_drawn_over_it() {
        let tile = window("tile", [0, 40, 500, 760], &json!({}));
        let middle = Point::new(250, 400);
        let over = |other: Listed| covered(&tile, Some(other), &[], middle);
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
        let under = |panel: Panel| covered(&tile, None, &[panel], middle);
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
            covered(&float, Some(other), &[], at)
        };
        assert!(!over(&json!({ "floating": true })));
        assert!(!over(&json!({})));
        assert!(over(&json!({ "floating": true, "pinned": true })));
        assert!(over(&json!({ "fullscreen": true })));
        // Its own dialog is over it.
        assert!(over(&json!({ "floating": true, "parent": "float" })));
    }

    #[test]
    fn nothing_is_awake_while_the_screen_is_locked() {
        let window_with = |active| window("w", [0, 0, 9, 9], &json!({ "active": active }));
        assert!(!awake(&[window_with(false)], &[]));
        assert!(awake(&[window_with(true)], &[]));
        let mut launcher = panel("top", [0, 0, 9, 9]);
        launcher.focused = true;
        assert!(awake(&[window_with(false)], &[launcher]));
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
