//! What a person does to the page in the browser's panel besides using it:
//! its right-click menu, its zoom, finding a text in it, and the files it
//! asks for.

// Rust guideline compliant 2026-10-09

use std::path::PathBuf;

use harlo_browser::wire::{Ask, Choice, Edit, Menu, Tab};
use lucide_icons::Icon;

use super::browser::{Browser, BrowserEvent, BrowserTab, address};
use super::sidebar_menu::row;
use super::{App, Message};
use crate::model::{Item, Picker};
use crate::task::{Effect, Task};

/// The zooms a page can have, in hundredths.
const ZOOMS: [i32; 17] = [
    25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500,
];

/// How much of a selected text the menu shows.
const SHOWN: usize = 24;

/// The longest text that's searched for on the web, in bytes.
const SEARCHED: usize = 1000;

/// Something done to the page shown.
#[derive(Debug, Clone, PartialEq)]
pub enum PageEvent {
    /// Show it a step larger.
    Larger,
    /// Show it a step smaller.
    Smaller,
    /// Show it at its own size.
    OwnSize,
    /// Open the field to find a text in it.
    Find,
    /// What's typed there.
    Finding(String),
    /// Go to the next place it's at, or the one before.
    Next(bool),
    /// Close the field.
    EndFind,
    /// Open an address in a tab of its own, out of sight.
    Aside(String),
    /// Copy a text.
    Copy(String),
    /// Copy what's selected, and remove it.
    Cut,
    /// Put the clipboard's text in.
    Paste,
    /// Change the text of the field with the keyboard.
    Edit(Edit),
    /// Save what's at an address.
    Save(String),
    /// Search the web for what's selected.
    Search,
    /// The files chosen for a tab; none when the dialog was cancelled.
    Chosen(Tab, Vec<PathBuf>),
}

/// A text being looked for in the page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finding {
    /// The text.
    pub text: String,
    /// How many there are, once that's known.
    pub count: Option<i32>,
    /// Which one is shown, from 1.
    pub at: i32,
}

/// The zoom after `now`, up or down.
fn step(now: i32, up: bool) -> i32 {
    let now = if now == 0 { 100 } else { now };
    if up {
        ZOOMS.into_iter().find(|zoom| *zoom > now)
    } else {
        ZOOMS.into_iter().rev().find(|zoom| *zoom < now)
    }
    .unwrap_or(now)
}

/// Whether `address` is one that a tab can be opened at from a menu.
fn opens(address: &str) -> bool {
    address.starts_with("http://") || address.starts_with("https://")
}

impl Browser {
    /// Stops looking for a text in the page shown.
    pub(super) fn end_find(&mut self) {
        if self.finding.take().is_some()
            && let Some(shown) = self.shown
        {
            self.ask(&Ask::EndFind(shown));
        }
    }

    /// Goes to what's typed: the first there is, or the next.
    fn look(&self, forward: bool) {
        if let (Some(tab), Some(finding)) = (self.shown, &self.finding)
            && !finding.text.is_empty()
        {
            self.ask(&Ask::Find {
                tab,
                text: finding.text.clone(),
                forward,
            });
        }
    }

    fn zoom(&self, to: impl FnOnce(i32) -> i32) {
        if let Some(tab) = self.tab().filter(|tab| !tab.is_empty()) {
            self.ask(&Ask::Zoom(tab.page.tab, to(tab.page.zoom)));
        }
    }

    /// Opens `address` in a tab beside the one shown, which stays.
    fn aside(&mut self, address: String) {
        let tab = self.next_tab();
        let after = (self.tabs.iter())
            .position(|t| Some(t.page.tab) == self.shown)
            .map_or(self.tabs.len(), |at| at + 1);
        self.tabs
            .insert(after, BrowserTab::new(tab, address.clone()));
        self.ask(&Ask::Open(tab, address));
    }
}

