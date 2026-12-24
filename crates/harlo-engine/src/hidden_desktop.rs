//! The hidden desktop: a screen nobody sees, on which an agent opens the
//! app it works on and tries it, away from the person's own desktop.
//!
//! The engine knows the tool and what a call of it asks for; the host has
//! the desktop ([`HiddenDesktop`]). Opening an app runs a command, so it is
//! decided by the rules for commands and held to the sandbox as the shell
//! tool's are.

// Rust guideline compliant 2026-10-09

use futures_util::future::BoxFuture;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use crate::sandbox::Confined;
use crate::tools::Output;

/// The tool's name.
pub const TOOL: &str = "hidden_desktop";

/// The longest text filled in or typed at once, in bytes: a form's field,
/// not a file.
const LONGEST: usize = 20_000;

/// What a call of the tool asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// The app it is about, when it names one.
    pub app: Option<String>,
    /// What to do.
    pub act: Act,
}

/// Something done on the hidden desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Run a command there and wait for its window.
    Open {
        /// The command.
        command: String,
    },
    /// Read an app's windows as text.
    Read,
    /// Click.
    Click(Spot),
    /// Put text in a field, or type it where the keyboard is.
    Fill {
        /// The field's number; none types.
        control: Option<u32>,
        /// The text.
        text: String,
    },
    /// Press keys.
    Keys {
        /// The keys, such as `ctrl+s enter`.
        keys: String,
    },
    /// Turn the mouse wheel.
    Scroll {
        /// Where; `None` is the middle of the app's window.
        at: Option<Spot>,
        /// Whether towards the start, else towards the end.
        up: bool,
    },
    /// Take a picture of the screen.
    Picture,
    /// End the apps and the desktop.
    Close,
}

/// Where to click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// On the control with this number.
    Control(u32),
    /// At this point of the screen.
    Point {
        /// How far from the left, in pixels.
        x: i32,
        /// How far from the top, in pixels.
        y: i32,
    },
}

impl Act {
    /// The action's name, as a call gives it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Open { .. } => "open",
            Self::Read => "read",
            Self::Click(_) => "click",
            Self::Fill { .. } => "fill",
            Self::Keys { .. } => "keys",
            Self::Scroll { .. } => "scroll",
            Self::Picture => "picture",
            Self::Close => "close",
        }
    }
}

/// A session's hidden desktop, which the host opens when it is first used.
pub trait HiddenDesktop: Send + Sync + std::fmt::Debug {
    /// Does what `call` asks. An app it opens runs in the sandbox when it is
    /// `confined`; waiting ends when `stop` is cancelled.
    ///
    /// # Errors
    ///
    /// With a message for the model when it can't be done.
    fn run<'a>(
        &'a self,
        call: Call,
        confined: Option<Confined>,
        stop: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<Output, String>>;
}

/// The tool's definition, as a model is told about it.
#[must_use]
pub fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": "A desktop of your own, hidden from the person, to open and try apps with \
            windows. open runs `command` there and waits for its window. Apps come back as text; \
            things to act on have a number, as in button \"Save\" [12], for click and fill. \
            picture shows the screen.",
        "parameters": { "type": "object", "properties": {
            "action": { "type": "string", "enum": ["open", "read", "click", "fill", "keys", "scroll", "picture", "close"] },
            "command": { "type": "string" },
            "ref": { "type": "integer", "description": "The number in [ ]" },
            "x": { "type": "integer", "description": "With y, where to click in the picture instead" },
            "y": { "type": "integer" },
            "text": { "type": "string", "description": "What to fill in; keys such as \"ctrl+s enter\"; or up, to scroll up" },
            "app": { "type": "string", "description": "Which, when several are open" }
        }, "required": ["action"] }
    })
}

