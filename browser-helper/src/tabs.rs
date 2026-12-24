//! The tabs, and what the window asks of them.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cef::{
    Browser, BrowserHost, BrowserSettings, CefString, CefStringList, Client, FileDialogCallback,
    ImplBrowser as _, ImplBrowserHost as _, ImplFileDialogCallback as _, ImplFrame as _,
    ImplJsdialogCallback as _, JsdialogCallback, KeyEvent, KeyEventType, MouseButtonType,
    MouseEvent, PaintElementType, WindowInfo, browser_host_create_browser_sync, quit_message_loop,
};
use harlo_browser_wire::{
    Ask, Buffer, Button, Edit, FIRST_POPUP, Frame, Held, Page, Place, Socket, Tab, Tell, lend,
    send, send_with,
};

use crate::agent::Desk;
use crate::callbacks;

/// How long the window may keep a frame. Past it the browser draws on, and
/// the window may see a frame torn; the buffer itself stays valid while it's
/// open.
const LENT: Duration = Duration::from_millis(250);

/// How often a page may draw, a second.
const RATE: i32 = 60;

/// The longest title or address told: a page chooses its own.
const LONGEST: usize = 8 * 1024;

/// The view, as the window last said.
#[derive(Debug, Clone, Copy)]
struct View {
    width: i32,
    height: i32,
    scale: f32,
    hidden: bool,
    focused: bool,
}

impl View {
    /// `at` of the view in pixels.
    ///
    /// The browser is told of pixels only, and zooms its pages by the scale:
    /// in the windowless mode that shares its buffers, CEF 156 draws at 1×
    /// whatever scale the screen is said to have.
    #[expect(clippy::cast_possible_truncation, reason = "a view is far smaller")]
    fn scaled(&self, at: i32) -> i32 {
        (f64::from(at) * f64::from(self.scale)).round() as i32
    }
}

/// One tab.
struct Open {
    /// Its browser, once made.
    browser: Option<Browser>,
    page: Page,
    /// Where the list over its page hangs, in pixels.
    list: (i32, i32),
    /// What waits for the answer to its page's question.
    asking: Option<JsdialogCallback>,
    /// What that question says.
    asks: String,
    /// What waits for the files its page wants.
    choosing: Option<FileDialogCallback>,
}

/// The tabs, and which is shown.
#[derive(Default)]
struct Tabs {
    open: BTreeMap<Tab, Open>,
    shown: Option<Tab>,
    popups: Tab,
    /// The tabs whose pages opened others that aren't there yet.
    openers: BTreeMap<Tab, Tab>,
    /// How large each site is shown, in hundredths, by its host's name.
    zooms: BTreeMap<String, i32>,
    /// Whether the browser ends once every tab has.
    quitting: bool,
}

/// What the browser's thread and the one that listens to the window share.
pub(crate) struct Browsing {
    /// What agents do to the tabs.
    pub(crate) desk: Desk,
    socket: Socket,
    downloads: PathBuf,
    view: Mutex<View>,
    /// Never held while calling the browser, which may call back at once.
    tabs: Mutex<Tabs>,
    /// The last frame the window is done with.
    done: Mutex<u64>,
    came: Condvar,
    sent: AtomicU64,
    gone: AtomicBool,
}

/// What `mutex` guards; a thread that panicked leaves it usable.
pub(crate) fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `text`, cut where it gets too long to tell.
pub(crate) fn short(text: &str) -> String {
    let end = text.floor_char_boundary(LONGEST);
    text[..end].to_owned()
}

/// What zoom goes by: the name of the host of the page in `browser`, or its
/// address when there's none.
fn site(browser: &Browser) -> String {
    let address = browser
        .main_frame()
        .map(|frame| CefString::from(&frame.url()).to_string())
        .unwrap_or_default();
    url::Url::parse(&address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or(address)
}

/// Has a text go in place of what's selected: no range of its own, which has
/// to be said, or nothing happens.
const NO_RANGE: cef::Range = cef::Range {
    from: u32::MAX,
    to: u32::MAX,
};

/// Chromium's flags for Control and for Command, as the window calls them.
#[cfg(target_os = "macos")]
const CONTROL: u32 = 128;
#[cfg(target_os = "macos")]
const META: u32 = 4;
#[cfg(not(target_os = "macos"))]
const CONTROL: u32 = 4;
/// The desktop's own, which pages aren't told of.
#[cfg(not(target_os = "macos"))]
const META: u32 = 0;

/// Chromium's flag for a wheel that says exactly how far it turned, as all do
/// on a Mac: it mustn't glide after one that glides already.
const EXACT: u32 = if cfg!(target_os = "macos") {
    1 << 14
} else {
    0
};

/// The flags Chromium gives the keys held.
fn flags(held: Held) -> u32 {
    [
        (held.shift, 2),
        (held.control, CONTROL),
        (held.alt, 8),
        (held.meta, META),
        (held.pressed, 16),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, flag)| flag)
    .sum()
}

