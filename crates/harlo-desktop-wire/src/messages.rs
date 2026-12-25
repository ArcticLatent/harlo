//! The messages: one JSON message a line, an [`Ask`] to the desktop helper
//! and a [`Tell`] in reply.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// A request to the desktop helper.
///
/// On a hidden desktop every app is the agent's own, so there `allowed`
/// holds nothing back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// The running apps with windows an agent could be allowed to use.
    Apps,
    /// The outline of an app's windows, numbering the controls.
    Read {
        /// The chat that asks: the numbers of an outline are its own.
        chat: String,
        /// The app's name, as [`AppInfo::name`] gives it.
        app: String,
        /// The apps this chat may use. The helper refuses any other.
        allowed: Vec<String>,
    },
    /// An action on a control numbered in the app's last outline.
    Act {
        /// The chat that asks: the numbers of an outline are its own.
        chat: String,
        /// The app's name, as [`AppInfo::name`] gives it.
        app: String,
        /// The apps this chat may use. The helper refuses any other.
        allowed: Vec<String>,
        /// The control's number in the app's last outline.
        control: u32,
        /// What to do to it.
        action: Action,
    },
    /// A picture of the app's window. X11 shows only what is in front, so
    /// it is brought there first.
    Picture {
        /// The app's name, as [`AppInfo::name`] gives it.
        app: String,
        /// The apps this chat may use. The helper refuses any other.
        allowed: Vec<String>,
    },
    /// A real click, with the pointer, on a control numbered in the app's
    /// last outline, its window brought to the front first.
    Click {
        /// The chat that asks: the numbers of an outline are its own.
        chat: String,
        /// The app's name, as [`AppInfo::name`] gives it.
        app: String,
        /// The apps this chat may use. The helper refuses any other.
        allowed: Vec<String>,
        /// The control's number in the app's last outline.
        control: u32,
        /// Which button, and how often.
        #[serde(default)]
        how: How,
    },
    /// One control dragged onto another of the same window with the
    /// pointer, the window brought to the front first. Not on a hidden
    /// desktop.
    Drag {
        /// The chat that asks: the numbers of an outline are its own.
        chat: String,
        /// The app's name, as [`AppInfo::name`] gives it.
        app: String,
        /// The apps this chat may use. The helper refuses any other.
        allowed: Vec<String>,
        /// The number of the control to drag.
        from: u32,
        /// The number of the control to drop it on.
        to: u32,
    },
    /// Real key presses into the app's window, brought to the front first.
    Keys {
        /// The chat that asks: the numbers of an outline are its own.
        chat: String,
        /// The app's name, as [`AppInfo::name`] gives it.
        app: String,
        /// The apps this chat may use. The helper refuses any other.
        allowed: Vec<String>,
        /// The keys, as combinations such as `ctrl+s` or `enter`, separated
        /// by spaces.
        keys: String,
    },
    /// A picture of the whole screen. On a hidden desktop only, as are the
    /// asks after it.
    Screen,
    /// A real click at a point of the screen, for an app that shows no
    /// controls.
    Point {
        /// How far from the left, in pixels.
        x: i32,
        /// How far from the top, in pixels.
        y: i32,
    },
    /// Real key presses into the window that has the keyboard.
    Press {
        /// The keys, as [`Ask::Keys`] takes them.
        keys: String,
    },
    /// Text typed into the window that has the keyboard.
    Write {
        /// The text.
        text: String,
    },
    /// A real turn of the mouse wheel, the app's window brought to the
    /// front first. On any desktop.
    Scroll {
        /// The chat that asks: the numbers of an outline are its own.
        #[serde(default)]
        chat: String,
        /// The app, as [`AppInfo::name`] gives it.
        app: String,
        /// The apps this chat may use. The helper refuses any other.
        #[serde(default)]
        allowed: Vec<String>,
        /// What the pointer is over.
        over: Over,
        /// Whether towards the start of what is scrolled, else its end.
        up: bool,
    },
}

/// How an [`Ask::Click`] presses the mouse.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The left button, once.
    #[default]
    Once,
    /// The left button, twice: a double click.
    Twice,
    /// The right button, once.
    Right,
}