/// What the call with `input` asks for.
///
/// # Errors
///
/// When something is missing or unknown, with a message for the model.
pub fn parse(input: &Map<String, Value>) -> Result<Call, String> {
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let given = |key: &str, what: &str| {
        text(key)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{key} is missing: {what}."))
    };
    // (Some write a number as text, or as the outline shows it.)
    let number = |key: &str| {
        let value = input.get(key)?;
        value
            .as_i64()
            .or_else(|| value.as_str()?.trim_matches(['[', ']', ' ']).parse().ok())
            .and_then(|number| i32::try_from(number).ok())
    };
    let control = number("ref").and_then(|number| u32::try_from(number).ok());
    let spot = match (control, number("x"), number("y")) {
        (Some(control), ..) => Some(Spot::Control(control)),
        (None, Some(x), Some(y)) => Some(Spot::Point { x, y }),
        _ => None,
    };
    let act = match text("action").unwrap_or_default() {
        "open" => Act::Open {
            command: given("command", "what to run")?,
        },
        "read" => Act::Read,
        "click" => {
            Act::Click(spot.ok_or("Say where: ref, a number in [ ], or x and y in the picture.")?)
        }
        "scroll" => Act::Scroll {
            at: spot,
            up: text("text").is_some_and(|way| way.trim().eq_ignore_ascii_case("up")),
        },
        "fill" => {
            let text = text("text").ok_or("text is missing: what to fill in.")?;
            if text.len() > LONGEST {
                return Err(format!("That's too long: at most {LONGEST} bytes at once."));
            }
            Act::Fill {
                control,
                text: text.to_owned(),
            }
        }
        "keys" => Act::Keys {
            keys: given("text", "keys such as ctrl+s or enter, with spaces between")?,
        },
        "picture" => Act::Picture,
        "close" => Act::Close,
        other => {
            return Err(format!(
                "There's no action {other}. One of: open, read, click, fill, keys, scroll, picture, close."
            ));
        }
    };
    Ok(Call {
        app: text("app")
            .map(str::trim)
            .filter(|app| !app.is_empty())
            .map(str::to_owned),
        act,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The call `input`, a JSON object, asks for.
    fn asked(input: Value) -> Result<Act, String> {
        let Value::Object(input) = input else {
            panic!("a call's input is an object");
        };
        parse(&input).map(|call| call.act)
    }

    #[test]
    fn a_click_is_on_a_number_or_at_a_point() {
        assert_eq!(
            asked(json!({ "action": "click", "ref": "[12]" })),
            Ok(Act::Click(Spot::Control(12)))
        );
        assert_eq!(
            asked(json!({ "action": "click", "x": 40, "y": 7 })),
            Ok(Act::Click(Spot::Point { x: 40, y: 7 }))
        );
        let nowhere = asked(json!({ "action": "click", "x": 40 }));
        assert!(nowhere.is_err_and(|why| why.contains("x and y")));
    }

    #[test]
    fn the_wheel_turns_down_unless_told_up() {
        assert_eq!(
            asked(json!({ "action": "scroll" })),
            Ok(Act::Scroll {
                at: None,
                up: false
            })
        );
        assert_eq!(
            asked(json!({ "action": "scroll", "ref": 4, "text": "Up" })),
            Ok(Act::Scroll {
                at: Some(Spot::Control(4)),
                up: true
            })
        );
    }

    #[test]
    fn text_is_filled_in_a_field_or_typed_where_the_keyboard_is() {
        let fill = |control| Act::Fill {
            control,
            text: String::new(),
        };
        // (Emptying a field is filling it with nothing.)
        assert_eq!(
            asked(json!({ "action": "fill", "ref": 3, "text": "" })),
            Ok(fill(Some(3)))
        );
        assert_eq!(
            asked(json!({ "action": "fill", "text": "" })),
            Ok(fill(None))
        );
        let nothing = asked(json!({ "action": "fill", "ref": 3 }));
        assert!(nothing.is_err_and(|why| why.contains("text is missing")));
        let long = asked(json!({ "action": "fill", "text": "x".repeat(LONGEST + 1) }));
        assert!(long.is_err_and(|why| why.contains("too long")));
    }

    #[test]
    fn what_is_missing_or_unknown_is_said() {
        let missing = asked(json!({ "action": "open" }));
        assert_eq!(missing, Err("command is missing: what to run.".to_owned()));
        let unknown = asked(json!({ "action": "drag" }));
        assert!(unknown.is_err_and(|why| why.contains("no action drag")));
    }
}