/// Gives the page of `host` the key `code`, which writes `writes`.
pub(crate) fn key(host: &BrowserHost, code: i32, writes: Option<char>, down: bool, held: Held) {
    let mut units = [0; 2];
    let units: &[u16] = writes.map_or(&[], |c| c.encode_utf16(&mut units));
    let letter = units.first().copied().unwrap_or(0);
    #[cfg_attr(
        not(target_os = "macos"),
        expect(unused_mut, reason = "a Mac wants more")
    )]
    let mut event = KeyEvent {
        type_: if down {
            KeyEventType::RAWKEYDOWN
        } else {
            KeyEventType::KEYUP
        },
        modifiers: flags(held),
        windows_key_code: code,
        character: letter,
        unmodified_character: letter,
        ..KeyEvent::default()
    };
    #[cfg(target_os = "macos")]
    crate::mac::complete(&mut event);
    host.send_key_event(Some(&event));
    // A key held with Control is a command, and writes nothing.
    if down && !held.control && !(cfg!(target_os = "macos") && held.meta) {
        for unit in units {
            host.send_key_event(Some(&KeyEvent {
                type_: KeyEventType::CHAR,
                windows_key_code: i32::from(*unit),
                character: *unit,
                unmodified_character: *unit,
                ..event.clone()
            }));
        }
    }
}

/// How windows of tabs are made: without one on the screen, in buffers that
/// can be shared.
pub(crate) fn windowless() -> WindowInfo {
    #[cfg(target_os = "macos")]
    let none = std::ptr::null_mut();
    #[cfg(not(target_os = "macos"))]
    let none = 0;
    WindowInfo {
        shared_texture_enabled: 1,
        ..WindowInfo::default().set_as_windowless(none)
    }
}

/// White, with its opacity first.
const WHITE: u32 = 0xFFFF_FFFF;

/// How tabs behave.
pub(crate) fn behaviour() -> BrowserSettings {
    BrowserSettings {
        windowless_frame_rate: RATE,
        // A page without a background of its own is see-through otherwise,
        // and black in the pictures taken of it.
        background_color: WHITE,
        ..BrowserSettings::default()
    }
}

impl Browsing {
    pub(crate) fn new(socket: Socket, downloads: PathBuf) -> Self {
        Self {
            desk: Desk::default(),
            socket,
            downloads,
            view: Mutex::new(View {
                width: 720,
                height: 720,
                scale: 1.0,
                hidden: false,
                focused: false,
            }),
            tabs: Mutex::default(),
            done: Mutex::new(0),
            came: Condvar::new(),
            sent: AtomicU64::new(0),
            gone: AtomicBool::new(false),
        }
    }

    pub(crate) fn socket(&self) -> &Socket {
        &self.socket
    }

    pub(crate) fn downloads(&self) -> &Path {
        &self.downloads
    }

    /// Tells the window something.
    pub(crate) fn tell(&self, message: &Tell) {
        if send(&self.socket, message).is_err() {
            self.gone.store(true, Ordering::Release);
        }
    }

    /// Tells the window the text that's selected in `tab`.
    pub(crate) fn selected(&self, tab: Tab, text: &str) {
        if self.is_shown(tab) {
            let _ = send_with(&self.socket, &Tell::Selected, text);
        }
    }

    /// The view's size in pixels.
    pub(crate) fn pixels(&self) -> (i32, i32) {
        let view = *held(&self.view);
        (
            view.scaled(view.width).max(1),
            view.scaled(view.height).max(1),
        )
    }

    pub(crate) fn is_shown(&self, tab: Tab) -> bool {
        held(&self.tabs).shown == Some(tab)
    }

