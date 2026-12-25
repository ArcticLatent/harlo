//! What Sway tells of the desktop, over its socket.
//!
//! A message is a fixed word, a length, a kind and JSON or a command; the
//! answer is framed the same way. Sway tells of its windows but not of
//! panels, notifications and the like, so what shows at a spot is compared
//! with the window's own picture before anything is clicked there. Nor does
//! it tell of a locked screen, which [`Sway::unlocked`] finds out.

// Rust guideline compliant 2026-10-09

use std::io::{Read as _, Write as _};
use std::path::PathBuf;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use xa11y::{Point, Rect, Screenshot};

use crate::desk::{self, View, Window, rect};
use crate::screen::contains;
use crate::wayland::{Unseen, Wayland};

/// What every message starts with.
const MAGIC: &[u8; 6] = b"i3-ipc";

/// The kinds of message, as the protocol numbers them.
const RUN_COMMAND: u32 = 0;
const GET_OUTPUTS: u32 = 3;
const GET_TREE: u32 = 4;

/// The longest answer read: a desktop of thousands of windows has less.
const LONGEST: u32 = 16 << 20;

/// How far around a spot what shows is compared with the window's picture:
/// about a button, which has a word or a picture on it to tell it by.
const AROUND: (i32, i32) = (40, 16);

/// How often that is doubled around a spot that is all one color, which
/// tells nothing: up to about a whole window.
const WIDER: u32 = 5;

/// The side of the patches of it whose colors are compared. A window's own
/// picture has a pixel a point whatever the screen's scale is, so the two
/// never match pixel by pixel on a scaled one.
const PATCH: i32 = 4;

/// How much two patches may differ in one color and still be the same.
const SHADE: u8 = 24;

/// The share of patches that may differ, one in this many: a blinking caret,
/// but not a corner of something else. (Measured at four scales: the same
/// spot differs in none, one with a plain panel over it in one of eleven.)
const DIFFER: usize = 20;

/// How many may, however many are compared: something small and plain in
/// front, on a plain spot, still shows by its edge.
const MOST: usize = 8;

/// The compositor, by the socket it answers on.
#[derive(Debug)]
pub(crate) struct Sway {
    socket: PathBuf,
}

/// A part of the desktop: a screen, a workspace, a split or a window.
#[derive(Debug, Clone, Deserialize)]
struct Node {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    focused: bool,
    rect: Place,
    /// Where its contents are inside `rect`.
    window_rect: Place,
    /// The process, of a window only.
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    visible: bool,
    #[serde(default)]
    shell: Option<String>,
    #[serde(default)]
    foreign_toplevel_identifier: Option<String>,
    /// Whether it keeps the screen from going idle now.
    #[serde(default)]
    inhibit_idle: bool,
    #[serde(default)]
    idle_inhibitors: Option<Inhibitors>,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    floating_nodes: Vec<Node>,
}

/// What keeps the screen from going idle for a window.
#[derive(Debug, Clone, Deserialize)]
struct Inhibitors {
    /// When the person's settings say it does.
    user: Idle,
}

/// When a window is set to keep the screen from going idle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Idle {
    None,
    Focus,
    Fullscreen,
    Open,
    Visible,
}

