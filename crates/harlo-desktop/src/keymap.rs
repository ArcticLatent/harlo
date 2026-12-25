//! The keyboard layout keys are pressed through on Wayland: which key, with
//! what held, makes a character.

// Rust guideline compliant 2026-10-09

use xa11y::Key;
use xkbcommon::xkb::{self, keysyms};

/// How far xkb's key codes are from the ones the kernel and Wayland use.
const OFFSET: u32 = 8;

/// The most ways to reach one symbol of a key that are looked at.
const WAYS: usize = 16;

/// The modifier that reaches a key's third symbol.
const LEVEL_THREE: &str = "Mod5";

/// A key to press: its code, and what must be held for the symbol meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stroke {
    pub(crate) code: u32,
    /// The modifiers, as the layout numbers them.
    pub(crate) held: u32,
    /// Which of the keymap's layouts it is on.
    pub(crate) layout: u32,
}

/// A keyboard's layouts.
pub(crate) struct Keymap {
    text: String,
    keymap: xkb::Keymap,
}

impl Keymap {
    /// The keymap `text` describes, or the system's own without one.
    pub(crate) fn new(text: Option<String>) -> Result<Self, String> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        let format = xkb::KEYMAP_FORMAT_TEXT_V1;
        let keymap = match text {
            Some(text) => xkb::Keymap::new_from_string(&context, text, format, flags),
            None => xkb::Keymap::new_from_names(&context, "", "", "", "", None, flags),
        }
        .ok_or("Harlo couldn't read the keyboard's layout.")?;
        let text = keymap.get_as_string(format);
        Ok(Self { text, keymap })
    }

    /// The keymap of the layouts `names`, such as `us,ru`.
    #[cfg(test)]
    pub(crate) fn named(names: &str) -> Self {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        let keymap = xkb::Keymap::new_from_names(&context, "", "", names, "", None, flags)
            .expect("the layouts are installed");
        Self::new(Some(keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1))).expect("a keymap")
    }

    /// The keymap as the compositor takes it.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// How `key` is pressed, if the keyboard has it.
    ///
    /// The first layout that has it is used, whichever one is in use now: a
    /// letter is typed as that letter on a keyboard set to another script.
    pub(crate) fn stroke(&self, key: &Key) -> Option<Stroke> {
        let wanted = symbol(key)?;
        (0..self.keymap.num_layouts()).find_map(|layout| self.on_layout(wanted, layout))
    }

    /// How `key` is pressed on `layout`, if that has it.
    pub(crate) fn stroke_on(&self, key: &Key, layout: u32) -> Option<Stroke> {
        self.on_layout(symbol(key)?, layout)
    }

    /// The keys to hold down on `layout` for the modifiers `held`, each with
    /// its own; `None` when a key is missing for one.
    pub(crate) fn holders(&self, held: u32, layout: u32) -> Option<Vec<(Stroke, u32)>> {
        let mut left = held;
        let mut keys = Vec::new();
        for (name, symbol) in [
            (xkb::MOD_NAME_SHIFT, keysyms::KEY_Shift_L),
            // What AltGr is, wherever a layout puts it.
            (LEVEL_THREE, keysyms::KEY_ISO_Level3_Shift),
        ] {
            let bit = self.modifier(name);
            if left & bit != 0 {
                keys.push((self.on_layout(symbol.into(), layout)?, bit));
                left &= !bit;
            }
        }
        (left == 0).then_some(keys)
    }

    /// How the symbol `wanted` is pressed on `layout`, the way that holds
    /// the least first.
    fn on_layout(&self, wanted: xkb::Keysym, layout: u32) -> Option<Stroke> {
        let first = self.keymap.min_keycode().raw().max(OFFSET);
        let last = self.keymap.max_keycode().raw();
        let mut found: Option<Stroke> = None;
        for raw in first..=last {
            let code = xkb::Keycode::new(raw);
            // A key with fewer layouts than the keyboard, as Shift and Enter
            // have, starts over with its first.
            let Some(own) = layout.checked_rem(self.keymap.num_layouts_for_key(code)) else {
                continue;
            };
            for level in 0..self.keymap.num_levels_for_key(code, own) {
                if self.keymap.key_get_syms_by_level(code, own, level) != [wanted] {
                    continue;
                }
                let Some(held) = self.held_for(code, own, level) else {
                    continue;
                };
                if found.is_none_or(|best| held.count_ones() < best.held.count_ones()) {
                    found = Some(Stroke {
                        code: raw - OFFSET,
                        held,
                        layout,
                    });
                }
            }
        }
        found
    }

    /// What must be held for `level` of a key: never a lock, which would
    /// stay on.
    fn held_for(&self, code: xkb::Keycode, layout: u32, level: u32) -> Option<u32> {
        let locks = self.modifier(xkb::MOD_NAME_CAPS) | self.modifier(xkb::MOD_NAME_NUM);
        let mut ways = [0; WAYS];
        let count = self
            .keymap
            .key_get_mods_for_level(code, layout, level, &mut ways);
        ways.into_iter()
            .take(count)
            .filter(|held| held & locks == 0)
            .min_by_key(|held| held.count_ones())
    }

    /// The bit of the modifier `name`, or none when the keymap lacks it.
    fn modifier(&self, name: &str) -> u32 {
        1_u32
            .checked_shl(self.keymap.mod_get_index(name))
            .unwrap_or(0)
    }

    /// The bit that `key`, held, sets.
    pub(crate) fn holding(&self, key: &Key) -> u32 {
        match key {
            Key::Shift => self.modifier(xkb::MOD_NAME_SHIFT),
            Key::Ctrl => self.modifier(xkb::MOD_NAME_CTRL),
            Key::Alt => self.modifier(xkb::MOD_NAME_ALT),
            Key::Meta => self.modifier(xkb::MOD_NAME_LOGO),
            _ => 0,
        }
    }
}

