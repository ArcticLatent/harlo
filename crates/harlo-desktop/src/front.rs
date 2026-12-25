//! An app's window brought to the front of a Wayland desktop, and clicks
//! aimed into it.
//!
//! Nothing is pressed until the compositor says the window has the
//! keyboard and nothing is drawn over the spot, asked again right before
//! the press.

// Rust guideline compliant 2026-10-09

use std::thread;
use std::time::{Duration, Instant};

use harlo_desktop_wire::{Refusal, Tell};
use xa11y::{Point, Rect};

use crate::extents::{self, Address};
use crate::umbriel::{Umbriel, Window};
use crate::wayland::{Unseen, Wayland};

/// How long the compositor has to bring a window to the front.
const RAISE: Duration = Duration::from_secs(1);

/// How often it is asked meanwhile whether it did.
const LOOK: Duration = Duration::from_millis(30);

/// How long a window takes to slide to where it was put, at most. The
/// compositor tells where it is going, not where it is, so a click before
/// that would land beside what it was meant for, maybe in another app.
const SLIDE: Duration = Duration::from_millis(500);

/// How often a window is given that long, when it keeps being put elsewhere.
const SLIDES: usize = 4;

/// A window in front, with the keyboard.
pub(crate) struct Front {
    umbriel: Umbriel,
    window: Window,
}

/// A control to click on, and the window accessibility says it is in.
pub(crate) struct Target<'a> {
    pub(crate) control: &'a Address,
    pub(crate) window: &'a Address,
    /// What is directly in that window.
    pub(crate) parts: &'a [Address],
}

impl Front {
    /// Brings a window of one of the processes `pids` to the front with the
    /// keyboard: the one titled `title`, else the one most in front.
    pub(crate) fn bring(umbriel: Umbriel, pids: &[u32], title: Option<&str>) -> Result<Self, Tell> {
        let windows = umbriel.windows().map_err(failed)?;
        let window = choose(&windows, pids, title)?;
        let id = window.id.clone();
        umbriel.focus(&id).map_err(failed)?;
        let asked = Instant::now();
        loop {
            let windows = umbriel.windows().map_err(failed)?;
            // A dialog of the window's takes the keyboard in its place, which
            // will do for keys but not for a control in the window.
            let front = windows.into_iter().find(|window| {
                window.active
                    && (window.id == id
                        || (title.is_none() && pids.iter().any(|&pid| window.is_of(pid))))
            });
            if let Some(window) = front {
                return Ok(Self { umbriel, window });
            }
            if asked.elapsed() > RAISE {
                return Err(Tell::Refused {
                    refusal: Refusal::Covered,
                });
            }
            thread::sleep(LOOK);
        }
    }

    /// Whether a window of the app still has the keyboard.
    pub(crate) fn has_keyboard(&self, pids: &[u32]) -> bool {
        self.umbriel.windows().is_ok_and(|windows| {
            windows
                .iter()
                .any(|window| window.active && pids.iter().any(|&pid| window.is_of(pid)))
        })
    }

    /// A real click on `target`, a control of this window.
    pub(crate) fn click(&self, target: &Target<'_>) -> Result<(), Tell> {
        let covered = || Tell::Refused {
            refusal: Refusal::Covered,
        };
        let place = self.settled()?.ok_or_else(covered)?;
        // (Asked after the window settled, as it may have been laid out anew.)
        let point = aim(target, place, self.window.stretched()).map_err(failed)?;
        let desk = self.umbriel.desk().map_err(failed)?;
        let span = desk
            .span_at(point)
            .filter(|_| crate::screen::contains(place, point))
            .ok_or_else(|| failed(UNPLACED.to_owned()))?;
        // Asked once more when the pointer is there: something may have come
        // up over the spot, or the window moved, since.
        let clear = || {
            self.umbriel.desk().is_ok_and(|desk| {
                self.now(&desk.windows)
                    .is_some_and(|(window, now)| now == place && !desk.covered(window, point))
            })
        };
        if !clear() {
            return Err(covered());
        }
        let clicked = Wayland::connect()
            .and_then(|mut wayland| wayland.click(point, span, clear))
            .map_err(failed)?;
        if clicked { Ok(()) } else { Err(covered()) }
    }

    /// Where this window is, once it has stayed there long enough not to be
    /// on its way; `None` when it no longer has the keyboard, or is never
    /// left in place.
    fn settled(&self) -> Result<Option<Rect>, Tell> {
        let mut last = None;
        for _ in 0..SLIDES {
            let windows = self.umbriel.windows().map_err(failed)?;
            let Some((_, place)) = self.now(&windows) else {
                return Ok(None);
            };
            if last == Some(place) {
                return Ok(last);
            }
            last = Some(place);
            thread::sleep(SLIDE);
        }
        Ok(None)
    }

