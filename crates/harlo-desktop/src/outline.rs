//! An app's controls written as text an agent reads: a line for each
//! control that says something, indented under the ones it sits in.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;

/// The most text of one outline: a large app's main window fits, and an
/// agent's context is spared the rest.
const MOST: usize = 48 * 1024;

/// The deepest a line is set in: past it the depth says nothing more.
const DEEPEST: usize = 12;

/// The most characters of one name or value.
const LONGEST: usize = 200;

/// One control of an app, as read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Control {
    /// The control it sits in, as an index into the same list.
    pub parent: Option<usize>,
    /// Its role, such as `button` or `text_field`.
    pub role: &'static str,
    /// Its label or title.
    pub name: Option<String>,
    /// What it holds: a field's text, a slider's position.
    pub value: Option<String>,
    /// The hint an empty field shows.
    pub placeholder: Option<String>,
    /// Whether it is a password field. Its value is never written.
    pub secret: bool,
    /// States worth saying, such as `focused` or `checked`.
    pub states: Vec<&'static str>,
    /// Its number, when an agent can act on it.
    pub number: Option<u32>,
}

impl Control {
    /// Whether the control gets a line of its own.
    fn says_something(&self) -> bool {
        self.number.is_some()
            || self.secret
            || self.role == "window"
            || self.role == "dialog"
            || filled(self.name.as_deref())
            || filled(self.value.as_deref())
    }
}

/// Writes `controls`, given parents first, as an outline. Says whether it
/// had to stop before the end.
pub(crate) fn write(controls: &[Control]) -> (String, bool) {
    let mut depths = Vec::with_capacity(controls.len());
    let mut text = String::new();
    for (at, control) in controls.iter().enumerate() {
        let depth = control
            .parent
            .and_then(|parent| {
                let above = depths.get(parent).copied()?;
                let shown = controls.get(parent).is_some_and(Control::says_something);
                Some(above + usize::from(shown))
            })
            .unwrap_or(0);
        depths.push(depth);
        if !control.says_something() || echoes(controls, control) {
            continue;
        }
        let line = line(control, depth);
        if text.len() + line.len() > MOST {
            let rest = controls
                .get(at..)
                .map_or(0, |rest| rest.iter().filter(|c| c.says_something()).count());
            let _ = writeln!(text, "… {rest} more lines not shown");
            return (text, true);
        }
        text.push_str(&line);
    }
    (text, false)
}

/// Whether `control` is only the label of the control it sits in, such as
/// a button's text, which that control's line already says.
fn echoes(controls: &[Control], control: &Control) -> bool {
    let parent = control.parent.and_then(|parent| controls.get(parent));
    control.number.is_none()
        && control.role == "static_text"
        && parent.is_some_and(|parent| {
            let said = parent.name.as_deref().map(str::trim);
            said.is_some() && control.name.as_deref().map(str::trim) == said
        })
}

/// One control's line, ending in a line break.
fn line(control: &Control, depth: usize) -> String {
    let mut line = "  ".repeat(depth.min(DEEPEST));
    if let Some(number) = control.number {
        let _ = write!(line, "[{number}] ");
    }
    line.push_str(if control.secret {
        "password_field"
    } else {
        control.role
    });
    let name = control.name.as_deref().filter(|name| filled(Some(name)));
    if let Some(name) = name {
        let _ = write!(line, " \"{}\"", clip(name));
    }
    let value = control.value.as_deref().filter(|v| filled(Some(v)));
    let hint = control.placeholder.as_deref().filter(|h| filled(Some(h)));
    match (control.secret, value, hint) {
        (true, _, _) => line.push_str(" (contents hidden)"),
        (false, Some(value), _) if Some(value) != name => {
            let _ = write!(line, " = \"{}\"", clip(value));
        }
        (false, None, Some(hint)) if Some(hint) != name => {
            let _ = write!(line, " (empty, hint \"{}\")", clip(hint));
        }
        (false, _, _) => {}
    }
    if !control.states.is_empty() {
        let _ = write!(line, " [{}]", control.states.join(", "));
    }
    line.push('\n');
    line
}

/// Whether `text` has anything but spaces and icons.
fn filled(text: Option<&str>) -> bool {
    text.is_some_and(|text| text.chars().any(|c| !c.is_whitespace() && !is_icon(c)))
}

/// Whether `c` is a picture of an icon font: such fonts use the characters
/// Unicode leaves to everyone, which say nothing without the font.
fn is_icon(c: char) -> bool {
    matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..)
}

/// `text` on one line without icons, at most [`LONGEST`] characters, quotes
/// escaped.
fn clip(text: &str) -> String {
    let flat: String = text
        .chars()
        .filter(|&c| !is_icon(c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.trim();
    let mut short: String = flat.chars().take(LONGEST).collect();
    if short.len() < flat.len() {
        short.push('…');
    }
    short.replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(parent: Option<usize>, role: &'static str, name: &str) -> Control {
        Control {
            parent,
            role,
            name: Some(name.to_owned()),
            ..Control::default()
        }
    }

    #[test]
    fn numbers_controls_and_indents_them() {
        let controls = vec![
            control(None, "window", "Probe Target"),
            Control {
                parent: Some(0),
                role: "group",
                ..Control::default()
            },
            Control {
                number: Some(1),
                placeholder: Some("Name".to_owned()),
                states: vec!["focused"],
                ..control(Some(1), "text_field", "")
            },
            Control {
                number: Some(2),
                ..control(Some(1), "button", "Press me")
            },
            control(Some(3), "static_text", "Press me"),
            Control {
                value: Some("Clicked 0 times".to_owned()),
                ..control(Some(1), "static_text", "Clicked 0 times")
            },
        ];
        let (text, cut) = write(&controls);
        assert!(!cut);
        assert_eq!(
            text,
            "window \"Probe Target\"\n  \
             [1] text_field (empty, hint \"Name\") [focused]\n  \
             [2] button \"Press me\"\n  \
             static_text \"Clicked 0 times\"\n"
        );
    }

    #[test]
    fn leaves_icons_out() {
        let button = Control {
            number: Some(1),
            ..control(None, "button", "\u{f0415} Add")
        };
        let icon = control(Some(0), "unknown", "\u{e145}");
        let (text, _) = write(&[button, icon]);
        assert_eq!(text, "[1] button \"Add\"\n");
    }

    #[test]
    fn never_writes_a_password() {
        let controls = vec![Control {
            secret: true,
            value: Some("hunter2".to_owned()),
            ..control(None, "text_field", "Password")
        }];
        let (text, _) = write(&controls);
        assert_eq!(text, "password_field \"Password\" (contents hidden)\n");
    }

    #[test]
    fn keeps_each_line_short_and_whole() {
        let long = format!("a\"b\nc{}", "x".repeat(500));
        let (text, _) = write(&[control(None, "static_text", &long)]);
        assert_eq!(text.lines().count(), 1);
        assert!(text.starts_with("static_text \"a\\\"b c"));
        assert!(text.chars().count() < 230, "{}", text.chars().count());
    }

    #[test]
    fn stops_at_its_size_and_says_so() {
        let controls: Vec<Control> = (0..2000)
            .map(|at| {
                control(
                    None,
                    "static_text",
                    &format!("line {at} {}", "y".repeat(60)),
                )
            })
            .collect();
        let (text, cut) = write(&controls);
        assert!(cut);
        assert!(text.len() <= MOST + 64);
        assert!(
            text.ends_with("more lines not shown\n"),
            "{}",
            &text[text.len() - 60..]
        );
    }
}
