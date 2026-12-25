//! The helper's side: other apps read and acted on through the system's
//! accessibility API, with what is off limits refused.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::Duration;

use harlo_desktop_wire::{Action, AppInfo, AppKind, Ask, How, Outline, Over, Refusal, Tell};
use xa11y::{
    App, AppExt as _, Capture, CaptureOptions, Element, ElementData, Key, MouseButton,
    NodeIdentity, Point, Rect, Role,
};

use crate::desk::Desk;
use crate::extents::Address;
use crate::front::{self, Deed, Front, Target};
use crate::outline::{self, Control};
use crate::rules;
use crate::screen::{self, Combo, Screen, middle};
use crate::wayland::Wayland;

/// How long an app has after an action before it is read again. Read at
/// once, an app often still shows how it was.
const SETTLE: Duration = Duration::from_millis(400);

/// How far the mouse wheel turns for one ask, in notches: most of a window.
const NOTCHES: i32 = 5;

/// How long the pointer rests beside a spot on X11 before it is used there.
const HOVER: Duration = Duration::from_millis(80);

/// How long a drag is on its way on X11, and how often it moves on. Apps
/// take the first moves for the start of a drag and follow the rest.
const CARRY: Duration = Duration::from_millis(320);
const STEP: Duration = Duration::from_millis(16);

/// How long a drag rests over its end before it is let go, for the app to
/// say it takes what is dropped.
const REST: Duration = Duration::from_millis(200);

/// The name the one session of a hidden desktop goes by.
const CHAT: &str = "";

/// How often the apps are listed at most when a listing fails because one
/// of them ended meanwhile.
const LISTINGS: usize = 5;

/// How long after such a listing the next one is.
const LIST_AGAIN: Duration = Duration::from_millis(50);

/// How long an app has to move the keyboard to another field after a key
/// that may do so.
const FOCUS: Duration = Duration::from_millis(60);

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

impl Found {
    /// Where it is told to be, for a compositor's pointer.
    fn target<'a>(&'a self, control: Option<&'a Address>) -> Result<Target<'a>, Tell> {
        let (Some(control), Some(window)) = (control, &self.window.address) else {
            return Err(unplaced());
        };
        Ok(Target {
            control,
            window,
            parts: &self.window.parts,
        })
    }
}

/// What the pointer does to a control, or in an app's window.
enum Move {
    Click(How),
    /// Drags it onto the control with this number.
    Drag(u32),
    /// Turns the wheel this many notches down, or up when negative.
    Turn(i32),
}

/// An app's window as accessibility tells of it.
struct Window {
    title: Option<String>,
    address: Option<Address>,
    /// What is directly in it.
    parts: Vec<Address>,
}

/// How this desktop's screen, pointer and keyboard are reached.
enum Way {
    X11,
    Wayland(Desk),
}

/// The way of the desktop this process is on, if there is one that reaches
/// no other app than the one meant.
fn way() -> Option<Way> {
    if screen::here() {
        return Some(Way::X11);
    }
    wayland().map(Way::Wayland)
}

/// The compositor of a Wayland desktop that offers pictures, clicks and
/// keys and tells which window is where.
fn wayland() -> Option<Desk> {
    if screen::x11() {
        return None;
    }
    Desk::here().filter(Desk::able)
}