impl Idle {
    /// Its word in a command.
    fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Focus => "focus",
            Self::Fullscreen => "fullscreen",
            Self::Open => "open",
            Self::Visible => "visible",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Place {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// A monitor.
#[derive(Debug, Clone, Deserialize)]
struct Output {
    name: String,
    active: bool,
    rect: Place,
}

/// How a command went.
#[derive(Debug, Deserialize)]
struct Outcome {
    success: bool,
    #[serde(default)]
    error: String,
}

impl Sway {
    /// The compositor of the Wayland display this process is on, when it is
    /// a Sway.
    pub(crate) fn here() -> Option<Self> {
        let socket = PathBuf::from(std::env::var_os("SWAYSOCK")?);
        desk::same_session(&socket)?;
        Some(Self { socket })
    }

    /// What the compositor answers to a message of `kind`.
    fn ask<T: DeserializeOwned>(&self, kind: u32, message: &str) -> Result<T, String> {
        let answer = || -> std::io::Result<Vec<u8>> {
            let mut stream = desk::connect(&self.socket)?;
            let length = u32::try_from(message.len()).map_err(std::io::Error::other)?;
            let mut asked = MAGIC.to_vec();
            asked.extend_from_slice(&length.to_ne_bytes());
            asked.extend_from_slice(&kind.to_ne_bytes());
            asked.extend_from_slice(message.as_bytes());
            stream.write_all(&asked)?;
            let mut start = [0; MAGIC.len()];
            stream.read_exact(&mut start)?;
            let mut number = [0; size_of::<u32>()];
            stream.read_exact(&mut number)?;
            let length = u32::from_ne_bytes(number);
            stream.read_exact(&mut number)?;
            if &start != MAGIC || length > LONGEST {
                return Err(std::io::Error::other("an answer of another kind"));
            }
            let mut said = Vec::new();
            stream.take(u64::from(length)).read_to_end(&mut said)?;
            Ok(said)
        };
        let said =
            answer().map_err(|error| format!("The desktop's compositor didn't answer: {error}"))?;
        serde_json::from_slice(&said).map_err(|error| {
            format!("Harlo couldn't read what the desktop's compositor said: {error}")
        })
    }

    fn tree(&self) -> Result<Node, String> {
        self.ask(GET_TREE, "")
    }

    fn outputs(&self) -> Result<Vec<Output>, String> {
        let mut outputs: Vec<Output> = self.ask(GET_OUTPUTS, "")?;
        outputs.retain(|output| output.active);
        Ok(outputs)
    }

    /// Runs `command` on the window `id`.
    fn run(&self, id: &str, command: &str) -> Result<(), String> {
        let done: Vec<Outcome> = self.ask(RUN_COMMAND, &format!("[con_id={id}] {command}"))?;
        match done.iter().find(|outcome| !outcome.success) {
            None => Ok(()),
            Some(outcome) => Err(format!(
                "The desktop's compositor refused: {}",
                outcome.error
            )),
        }
    }

    /// The windows there are now. None has the keyboard while the screen is
    /// locked.
    pub(crate) fn windows(&self) -> Result<Vec<Window>, String> {
        let tree = self.tree()?;
        let mut windows = Vec::new();
        tree.gather(&mut windows);
        if windows.iter().any(|window| window.active) && !self.unlocked(&tree)? {
            for window in &mut windows {
                window.active = false;
            }
        }
        Ok(windows)
    }

    /// Whether the screen isn't locked, going by a window of `tree`.
    ///
    /// Sway goes on calling a window focused under a lock. But no window
    /// keeps a locked screen from going idle, not even one set to, and that
    /// it does tell. So one is set to for as long as it takes to ask.
    fn unlocked(&self, tree: &Node) -> Result<bool, String> {
        let Some((id, set)) = tree.with_idle() else {
            return Ok(false);
        };
        if tree.keeps_awake() {
            return Ok(true);
        }
        let id = id.to_string();
        let asked = self
            .run(&id, &format!("inhibit_idle {}", Idle::Open.word()))
            .and_then(|()| self.tree());
        // Put back whatever came of it. (The window may have closed since,
        // and what it was set to with it.)
        let back = self.run(&id, &format!("inhibit_idle {}", set.word()));
        let unlocked = asked?.keeps_awake();
        back.map(|()| unlocked)
    }

    /// The desktop now. What is over a window isn't told.
    pub(crate) fn view(&self) -> Result<View, String> {
        Ok(View {
            windows: self.windows()?,
            screens: self
                .outputs()?
                .iter()
                .filter_map(|output| output.rect.whole())
                .collect(),
            over: Vec::new(),
        })
    }

    /// Whether a window or a workspace has the keyboard, on a screen that
    /// isn't locked.
    pub(crate) fn awake(&self) -> Result<bool, String> {
        let tree = self.tree()?;
        Ok(tree.has_focus() && self.unlocked(&tree)?)
    }

    /// Brings the window `id` to the front with the keyboard.
    pub(crate) fn focus(&self, id: &str) -> Result<(), String> {
        self.run(id, "focus")
    }

    /// Whether what shows at `point` is `window`'s own: whether the screen
    /// looks there as the window does by itself.
    pub(crate) fn shows(&self, window: &Window, point: Point) -> Result<bool, String> {
        let outputs = self.outputs()?;
        let Some((output, screen)) = outputs.iter().find_map(|output| {
            let place = output.rect.whole()?;
            contains(place, point).then_some((output, place))
        }) else {
            return Ok(false);
        };
        let Some(place) = window.place else {
            return Ok(false);
        };
        let whole = Wayland::connect()?.screen(&output.name)?;
        let own = match Wayland::connect()?.picture(&window.capture) {
            Ok(own) => own,
            Err(Unseen::Withheld) => return Ok(false),
            Err(Unseen::Failed(message)) => return Err(message),
        };
        Ok(alike(
            &Shown::new(&whole, screen),
            &Shown::new(&own, place),
            point,
        ))
    }
}

impl Node {
    /// Adds the windows in it to `windows`.
    fn gather(&self, windows: &mut Vec<Window>) {
        if let Some(pid) = self.pid {
            let (outer, inner) = (self.rect, self.window_rect);
            windows.push(Window {
                id: self.id.to_string(),
                capture: self.foreign_toplevel_identifier.clone().unwrap_or_default(),
                pid: Some(pid),
                title: self.name.clone().unwrap_or_default(),
                active: self.focused,
                visible: self.visible,
                place: rect(
                    outer.x + inner.x,
                    outer.y + inner.y,
                    inner.width,
                    inner.height,
                ),
                stretched: self.shell.as_deref() == Some("xwayland"),
            });
        }
        for node in self.parts() {
            node.gather(windows);
        }
    }

    /// What is directly in it.
    fn parts(&self) -> impl Iterator<Item = &Self> {
        self.nodes.iter().chain(&self.floating_nodes)
    }

    /// Whether it, or something in it, has the keyboard.
    fn has_focus(&self) -> bool {
        self.focused || self.parts().any(Self::has_focus)
    }

    /// Whether a window in it keeps the screen from going idle.
    fn keeps_awake(&self) -> bool {
        self.inhibit_idle || self.parts().any(Self::keeps_awake)
    }

    /// The first window in it, and when that is set to keep the screen from
    /// going idle.
    fn with_idle(&self) -> Option<(i64, Idle)> {
        self.pid
            .and(self.idle_inhibitors.as_ref())
            .map(|set| (self.id, set.user))
            .or_else(|| self.parts().find_map(Self::with_idle))
    }
}

impl Place {
    fn whole(self) -> Option<Rect> {
        rect(self.x, self.y, self.width, self.height)
    }
}

/// A picture and where on the desktop it is of.
struct Shown<'a> {
    picture: &'a Screenshot,
    place: Rect,
}

impl<'a> Shown<'a> {
    fn new(picture: &'a Screenshot, place: Rect) -> Self {
        Self { picture, place }
    }