impl App {
    /// Handles something done to the page shown.
    pub(super) fn page_event(&mut self, event: PageEvent) -> Task<Message> {
        if self.picker == Some(Picker::Page) {
            self.picker = None;
        }
        let browser = &mut self.browser;
        let page = Task::effect(Effect::Focus(crate::ids::BROWSER_PAGE));
        match event {
            PageEvent::Larger => browser.zoom(|now| step(now, true)),
            PageEvent::Smaller => browser.zoom(|now| step(now, false)),
            PageEvent::OwnSize => browser.zoom(|_| 100),
            PageEvent::Find => {
                if browser.tab().is_some_and(|tab| !tab.is_empty()) {
                    browser.finding.get_or_insert_default();
                    return Task::effect(Effect::Focus(crate::ids::BROWSER_FIND));
                }
            }
            PageEvent::Finding(text) => {
                let shown = browser.shown;
                let Some(finding) = &mut browser.finding else {
                    return Task::none();
                };
                let emptied = text.is_empty();
                *finding = Finding {
                    text,
                    ..Finding::default()
                };
                if let Some(shown) = shown.filter(|_| emptied) {
                    browser.ask(&Ask::EndFind(shown));
                }
                browser.look(true);
            }
            PageEvent::Next(forward) => browser.look(forward),
            PageEvent::EndFind => {
                browser.end_find();
                return page;
            }
            PageEvent::Aside(address) => {
                if opens(&address) {
                    browser.aside(address);
                }
                return page;
            }
            PageEvent::Copy(text) => {
                browser.copying = text;
                return Task::effect(Effect::Focus(crate::ids::BROWSER_COPY));
            }
            PageEvent::Cut => {
                browser.copying.clone_from(&browser.selected);
                if let Some(shown) = browser.shown {
                    browser.ask(&Ask::Edit(shown, Edit::Delete));
                }
                return Task::effect(Effect::Focus(crate::ids::BROWSER_COPY));
            }
            PageEvent::Paste => {
                return Task::effect(Effect::Focus(crate::ids::BROWSER_PASTE));
            }
            PageEvent::Edit(edit) => {
                if let Some(shown) = browser.shown {
                    browser.ask(&Ask::Edit(shown, edit));
                }
                return page;
            }
            PageEvent::Save(address) => {
                if let Some(shown) = browser.shown {
                    browser.ask(&Ask::Save(shown, address));
                }
                return page;
            }
            PageEvent::Search => {
                let end = browser.selected.floor_char_boundary(SEARCHED);
                // A question mark first has it searched for, whatever it
                // looks like.
                if let Some(to) = address(&format!("? {}", &browser.selected[..end])) {
                    browser.aside(to);
                }
                return page;
            }
            PageEvent::Chosen(tab, paths) => {
                let paths: Vec<String> = paths
                    .into_iter()
                    .filter_map(|path| path.into_os_string().into_string().ok())
                    .collect();
                browser.choose(tab, &paths);
                return page;
            }
        }
        Task::none()
    }

    /// Opens the menu for what's under the pointer.
    pub(super) fn page_menu(&mut self, menu: Menu) -> Task<Message> {
        if self.picker.is_some() || self.browser.shown != Some(menu.tab) {
            return Task::none();
        }
        self.browser.menu = Some(menu);
        self.picker_action(Message::TogglePicker(Picker::Page))
    }
}

/// Has the person choose the files that the page in `tab` wants.
pub(super) fn choose(tab: Tab, what: Choice, endings: &[String]) -> Task<Message> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title(match what {
        Choice::File => "Choose a file for the page",
        Choice::Files => "Choose files for the page",
        Choice::Folder => "Choose a folder for the page",
    });
    let endings: Vec<&str> = endings
        .iter()
        .map(|ending| ending.trim_start_matches('.'))
        .collect();
    if !endings.is_empty() {
        dialog = dialog
            .add_filter("What the page takes", &endings)
            .add_filter("All files", &["*"]);
    }
    let chosen = async move {
        match what {
            Choice::File => dialog.pick_file().await.map(|file| vec![file]),
            Choice::Files => dialog.pick_files().await,
            Choice::Folder => dialog.pick_folder().await.map(|folder| vec![folder]),
        }
    };
    Task::future(async move {
        let files = chosen.await.unwrap_or_default();
        let paths = files.iter().map(|file| file.path().to_owned()).collect();
        Message::Browser(BrowserEvent::Page(PageEvent::Chosen(tab, paths)))
    })
}

