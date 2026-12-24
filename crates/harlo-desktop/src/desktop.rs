//! The helper's side: other apps read and acted on through the system's
//! accessibility API, with what is off limits refused.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::Duration;

use xa11y::{
    App, AppExt as _, Capture, CaptureOptions, Element, ElementData, NodeIdentity, Point, Rect,
    Role,
};

use crate::outline::{self, Control};
use crate::rules;
use crate::screen::{self, Screen};
use crate::wire::{Action, AppInfo, AppKind, Ask, Outline, Refusal, Tell};

/// How long an app has after an action before it is read again. Read at
/// once, an app often still shows how it was.
const SETTLE: Duration = Duration::from_millis(400);

/// The most controls read of one app.
const MOST_CONTROLS: usize = 1500;

/// The deepest a control is read.
const DEEPEST: usize = 60;

/// The longest one app is read for. What was read by then is shown.
const READ_TIME: Duration = Duration::from_secs(6);

/// A numbered control, as it was read: an action must find it again.
#[derive(Debug, Clone)]
struct Pin {
    identity: NodeIdentity,
    role: Role,
    name: Option<String>,
}

/// A control found again, and the window it is in.
struct Found {
    element: Element,
    window: Window,
}

/// An app's window as accessibility tells of it.
struct Window {
    title: Option<String>,
}

/// Other apps on this desktop, as the helper reads them and acts on them.
///
/// It remembers each app's last outline, so an action can name a control
/// by its number, and checks before acting that the number still names the
/// same control.
#[derive(Debug)]
pub struct Desktop {
    /// The processes never read: Harlo's window and this helper.
    owners: Vec<u32>,
    /// The numbered controls of each app's last outline, numbers from 1,
    /// by the chat that read it and the app. Two chats that use one app
    /// each go by the outline they were shown.
    pins: HashMap<(String, String), Vec<Pin>>,
}

impl Desktop {
    /// A desktop that never reads or acts on the processes in `owners`.
    pub fn new(owners: impl IntoIterator<Item = u32>) -> Self {
        Self {
            owners: owners.into_iter().collect(),
            pins: HashMap::new(),
        }
    }

    /// Does what `ask` asks, or says why not.
    pub fn answer(&mut self, ask: Ask) -> Tell {
        match ask {
            Ask::Apps => self.apps(),
            Ask::Read { chat, app, allowed } => self.read(&chat, &app, &allowed),
            Ask::Act {
                chat,
                app,
                allowed,
                control,
                action,
            } => self.act(&chat, &app, &allowed, control, &action),
            Ask::Picture { app, allowed } => self.picture(&app, &allowed),
            Ask::Click {
                chat,
                app,
                allowed,
                control,
            } => self.click(&chat, &app, &allowed, control),
            Ask::Keys {
                chat,
                app,
                allowed,
                keys,
            } => self.keys(&chat, &app, &allowed, &keys),
        }
    }

    /// The running apps with windows an agent could be allowed.
    fn apps(&self) -> Tell {
        let apps = match App::list() {
            Ok(apps) => apps,
            Err(error) => return failed(&error),
        };
        let apps = apps
            .into_iter()
            .filter(|app| !self.owned(app))
            .filter_map(|app| {
                let (name, kind) = identify(&app)?;
                let windows = app.windows().ok()?;
                if windows.is_empty() {
                    return None;
                }
                let windows = windows.iter().map(|window| title(window.data())).collect();
                Some(AppInfo {
                    name,
                    pid: app.pid,
                    kind,
                    windows,
                })
            })
            .collect();
        Tell::Apps { apps }
    }

    /// The outline of `app`'s windows, its controls numbered afresh for
    /// `chat`.
    fn read(&mut self, chat: &str, app: &str, allowed: &[String]) -> Tell {
        if let Some(refusal) = gate(app, allowed) {
            return refused(refusal);
        }
        let running = match self.running(app) {
            Ok(running) => running,
            Err(tell) => return tell,
        };
        let mut controls = Vec::new();
        let mut pins = Vec::new();
        let mut short = false;
        for running in &running {
            match capture(running) {
                Ok(capture) => {
                    short |= capture.truncated.any();
                    gather(&capture, &mut controls, &mut pins);
                }
                Err(error) => return failed(&error),
            }
        }
        let (mut text, cut) = outline::write(&controls);
        if short && !cut {
            text.push_str("… the app has more than one outline holds\n");
        }
        let numbered = u32::try_from(pins.len()).unwrap_or(u32::MAX);
        self.pins.insert((chat.to_owned(), app.to_owned()), pins);
        Tell::Outline(Outline {
            app: app.to_owned(),
            text,
            controls: numbered,
            cut: short || cut,
        })
    }