    /// The color, on average, of the patch of the desktop at `corner`, if the
    /// picture has all of it.
    fn patch(&self, corner: Point) -> Option<[u8; 3]> {
        let end = Point::new(corner.x.checked_add(PATCH)?, corner.y.checked_add(PATCH)?);
        let last = Point::new(end.x - 1, end.y - 1);
        if !contains(self.place, corner) || !contains(self.place, last) {
            return None;
        }
        // The pixel an edge falls on, to the nearest.
        let edge = |at: i32, start: i32, length: u32, pixels: u32| {
            let inside = u64::try_from(i64::from(at) - i64::from(start)).ok()?;
            let length = u64::from(length.max(1));
            usize::try_from((inside * u64::from(pixels) + length / 2) / length).ok()
        };
        let (place, picture) = (self.place, self.picture);
        let across = |x| edge(x, place.x, place.width, picture.width);
        let down = |y| edge(y, place.y, place.height, picture.height);
        let (left, right) = (across(corner.x)?, across(end.x)?);
        let row = usize::try_from(picture.width).ok()?;

        let (mut sums, mut count) = ([0_u64; 3], 0_u64);
        for y in down(corner.y)?..down(end.y)? {
            let line = picture
                .pixels
                .get((y * row + left) * 4..(y * row + right) * 4)?;
            for pixel in line.as_chunks::<4>().0 {
                for (sum, &color) in sums.iter_mut().zip(pixel) {
                    *sum += u64::from(color);
                }
                count += 1;
            }
        }
        let [red, green, blue] = sums.map(|sum| {
            sum.checked_div(count)
                .and_then(|color| u8::try_from(color).ok())
        });
        Some([red?, green?, blue?])
    }
}

/// Whether `screen` looks around `point` as `window` does by itself.
///
/// A window that is all one color tells nothing, so that is a no.
fn alike(screen: &Shown<'_>, window: &Shown<'_>, point: Point) -> bool {
    for wider in 0..=WIDER {
        let (mut compared, mut differ) = (0_usize, 0_usize);
        let (mut darkest, mut lightest) = ([u8::MAX; 3], [u8::MIN; 3]);
        let patches = |reach: i32| {
            let steps = (reach << wider) / PATCH;
            (-steps..steps).map(|step| step * PATCH)
        };
        for down in patches(AROUND.1) {
            for across in patches(AROUND.0) {
                let at = Point::new(point.x.saturating_add(across), point.y.saturating_add(down));
                // (Past the window's edge or the monitor's there's nothing to
                // compare.)
                let (Some(shown), Some(own)) = (screen.patch(at), window.patch(at)) else {
                    continue;
                };
                compared += 1;
                differ += usize::from(shown.iter().zip(own).any(|(a, b)| a.abs_diff(b) > SHADE));
                for (color, own) in own.into_iter().enumerate() {
                    darkest[color] = darkest[color].min(own);
                    lightest[color] = lightest[color].max(own);
                }
            }
        }
        if compared == 0 || differ > MOST.min(compared / DIFFER) {
            return false;
        }
        let plain = darkest
            .iter()
            .zip(lightest)
            .all(|(dark, light)| light - dark <= SHADE);
        if !plain {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_windows_contents_are_inside_its_borders() {
        let place =
            |x, y, width, height| json!({ "x": x, "y": y, "width": width, "height": height });
        let tree: Node = serde_json::from_value(json!({
            "id": 1, "name": "root", "focused": false, "type": "root",
            "rect": place(0, 0, 1280, 720), "window_rect": place(0, 0, 0, 0),
            "nodes": [{
                "id": 4, "name": "1", "focused": false, "type": "workspace",
                "rect": place(0, 0, 1280, 720), "window_rect": place(0, 0, 0, 0),
                "nodes": [],
                "floating_nodes": [{
                    "id": 9, "name": "Notes", "focused": true, "type": "floating_con",
                    "rect": place(100, 130, 404, 300), "window_rect": place(2, 0, 400, 298),
                    "pid": 77, "visible": true, "shell": "xdg_shell",
                    "foreign_toplevel_identifier": "abc", "nodes": [], "floating_nodes": [],
                }],
            }],
        }))
        .expect("a tree");
        let mut windows = Vec::new();
        tree.gather(&mut windows);
        let [window] = windows.as_slice() else {
            panic!("one window, not {windows:?}");
        };
        assert_eq!((window.id.as_str(), window.capture.as_str()), ("9", "abc"));
        assert_eq!(window.place, rect(102, 130, 400, 298));
        assert!(window.active && window.is_of(&[77]) && !window.stretched);
        assert!(tree.has_focus());
    }

    /// A picture of a button's word: stripes on a plain ground.
    fn picture(width: u32, height: u32, paint: impl Fn(u32, u32) -> u8) -> Screenshot {
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| [paint(x, y), paint(x, y), paint(x, y), u8::MAX])
            .collect();
        Screenshot::new(width, height, pixels, 1.0)
    }

    #[test]
    fn a_spot_is_the_windows_own_only_when_it_looks_so() {
        let own = |x: u32, _y: u32| if x % 8 < 2 { 0 } else { 240 };
        let place = rect(50, 20, 200, 100).expect("a rectangle");
        let whole = rect(0, 0, 400, 200).expect("a rectangle");
        let window = picture(200, 100, own);
        let on_screen = |over: Option<(u32, u8)>| {
            picture(400, 200, move |x, y| match over {
                // Something in front, from this row down.
                Some((from, shade)) if y >= from => shade,
                _ => match (x.checked_sub(50), y.checked_sub(20)) {
                    (Some(x), Some(y)) if x < 200 && y < 100 => own(x, y),
                    _ => 90,
                },
            })
        };
        let at = Point::new(150, 70);
        let same = |screen: &Screenshot, window: &Screenshot| {
            alike(&Shown::new(screen, whole), &Shown::new(window, place), at)
        };
        assert!(same(&on_screen(None), &window));
        assert!(!same(&on_screen(Some((0, 240))), &window));
        assert!(!same(&on_screen(Some((72, 30))), &window));
        // Nothing to tell a plain spot by.
        assert!(!same(
            &picture(400, 200, |_, _| 240),
            &picture(200, 100, |_, _| 240)
        ));
        // Except by what is further away, unless something plain is in
        // front, which its edge gives away.
        let far = |x, _y| if x < 8 { 0 } else { 240 };
        let page = |popup: bool| {
            picture(400, 200, move |x, y| {
                match (x.checked_sub(50), y.checked_sub(20)) {
                    (Some(x), Some(y)) if x < 200 && y < 100 => {
                        let (left, top) = (x.wrapping_sub(60), y.wrapping_sub(20));
                        let edge = popup && left < 80 && top < 60;
                        let inside = (4..76).contains(&left) && (4..56).contains(&top);
                        if edge && !inside { 120 } else { far(x, y) }
                    }
                    _ => 90,
                }
            })
        };
        assert!(same(&page(false), &picture(200, 100, far)));
        assert!(!same(&page(true), &picture(200, 100, far)));
        // A screen with twice the pixels.
        let sharp = picture(800, 400, |x, y| {
            match ((x / 2).checked_sub(50), (y / 2).checked_sub(20)) {
                (Some(x), Some(y)) if x < 200 && y < 100 => own(x, y),
                _ => 90,
            }
        });
        assert!(same(&sharp, &window));
    }
}