/// The rows of the page's right-click menu.
#[must_use]
pub fn page_menu_items(app: &App) -> Vec<Item> {
    let browser = &app.browser;
    let (Some(menu), Some(tab)) = (&browser.menu, browser.tab()) else {
        return Vec::new();
    };
    let page =
        |label: &str, icon, event| row(label, icon, Message::Browser(BrowserEvent::Page(event)));
    let selected = !browser.selected.trim().is_empty();
    let mut items = Vec::new();
    if opens(&menu.link) {
        let link = || menu.link.clone();
        items.push(page(
            "Open link in a new tab",
            Icon::Plus,
            PageEvent::Aside(link()),
        ));
        items.push(page("Copy link", Icon::Link, PageEvent::Copy(link())));
    }
    if opens(&menu.image) {
        let image = || menu.image.clone();
        items.push(page(
            "Open picture in a new tab",
            Icon::Image,
            PageEvent::Aside(image()),
        ));
        items.push(page(
            "Save picture",
            Icon::Download,
            PageEvent::Save(image()),
        ));
        items.push(page(
            "Copy picture's address",
            Icon::Link,
            PageEvent::Copy(image()),
        ));
    }
    if menu.editable {
        if menu.undo {
            items.push(page("Undo", Icon::Undo2, PageEvent::Edit(Edit::Undo)));
        }
        if menu.redo {
            items.push(page("Redo", Icon::Redo2, PageEvent::Edit(Edit::Redo)));
        }
        if selected {
            items.push(page("Cut", Icon::Scissors, PageEvent::Cut));
        }
    }
    if selected {
        let text = browser.selected.clone();
        items.push(page("Copy", Icon::Copy, PageEvent::Copy(text)));
    }
    if menu.editable {
        items.push(page("Paste", Icon::ClipboardPaste, PageEvent::Paste));
        items.push(page(
            "Select all",
            Icon::TextSelect,
            PageEvent::Edit(Edit::SelectAll),
        ));
    } else if selected {
        let words = browser
            .selected
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let short = if words.chars().count() > SHOWN {
            format!("{}…", words.chars().take(SHOWN).collect::<String>().trim())
        } else {
            words
        };
        items.push(page(
            &format!("Search for “{short}”"),
            Icon::Search,
            PageEvent::Search,
        ));
    }
    if items.is_empty() {
        let go = |label: &str, icon, event| row(label, icon, Message::Browser(event));
        if tab.page.back {
            items.push(go("Back", Icon::ArrowLeft, BrowserEvent::Back));
        }
        if tab.page.forward {
            items.push(go("Forward", Icon::ArrowRight, BrowserEvent::Forward));
        }
        items.push(go("Load again", Icon::RefreshCw, BrowserEvent::Reload));
        items.push(page("Find in page…", Icon::Search, PageEvent::Find));
        items.push(page(
            "Select all",
            Icon::TextSelect,
            PageEvent::Edit(Edit::SelectAll),
        ));
        items.push(go(
            "Open in your browser",
            Icon::ExternalLink,
            BrowserEvent::Outside,
        ));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn zoom_goes_in_steps_and_stops_at_the_ends() {
        assert_eq!(step(100, true), 110);
        assert_eq!(step(100, false), 90);
        assert_eq!(step(0, true), 110, "not known yet");
        assert_eq!(step(500, true), 500);
        assert_eq!(step(25, false), 25);
    }
}