    /// This window among `windows`, and its place, while it has the
    /// keyboard.
    fn now<'a>(&self, windows: &'a [Window]) -> Option<(&'a Window, Rect)> {
        let window = windows
            .iter()
            .find(|window| window.id == self.window.id && window.active && window.visible)?;
        Some((window, window.place()?))
    }
}

/// A picture of a window of one of the processes `pids`: the one most in
/// front. It stays where it is.
pub(crate) fn picture(umbriel: Umbriel, pids: &[u32]) -> Result<xa11y::Screenshot, Tell> {
    let desk = umbriel.desk().map_err(failed)?;
    let id = if desk.awake() {
        choose(&desk.windows, pids, None)?.id.clone()
    } else {
        // The screen may be locked, and then what is behind the lock isn't
        // for anyone to see. A window that comes to the front says it isn't.
        Front::bring(umbriel, pids, None)?.window.id
    };
    let taken = Wayland::connect()
        .map_err(Unseen::Failed)
        .and_then(|mut wayland| wayland.picture(&id));
    taken.map_err(|unseen| {
        failed(match unseen {
            Unseen::Withheld => "The person's desktop keeps that window out of pictures. Use read \
                                 instead."
                .to_owned(),
            Unseen::Failed(message) => message,
        })
    })
}

/// What is said when a control's place can't be told.
const UNPLACED: &str = "Harlo couldn't tell where that control is on the screen, so nothing was \
                        clicked. Use act instead.";

/// Where on the desktop to click on `target`, in a window shown at `place`.
fn aim(target: &Target<'_>, place: Rect, stretched: bool) -> Result<Point, String> {
    let mut asked = vec![target.control.clone(), target.window.clone()];
    asked.extend_from_slice(target.parts);
    let places = extents::in_window(&asked)?;
    let (Some(Some(control)), Some(Some(window))) = (places.first(), places.get(1)) else {
        return Err(UNPLACED.to_owned());
    };
    let parts: Vec<Rect> = places.iter().skip(2).copied().flatten().collect();
    extents::middle(*control, *window, &parts, place, stretched).ok_or_else(|| UNPLACED.to_owned())
}

/// The window of one of the processes `pids` most in front: the one titled
/// `title`, when that is given.
fn choose<'a>(
    windows: &'a [Window],
    pids: &[u32],
    title: Option<&str>,
) -> Result<&'a Window, Tell> {
    let mut own: Vec<&Window> = windows
        .iter()
        .filter(|window| pids.iter().any(|&pid| window.is_of(pid)))
        .collect();
    own.sort_by_key(|window| (!window.active, !window.visible));
    let Some(title) = title else {
        return own.first().copied().ok_or_else(windowless);
    };
    match own.as_slice() {
        [] => Err(windowless()),
        [only] => Ok(only),
        several => {
            let mut titled = several.iter().filter(|window| window.title == title);
            match (titled.next(), titled.next()) {
                (Some(window), None) => Ok(window),
                _ => Err(failed(
                    "Harlo couldn't tell which of the app's windows that control is in, so \
                     nothing was clicked. Use act instead."
                        .to_owned(),
                )),
            }
        }
    }
}

/// The reply when the compositor lists no window of the app's.
fn windowless() -> Tell {
    failed("The app has no window the desktop tells Harlo of. Use read and act instead.".to_owned())
}

/// The reply that says `message`.
fn failed(message: String) -> Tell {
    Tell::Failed { message }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn window(id: &str, pid: i64, title: &str, active: bool, visible: bool) -> Window {
        serde_json::from_value(json!({
            "id": id, "pid": pid, "title": title, "active": active, "visible": visible,
            "x": 0, "y": 0, "w": 10, "h": 10,
        }))
        .expect("a window")
    }

    #[test]
    fn the_window_most_in_front_is_chosen() {
        let windows = [
            window("other", 9, "Notes", true, true),
            window("hidden", 7, "One", false, false),
            window("shown", 7, "Two", false, true),
        ];
        let id = |pids: &[u32], title| {
            choose(&windows, pids, title)
                .ok()
                .map(|window| window.id.as_str())
        };
        assert_eq!(id(&[7], None), Some("shown"));
        assert_eq!(id(&[7], Some("One")), Some("hidden"));
        assert_eq!(id(&[8], None), None);
    }

    #[test]
    fn a_control_is_never_looked_for_in_the_wrong_window() {
        let windows = [
            window("a", 7, "Untitled", true, true),
            window("b", 7, "Untitled", false, true),
        ];
        choose(&windows, &[7], Some("Untitled")).unwrap_err();
        choose(&windows, &[7], Some("Renamed")).unwrap_err();
        // An app's only window is the one, whatever it calls itself by now.
        choose(&windows[..1], &[7], Some("Renamed")).expect("the only one");
    }
}