/// Whether agents can see and click in apps on the desktop this process is
/// on, beyond reading them.
///
/// Asks a Wayland compositor, which answers within a few milliseconds; the
/// answer stays the same for as long as the session lasts.
#[must_use]
pub fn sees() -> bool {
    screen::x11() || wayland().is_some()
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
    /// Whether this is a hidden desktop, where every app is one the agent
    /// opened.
    hidden: bool,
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
            hidden: false,
            pins: HashMap::new(),
        }
    }

    /// A hidden desktop, which holds only what an agent opened there.
    ///
    /// No app is off limits on it and password fields can be filled in, as
    /// the forms being tested are. Terminals aren't used: a command goes
    /// through the agent's own shell tool, by the rules for commands.
    #[must_use]
    pub fn hidden() -> Self {
        Self {
            owners: vec![std::process::id()],
            hidden: true,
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
                how,
            } => self.point(&chat, &app, &allowed, Some(control), &Move::Click(how)),
            Ask::Drag {
                chat,
                app,
                allowed,
                from,
                to,
            } => self.point(&chat, &app, &allowed, Some(from), &Move::Drag(to)),
            Ask::Scroll {
                chat,
                app,
                allowed,
                over,
                up,
            } if !self.hidden => {
                let turn = Move::Turn(if up { -NOTCHES } else { NOTCHES });
                match over {
                    Over::Control(number) => self.point(&chat, &app, &allowed, Some(number), &turn),
                    Over::Window => self.point(&chat, &app, &allowed, None, &turn),
                    // A point of the person's screen may be any app's.
                    Over::Point(..) => refused(Refusal::NotHere),
                }
            }
            Ask::Keys {
                chat,
                app,
                allowed,
                keys,
            } => self.keys(&chat, &app, &allowed, &keys),
            Ask::Screen
            | Ask::Point { .. }
            | Ask::Press { .. }
            | Ask::Write { .. }
            | Ask::Scroll { .. }
                if !self.hidden || !screen::here() =>
            {
                refused(Refusal::NotHere)
            }
            Ask::Screen => whole(),
            Ask::Scroll { app, over, up, .. } => self.scroll(&app, over, up),
            Ask::Point { x, y } => point(Point::new(x, y)),
            Ask::Press { keys } => press(&keys),
            Ask::Write { text } => write(&text),
        }
    }

    /// The running apps with windows an agent could be allowed.
    fn apps(&self) -> Tell {
        let apps = match listed() {
            Ok(apps) => apps,
            Err(error) => return failed(&error),
        };
        let mut apps: Vec<AppInfo> = apps
            .into_iter()
            .filter(|app| !self.owned(app))
            .filter_map(|app| {
                let (name, kind) = self.identify(&app)?;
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
                    readable: true,
                })
            })
            .collect();
        if self.hidden {
            match unread(&apps) {
                Ok(unread) => apps.extend(unread),
                Err(message) => return Tell::Failed { message },
            }
        }
        Tell::Apps { apps }
    }

    /// What `app` is called and what sort it is; `None` when it is off
    /// limits, or nothing says what it is.
    fn identify(&self, app: &App) -> Option<(String, AppKind)> {
        let programs = app.pid.map(rules::programs).unwrap_or_default();
        let name = rules::called(&app.name, &programs)?;
        let kind = if self.hidden {
            hidden_kind(&name, &programs)
        } else {
            rules::kind_of(&name, &programs)?
        };
        Some((name, kind))
    }

    /// Why `app` may not be used by this chat, if it may not.
    fn gate(&self, app: &str, allowed: &[String]) -> Option<Refusal> {
        if self.hidden {
            rules::is_terminal(app, &[]).then_some(Refusal::Terminal)
        } else if rules::kind(app).is_none() {
            Some(Refusal::OffLimits)
        } else if !allowed.iter().any(|allowed| allowed == app) {
            Some(Refusal::NotAllowed)
        } else {
            None
        }
    }

    /// The outline of `app`'s windows, its controls numbered afresh for
    /// `chat`.
    fn read(&mut self, chat: &str, app: &str, allowed: &[String]) -> Tell {
        if let Some(refusal) = self.gate(app, allowed) {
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
                    gather(&capture, self.hidden, &mut controls, &mut pins);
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
        let found = match self.control(chat, app, allowed, number) {
            Ok(found) => found,
            Err(tell) => return tell,
        };
        if let Err(error) = perform(&found.element, action) {
            // A field that takes no text through accessibility takes keys.
            let typed = match action {
                Action::SetText(text) if self.hidden => self.type_over(app, &found, text),
                _ => Err(failed(&error)),
            };
            if let Err(tell) = typed {
                return tell;
            }
        }
        thread::sleep(SETTLE);
        self.read(chat, app, allowed)
    }

    /// Types `text` over what is in the field `found` of `app`, as a person
    /// would.
    fn type_over(&self, app: &str, found: &Found, text: &str) -> Result<(), Tell> {
        let point = self.aim(app, found)?;
        let typed = xa11y::input_sim().and_then(|input| {
            input.mouse().click(point)?;
            let keyboard = input.keyboard();
            keyboard.chord(Key::Char('a'), &[Key::Ctrl])?;
            keyboard.type_text(text)
        });
        typed.map_err(|error| failed(&error))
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
        if let Some(refusal) = self.gate(app, allowed) {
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
        if data.states.password && !self.hidden {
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

    /// How this desktop is reached; a hidden one only as the X11 it is.
    fn way(&self) -> Option<Way> {
        if self.hidden {
            screen::here().then_some(Way::X11)
        } else {
            way()
        }
    }

    /// A picture of `app`'s window. On X11 it is brought to the front first.
    fn picture(&self, app: &str, allowed: &[String]) -> Tell {
        if let Some(refusal) = self.gate(app, allowed) {
            return refused(refusal);
        }
        let shown = match self.way() {
            Some(Way::X11) => self.picture_in_front(app),
            Some(Way::Wayland(desk)) => self.pids(app).and_then(|pids| {
                screen::pictured(&front::picture(desk, &pids)?)
                    .map_err(|message| Tell::Failed { message })
            }),
            None => Err(refused(Refusal::NotHere)),
        };
        shown.unwrap_or_else(|tell| tell)
    }

    /// A picture of what shows where `app`'s window is, once that is in
    /// front.
    fn picture_in_front(&self, app: &str) -> Result<Tell, Tell> {
        let (screen, pid, place) = self.front(app, None)?;
        // Only what shows on the screen can be seen.
        let place = screen
            .on_screen(place)
            .filter(|&place| screen.on_top(pid, place))
            .ok_or_else(|| refused(Refusal::Covered))?;
        screen::picture(place).map_err(|message| Tell::Failed { message })
    }

    /// Points at control `number` of the last outline of `app` that `chat`
    /// read, or at the middle of its window, and does `what` there; then the
    /// app is read again.
    fn point(
        &mut self,
        chat: &str,
        app: &str,
        allowed: &[String],
        number: Option<u32>,
        what: &Move,
    ) -> Tell {
        if let Some(refusal) = self.gate(app, allowed) {
            return refused(refusal);
        }
        let Some(way) = self.way() else {
            return refused(Refusal::NotHere);
        };
        let control = |number| self.control(chat, app, allowed, number);
        let done = number.map(control).transpose().and_then(|found| {
            let end = match (what, &found) {
                (Move::Drag(to), Some(from)) => Some(together(from, control(*to)?)?),
                _ => None,
            };
            match way {
                Way::X11 => self.point_at(app, found.as_ref(), end.as_ref(), what),
                Way::Wayland(desk) => self.point_in(desk, app, found.as_ref(), end.as_ref(), what),
            }
        });
        if let Err(tell) = done {
            return tell;
        }
        thread::sleep(SETTLE);
        self.read(chat, app, allowed)
    }

    /// Does `what` at `found`, a control of `app`, on X11.
    fn point_at(
        &self,
        app: &str,
        found: Option<&Found>,
        end: Option<&Found>,
        what: &Move,
    ) -> Result<(), Tell> {
        let at = match found {
            Some(found) => match self.aim(app, found) {
                Ok(at) => at,
                // Out of sight, or its place isn't told: pressed all the same.
                Err(_) if self.hidden && matches!(what, Move::Click(How::Once)) => {
                    return found.element.press().map_err(|error| failed(&error));
                }
                Err(tell) => return Err(tell),
            },
            None => self.center(app)?,
        };
        let input = xa11y::input_sim().map_err(|error| failed(&error))?;
        let mouse = input.mouse();
        // In from the side, as a person's hand is: an app that was just
        // dropped on takes no wheel until the pointer moves in it.
        let beside = Point::new(if at.x > 0 { at.x - 1 } else { at.x + 1 }, at.y);
        mouse.move_to(beside).map_err(|error| failed(&error))?;
        thread::sleep(HOVER);
        match what {
            Move::Click(How::Once) => mouse.click(at),
            Move::Click(How::Twice) => mouse.double_click(at),
            Move::Click(How::Right) => mouse.right_click(at),
            Move::Turn(notches) => mouse.scroll(at, xa11y::ScrollDelta::vertical(*notches)),
            Move::Drag(_) => {
                let end = end.ok_or_else(unplaced)?;
                return self.drag(app, &mouse, at, end);
            }
        }
        .map_err(|error| failed(&error))
    }

    /// Drags what is at `from` onto `end`, a control of the same window of
    /// `app`, on X11.
    fn drag(
        &self,
        app: &str,
        mouse: &xa11y::Mouse<'_>,
        from: Point,
        end: &Found,
    ) -> Result<(), Tell> {
        let to = self.aim(app, end)?;
        let carry = || -> xa11y::Result<()> {
            mouse.down(MouseButton::Left)?;
            let steps = i64::try_from(CARRY.as_millis() / STEP.as_millis()).unwrap_or(1);
            for step in 1..=steps {
                let along = |from: i32, to: i32| {
                    let way = (i64::from(to) - i64::from(from)) * step / steps;
                    i32::try_from(i64::from(from) + way).unwrap_or(to)
                };
                mouse.move_to(Point::new(along(from.x, to.x), along(from.y, to.y)))?;
                thread::sleep(STEP);
            }
            thread::sleep(REST);
            mouse.move_to(to)
        };
        mouse.move_to(from).map_err(|error| failed(&error))?;
        let carried = carry();
        // Something may have come up over the end meanwhile. (What is
        // dragged may be a window of its own under the pointer.)
        let clear = Screen::connect().is_ok_and(|screen| {
            screen
                .owner_at(to)
                .is_none_or(|owner| self.pids(app).is_ok_and(|pids| pids.contains(&owner)))
        });
        if carried.is_err() || !clear {
            // Back to where it was, not dropped on something else.
            drop(mouse.move_to(from));
            thread::sleep(STEP);
        }
        // In any case no button stays down.
        let released = mouse.up(MouseButton::Left);
        carried.and(released).map_err(|error| failed(&error))?;
        if clear {
            Ok(())
        } else {
            Err(refused(Refusal::Covered))
        }
    }

    /// The middle of `app`'s window, once that is in front, on X11.
    fn center(&self, app: &str) -> Result<Point, Tell> {
        let (screen, pid, place) = self.front(app, None)?;
        let point = middle(place);
        if screen.reaches(point) && screen.owner_at(point) == Some(pid) {
            Ok(point)
        } else {
            Err(refused(Refusal::Covered))
        }
    }

    /// Does `what` at `found`, a control of `app`, on Wayland.
    fn point_in(
        &self,
        desk: Desk,
        app: &str,
        found: Option<&Found>,
        end: Option<&Found>,
        what: &Move,
    ) -> Result<(), Tell> {
        let address = |found: Option<&Found>| found.and_then(|it| Address::of(it.element.data()));
        let (control, onto) = (address(found), address(end));
        let target = found
            .map(|found| found.target(control.as_ref()))
            .transpose()?;
        let title = found.map(|found| found.window.title.as_deref().unwrap_or_default());
        let end = end.map(|end| end.target(onto.as_ref())).transpose()?;
        let deed = match (what, &end) {
            (Move::Click(how), _) => Deed::Click(*how),
            (Move::Turn(notches), _) => Deed::Turn(*notches),
            (Move::Drag(_), Some(end)) => Deed::Drop(end),
            (Move::Drag(_), None) => return Err(unplaced()),
        };
        Front::bring(desk, &self.pids(app)?, title)?.point(target.as_ref(), &deed)
    }

    /// Turns the mouse wheel over a part of `app`, `up` or down.
    fn scroll(&self, app: &str, over: Over, up: bool) -> Tell {
        let at = match over {
            Over::Point(x, y) => Ok(Point::new(x, y)),
            Over::Control(number) => self
                .control(CHAT, app, &[], number)
                .and_then(|found| self.aim(app, &found)),
            Over::Window => self.front(app, None).map(|(_, _, place)| middle(place)),
        };
        let at = match at {
            Ok(at) => at,
            Err(tell) => return tell,
        };
        let notches = if up { -NOTCHES } else { NOTCHES };
        let turned = Screen::connect().and_then(|screen| {
            if let Some(refusal) = terminal(screen.raise_at(at)?) {
                return Ok(refused(refusal));
            }
            xa11y::input_sim()
                .and_then(|input| {
                    input
                        .mouse()
                        .scroll(at, xa11y::ScrollDelta::vertical(notches))
                })
                .map_err(|error| error.to_string())?;
            Ok(Tell::Done)
        });
        settled(turned)
    }

    /// Where on the screen to click on `found`, a control of `app`, whose
    /// window is brought to the front first.
    fn aim(&self, app: &str, found: &Found) -> Result<Point, Tell> {
        let Some(bounds) = found.element.data().bounds else {
            return Err(unplaced());
        };
        let (screen, pid, place) = self.front(app, found.window.title.as_deref())?;
        let point = on_screen(bounds, place, screen.scale(pid));
        if !screen::contains(place, point) || !screen.reaches(point) {
            return Err(Tell::Failed {
                message: "Harlo couldn't tell where that control is on the screen, so nothing \
                          was done. Use act instead."
                    .to_owned(),
            });
        }
        if screen.owner_at(point) != Some(pid) {
            return Err(refused(Refusal::Covered));
        }
        Ok(point)
    }

    /// Real key presses into `app`'s window, then the app read again.
    fn keys(&mut self, chat: &str, app: &str, allowed: &[String], keys: &str) -> Tell {
        if let Some(refusal) = self.gate(app, allowed) {
            return refused(refusal);
        }
        let Some(way) = self.way() else {
            return refused(Refusal::NotHere);
        };
        let combos = match screen::combos(keys) {
            Ok(combos) => combos,
            Err(message) => return Tell::Failed { message },
        };
        let typed = match way {
            Way::X11 => self.keys_at(app, &combos),
            Way::Wayland(desk) => self.keys_in(desk, app, &combos),
        };
        if let Err(tell) = typed {
            return tell;
        }
        thread::sleep(SETTLE);
        self.read(chat, app, allowed)
    }

    /// Presses `combos` in `app`'s window on X11.
    fn keys_at(&self, app: &str, combos: &[Combo]) -> Result<(), Tell> {
        let (screen, pid, _) = self.front(app, None)?;
        let input = xa11y::input_sim().map_err(|error| failed(&error))?;
        self.strike_all(
            app,
            combos,
            || screen.focused() == Some(pid),
            |combo| strike(&input.keyboard(), combo).map_err(|error| failed(&error)),
        )
    }

    /// Presses `combos` in `app`'s window on Wayland.
    fn keys_in(&self, desk: Desk, app: &str, combos: &[Combo]) -> Result<(), Tell> {
        let say = |message| Tell::Failed { message };
        // A compositor keeps these for itself: they'd close windows, start
        // programs or end the session, whichever app is in front.
        if combos.iter().any(|combo| combo.held.contains(&Key::Meta)) {
            return Err(say(
                "Shortcuts with super are the desktop's own, not the app's, so no key was \
                 pressed."
                    .to_owned(),
            ));
        }
        let pids = self.pids(app)?;
        let front = Front::bring(desk, &pids, None)?;
        let mut keyboard = Wayland::connect()
            .and_then(Wayland::keyboard)
            .map_err(say)?;
        keyboard.has(combos).map_err(say)?;
        self.strike_all(
            app,
            combos,
            || front.has_keyboard(&pids),
            |combo| keyboard.strike(combo).map_err(say),
        )
    }

    /// Presses `combos` in `app`, by `strike`, for as long as it `has_keyboard`
    /// and no password field would take them.
    fn strike_all(
        &self,
        app: &str,
        combos: &[Combo],
        has_keyboard: impl Fn() -> bool,
        mut strike: impl FnMut(&Combo) -> Result<(), Tell>,
    ) -> Result<(), Tell> {
        let total = combos.len();
        // Whether the keyboard may be in another field than it was.
        let mut moved = true;
        for (done, combo) in combos.iter().enumerate() {
            // Another window may take the keyboard meanwhile: what is left
            // would go there, so nothing more is pressed.
            if !has_keyboard() {
                return Err(if done == 0 {
                    refused(Refusal::Covered)
                } else {
                    Tell::Failed {
                        message: format!(
                            "Another window took the keyboard after {done} of {total} keys, so \
                             the rest weren't pressed. Read the app to see where it stands."
                        ),
                    }
                });
            }
            // Keys typed into a password field would fill in a password.
            if moved && !self.hidden && self.typing_secret(app)? {
                return Err(if done == 0 {
                    refused(Refusal::Secret)
                } else {
                    Tell::Failed {
                        message: format!(
                            "After {done} of {total} keys a password field had the keyboard, so \
                             the rest weren't pressed: agents never fill in passwords."
                        ),
                    }
                });
            }
            strike(combo)?;
            moved = !combo.held.is_empty() || !matches!(combo.key, Key::Char(_));
            if moved && done + 1 < total {
                thread::sleep(FOCUS);
            }
        }
        Ok(())
    }

    /// The processes `app` runs as.
    fn pids(&self, app: &str) -> Result<Vec<u32>, Tell> {
        Ok(self
            .running(app)?
            .iter()
            .filter_map(|app| app.pid)
            .collect())
    }

    /// Brings `app`'s window to the front: the screen, the app's process and
    /// where its window is.
    fn front(&self, app: &str, title: Option<&str>) -> Result<(Screen, u32, Rect), Tell> {
        let screen = Screen::connect().map_err(|message| Tell::Failed { message })?;
        let mut last = None;
        let mut pids = self.pids(app)?;
        // (Two programs of one name are one app here: the one whose window
        // it is comes first, and else the one highest up.)
        pids.sort_by_key(|&pid| screen.height_of(pid, title));
        for pid in pids {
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
                let parts = capture
                    .nodes
                    .iter()
                    .filter(|node| node.parent == Some(top.index))
                    .filter_map(|node| Address::of(node.data()));
                return Ok(Found {
                    element: node.element.clone(),
                    window: Window {
                        title: window.name.clone(),
                        address: Address::of(window),
                        parts: parts.collect(),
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
                !self.owned(running) && self.identify(running).is_some_and(|(name, _)| name == app)
            })
            .collect();
        if running.is_empty() {
            return Err(refused(Refusal::NotRunning));
        }
        if self.hidden
            && let Some(refusal) = running.iter().find_map(|app| terminal(app.pid))
        {
            return Err(refused(refusal));
        }
        Ok(running)
    }

    /// Whether `app` is one of Harlo's own processes.
    fn owned(&self, app: &App) -> bool {
        app.pid.is_some_and(|pid| self.owners.contains(&pid))
    }
}

/// What sort of app one called `name` that runs as `programs` is on a hidden
/// desktop.
fn hidden_kind(name: &str, programs: &[String]) -> AppKind {
    if rules::is_terminal(name, programs) {
        AppKind::Terminal
    } else {
        AppKind::Ordinary
    }
}

/// The apps with windows on a hidden desktop that aren't among `read`: they
/// show no controls, or none yet.
fn unread(read: &[AppInfo]) -> Result<Vec<AppInfo>, String> {
    let screen = Screen::connect()?;
    screen.fit_windows()?;
    let mut found: Vec<AppInfo> = Vec::new();
    for (pid, title) in screen.windows() {
        if pid.is_some() && read.iter().any(|app| app.pid == pid) {
            continue;
        }
        if let Some(app) = found.iter_mut().find(|app| pid.is_some() && app.pid == pid) {
            app.windows.push(title);
            continue;
        }
        let programs = pid.map(rules::programs).unwrap_or_default();
        let name = programs.first().cloned().unwrap_or_else(|| title.clone());
        found.push(AppInfo {
            kind: hidden_kind(&name, &programs),
            name,
            pid,
            windows: vec![title],
            readable: false,
        });
    }
    Ok(found)
}

/// Why nothing is done to the app of process `pid` on a hidden desktop, if
/// nothing is: it is a terminal.
fn terminal(pid: Option<u32>) -> Option<Refusal> {
    let programs = pid.map(rules::programs).unwrap_or_default();
    rules::is_terminal("", &programs).then_some(Refusal::Terminal)
}

/// A picture of the whole screen.
fn whole() -> Tell {
    let place = Screen::connect().and_then(|screen| {
        screen
            .whole()
            .ok_or_else(|| "The X server has no screen.".to_owned())
    });
    place
        .and_then(screen::picture)
        .unwrap_or_else(|message| Tell::Failed { message })
}

/// A real click at `point`, on the window there.
fn point(point: Point) -> Tell {
    let clicked = Screen::connect().and_then(|screen| {
        if let Some(refusal) = terminal(screen.raise_at(point)?) {
            return Ok(refused(refusal));
        }
        xa11y::input_sim()
            .and_then(|input| input.mouse().click(point))
            .map_err(|error| error.to_string())?;
        Ok(Tell::Done)
    });
    settled(clicked)
}

/// Real key presses into the window that has the keyboard.
fn press(keys: &str) -> Tell {
    typed(|input| {
        for combo in &screen::combos(keys)? {
            strike(&input.keyboard(), combo).map_err(|error| error.to_string())?;
        }
        Ok(())
    })
}

/// `text` typed into the window that has the keyboard.
fn write(text: &str) -> Tell {
    typed(|input| {
        input
            .keyboard()
            .type_text(text)
            .map_err(|error| error.to_string())
    })
}

/// What `f` types into the window that has the keyboard, unless that is a
/// terminal or there is none.
fn typed(f: impl FnOnce(&xa11y::InputSim) -> Result<(), String>) -> Tell {
    let done = Screen::connect().and_then(|screen| {
        let Some(pid) = screen.typing_into() else {
            return Err("No window has the keyboard: click in one first.".to_owned());
        };
        if let Some(refusal) = terminal(Some(pid)) {
            return Ok(refused(refusal));
        }
        let input = xa11y::input_sim().map_err(|error| error.to_string())?;
        f(&input)?;
        Ok(Tell::Done)
    });
    settled(done)
}

/// The reply `done` is, once the app had time to take it in.
fn settled(done: Result<Tell, String>) -> Tell {
    match done {
        Ok(tell) => {
            thread::sleep(SETTLE);
            tell
        }
        Err(message) => Tell::Failed { message },
    }
}

/// Presses `combo` once.
fn strike(keyboard: &xa11y::Keyboard<'_>, combo: &Combo) -> xa11y::Result<()> {
    if combo.held.is_empty() {
        keyboard.press(combo.key.clone())
    } else {
        keyboard.chord(combo.key.clone(), &combo.held)
    }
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
/// can act on and pinning them in `pins`. Password fields are among those
/// when it may `fill_secrets`; what is in them never shows.
fn gather(capture: &Capture, fill_secrets: bool, controls: &mut Vec<Control>, pins: &mut Vec<Pin>) {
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
        let acts = (!secret || fill_secrets)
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

/// The reply when an app doesn't tell where a control is.
fn unplaced() -> Tell {
    Tell::Failed {
        message: "The app doesn't say where that control is: use act instead.".to_owned(),
    }
}

/// `end` as what `from` is dragged onto: another control of its window.
fn together(from: &Found, end: Found) -> Result<Found, Tell> {
    let same = |a: &Option<Address>, b: &Option<Address>| a.is_some() && a == b;
    let message = if !same(&from.window.address, &end.window.address) {
        "Both have to be in the same window, so nothing was dragged."
    } else if same(
        &Address::of(from.element.data()),
        &Address::of(end.element.data()),
    ) {
        "That would drag it onto itself, so nothing was done."
    } else {
        return Ok(end);
    };
    Err(Tell::Failed {
        message: message.to_owned(),
    })
}

/// The apps that tell of their controls.
///
/// # Errors
///
/// When the accessibility service can't be asked.
pub(crate) fn listed() -> xa11y::Result<Vec<App>> {
    for _ in 1..LISTINGS {
        match App::list() {
            Err(xa11y::Error::ElementStale { .. }) => std::thread::sleep(LIST_AGAIN),
            done => return done,
        }
    }
    App::list()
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
        assert!(screen::contains(place, Point::new(640, 282)));
        assert!(!screen::contains(place, Point::new(1200, 282)));
    }
}