/// What the pointer is over while the mouse wheel turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Over {
    /// The control with this number in the app's last outline.
    Control(u32),
    /// The point this far from the left and the top of the screen. On a
    /// hidden desktop only.
    Point(i32, i32),
    /// The middle of the app's window.
    Window,
}

/// What an agent can do to a control.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", content = "text", rename_all = "snake_case")]
pub enum Action {
    /// Press a button, or activate a link or menu item.
    Press,
    /// Move keyboard focus to the control.
    Focus,
    /// Replace a field's text.
    SetText(String),
    /// Switch a check box or toggle.
    Toggle,
    /// Select an item of a list, tab group or menu.
    Select,
    /// Open a tree item, combo box or disclosure.
    Expand,
    /// Close a tree item, combo box or disclosure.
    Collapse,
    /// Scroll the control's container until it shows.
    ScrollIntoView,
    /// Step a slider or spin button up.
    Increment,
    /// Step a slider or spin button down.
    Decrement,
}

/// The desktop helper's reply to an [`Ask`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Tell {
    /// The reply to [`Ask::Apps`].
    Apps {
        /// The apps, in the order the system lists them.
        apps: Vec<AppInfo>,
    },
    /// The reply to [`Ask::Read`], and to [`Ask::Act`], [`Ask::Click`],
    /// [`Ask::Drag`], [`Ask::Scroll`] and [`Ask::Keys`] once done: the app as
    /// it is now.
    Outline(Outline),
    /// The reply to [`Ask::Picture`].
    Picture {
        /// The picture, a PNG in base64.
        png: String,
        /// Its width, in pixels.
        width: u32,
        /// Its height, in pixels.
        height: u32,
    },
    /// The helper would not do it.
    Refused {
        /// Why.
        refusal: Refusal,
    },
    /// The system could not do it.
    Failed {
        /// What went wrong, in a sentence for the agent.
        message: String,
    },
    /// The reply to [`Ask::Point`], [`Ask::Press`] and [`Ask::Write`], and
    /// to [`Ask::Scroll`] on a hidden desktop.
    Done,
    /// The first thing a hidden desktop's helper says, unasked: the desktop
    /// is there.
    Opened {
        /// What a program to run on it has in its environment.
        set: BTreeMap<String, String>,
        /// What such a program must not have there.
        unset: Vec<String>,
    },
}

/// A running app with windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    /// The name the system knows the app by, and an agent asks for it by.
    pub name: String,
    /// Its process, when the system says.
    pub pid: Option<u32>,
    /// Whether it is a terminal, which the window asks about more plainly.
    pub kind: AppKind,
    /// Its windows' titles.
    pub windows: Vec<String>,
    /// Whether its controls can be read. Told of on a hidden desktop only:
    /// elsewhere, an app that shows none isn't listed.
    #[serde(default = "readable")]
    pub readable: bool,
}

/// What an [`AppInfo`] that doesn't say is.
fn readable() -> bool {
    true
}

/// What sort of app an [`AppInfo`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppKind {
    /// Any app that is neither off limits nor a terminal.
    Ordinary,
    /// A terminal: whoever uses it can run any command as the user.
    Terminal,
}

/// An app's windows as text, a line for each control.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outline {
    /// The app's name.
    pub app: String,
    /// The outline. Controls an agent can act on start with `[n]`.
    pub text: String,
    /// How many controls are numbered.
    pub controls: u32,
    /// Whether the app had more than an outline holds.
    pub cut: bool,
}

