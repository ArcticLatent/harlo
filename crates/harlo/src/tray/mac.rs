//! The tray icon on macOS: an item in the menu bar, with the sessions that
//! need the user or are working in its menu. It lives on the window's thread.

// Rust guideline compliant 2026-10-09

use std::fmt;
use std::rc::Rc;

use harlo_core::layout::TrayIcon;
use resvg::usvg;
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use super::{Choice, Entry, LOGO, Summary, WAITING, WORKING, describe, draw, titled};

/// The size the icon is drawn at: a menu bar's icons are 22 points tall,
/// and a dense screen shows two pixels a point. The system scales it.
const SIZE: u16 = 44;

slint::slint! {
    #[edition = "1.19"]
    // A session in the menu.
    export struct MenuEntry {
        id: string,
        title: string,
    }

    // Harlo's item in the menu bar.
    export component MenuBarItem inherits SystemTrayIcon {
        // The logo, with the dot of what sessions are doing.
        in property <image> mark;
        // What sessions are doing, in words.
        in property <string> tip;
        // The sessions that need the user, then the ones working.
        in property <[MenuEntry]> waiting;
        in property <[MenuEntry]> working;
        callback show-window();
        callback open(id: string);
        callback quit();

        icon: root.mark;
        tooltip: root.tip;

        Menu {
            if root.waiting.length > 0: MenuItem {
                title: "Needs you";
                enabled: false;
            }
            for entry in root.waiting: MenuItem {
                title: entry.title;
                activated => { root.open(entry.id); }
            }
            if root.waiting.length > 0: MenuSeparator { }
            if root.working.length > 0: MenuItem {
                title: "Working";
                enabled: false;
            }
            for entry in root.working: MenuItem {
                title: entry.title;
                activated => { root.open(entry.id); }
            }
            if root.working.length > 0: MenuSeparator { }
            MenuItem {
                title: "Show Harlo";
                activated => { root.show-window(); }
            }
            MenuItem {
                title: "Quit Harlo";
                activated => { root.quit(); }
            }
        }
    }
}

/// Harlo's item in the menu bar.
pub struct Tray {
    /// The item; it leaves the menu bar when dropped.
    item: MenuBarItem,
    /// The icon in each state, drawn once for [`Self::look`].
    marks: Marks,
    /// What it shows now, so unchanged summaries aren't set again.
    shown: Summary,
    /// How its icon is drawn now.
    look: TrayIcon,
}

impl fmt::Debug for Tray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tray")
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl Tray {
    /// Puts Harlo's icon, drawn as `look` says, in the menu bar, calling
    /// `on` with what the user chooses in it.
    ///
    /// Call it on the window's thread.
    ///
    /// # Errors
    ///
    /// Fails when the window system can't be reached.
    pub fn start(
        look: TrayIcon,
        on: impl Fn(Choice) + Send + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let item = MenuBarItem::new()?;
        let on = Rc::new(on);
        item.on_show_window({
            let on = Rc::clone(&on);
            move || on(Choice::Show)
        });
        item.on_open({
            let on = Rc::clone(&on);
            move |id| on(Choice::Open(id.into()))
        });
        item.on_quit(move || on(Choice::Quit));
        let tray = Self {
            item,
            marks: Marks::draw(look),
            shown: Summary::default(),
            look,
        };
        tray.set();
        tray.item.show()?;
        Ok(tray)
    }

    /// Shows `summary` with the icon drawn as `look` says, if either changed.
    pub fn show(&mut self, summary: Summary, look: TrayIcon) {
        if summary == self.shown && look == self.look {
            return;
        }
        if look != self.look {
            self.marks = Marks::draw(look);
            self.look = look;
        }
        self.shown = summary;
        self.set();
    }

    /// Puts what's shown now in the item.
    fn set(&self) {
        let entries = |entries: &[Entry]| {
            ModelRc::new(VecModel::from(
                entries
                    .iter()
                    .map(|entry| MenuEntry {
                        id: entry.id.as_str().into(),
                        title: titled(&entry.title).into(),
                    })
                    .collect::<Vec<_>>(),
            ))
        };
        let mark = if !self.shown.waiting.is_empty() {
            &self.marks.waiting
        } else if !self.shown.working.is_empty() {
            &self.marks.working
        } else {
            &self.marks.idle
        };
        self.item.set_mark(mark.clone());
        self.item
            .set_tip(format!("Harlo: {}", describe(&self.shown)).into());
        self.item.set_waiting(entries(&self.shown.waiting));
        self.item.set_working(entries(&self.shown.working));
    }
}

/// The icon in each state.
struct Marks {
    idle: Image,
    working: Image,
    waiting: Image,
}

impl Marks {
    /// Draws the logo as `look` says, plain and with each dot.
    fn draw(look: TrayIcon) -> Self {
        let logo = usvg::Tree::from_data(LOGO, &usvg::Options::default()).ok();
        let mark = |dot: Option<[u8; 3]>| mark(logo.as_ref(), look, dot).unwrap_or_default();
        Self {
            idle: mark(None),
            working: mark(Some(WORKING)),
            waiting: mark(Some(WAITING)),
        }
    }
}

/// The icon [`draw`] makes, as the menu bar takes it.
fn mark(logo: Option<&usvg::Tree>, look: TrayIcon, dot: Option<[u8; 3]>) -> Option<Image> {
    let pixmap = draw(logo, SIZE, look, dot)?;
    let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        pixmap.data(),
        pixmap.width(),
        pixmap.height(),
    );
    Some(Image::from_rgba8_premultiplied(pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_drawn_for_a_dense_screen_in_every_state() {
        let logo = usvg::Tree::from_data(LOGO, &usvg::Options::default()).expect("the logo");
        for dot in [None, Some(WORKING), Some(WAITING)] {
            let image = mark(Some(&logo), TrayIcon::Color, dot).expect("a mark");
            let size = image.size();
            assert_eq!((size.width, size.height), (44, 44));
        }
    }
}