    /// The window is done with frame `number`.
    pub(crate) fn returned(&self, number: u64) {
        let mut done = held(&self.done);
        *done = number.max(*done);
        self.came.notify_all();
    }

    /// The window went away: no frame waits for it any more.
    pub(crate) fn abandoned(&self) {
        self.gone.store(true, Ordering::Release);
        // Under the lock, so a frame about to wait sees it.
        drop(held(&self.done));
        self.came.notify_all();
    }

    /// Lends a frame's buffer to the window until it's done with it.
    pub(crate) fn lend(&self, mut frame: Frame, buffer: Buffer<'_>) {
        if self.gone.load(Ordering::Acquire) || !self.is_shown(frame.tab) {
            return;
        }
        frame.number = self.sent.fetch_add(1, Ordering::Relaxed) + 1;
        if lend(&self.socket, frame, buffer).is_err() {
            self.gone.store(true, Ordering::Release);
            return;
        }
        let done = held(&self.done);
        let (_done, wait) = self
            .came
            .wait_timeout_while(done, LENT, |done| {
                *done < frame.number && !self.gone.load(Ordering::Acquire)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if wait.timed_out() {
            eprintln!("harlo-browser-helper: frame {} kept too long", frame.number);
        }
    }

    /// Changes what's known of `tab`'s page, and tells the window if that
    /// made a difference.
    pub(crate) fn page(&self, tab: Tab, change: impl FnOnce(&mut Page)) {
        let changed = {
            let mut tabs = held(&self.tabs);
            let Some(open) = tabs.open.get_mut(&tab) else {
                return;
            };
            let before = open.page.clone();
            change(&mut open.page);
            (open.page != before).then(|| open.page.clone())
        };
        if let Some(page) = changed {
            self.tell(&Tell::Page(page));
        }
    }

    /// Where the list over `tab`'s page hangs.
    pub(crate) fn list(&self, tab: Tab) -> (i32, i32) {
        held(&self.tabs).open.get(&tab).map_or((0, 0), |o| o.list)
    }

    pub(crate) fn put_list(&self, tab: Tab, at: (i32, i32)) {
        if let Some(open) = held(&self.tabs).open.get_mut(&tab) {
            open.list = at;
        }
    }

    /// Keeps `callback` for the answer to `tab`'s question, which says
    /// `text`; `None` drops one whose page is gone.
    pub(crate) fn asking(&self, tab: Tab, callback: Option<JsdialogCallback>, text: String) {
        let before = held(&self.tabs).open.get_mut(&tab).and_then(|open| {
            open.asks = text;
            std::mem::replace(&mut open.asking, callback)
        });
        drop(before);
    }

    /// What `tab`'s page asks, while it waits for the answer.
    pub(crate) fn asks(&self, tab: Tab) -> Option<String> {
        let tabs = held(&self.tabs);
        let open = tabs.open.get(&tab)?;
        open.asking.is_some().then(|| open.asks.clone())
    }

    /// How `tab`'s page stands.
    pub(crate) fn standing(&self, tab: Tab) -> Option<Page> {
        held(&self.tabs).open.get(&tab).map(|o| o.page.clone())
    }

    /// Takes a number for a tab that the page of `by` opens.
    pub(crate) fn reserve(&self, by: Tab) -> Tab {
        let mut tabs = held(&self.tabs);
        tabs.popups += 1;
        let tab = FIRST_POPUP + tabs.popups;
        tabs.openers.insert(tab, by);
        tab
    }

    /// Has `tab`'s browser draw and take the keyboard as the window last
    /// said: an agent may have acted on it out of sight.
    pub(crate) fn rest(&self, tab: Tab, host: &BrowserHost) {
        let view = *held(&self.view);
        let shown = self.is_shown(tab);
        host.set_focus((shown && view.focused).into());
        host.was_hidden((!shown || view.hidden).into());
    }

    /// `tab`'s browser was made.
    pub(crate) fn created(&self, tab: Tab, browser: &Browser) {
        let (own, by, shown) = {
            let mut tabs = held(&self.tabs);
            let by = tabs.openers.remove(&tab);
            let open = tabs.open.entry(tab).or_insert_with(|| Open {
                browser: None,
                page: Page {
                    tab,
                    ..Page::default()
                },
                list: (0, 0),
                asking: None,
                asks: String::new(),
                choosing: None,
            });
            let own = open.browser.is_none() && tab > FIRST_POPUP;
            open.browser = Some(browser.clone());
            (own, by, tabs.shown == Some(tab))
        };
        if own {
            self.tell(&Tell::Opened {
                tab,
                by: by.unwrap_or(0),
            });
        }
        if let Some(host) = browser.host()
            && !shown
        {
            host.was_hidden(1);
        }
        self.zoom(tab, browser);
    }

    /// Keeps `callback` until the person chose files for `tab`'s page.
    pub(crate) fn choosing(&self, tab: Tab, callback: FileDialogCallback) {
        let before = held(&self.tabs)
            .open
            .get_mut(&tab)
            .and_then(|open| open.choosing.replace(callback));
        if let Some(before) = before {
            before.cancel();
        }
    }

    /// Gives `tab`'s page the files at `paths`, a JSON list.
    fn chosen(&self, tab: Tab, paths: &str) {
        let callback = held(&self.tabs)
            .open
            .get_mut(&tab)
            .and_then(|open| open.choosing.take());
        let Some(callback) = callback else {
            return;
        };
        let paths: Vec<String> = serde_json::from_str(paths).unwrap_or_default();
        if paths.is_empty() {
            callback.cancel();
            return;
        }
        let mut list = CefStringList::new();
        for path in &paths {
            list.append(path);
        }
        callback.cont(Some(&mut list));
    }

    /// `tab`'s browser closed.
    pub(crate) fn closed(&self, tab: Tab) {
        let (open, over) = {
            let mut tabs = held(&self.tabs);
            let open = tabs.open.remove(&tab);
            if tabs.shown == Some(tab) {
                tabs.shown = None;
            }
            (open, tabs.quitting && tabs.open.is_empty())
        };
        drop(open);
        self.desk.forget(tab);
        self.tell(&Tell::Closed(tab));
        if over {
            quit_message_loop();
        }
    }

    /// Zooms a page by the display's scale, and as the person wants its
    /// site. The browser keeps zoom by site, so each new one needs it again.
    pub(crate) fn zoom(&self, tab: Tab, browser: &Browser) {
        let scale = held(&self.view).scale;
        let site = site(browser);
        let zoom = held(&self.tabs).zooms.get(&site).copied().unwrap_or(100);
        if let Some(host) = browser.host() {
            // A step of the browser's zoom is a fifth larger.
            host.set_zoom_level((f64::from(scale) * f64::from(zoom) / 100.0).log(1.2));
        }
        self.page(tab, |page| page.zoom = zoom);
    }

    /// Shows the site in `tab` at `zoom` hundredths, in every tab of it.
    fn zoom_site(&self, tab: Tab, zoom: i32) {
        let Some(wanted) = self.browser(tab).map(|browser| site(&browser)) else {
            return;
        };
        held(&self.tabs)
            .zooms
            .insert(wanted.clone(), zoom.clamp(25, 500));
        for (tab, browser) in self.browsers() {
            if site(&browser) == wanted {
                self.zoom(tab, &browser);
            }
        }
    }

    pub(crate) fn browser(&self, tab: Tab) -> Option<Browser> {
        held(&self.tabs).open.get(&tab)?.browser.clone()
    }

    fn shown(&self) -> Option<Browser> {
        let tab = held(&self.tabs).shown?;
        self.browser(tab)
    }

    fn browsers(&self) -> Vec<(Tab, Browser)> {
        let tabs = held(&self.tabs);
        tabs.open
            .iter()
            .filter_map(|(tab, o)| Some((*tab, o.browser.clone()?)))
            .collect()
    }

    /// Does what the window asked, on the browser's thread. `text` came
    /// along.
    pub(crate) fn act(self: &Arc<Self>, ask: &Ask, text: &str) {
        match ask {
            Ask::Done(_) => {}
            Ask::Open(tab, address) => self.open(*tab, address),
            Ask::Show(tab) => self.show(*tab),
            Ask::Size {
                width,
                height,
                scale,
            } => {
                {
                    let mut view = held(&self.view);
                    (view.width, view.height, view.scale) = (*width, *height, *scale);
                }
                for (tab, browser) in self.browsers() {
                    self.zoom(tab, &browser);
                    if let Some(host) = browser.host() {
                        host.was_resized();
                    }
                }
            }
            Ask::Hidden(hidden) => {
                held(&self.view).hidden = *hidden;
                if let Some(host) = self.shown().and_then(|browser| browser.host()) {
                    host.was_hidden((*hidden).into());
                }
            }
            Ask::Focus(focused) => {
                held(&self.view).focused = *focused;
                if let Some(host) = self.shown().and_then(|browser| browser.host()) {
                    host.set_focus((*focused).into());
                }
            }
            Ask::Close(tab) => {
                if let Some(host) = self.browser(*tab).and_then(|browser| browser.host()) {
                    // Asked for by the person: no page keeps its tab open.
                    host.close_browser(1);
                }
            }
            Ask::Go(tab, address) => {
                if let Some(frame) = self.browser(*tab).and_then(|b| b.main_frame()) {
                    frame.load_url(Some(&CefString::from(address.as_str())));
                }
            }
            Ask::Back(tab) => self.with(*tab, Browser::go_back),
            Ask::Forward(tab) => self.with(*tab, Browser::go_forward),
            Ask::Reload(tab) => self.with(*tab, Browser::reload),
            Ask::Stop(tab) => self.with(*tab, Browser::stop_load),
            Ask::Answer { tab, yes, text } => {
                let asking = held(&self.tabs)
                    .open
                    .get_mut(tab)
                    .and_then(|o| o.asking.take());
                if let Some(asking) = asking {
                    asking.cont((*yes).into(), Some(&CefString::from(text.as_str())));
                }
            }
            Ask::Zoom(tab, zoom) => self.zoom_site(*tab, *zoom),
            Ask::Find { .. } | Ask::EndFind(_) | Ask::Edit(..) | Ask::Save(..) => {
                self.page_tool(ask);
            }
            Ask::Chosen(tab) => self.chosen(*tab, text),
            Ask::Point { .. } | Ask::EndPoint(_) | Ask::Pick { .. } => self.point(ask),
            Ask::Quit => {
                let browsers = self.browsers();
                held(&self.tabs).quitting = true;
                if browsers.is_empty() {
                    quit_message_loop();
                }
                for host in browsers.iter().filter_map(|(_, browser)| browser.host()) {
                    host.close_browser(1);
                }
            }
            Ask::Move { .. }
            | Ask::Press { .. }
            | Ask::Wheel { .. }
            | Ask::Key { .. }
            | Ask::Compose(_)
            | Ask::Paste => {
                self.input(ask, text);
            }
            Ask::Act {
                call,
                tab,
                sites,
                act,
            } => crate::agent::start(self, *call, *tab, sites.clone(), act.clone()),
            Ask::Halt(call) => self.desk.halt(*call),
        }
    }

    /// Follows the person who points at things on a page.
    fn point(self: &Arc<Self>, ask: &Ask) {
        let view = *held(&self.view);
        let scaled = |x, y| (view.scaled(x), view.scaled(y));
        match ask {
            Ask::Point { tab, over, marks } => {
                crate::point::watch(self, *tab, over.map(|(x, y)| scaled(x, y)), marks.clone());
            }
            Ask::EndPoint(tab) => {
                held(&self.desk.pointing).remove(tab);
            }
            Ask::Pick { tab, id, place } => {
                let (x, y) = scaled(place.x, place.y);
                let (width, height) = scaled(place.width, place.height);
                let place = Place {
                    x,
                    y,
                    width,
                    height,
                };
                crate::point::pick(self, *tab, *id, place);
            }
            _ => {}
        }
    }

    /// Finds a text, changes a field or saves something for the person.
    fn page_tool(&self, ask: &Ask) {
        match ask {
            Ask::Find { tab, text, forward } => {
                if let Some(host) = self.browser(*tab).and_then(|browser| browser.host()) {
                    let text = CefString::from(text.as_str());
                    // "Next" also starts anew with a new text; without it
                    // Chromium only counts.
                    host.find(Some(&text), (*forward).into(), 0, 1);
                }
            }
            Ask::EndFind(tab) => {
                if let Some(host) = self.browser(*tab).and_then(|browser| browser.host()) {
                    host.stop_finding(0);
                }
            }
            Ask::Edit(tab, edit) => {
                if let Some(frame) = self.browser(*tab).and_then(|b| b.focused_frame()) {
                    match edit {
                        Edit::Undo => frame.undo(),
                        Edit::Redo => frame.redo(),
                        Edit::Delete => frame.del(),
                        Edit::SelectAll => frame.select_all(),
                    }
                }
            }
            Ask::Save(tab, address) => {
                if let Some(host) = self.browser(*tab).and_then(|browser| browser.host()) {
                    host.start_download(Some(&CefString::from(address.as_str())));
                }
            }
            _ => {}
        }
    }

    fn with(&self, tab: Tab, act: impl FnOnce(&Browser)) {
        if let Some(browser) = self.browser(tab) {
            act(&browser);
        }
    }

    fn open(self: &Arc<Self>, tab: Tab, address: &str) {
        let mut client: Client = callbacks::client(self, tab);
        let made = browser_host_create_browser_sync(
            Some(&windowless()),
            Some(&mut client),
            Some(&CefString::from(address)),
            Some(&behaviour()),
            None,
            None,
        );
        if made.is_none() {
            self.tell(&Tell::Closed(tab));
        }
    }

    /// Shows `tab` in place of the one before.
    fn show(&self, tab: Tab) {
        let before = {
            let mut tabs = held(&self.tabs);
            if !tabs.open.contains_key(&tab) {
                return;
            }
            tabs.shown.replace(tab)
        };
        let view = *held(&self.view);
        if let Some(host) = before
            .filter(|before| *before != tab)
            .and_then(|before| self.browser(before))
            .and_then(|browser| browser.host())
        {
            host.set_focus(0);
            host.was_hidden(1);
        }
        if let Some(host) = self.browser(tab).and_then(|browser| browser.host()) {
            host.was_hidden(view.hidden.into());
            host.was_resized();
            host.set_focus(view.focused.into());
            host.invalidate(PaintElementType::VIEW);
        }
    }

    /// The pointer and the keyboard, for the tab shown.
    fn input(&self, ask: &Ask, text: &str) {
        let Some(host) = self.shown().and_then(|browser| browser.host()) else {
            return;
        };
        let view = *held(&self.view);
        let at = |x, y, held| MouseEvent {
            x: view.scaled(x),
            y: view.scaled(y),
            modifiers: flags(held),
        };
        match *ask {
            Ask::Move { x, y, held, left } => {
                host.send_mouse_move_event(Some(&at(x, y, held)), left.into());
            }
            Ask::Press {
                x,
                y,
                button,
                down,
                clicks,
                held,
            } => {
                let button = match button {
                    Button::Left => MouseButtonType::LEFT,
                    Button::Middle => MouseButtonType::MIDDLE,
                    Button::Right => MouseButtonType::RIGHT,
                };
                host.send_mouse_click_event(Some(&at(x, y, held)), button, (!down).into(), clicks);
            }
            Ask::Wheel {
                x,
                y,
                across,
                by,
                held,
            } => {
                let mut at = at(x, y, held);
                at.modifiers |= EXACT;
                host.send_mouse_wheel_event(Some(&at), view.scaled(across), view.scaled(by));
            }
            Ask::Key {
                code,
                writes,
                down,
                held,
            } => {
                #[cfg(target_os = "macos")]
                if down && let Some(command) = crate::mac::command(code, held) {
                    let number = self.desk.number();
                    crate::mac::send(&host, number, command, (code, writes), held);
                    return;
                }
                key(&host, code, writes, down, held);
            }
            Ask::Compose(ref text) if text.is_empty() => host.ime_cancel_composition(),
            Ask::Compose(ref text) => {
                let end = u32::try_from(text.encode_utf16().count()).unwrap_or(0);
                // All of it has the thin line that says it isn't done.
                let line = cef::CompositionUnderline {
                    range: cef::Range { from: 0, to: end },
                    color: 0xff00_0000,
                    ..Default::default()
                };
                host.ime_set_composition(
                    Some(&CefString::from(text.as_str())),
                    Some(&[line]),
                    Some(&NO_RANGE),
                    Some(&cef::Range { from: end, to: end }),
                );
            }
            Ask::Paste => {
                host.ime_commit_text(Some(&CefString::from(text)), Some(&NO_RANGE), 0);
            }
            _ => {}
        }
    }
}