/// The symbol `key` stands for.
fn symbol(key: &Key) -> Option<xkb::Keysym> {
    let raw = match key {
        Key::Char(c) => return Some(xkb::utf32_to_keysym(u32::from(*c))),
        Key::F(number) if (1..=24).contains(number) => {
            keysyms::KEY_F1 + u32::from(*number).saturating_sub(1)
        }
        Key::Enter => keysyms::KEY_Return,
        Key::Escape => keysyms::KEY_Escape,
        Key::Backspace => keysyms::KEY_BackSpace,
        Key::Tab => keysyms::KEY_Tab,
        Key::Space => keysyms::KEY_space,
        Key::Delete => keysyms::KEY_Delete,
        Key::Insert => keysyms::KEY_Insert,
        Key::ArrowUp => keysyms::KEY_Up,
        Key::ArrowDown => keysyms::KEY_Down,
        Key::ArrowLeft => keysyms::KEY_Left,
        Key::ArrowRight => keysyms::KEY_Right,
        Key::Home => keysyms::KEY_Home,
        Key::End => keysyms::KEY_End,
        Key::PageUp => keysyms::KEY_Page_Up,
        Key::PageDown => keysyms::KEY_Page_Down,
        Key::Shift => keysyms::KEY_Shift_L,
        Key::Ctrl => keysyms::KEY_Control_L,
        Key::Alt => keysyms::KEY_Alt_L,
        Key::Meta => keysyms::KEY_Super_L,
        Key::F(_) => return None,
    };
    Some(xkb::Keysym::new(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The kernel's codes of the keys a US keyboard has there.
    const Q: u32 = 16;
    const A: u32 = 30;
    const SLASH: u32 = 53;

    #[test]
    fn a_letter_is_the_key_that_makes_it_on_the_layout() {
        let on = |names, c| {
            Keymap::named(names)
                .stroke(&Key::Char(c))
                .expect("a stroke")
        };
        assert_eq!((on("us", 'a').code, on("us", 'a').held), (A, 0));
        assert_eq!(on("fr", 'a').code, Q);
        // With another script in use, letters come from the layout that has them.
        let latin = on("ru,us", 'a');
        assert_eq!((latin.code, latin.layout), (A, 1));
    }

    #[test]
    fn what_a_symbol_needs_held_is_held() {
        let us = Keymap::named("us");
        let question = us.stroke(&Key::Char('?')).expect("a stroke");
        assert_eq!(question.code, SLASH);
        assert_eq!(question.held, us.holding(&Key::Shift));
        // On a German keyboard an at sign takes AltGr, which is no Shift.
        let german = Keymap::named("de");
        let at = german.stroke(&Key::Char('@')).expect("a stroke");
        assert_eq!(at.code, Q);
        assert!(at.held != 0 && at.held != german.holding(&Key::Shift));
    }

    #[test]
    fn a_second_layout_has_the_keys_all_layouts_share() {
        let both = Keymap::named("us,de");
        let at = both.stroke_on(&Key::Char('@'), 1).expect("AltGr and Q");
        assert_eq!(both.holders(at.held, 1).map(|keys| keys.len()), Some(1));
        let upper = both.stroke_on(&Key::Char('B'), 1).expect("Shift and B");
        assert_eq!(both.holders(upper.held, 1).map(|keys| keys.len()), Some(1));
        both.stroke_on(&Key::Enter, 1).expect("Enter");
    }

    #[test]
    fn every_key_that_can_be_asked_for_is_on_a_plain_keyboard() {
        let us = Keymap::named("us");
        for key in [
            Key::Enter,
            Key::Escape,
            Key::Backspace,
            Key::Tab,
            Key::Space,
            Key::Delete,
            Key::Insert,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Shift,
            Key::Ctrl,
            Key::Alt,
            Key::Meta,
        ] {
            let stroke = us.stroke(&key);
            assert!(stroke.is_some_and(|stroke| stroke.held == 0), "{key:?}");
        }
        for number in 1..=12 {
            assert!(us.stroke(&Key::F(number)).is_some(), "f{number}");
        }
        for c in ' '..='~' {
            assert!(us.stroke(&Key::Char(c)).is_some(), "{c:?}");
        }
    }
}
