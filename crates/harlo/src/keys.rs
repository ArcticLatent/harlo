//! Key presses as the window reports them: the key's text, which Slint gives
//! as the character typed or a private-use character for a named key, and
//! the modifiers held.

// Rust guideline compliant 2026-10-09

/// A key, as far as Harlo's shortcuts tell keys apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// A key that types this character, lowercased.
    Character(char),
    /// Tab.
    Tab,
    /// Enter.
    Enter,
    /// Escape.
    Escape,
    /// The arrow keys.
    Left,
    /// Right arrow.
    Right,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// F1, the key for help.
    F1,
    /// Any other key.
    Other,
}

/// The text Slint reports for its named keys (see `slint::platform::Key`).
mod named {
    pub const TAB: char = '\t';
    pub const BACKTAB: char = '\u{19}';
    pub const ENTER: char = '\n';
    pub const RETURN: char = '\r';
    pub const ESCAPE: char = '\u{1b}';
    pub const LEFT: char = '\u{F702}';
    pub const RIGHT: char = '\u{F703}';
    pub const UP: char = '\u{F700}';
    pub const DOWN: char = '\u{F701}';
    pub const PAGE_UP: char = '\u{F72C}';
    pub const PAGE_DOWN: char = '\u{F72D}';
    pub const F1: char = '\u{F704}';
}

/// A key press, with the modifiers held.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a key that's held or not"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress {
    /// The key.
    pub key: Key,
    /// Control (Command on macOS).
    pub command: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
    /// Whether it's a key being held down, sending itself again.
    pub repeat: bool,
}

impl KeyPress {
    /// Reads a key press from the text Slint reports and the modifiers.
    #[must_use]
    pub fn new(text: &str, command: bool, shift: bool, alt: bool) -> Self {
        let mut chars = text.chars();
        let key = match (chars.next(), chars.next()) {
            (Some(c), None) => match c {
                named::TAB | named::BACKTAB => Key::Tab,
                named::ENTER | named::RETURN => Key::Enter,
                named::ESCAPE => Key::Escape,
                named::LEFT => Key::Left,
                named::RIGHT => Key::Right,
                named::UP => Key::Up,
                named::DOWN => Key::Down,
                named::PAGE_UP => Key::PageUp,
                named::PAGE_DOWN => Key::PageDown,
                named::F1 => Key::F1,
                c if !c.is_control() => Key::Character(c.to_lowercase().next().unwrap_or(c)),
                _ => Key::Other,
            },
            _ => Key::Other,
        };
        Self {
            key,
            command,
            shift,
            alt,
            repeat: false,
        }
    }

    /// The same press, sent by a key held down when `repeat`.
    #[must_use]
    pub fn repeated(self, repeat: bool) -> Self {
        Self { repeat, ..self }
    }
}

/// `text` with its shortcuts written as this system writes them.
///
/// Shortcuts are written in the code as "Ctrl+Shift+D", alone, in lists
/// ("Ctrl+Tab, Ctrl+Page Down") or inside a sentence. On a Mac the Command
/// key does what Control does elsewhere, and keys are written with signs
/// and no plus: "⇧⌘D". Elsewhere the text is returned as it is.
#[must_use]
pub fn written(text: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(target_os = "macos") {
        on_a_mac(text).into()
    } else {
        text.into()
    }
}

/// `text` with its shortcuts as a Mac writes them.
///
/// Control becomes Command, except with Tab: Command+Tab is the system's,
/// so tabs are switched with the Control key itself there.
fn on_a_mac(text: &str) -> String {
    /// The modifiers in the order a Mac writes them, by their names here.
    const SIGNS: [(&str, &str); 4] = [
        ("Control", "\u{2303}"),
        ("Alt", "\u{2325}"),
        ("Shift", "\u{21e7}"),
        ("Ctrl", "\u{2318}"),
    ];
    text.split(' ')
        .map(|word| {
            let mut held: Vec<&str> = Vec::new();
            let mut rest = word;
            while let Some((name, after)) = rest.split_once('+')
                && matches!(name, "Ctrl" | "Shift" | "Alt")
                && !after.is_empty()
            {
                held.push(name);
                rest = after;
            }
            if held.is_empty() {
                return word.to_owned();
            }
            if rest.starts_with("Tab") {
                for name in &mut held {
                    if *name == "Ctrl" {
                        *name = "Control";
                    }
                }
            }
            let signs: String = SIGNS
                .iter()
                .filter(|(name, _)| held.contains(name))
                .map(|(_, sign)| *sign)
                .collect();
            format!("{signs}{rest}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod written_tests {
    use super::on_a_mac;

    #[test]
    fn a_mac_writes_command_with_signs_and_no_plus() {
        assert_eq!(on_a_mac("Ctrl+N"), "\u{2318}N");
        assert_eq!(on_a_mac("Ctrl+,"), "\u{2318},");
        assert_eq!(on_a_mac("Ctrl+Shift+D"), "\u{21e7}\u{2318}D");
        assert_eq!(on_a_mac("Ctrl++"), "\u{2318}+");
        assert_eq!(on_a_mac("Shift+Enter"), "\u{21e7}Enter");
        assert_eq!(on_a_mac("Esc"), "Esc");
    }

    #[test]
    fn lists_and_sentences_keep_their_other_words() {
        assert_eq!(
            on_a_mac("Ctrl+F6, Ctrl+Shift+F6"),
            "\u{2318}F6, \u{21e7}\u{2318}F6"
        );
        assert_eq!(
            on_a_mac("Quit from the tray or with Ctrl+Q."),
            "Quit from the tray or with \u{2318}Q."
        );
        assert_eq!(
            on_a_mac("Ctrl+Page Down moves on"),
            "\u{2318}Page Down moves on"
        );
    }

    #[test]
    fn tabs_are_switched_with_the_control_key_itself() {
        assert_eq!(
            on_a_mac("Ctrl+Tab, Ctrl+Page Down"),
            "\u{2303}Tab, \u{2318}Page Down"
        );
        assert_eq!(on_a_mac("Ctrl+Shift+Tab"), "\u{2303}\u{21e7}Tab");
    }
}
