//! Keys for web pages: what the window calls a key, as a browser knows it.

// Rust guideline compliant 2026-10-09

use crate::term::Key;

/// A key as a web page gets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageKey {
    /// Its number, as Windows numbers the keys, which browsers go by.
    pub code: i32,
    /// What it writes, if anything.
    pub writes: Option<char>,
}

/// The key whose text Slint reports as `text`; `None` for one that pages
/// don't get, such as Shift alone, and for a text of several characters.
#[must_use]
pub fn page_key(text: &str) -> Option<PageKey> {
    let silent = |code| PageKey { code, writes: None };
    Some(match Key::from_text(text)? {
        Key::Text(text) => {
            let mut chars = text.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            PageKey {
                code: code(c),
                writes: Some(c),
            }
        }
        Key::Enter => PageKey {
            code: 0x0D,
            writes: Some('\r'),
        },
        Key::Backspace => silent(0x08),
        Key::Tab => silent(0x09),
        Key::Escape => silent(0x1B),
        Key::PageUp => silent(0x21),
        Key::PageDown => silent(0x22),
        Key::End => silent(0x23),
        Key::Home => silent(0x24),
        Key::Left => silent(0x25),
        Key::Up => silent(0x26),
        Key::Right => silent(0x27),
        Key::Down => silent(0x28),
        Key::Insert => silent(0x2D),
        Key::Delete => silent(0x2E),
        Key::F(n) => silent(0x6F + i32::from(n)),
    })
}

/// The number of the key that writes `c` on a US keyboard, with or without
/// Shift; 0 for a letter it doesn't have.
fn code(c: char) -> i32 {
    let key = match c {
        'a'..='z' => c.to_ascii_uppercase(),
        'A'..='Z' | '0'..='9' | ' ' => c,
        ')' => '0',
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ';' | ':' => return 0xBA,
        '=' | '+' => return 0xBB,
        ',' | '<' => return 0xBC,
        '-' | '_' => return 0xBD,
        '.' | '>' => return 0xBE,
        '/' | '?' => return 0xBF,
        '`' | '~' => return 0xC0,
        '[' | '{' => return 0xDB,
        '\\' | '|' => return 0xDC,
        ']' | '}' => return 0xDD,
        '\'' | '"' => return 0xDE,
        _ => return 0,
    };
    i32::from(u8::try_from(key).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::{PageKey, page_key};

    #[test]
    fn keys_have_the_numbers_pages_expect() {
        let cases = [
            ("a", 65, Some('a')),
            ("A", 65, Some('A')),
            ("!", 49, Some('!')),
            (" ", 32, Some(' ')),
            ("é", 0, Some('é')),
            ("\n", 13, Some('\r')),
            ("\u{8}", 8, None),
            ("\t", 9, None),
            ("\u{19}", 9, None),
            ("\u{F702}", 37, None),
            ("\u{F704}", 112, None),
            ("\u{F70F}", 123, None),
        ];
        for (text, code, writes) in cases {
            assert_eq!(page_key(text), Some(PageKey { code, writes }), "{text:?}");
        }
        // Shift alone, and several letters at once.
        assert_eq!(page_key("\u{10}"), None);
        assert_eq!(page_key("ab"), None);
    }
}
