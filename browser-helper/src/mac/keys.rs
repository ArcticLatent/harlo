//! Keys as a Mac knows them.
//!
//! The window numbers keys as Windows does. Chromium goes by the Mac's own
//! numbers here, and by the characters it gives the keys that write nothing.
//! It also leaves it to the system to say which keys move the caret by a
//! word or a line, which nothing does for a page without a window.

// Rust guideline compliant 2026-10-09

use cef::{BrowserHost, ImplBrowserHost as _, KeyEvent};
use harlo_browser_wire::Held;
use serde_json::json;

/// One of a page's editing commands, by Chromium's name for it.
type Command = &'static str;

/// A key: its number on Windows, its number here, the character it gives,
/// and what a page calls its place on the keyboard.
type Known = (i32, i32, u16, &'static str);

/// The keys that write nothing, or no letter.
const NAMED: &[Known] = &[
    (0x08, 51, 0x7F, "Backspace"),
    (0x09, 48, 0x09, "Tab"),
    (0x0D, 36, 0x0D, "Enter"),
    (0x1B, 53, 0x1B, "Escape"),
    (0x21, 116, 0xF72C, "PageUp"),
    (0x22, 121, 0xF72D, "PageDown"),
    (0x23, 119, 0xF72B, "End"),
    (0x24, 115, 0xF729, "Home"),
    (0x25, 123, 0xF702, "ArrowLeft"),
    (0x26, 126, 0xF700, "ArrowUp"),
    (0x27, 124, 0xF703, "ArrowRight"),
    (0x28, 125, 0xF701, "ArrowDown"),
    (0x2D, 114, 0xF727, "Insert"),
    (0x2E, 117, 0xF728, "Delete"),
];

/// The numbers of F1 to F12, from 0x70 on Windows.
const FUNCTION: [i32; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];

/// The numbers of the letters, from A.
const LETTERS: [i32; 26] = [
    0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6,
];

/// The numbers of the digits, from 0.
const DIGITS: [i32; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];

/// The numbers of the signs, by theirs on Windows.
const SIGNS: &[(i32, i32)] = &[
    (0x20, 49),
    (0xBA, 41),
    (0xBB, 24),
    (0xBC, 43),
    (0xBD, 27),
    (0xBE, 47),
    (0xBF, 44),
    (0xC0, 50),
    (0xDB, 33),
    (0xDC, 42),
    (0xDD, 30),
    (0xDE, 39),
];

/// The number of no key, for one that isn't known here: 0 is the A's.
const NONE: i32 = 0x7F;

/// The number of a key here, and the character it gives if it writes none.
fn known(code: i32) -> (i32, Option<u16>) {
    let at = |from: i32| usize::try_from(code - from).ok();
    let letter = at(0x41).and_then(|at| LETTERS.get(at));
    let digit = at(0x30).and_then(|at| DIGITS.get(at));
    let sign = SIGNS.iter().find(|(sign, _)| *sign == code);
    if let Some(&(_, number, gives, _)) = NAMED.iter().find(|key| key.0 == code) {
        (number, Some(gives))
    } else if let Some((at, number)) = at(0x70).and_then(|at| Some((at, FUNCTION.get(at)?))) {
        (*number, u16::try_from(at).ok().map(|at| 0xF704 + at))
    } else {
        let number = letter.or(digit).or(sign.map(|(_, number)| number));
        (number.copied().unwrap_or(NONE), None)
    }
}

/// Completes `event` with what Chromium reads here.
pub(crate) fn complete(event: &mut KeyEvent) {
    let (number, gives) = known(event.windows_key_code);
    event.native_key_code = number;
    if let Some(gives) = gives {
        event.character = gives;
        event.unmodified_character = gives;
    }
}

/// What a page calls the key `code`, which writes `writes`: what it does,
/// and its place on the keyboard.
fn names(code: i32, writes: Option<char>) -> (String, String) {
    if let Some((.., name)) = NAMED.iter().find(|key| key.0 == code) {
        return ((*name).to_owned(), (*name).to_owned());
    }
    let place = u8::try_from(code)
        .ok()
        .filter(u8::is_ascii_uppercase)
        .map(|letter| format!("Key{}", char::from(letter)))
        .unwrap_or_default();
    (writes.map(String::from).unwrap_or_default(), place)
}

/// What the key `code` does to a text with what's `held`, as everywhere on a
/// Mac; `None` for one that does nothing of the kind, or that Chromium
/// knows itself.
pub(crate) fn command(code: i32, held: Held) -> Option<Command> {
    /// The command, and the one that selects on the way.
    type Move = (Command, Command);
    let only = |which: bool| {
        which
            && [held.control, held.alt, held.meta]
                .iter()
                .filter(|on| **on)
                .count()
                == 1
    };
    let moves = |(plain, selects): Move| Some(if held.shift { selects } else { plain });
    let plain = |command| (!held.shift).then_some(command);
    if only(held.control) {
        return match code {
            0x25 => moves((
                "moveToLeftEndOfLine",
                "moveToLeftEndOfLineAndModifySelection",
            )),
            0x27 => moves((
                "moveToRightEndOfLine",
                "moveToRightEndOfLineAndModifySelection",
            )),
            0x26 => moves((
                "moveToBeginningOfDocument",
                "moveToBeginningOfDocumentAndModifySelection",
            )),
            0x28 => moves((
                "moveToEndOfDocument",
                "moveToEndOfDocumentAndModifySelection",
            )),
            0x08 => plain("deleteToBeginningOfLine"),
            // A, C, X and Z.
            0x41 => plain("selectAll"),
            0x43 => plain("copy"),
            0x58 => plain("cut"),
            0x5A => moves(("undo", "redo")),
            _ => None,
        };
    }
    if only(held.alt) {
        return match code {
            0x25 => moves(("moveWordLeft", "moveWordLeftAndModifySelection")),
            0x27 => moves(("moveWordRight", "moveWordRightAndModifySelection")),
            0x26 => moves((
                "moveToBeginningOfParagraph",
                "moveParagraphBackwardAndModifySelection",
            )),
            0x28 => moves((
                "moveToEndOfParagraph",
                "moveParagraphForwardAndModifySelection",
            )),
            0x08 => plain("deleteWordBackward"),
            0x2E => plain("deleteWordForward"),
            _ => None,
        };
    }
    if only(held.meta) {
        // The keys of old that a Mac has kept for every text.
        return match u8::try_from(code).ok()? {
            b'A' => moves((
                "moveToBeginningOfParagraph",
                "moveToBeginningOfParagraphAndModifySelection",
            )),
            b'E' => moves((
                "moveToEndOfParagraph",
                "moveToEndOfParagraphAndModifySelection",
            )),
            b'B' => moves(("moveBackward", "moveBackwardAndModifySelection")),
            b'F' => moves(("moveForward", "moveForwardAndModifySelection")),
            b'N' => moves(("moveDown", "moveDownAndModifySelection")),
            b'P' => moves(("moveUp", "moveUpAndModifySelection")),
            b'D' => plain("deleteForward"),
            b'H' => plain("deleteBackward"),
            b'K' => plain("deleteToEndOfParagraph"),
            b'T' => plain("transpose"),
            _ => None,
        };
    }
    None
}

/// Presses the key `code`, which writes `writes`, in the page of `host`, with
/// the `command` it stands for: the page gets the key first, and the command
/// is done unless it wants to handle the key itself.
///
/// `number` is that of the browser's next step.
pub(crate) fn send(
    host: &BrowserHost,
    number: i32,
    command: Command,
    (code, writes): (i32, Option<char>),
    held: Held,
) {
    let (key, place) = names(code, writes);
    let modifiers = [
        (held.alt, 1),
        (held.meta, 2),
        (held.control, 4),
        (held.shift, 8),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .fold(0, |all, (_, flag)| all | flag);
    let message = json!({
        "id": number,
        "method": "Input.dispatchKeyEvent",
        "params": {
            "type": "rawKeyDown",
            "modifiers": modifiers,
            "key": key,
            "code": place,
            "windowsVirtualKeyCode": code,
            "nativeVirtualKeyCode": known(code).0,
            "commands": [command],
        },
    });
    host.send_dev_tools_message(Some(message.to_string().as_bytes()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_macs_numbers_and_characters() {
        let completed = |code| {
            let mut event = KeyEvent {
                windows_key_code: code,
                character: 1,
                ..KeyEvent::default()
            };
            complete(&mut event);
            (event.native_key_code, event.character)
        };
        assert_eq!(completed(0x41), (0, 1));
        assert_eq!(completed(0x5A), (6, 1));
        assert_eq!(completed(0x31), (18, 1));
        assert_eq!(completed(0xBF), (44, 1));
        assert_eq!(completed(0x25), (123, 0xF702));
        assert_eq!(completed(0x74), (96, 0xF708));
        assert_eq!(completed(0), (NONE, 1));
    }

    #[test]
    fn a_mac_moves_by_words_and_lines_in_its_own_way() {
        let held = Held::default();
        let alt = Held { alt: true, ..held };
        let command_key = Held {
            control: true,
            ..held
        };
        assert_eq!(command(0x25, held), None);
        assert_eq!(command(0x25, alt), Some("moveWordLeft"));
        assert_eq!(command(0x27, command_key), Some("moveToRightEndOfLine"));
        let shift = Held {
            shift: true,
            ..command_key
        };
        assert_eq!(command(0x5A, command_key), Some("undo"));
        assert_eq!(command(0x5A, shift), Some("redo"));
        let both = Held {
            alt: true,
            ..command_key
        };
        assert_eq!(command(0x41, both), None);
    }
}