    /// Does `action` to control `number` of the last outline of `app` that
    /// `chat` read, then reads the app again.
    fn act(
        &mut self,
        chat: &str,
        app: &str,
        allowed: &[String],
        number: u32,
        action: &Action,
    ) -> Tell {
        let element = match self.control(chat, app, allowed, number) {
            Ok(found) => found.element,
            Err(tell) => return tell,
        };
        if let Err(error) = perform(&element, action) {
            return failed(&error);
        }
        thread::sleep(SETTLE);
        self.read(chat, app, allowed)
    }

    /// Control `number` of the last outline of `app` that `chat` read, found
    /// again now, when an agent may act on it.
    fn control(
        &self,
        chat: &str,
        app: &str,
        allowed: &[String],
        number: u32,
    ) -> Result<Found, Tell> {
        if let Some(refusal) = gate(app, allowed) {
            return Err(refused(refusal));
        }
        let pin = number
            .checked_sub(1)
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| self.pins.get(&(chat.to_owned(), app.to_owned()))?.get(at))
            .cloned()
            .ok_or_else(|| refused(Refusal::NoSuchControl))?;
        let found = self.find(app, &pin)?;
        let data = found.element.data();
        if data.states.password {
            return Err(refused(Refusal::Secret));
        }
        if !data.states.visible {
            return Err(refused(Refusal::Stale));
        }
        if !data.states.enabled {
            return Err(Tell::Failed {
                message: "That control is turned off in the app right now.".to_owned(),
            });
        }
        Ok(found)
    }

    /// A picture of `app`'s window, brought to the front first.
    fn picture(&self, app: &str, allowed: &[String]) -> Tell {
        if let Some(refusal) = gate(app, allowed) {
            return refused(refusal);
        }
        if !screen::here() {
            return refused(Refusal::NotHere);
        }
        let (screen, pid, place) = match self.front(app, None) {
            Ok(front) => front,
            Err(tell) => return tell,
        };
        // Only what shows on the screen can be seen.
        let Some(place) = screen.on_screen(place) else {
            return refused(Refusal::Covered);
        };
        if !screen.on_top(pid, place) {
            return refused(Refusal::Covered);
        }
        match screen::picture(place) {
            Ok((png, width, height)) => Tell::Picture { png, width, height },
            Err(message) => Tell::Failed { message },
        }
    }

    /// A real click on control `number` of the last outline of `app` that
    /// `chat` read, then the app read again.
    fn click(&mut self, chat: &str, app: &str, allowed: &[String], number: u32) -> Tell {
        if let Some(refusal) = gate(app, allowed) {
            return refused(refusal);
        }
        if !screen::here() {
            return refused(Refusal::NotHere);
        }
        let found = match self.control(chat, app, allowed, number) {
            Ok(found) => found,
            Err(tell) => return tell,
        };
        let Some(bounds) = found.element.data().bounds else {
            return Tell::Failed {
                message: "The app doesn't say where that control is: use act instead.".to_owned(),
            };
        };
        let (screen, pid, place) = match self.front(app, found.window.title.as_deref()) {
            Ok(front) => front,
            Err(tell) => return tell,
        };
        let point = on_screen(bounds, place, screen.scale(pid));
        if !inside(point, place) {
            return Tell::Failed {
                message: "Harlo couldn't tell where that control is on the screen, so nothing \
                          was clicked. Use act instead."
                    .to_owned(),
            };
        }
        if screen.owner_at(point) != Some(pid) {
            return refused(Refusal::Covered);
        }
        let clicked = xa11y::input_sim().and_then(|input| input.mouse().click(point));
        if let Err(error) = clicked {
            return failed(&error);
        }
        thread::sleep(SETTLE);
        self.read(chat, app, allowed)
    }

    /// Real key presses into `app`'s window, then the app read again.
    fn keys(&mut self, chat: &str, app: &str, allowed: &[String], keys: &str) -> Tell {
        if let Some(refusal) = gate(app, allowed) {
            return refused(refusal);
        }
        if !screen::here() {
            return refused(Refusal::NotHere);
        }
        let combos = match screen::combos(keys) {
            Ok(combos) => combos,
            Err(message) => return Tell::Failed { message },
        };
        let (screen, pid, _) = match self.front(app, None) {
            Ok(front) => front,
            Err(tell) => return tell,
        };
        if screen.focused() != Some(pid) {
            return refused(Refusal::Covered);
        }
        // Keys typed into a password field would fill in a password.
        match self.typing_secret(app) {
            Ok(false) => {}
            Ok(true) => return refused(Refusal::Secret),
            Err(tell) => return tell,
        }
        let input = match xa11y::input_sim() {
            Ok(input) => input,
            Err(error) => return failed(&error),
        };
        let keyboard = input.keyboard();
        let total = combos.len();
        for (done, combo) in combos.into_iter().enumerate() {
            // Another window may take the keyboard meanwhile: what is left
            // would go there, so nothing more is pressed.
            if done > 0 && screen.focused() != Some(pid) {
                return Tell::Failed {
                    message: format!(
                        "Another window took the keyboard after {done} of {total} keys, so the \
                         rest weren't pressed. Read the app to see where it stands."
                    ),
                };
            }
            let pressed = if combo.held.is_empty() {
                keyboard.press(combo.key)
            } else {
                keyboard.chord(combo.key, &combo.held)
            };
            if let Err(error) = pressed {
                return failed(&error);
            }
        }
        thread::sleep(SETTLE);
        self.read(chat, app, allowed)
    }

    /// Brings `app`'s window to the front: the screen, the app's process and
    /// where its window is.
    fn front(&self, app: &str, title: Option<&str>) -> Result<(Screen, u32, Rect), Tell> {
        let screen = Screen::connect().map_err(|message| Tell::Failed { message })?;
        let mut last = None;
        for running in self.running(app)? {
            let Some(pid) = running.pid else {
                continue;
            };
            match screen.raise(pid, title) {
                Ok(place) => return Ok((screen, pid, place)),
                Err(message) => last = Some(message),
            }
        }
        Err(Tell::Failed {
            message: last
                .unwrap_or_else(|| "The system doesn't say which process the app is.".to_owned()),
        })
    }

    /// Whether the control with the keyboard in `app` is a password field.
    fn typing_secret(&self, app: &str) -> Result<bool, Tell> {
        for running in self.running(app)? {
            let capture = capture(&running).map_err(|error| failed(&error))?;
            let secret = capture.nodes.iter().any(|node| {
                let states = &node.data().states;
                states.focused && states.password
            });
            if secret {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The control `pin` names, read again now, with the window it is in:
    /// refused as stale when it is gone or has become another control.
    fn find(&self, app: &str, pin: &Pin) -> Result<Found, Tell> {
        for running in &self.running(app)? {
            let capture = capture(running).map_err(|error| failed(&error))?;
            let found = capture.nodes.iter().find(|node| {
                node.identity()
                    .is_ok_and(|identity| identity == pin.identity)
            });
            if let Some(node) = found {
                let data = node.data();
                if data.role != pin.role || data.name != pin.name {
                    return Err(refused(Refusal::Stale));
                }
                // Up to the window: the first node under the app itself.
                let mut top = node;
                while let Some(parent) = top.parent.and_then(|at| capture.nodes.get(at))
                    && parent.parent.is_some()
                {
                    top = parent;
                }
                let window = top.data();
                return Ok(Found {
                    element: node.element.clone(),
                    window: Window {
                        title: window.name.clone(),
                    },
                });
            }
        }
        Err(refused(Refusal::Stale))
    }

    /// The running copies of `app`, Harlo's own processes and any that turn
    /// out to be off limits left out.
    fn running(&self, app: &str) -> Result<Vec<App>, Tell> {
        let running: Vec<App> = App::list()
            .map_err(|error| failed(&error))?
            .into_iter()
            .filter(|running| {
                !self.owned(running) && identify(running).is_some_and(|(name, _)| name == app)
            })
            .collect();
        if running.is_empty() {
            return Err(refused(Refusal::NotRunning));
        }
        Ok(running)
    }

    /// Whether `app` is one of Harlo's own processes.
    fn owned(&self, app: &App) -> bool {
        app.pid.is_some_and(|pid| self.owners.contains(&pid))
    }
}

/// What `app` is called and what sort it is, by its name and its program;
/// `None` when it is off limits, or nothing says what it is.
fn identify(app: &App) -> Option<(String, AppKind)> {
    let programs = app.pid.map(rules::programs).unwrap_or_default();
    let name = rules::called(&app.name, &programs)?;
    let kind = rules::kind_of(&name, &programs)?;
    Some((name, kind))
}

/// Where on the screen the middle of `control` is, for an app scaled up
/// `scale` times whose window is at `place`.
///
/// Scaled-up toolkits say where a control is as their window's corner on the
/// screen plus the control's offset in their own, unscaled units.
fn on_screen(control: Rect, place: Rect, scale: u32) -> Point {
    let along = |start: i32, length: u32, corner: i32| {
        let middle = i64::from(start) + i64::from(length / 2);
        let offset = (middle - i64::from(corner)) * i64::from(scale);
        i32::try_from(i64::from(corner) + offset).unwrap_or(i32::MAX)
    };
    Point::new(
        along(control.x, control.width, place.x),
        along(control.y, control.height, place.y),
    )
}

/// Whether `point` is inside `rect`.
fn inside(point: Point, rect: Rect) -> bool {
    let (x, y) = (i64::from(point.x), i64::from(point.y));
    x >= i64::from(rect.x)
        && y >= i64::from(rect.y)
        && x < i64::from(rect.x) + i64::from(rect.width)
        && y < i64::from(rect.y) + i64::from(rect.height)
}

/// Why `app` may not be used by this chat, if it may not.
fn gate(app: &str, allowed: &[String]) -> Option<Refusal> {
    if rules::kind(app).is_none() {
        Some(Refusal::OffLimits)
    } else if !allowed.iter().any(|allowed| allowed == app) {
        Some(Refusal::NotAllowed)
    } else {
        None
    }
}

/// Reads `app`'s windows, within the limits.
fn capture(app: &App) -> xa11y::Result<Capture> {
    app.capture(
        &CaptureOptions::new()
            .max_nodes(MOST_CONTROLS)
            .max_depth(DEEPEST)
            .timeout(READ_TIME),
    )
}

/// Adds `capture`'s shown controls to `controls`, numbering those an agent
/// can act on and pinning them in `pins`.
fn gather(capture: &Capture, controls: &mut Vec<Control>, pins: &mut Vec<Pin>) {
    let mut at: HashMap<usize, usize> = HashMap::new();
    let mut hidden: HashSet<usize> = HashSet::new();
    for node in &capture.nodes {
        // The first node is the app itself; its windows are the tops.
        let Some(parent) = node.parent else {
            continue;
        };
        let data = node.data();
        if hidden.contains(&parent) || !data.states.visible {
            hidden.insert(node.index);
            continue;
        }
        let secret = data.states.password;
        let acts = !secret
            && data.states.enabled
            && !matches!(data.role, Role::Window | Role::Application)
            && (!data.actions.is_empty() || data.states.editable);
        let number = acts
            .then(|| node.identity().ok())
            .flatten()
            .and_then(|identity| {
                pins.push(Pin {
                    identity,
                    role: data.role,
                    name: data.name.clone(),
                });
                u32::try_from(pins.len()).ok()
            });
        controls.push(Control {
            parent: at.get(&parent).copied(),
            role: data.role.to_snake_case(),
            name: data.name.clone(),
            value: if secret { None } else { data.value.clone() },
            placeholder: data.placeholder.clone(),
            secret,
            states: states(data),
            number,
        });
        at.insert(node.index, controls.len() - 1);
    }
}

/// The states of `data` worth saying.
fn states(data: &ElementData) -> Vec<&'static str> {
    let states = &data.states;
    let mut said = Vec::new();
    if !states.enabled {
        said.push("off");
    }
    if states.focused {
        said.push("focused");
    }
    match states.checked {
        Some(xa11y::Toggled::On) => said.push("checked"),
        Some(xa11y::Toggled::Off) => said.push("unchecked"),
        Some(xa11y::Toggled::Mixed) => said.push("partly checked"),
        None => {}
    }
    if states.selected {
        said.push("selected");
    }
    match states.expanded {
        Some(true) => said.push("expanded"),
        Some(false) => said.push("collapsed"),
        None => {}
    }
    if states.required {
        said.push("required");
    }
    if states.busy {
        said.push("busy");
    }
    said
}

/// A window's title, or a word for one without.
fn title(data: &ElementData) -> String {
    data.name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("untitled")
        .to_owned()
}

/// Does `action` to `element` through accessibility.
fn perform(element: &Element, action: &Action) -> xa11y::Result<()> {
    match action {
        Action::Press => element.press(),
        Action::Focus => element.focus(),
        Action::SetText(text) => element.set_value(text),
        Action::Toggle => element.toggle(),
        Action::Select => element.select(),
        Action::Expand => element.expand(),
        Action::Collapse => element.collapse(),
        Action::ScrollIntoView => element.scroll_into_view(),
        Action::Increment => element.increment(),
        Action::Decrement => element.decrement(),
    }
}

/// A refusal as a reply.
fn refused(refusal: Refusal) -> Tell {
    Tell::Refused { refusal }
}

/// A failure of the system's as a reply; a control that went away is a
/// stale one.
fn failed(error: &xa11y::Error) -> Tell {
    if matches!(error, xa11y::Error::ElementStale { .. }) {
        refused(Refusal::Stale)
    } else {
        Tell::Failed {
            message: error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scaled_up_apps_control_is_found_on_the_screen() {
        // As a doubled GTK 4 window under a window manager tells of its
        // button: the window's corner on the screen, plus the button's
        // offset in unscaled units.
        let place = Rect {
            x: 160,
            y: 48,
            width: 960,
            height: 720,
        };
        let button = Rect {
            x: 176,
            y: 148,
            width: 448,
            height: 34,
        };
        // Really at 192..1088 across and 248..316 down.
        assert_eq!(on_screen(button, place, 2), Point::new(640, 282));
        assert_eq!(on_screen(button, place, 1), Point::new(400, 165));
        assert!(inside(Point::new(640, 282), place));
        assert!(!inside(Point::new(1200, 282), place));
    }
}