/// Why the desktop helper would not do what it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The chat has not been allowed to use the app.
    NotAllowed,
    /// The app is never used by an agent: the desktop's shell, lock screen,
    /// sign-in and password dialogs, and Harlo itself.
    OffLimits,
    /// No app of that name is running with a window.
    NotRunning,
    /// The control is a password field.
    Secret,
    /// The control has changed since the app was read.
    Stale,
    /// No control has that number in the app's last outline.
    NoSuchControl,
    /// Pictures, clicks and keys aren't available on this desktop: it is a
    /// Wayland one that doesn't say which window is where.
    NotHere,
    /// Another window covers the app's, even after it was brought to the
    /// front, or the app's window doesn't have the keyboard.
    Covered,
    /// The app is a terminal, which a hidden desktop doesn't use: commands
    /// typed there would run past the rules that commands are held to.
    Terminal,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAllowed => "This chat has not been allowed to use that app.",
            Self::OffLimits => {
                "That app is off limits: agents never use the desktop's shell, its lock \
                 screen, sign-in and password dialogs, or Harlo itself."
            }
            Self::NotRunning => "No app of that name is running with a window.",
            Self::Secret => "That is a password field: agents never read or fill in passwords.",
            Self::Stale => {
                "The app has changed since it was read, so nothing was done: read it again and \
                 use the new numbers."
            }
            Self::NoSuchControl => {
                "No control has that number in the app's last outline: read the app again."
            }
            Self::NotHere => {
                "Pictures, the mouse and keys aren't available on this desktop. Use read and \
                 act instead."
            }
            Self::Covered => {
                "The app's window couldn't be brought to the front, so nothing was done. Ask \
                 the person to bring it to the front, or use read and act."
            }
            Self::Terminal => "That is a terminal: run commands with your shell tool instead.",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_read_as_plain_json() {
        let ask = Ask::Act {
            chat: "ses_1".to_owned(),
            app: "gnome-calculator".to_owned(),
            allowed: vec!["gnome-calculator".to_owned()],
            control: 4,
            action: Action::SetText("12".to_owned()),
        };
        let line = serde_json::to_string(&ask).expect("an ask is always JSON");
        assert_eq!(
            line,
            r#"{"ask":"act","chat":"ses_1","app":"gnome-calculator","allowed":["gnome-calculator"],"control":4,"action":{"do":"set_text","text":"12"}}"#
        );
        assert_eq!(serde_json::from_str::<Ask>(&line).ok(), Some(ask));
        assert_eq!(
            serde_json::from_str::<Action>(r#"{"do":"press"}"#).ok(),
            Some(Action::Press)
        );
    }

    /// A server and a helper of two versions still understand each other.
    #[test]
    fn asks_of_an_older_version_mean_what_they_did() {
        let click = r#"{"ask":"click","chat":"c","app":"a","allowed":["a"],"control":2}"#;
        assert_eq!(
            serde_json::from_str::<Ask>(click).ok(),
            Some(Ask::Click {
                chat: "c".to_owned(),
                app: "a".to_owned(),
                allowed: vec!["a".to_owned()],
                control: 2,
                how: How::Once,
            })
        );
        let scroll = r#"{"ask":"scroll","app":"a","over":"window","up":true}"#;
        assert_eq!(
            serde_json::from_str::<Ask>(scroll).ok(),
            Some(Ask::Scroll {
                chat: String::new(),
                app: "a".to_owned(),
                allowed: Vec::new(),
                over: Over::Window,
                up: true,
            })
        );
    }

    #[test]
    fn tells_come_back_whole() {
        for tell in [
            Tell::Refused {
                refusal: Refusal::Secret,
            },
            Tell::Outline(Outline {
                app: "a".to_owned(),
                text: "[1] button \"OK\"".to_owned(),
                controls: 1,
                cut: false,
            }),
            Tell::Apps {
                apps: vec![AppInfo {
                    name: "kitty".to_owned(),
                    pid: Some(7),
                    kind: AppKind::Terminal,
                    windows: vec!["~".to_owned()],
                    readable: true,
                }],
            },
            Tell::Opened {
                set: BTreeMap::from([("DISPLAY".to_owned(), ":7".to_owned())]),
                unset: vec!["WAYLAND_DISPLAY".to_owned()],
            },
            Tell::Done,
            Tell::Picture {
                png: "iVBORw0KGgo=".to_owned(),
                width: 640,
                height: 480,
            },
            Tell::Refused {
                refusal: Refusal::NotHere,
            },
        ] {
            let line = serde_json::to_string(&tell).expect("a tell is always JSON");
            assert_eq!(serde_json::from_str::<Tell>(&line).ok(), Some(tell));
        }
    }
}
