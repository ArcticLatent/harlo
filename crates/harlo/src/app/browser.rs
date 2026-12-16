//! The browser beside the chat: getting Chromium, its tabs, and how it's
//! doing. Off unless Settings → Browser turns it on.
//!
//! Chromium runs in a process of its own, started when the first page is
//! opened and ended with the last tab. Its frames don't come here: the
//! window draws them as they arrive.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use futures_util::Stream;
use harlo_browser::wire::{
    Ask, Download as Saved, FIRST_POPUP, Menu, Page, Pointer, Question, Tab, Tell,
};
use harlo_browser::{Heard, Lent, Options, PROGRAM, Runtime, SUPPORTED, Why};
use harlo_core::download::{Download, Fetch};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::sync::mpsc::UnboundedReceiver;

use super::browser_agents::{Agents, Request};
use super::browser_page::{Finding, PageEvent, choose};
use super::browser_points::{PointEvent, Pointing};
use super::{App, Message, Panel};
use crate::model::Picker;
use crate::task::{Effect, Handle, Task};

/// How long the browser may take to start before the panel says so.
const PATIENCE: Duration = Duration::from_secs(20);

/// Something that happened to the browser, or was asked of it.
#[derive(Debug, Clone, PartialEq)]
pub enum BrowserEvent {
    /// Download Chromium.
    Download,
    /// Stop downloading it.
    StopDownload,
    /// A step of the download.
    Downloading(Download),
    /// Unpacking got this far, from 0 to 1.
    Unpacking(f64),
    /// Unpacking ended, or why it didn't.
    Unpacked(Result<(), String>),
    /// Delete Chromium's files.
    Delete,
    /// They're gone, or why not.
    Deleted(Result<(), String>),
    /// Whether the desktop keeps keys, so sign-ins can stay; the browser
    /// then starts. With the number of the start.
    KeepsKeys(u64, bool),
    /// A start took too long, if it isn't over.
    Late(u64),
    /// The browser of that start said something.
    Heard(u64, Heard),
    /// The window can't draw the browser's frames.
    NoGpu,
    /// Open an empty tab.
    New,
    /// Show a tab.
    Select(Tab),
    /// Close a tab.
    Close(Tab),
    /// Close the tab shown.
    CloseShown,
    /// Take the tab shown to what was typed in the address field.
    Go(String),
    /// Go a page back.
    Back,
    /// Go a page forward.
    Forward,
    /// Load the page again, or stop loading it.
    Reload,
    /// Open the page in the system's browser.
    Outside,
    /// Answer what the page asks.
    Answer(bool, String),
    /// Start the browser again, with the tabs there were.
    Restart,
    /// Put the notice about a download away.
    HideNotice,
    /// Show the downloaded file in its folder.
    ShowDownload,
    /// Remove sign-ins, cookies and history.
    Clear,
    /// They're gone, or why not.
    Cleared(Result<(), String>),
    /// Something done to the page shown.
    Page(PageEvent),
    /// Something done while pointing at the page shown.
    Point(PointEvent),
    /// An agent wants something of the browser.
    Agent(Request),
    /// Stop the agent that works in the tab shown.
    StopAgent,
}

/// Getting Chromium's files, and how far that is, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Getting {
    /// Downloading.
    Downloading(f64),
    /// Unpacking.
    Unpacking(f64),
}

/// How the browser's process is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Life {
    /// Not needed.
    #[default]
    Off,
    /// On its way.
    Starting,
    /// Running.
    On,
    /// Not running, though it should be.
    Failed(Failure),
}

/// Why the browser isn't running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Another Harlo has it open.
    Busy,
    /// Its frames can't be drawn here.
    NoGpu,
    /// It stopped by itself.
    Stopped,
    /// It didn't get ready in time.
    Late,
    /// This system lacks something it needs.
    Lacks(Why),
    /// It couldn't be started.
    Start(String),
}

/// What a page asks, until it's answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    /// What kind of answer it wants.
    pub kind: Question,
    /// What it says.
    pub text: String,
    /// The text to start from.
    pub default: String,
}

/// A tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserTab {
    /// Its page. Without an address, it has none yet.
    pub page: Page,
    /// What the page asks.
    pub asking: Option<Asking>,
}

impl BrowserTab {
    pub(super) fn new(tab: Tab, address: String) -> Self {
        Self {
            page: Page {
                tab,
                loading: !address.is_empty(),
                zoom: 100,
                address,
                ..Page::default()
            },
            asking: None,
        }
    }

    /// Whether it's empty, with no page yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.page.address.is_empty() && self.page.tab < FIRST_POPUP
    }

    /// What the tab is called.
    #[must_use]
    pub fn title(&self) -> &str {
        let page = &self.page;
        if !page.title.is_empty() {
            &page.title
        } else if page.address.is_empty() {
            "New tab"
        } else {
            page.address
                .split_once("://")
                .map_or(page.address.as_str(), |(_, rest)| rest)
        }
    }
}

/// Where the browser's frames go.
#[derive(Clone)]
pub struct Screen(Arc<dyn Fn(Lent) + Send + Sync>);

impl Screen {
    /// Sends each frame to `see`, on a thread of the browser's.
    pub fn new(see: impl Fn(Lent) + Send + Sync + 'static) -> Self {
        Self(Arc::new(see))
    }
}

impl std::fmt::Debug for Screen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screen").finish_non_exhaustive()
    }
}

/// Where the browser's files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// Chromium's files.
    pub runtime: Runtime,
    /// The browser's own program, installed beside Harlo's.
    pub program: PathBuf,
    /// What sites keep: sign-ins, cookies and history.
    pub profile: PathBuf,
    /// Where downloads are saved.
    pub downloads: PathBuf,
}

impl Places {
    /// The user's, when this system and this copy of Harlo have the browser.
    #[must_use]
    pub fn user() -> Option<Self> {
        if !SUPPORTED {
            return None;
        }
        let program = std::env::var_os("HARLO_BROWSER_BIN")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join(PROGRAM)))
            .filter(|path| path.is_file())?;
        let data = harlo_core::paths::data()?;
        Some(Self {
            runtime: Runtime::new(data.join("browser")),
            program,
            profile: data.join("browser-profile"),
            downloads: dirs::download_dir().or_else(dirs::home_dir)?,
        })
    }
}

/// The browser's state.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the browser, not one state"
)]
pub struct Browser {
    /// Where its files are; `None` where there's no browser.
    pub places: Option<Places>,
    /// Whether Chromium is there.
    pub ready: bool,
    /// Getting Chromium, while that's under way.
    pub getting: Option<Getting>,
    /// Why getting or deleting it failed last.
    pub error: Option<String>,
    /// The download, which stops when dropped.
    download: Option<Handle>,
    /// How its process is.
    pub life: Life,
    /// The tabs, in order.
    pub tabs: Vec<BrowserTab>,
    /// The one shown.
    pub shown: Option<Tab>,
    /// Whether sign-ins go when it closes, as nothing here keeps keys.
    pub temporary: bool,
    /// A download that's under way or just over.
    pub notice: Option<Saved>,
    /// The text selected in the page shown.
    pub selected: String,
    /// What the pointer looks like over the page.
    pub pointer: Pointer,
    /// Whether a list hangs open over the page.
    pub listing: bool,
    /// Where what's being written with an input method starts, in pixels:
    /// from the left, from the top, and how tall the line is.
    pub caret: (i32, i32, i32),
    /// What the page's view is to put on the clipboard.
    pub copying: String,
    /// What's under the pointer, for the page's menu.
    pub menu: Option<Menu>,
    /// The text looked for in the page shown, while its field is open.
    pub finding: Option<Finding>,
    /// How pointing at pages goes.
    pub pointing: Pointing,
    /// How clearing what sites keep ended last.
    pub cleared: Option<Result<(), String>>,
    /// Where its frames go; tests leave them.
    pub screen: Option<Screen>,
    running: Option<harlo_browser::Browser>,
    /// Those on their way out.
    leaving: Vec<JoinHandle<()>>,
    /// Counts the starts, so a browser before this one isn't heard.
    turn: u64,
    /// Counts the tabs.
    opened: Tab,
    /// The view's size, and the display's scale.
    size: Option<(i32, i32, f32)>,
    hidden: bool,
    focused: bool,
    /// The agents that use it.
    pub(super) agents: Agents,
    /// For tests: what was asked, of a browser that isn't there.
    pretend: Option<RefCell<Vec<Ask>>>,
}

impl Browser {
    /// Has the browser kept at `places`.
    #[must_use]
    pub fn at(places: Option<Places>) -> Self {
        Self {
            ready: places.as_ref().is_some_and(|p| p.runtime.ready()),
            places,
            ..Self::default()
        }
    }

    /// One that only remembers what it's asked, for tests.
    #[must_use]
    pub fn pretending(places: Places) -> Self {
        Self {
            ready: true,
            places: Some(places),
            pretend: Some(RefCell::default()),
            ..Self::default()
        }
    }

    /// What a browser that isn't there was asked since the last call.
    #[must_use]
    pub fn take_asked(&self) -> Vec<Ask> {
        self.pretend.as_ref().map(RefCell::take).unwrap_or_default()
    }

    /// Whether it's one that only remembers.
    pub(super) fn pretends(&self) -> bool {
        self.pretend.is_some()
    }

    /// Whether the page shown has the keyboard.
    pub(super) fn has_keyboard(&self) -> bool {
        self.focused
    }

    /// Counts another tab.
    pub(super) fn next_tab(&mut self) -> Tab {
        self.opened += 1;
        self.opened
    }

    /// The number of the last start.
    #[must_use]
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// The tab shown.
    #[must_use]
    pub fn tab(&self) -> Option<&BrowserTab> {
        let shown = self.shown?;
        self.tabs.iter().find(|tab| tab.page.tab == shown)
    }

    /// The tab whose page is on screen.
    pub(super) fn page_seen(&self) -> Option<Tab> {
        let tab = self
            .tab()
            .filter(|_| self.life == Life::On && !self.hidden)?;
        (!tab.is_empty() && tab.page.failed.is_none()).then_some(tab.page.tab)
    }

    fn tab_mut(&mut self, tab: Tab) -> Option<&mut BrowserTab> {
        self.tabs.iter_mut().find(|t| t.page.tab == tab)
    }

    /// Asks the browser for something.
    pub fn ask(&self, ask: &Ask) {
        if let Some(asked) = &self.pretend {
            asked.borrow_mut().push(ask.clone());
        }
        if let Some(running) = &self.running {
            running.ask(ask);
        }
    }

    /// Puts `text` in the page's field that has the keyboard.
    pub fn paste(&self, text: &str) {
        if let Some(running) = &self.running {
            running.paste(text);
        } else {
            self.ask(&Ask::Paste);
        }
    }

    /// Gives the page in `tab` the files at `paths`, or none.
    pub(super) fn choose(&self, tab: Tab, paths: &[String]) {
        if let Some(running) = &self.running {
            running.choose(tab, paths);
        } else {
            self.ask(&Ask::Chosen(tab));
        }
    }

    /// Tells the browser the view's size, when it changed.
    pub fn resize(&mut self, width: i32, height: i32, scale: f32) {
        let size = Some((width, height, scale));
        if width > 0 && height > 0 && self.size != size {
            self.size = size;
            self.ask_size();
        }
    }

    fn ask_size(&self) {
        if let Some((width, height, scale)) = self.size {
            self.ask(&Ask::Size {
                width,
                height,
                scale,
            });
        }
    }

    /// Tells the browser whether its view has the keyboard.
    pub fn focus(&mut self, focused: bool) {
        self.focused = focused;
        self.ask(&Ask::Focus(focused));
    }

    /// Ends the browser's process.
    fn stop(&mut self) {
        self.turn += 1;
        self.finding = None;
        self.pointing.end();
        self.life = Life::Off;
        self.listing = false;
        self.selected.clear();
        self.leaving.retain(|thread| !thread.is_finished());
        if let Some(running) = self.running.take() {
            self.leaving.push(running.close());
        }
    }

    /// Ends the browser as Harlo quits, and waits until it has.
    pub fn shutdown(&mut self) {
        self.stop();
        for thread in self.leaving.drain(..) {
            // A thread that panicked has nothing left to end.
            let _ = thread.join();
        }
    }

    /// Shows `tab`.
    pub(super) fn show(&mut self, tab: Tab) {
        if self.shown != Some(tab) {
            self.end_find();
        }
        self.shown = Some(tab);
        self.selected.clear();
        self.listing = false;
        if self.life == Life::On && self.tab().is_some_and(|t| !t.is_empty()) {
            self.ask(&Ask::Show(tab));
        }
    }

    /// Takes `tab` out, and shows the one beside it if it was shown.
    fn remove(&mut self, tab: Tab) {
        let Some(at) = self.tabs.iter().position(|t| t.page.tab == tab) else {
            return;
        };
        self.tabs.remove(at);
        if self.tabs.iter().all(BrowserTab::is_empty) && self.life != Life::Off {
            self.stop();
        }
        if self.shown == Some(tab) {
            self.shown = None;
            let beside = self.tabs.get(at).or_else(|| self.tabs.last());
            if let Some(beside) = beside.map(|t| t.page.tab) {
                self.show(beside);
            }
        }
    }

    /// Gives the tabs that pages opened numbers of the window's: a browser
    /// that starts counts its own from the beginning again.
    fn renumber(&mut self) {
        for tab in &mut self.tabs {
            let before = tab.page.tab;
            if before >= FIRST_POPUP {
                self.opened += 1;
                tab.page.tab = self.opened;
                self.agents.renumber(before, self.opened);
                if self.shown == Some(before) {
                    self.shown = Some(self.opened);
                }
            }
        }
    }

    /// Takes what the running browser said.
    fn heard(&mut self, heard: Heard) {
        match heard {
            Heard::Selected(text) => self.selected = text,
            Heard::Gone(why) => {
                self.stop();
                self.life = Life::Failed(why.map_or(Failure::Stopped, Failure::Lacks));
            }
            Heard::Told(tell) => self.told(tell),
            // The app takes these before this.
            Heard::Acted(..) | Heard::Picked(..) => {}
        }
    }

    fn told(&mut self, tell: Tell) {
        match tell {
            Tell::Ready => {
                self.life = Life::On;
                self.ask_size();
                self.ask(&Ask::Hidden(self.hidden));
                self.ask(&Ask::Focus(self.focused));
                for tab in self.tabs.iter().filter(|tab| !tab.is_empty()) {
                    self.ask(&Ask::Open(tab.page.tab, tab.page.address.clone()));
                }
                if let Some(shown) = self.shown {
                    self.show(shown);
                }
            }
            Tell::NoGpu => {
                self.stop();
                self.life = Life::Failed(Failure::NoGpu);
            }
            Tell::Busy => {
                self.stop();
                self.life = Life::Failed(Failure::Busy);
            }
            Tell::Page(page) => {
                if let Some(tab) = self.tab_mut(page.tab) {
                    // A page that's left no longer waits for an answer.
                    if page.loading && !tab.page.loading {
                        tab.asking = None;
                    }
                    tab.page = page;
                }
            }
            Tell::Opened { tab, by } => {
                let after = (self.tabs.iter().position(|t| t.page.tab == by))
                    .map_or(self.tabs.len(), |at| at + 1);
                self.tabs.insert(after, BrowserTab::new(tab, String::new()));
                self.agents.follow(by, tab);
                // One that an agent's page opened out of sight stays there.
                if self.shown.is_none_or(|shown| shown == by) {
                    self.show(tab);
                }
            }
            Tell::Closed(tab) => self.remove(tab),
            Tell::Pointer(pointer) => self.pointer = pointer,
            Tell::Listing(listing) => self.listing = listing,
            Tell::Question {
                tab,
                kind,
                text,
                default,
            } => {
                if let Some(tab) = self.tab_mut(tab) {
                    tab.asking = Some(Asking {
                        kind,
                        text,
                        default,
                    });
                }
            }
            Tell::Download(download) => self.notice = Some(download),
            Tell::Caret { x, y, height } => self.caret = (x, y, height),
            Tell::Found { tab, count, at } => {
                if let Some(finding) = self.finding.as_mut().filter(|_| self.shown == Some(tab)) {
                    finding.count = Some(count);
                    // Counting goes on after the place is known.
                    if at > 0 || count == 0 {
                        finding.at = at;
                    }
                }
            }
            Tell::Pointing { tab, under, marks } => self.pointing.told(tab, under, marks),
            // Frames and text go another way, and the end is seen by itself.
            Tell::Frame(_)
            | Tell::Selected
            | Tell::Acted(_)
            | Tell::Picked(_)
            | Tell::Over
            // The app takes these two before this.
            | Tell::Menu(_)
            | Tell::Choose { .. } => {}
        }
    }
}

/// What comes over a channel, as a stream.
pub(super) fn received<T: Send + 'static>(
    from: UnboundedReceiver<T>,
) -> impl Stream<Item = T> + Send + 'static {
    futures_util::stream::unfold(
        from,
        |mut from| async move { Some((from.recv().await?, from)) },
    )
}

/// Where what was typed in the address field leads: an address as it is, or
/// completed, or else a search for it.
#[must_use]
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    // A question mark first asks for a search, as of what looks like an
    // address.
    let (asked, words) = match typed.strip_prefix('?') {
        Some(words) => (true, words.trim()),
        None => (false, typed),
    };
    Some(completed(typed).filter(|_| !asked).unwrap_or_else(|| {
        format!(
            "https://duckduckgo.com/?q={}",
            utf8_percent_encode(words, NON_ALPHANUMERIC)
        )
    }))
}

/// `typed` as an address, completed if need be; `None` when it isn't one.
pub(super) fn completed(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let lower = typed.to_ascii_lowercase();
    if ["http://", "https://", "file:///"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        || lower == "about:blank"
    {
        return Some(typed.to_owned());
    }
    let host = lower.split(['/', '?', '#']).next().unwrap_or_default();
    let name = host
        .rsplit_once(':')
        .filter(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(host, |(name, _)| name);
    let here = name == "localhost"
        || name.ends_with(".localhost")
        || name.parse::<std::net::Ipv4Addr>().is_ok()
        || (name.starts_with('[') && name.ends_with(']'));
    if here {
        // What runs on this computer or network seldom has a certificate.
        return Some(format!("http://{typed}"));
    }
    let named = name.contains('.')
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !typed.contains(char::is_whitespace)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-'));
    named.then(|| format!("https://{typed}"))
}

impl App {
    /// Whether the browser's panel is offered: it's there, and turned on.
    #[must_use]
    pub fn browser_on(&self) -> bool {
        self.preferences.browser && self.browser.places.is_some()
    }

    /// Turns the browser on or off.
    ///
    /// Turning it on downloads Chromium, if it isn't there yet.
    pub(super) fn toggle_browser(&mut self) -> Task<Message> {
        self.preferences.browser = !self.preferences.browser;
        self.browser.cleared = None;
        if self.preferences.browser {
            return Task::batch([self.download_browser(), self.offer_browser()]);
        }
        self.browser.agents.withdraw();
        self.browser.download = None;
        self.browser.getting = None;
        self.browser.error = None;
        self.close_browser();
        if self.maximized == Some(Panel::Browser) {
            self.maximized = None;
        }
        if self.panel == Some(Panel::Browser) {
            self.panel = None;
        }
        Task::none()
    }

    /// Closes every tab, and the browser with them.
    fn close_browser(&mut self) {
        self.browser.stop();
        self.browser.tabs.clear();
        self.browser.shown = None;
        self.browser.notice = None;
    }

    fn download_browser(&mut self) -> Task<Message> {
        let browser = &mut self.browser;
        let Some(places) = &browser.places else {
            return Task::none();
        };
        browser.error = None;
        browser.ready = places.runtime.ready();
        if browser.ready || browser.getting.is_some() || browser.pretend.is_some() {
            return Task::none();
        }
        let archive = places.runtime.archive();
        let fetch = Fetch {
            url: archive.url.to_owned(),
            path: archive.path,
            size: archive.size,
            sha256: Some(archive.sha256.to_owned()),
        };
        let (task, handle) = Task::run(fetch.download(), |step| {
            Message::Browser(BrowserEvent::Downloading(step))
        })
        .abortable();
        browser.download = Some(handle.abort_on_drop());
        browser.getting = Some(Getting::Downloading(0.0));
        task
    }

    /// Unpacks the downloaded archive, off the window's thread.
    fn unpack_browser(&mut self) -> Task<Message> {
        let Some(places) = &self.browser.places else {
            return Task::none();
        };
        let runtime = places.runtime.clone();
        self.browser.getting = Some(Getting::Unpacking(0.0));
        let (steps, told) = tokio::sync::mpsc::unbounded_channel();
        let work = Task::future(async move {
            let unpacked = tokio::task::spawn_blocking(move || {
                runtime.unpack(|step| {
                    // Fails only once nobody looks.
                    let _ = steps.send(step);
                })
            })
            .await;
            let result = match unpacked {
                Ok(result) => result.map_err(|e| format!("Couldn't unpack the browser: {e}")),
                Err(e) => Err(format!("Unpacking stopped: {e}")),
            };
            Message::Browser(BrowserEvent::Unpacked(result))
        });
        Task::batch([
            work,
            Task::run(received(told), |step| {
                Message::Browser(BrowserEvent::Unpacking(step))
            }),
        ])
    }

    /// Starts the browser, with the tabs there are.
    pub(super) fn start_browser(&mut self) -> Task<Message> {
        let browser = &mut self.browser;
        browser.stop();
        browser.renumber();
        browser.life = Life::Starting;
        let turn = browser.turn;
        // One that's still closing has the profile open.
        let leaving = std::mem::take(&mut browser.leaving);
        if browser.pretend.is_some() {
            return Task::none();
        }
        let keys = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    for thread in leaving {
                        let _ = thread.join();
                    }
                    harlo_browser::keeps_keys()
                })
                .await
                .unwrap_or(false)
            },
            move |keeps| Message::Browser(BrowserEvent::KeepsKeys(turn, keeps)),
        );
        let late = Task::future(async move {
            tokio::time::sleep(PATIENCE).await;
            Message::Browser(BrowserEvent::Late(turn))
        });
        Task::batch([keys, late])
    }

    /// Starts the browser's process, with a profile that stays when
    /// `keeps`.
    fn launch_browser(&mut self, keeps: bool) -> Task<Message> {
        let browser = &mut self.browser;
        let Some(places) = &browser.places else {
            return Task::none();
        };
        browser.temporary = !keeps;
        let options = Options {
            runtime: places.runtime.folder(),
            program: places.program.clone(),
            profile: keeps.then(|| places.profile.clone()),
            downloads: places.downloads.clone(),
        };
        let (say, said) = tokio::sync::mpsc::unbounded_channel();
        let screen = browser.screen.clone();
        let started = harlo_browser::Browser::start(
            &options,
            move |heard| {
                // Fails only once the window has gone.
                let _ = say.send(heard);
            },
            // A frame nobody takes is given back.
            move |lent| {
                if let Some(Screen(see)) = &screen {
                    see(lent);
                }
            },
        );
        match started {
            Ok(running) => {
                browser.running = Some(running);
                let turn = browser.turn;
                Task::run(received(said), move |heard| {
                    Message::Browser(BrowserEvent::Heard(turn, heard))
                })
            }
            Err(why) => {
                browser.life = Life::Failed(Failure::Start(why.to_string()));
                Task::none()
            }
        }
    }

    /// Takes the tab shown, or a new one, to what was typed.
    fn browse(&mut self, typed: &str) -> Task<Message> {
        let Some(to) = address(typed) else {
            return Task::none();
        };
        let browser = &mut self.browser;
        let page = Task::effect(Effect::Focus(crate::ids::BROWSER_PAGE));
        let shown = browser.shown.unwrap_or_else(|| {
            browser.opened += 1;
            browser.opened
        });
        let running = browser.life == Life::On;
        if let Some(tab) = browser.tab_mut(shown) {
            let empty = tab.is_empty();
            tab.page.address.clone_from(&to);
            tab.page.loading = true;
            tab.page.failed = None;
            if running {
                browser.ask(&if empty {
                    Ask::Open(shown, to)
                } else {
                    Ask::Go(shown, to)
                });
            }
        } else {
            browser.tabs.push(BrowserTab::new(shown, to.clone()));
            if running {
                browser.ask(&Ask::Open(shown, to));
            }
        }
        browser.show(shown);
        if matches!(browser.life, Life::Off | Life::Failed(_)) {
            return Task::batch([self.start_browser(), page]);
        }
        page
    }

    /// Does `ask` to the tab shown.
    fn ask_shown(&self, ask: impl FnOnce(Tab) -> Ask) {
        if let Some(shown) = self.browser.shown {
            self.browser.ask(&ask(shown));
        }
    }

    /// Handles `event` on the browser, after which agents go on with it.
    pub(super) fn browser_event(&mut self, event: BrowserEvent) -> Task<Message> {
        // Choosing from the page's menu closes it, and the browser going on
        // doesn't.
        let chose = self.picker == Some(Picker::Page)
            && matches!(
                event,
                BrowserEvent::Back
                    | BrowserEvent::Forward
                    | BrowserEvent::Reload
                    | BrowserEvent::Outside
            );
        if chose {
            self.picker = None;
        }
        let task = match event {
            BrowserEvent::Agent(request) => {
                self.agent_asks(request);
                Task::none()
            }
            BrowserEvent::StopAgent => {
                self.stop_agent();
                Task::none()
            }
            BrowserEvent::Heard(turn, Heard::Acted(call, outcome)) => {
                if turn == self.browser.turn {
                    self.agent_did(call, outcome);
                }
                Task::none()
            }
            BrowserEvent::Page(event) => self.page_event(event),
            BrowserEvent::Point(event) => self.point_event(event),
            BrowserEvent::Heard(turn, _) if turn != self.browser.turn => Task::none(),
            BrowserEvent::Heard(_, Heard::Picked(id, picked)) => self.picked(id, *picked),
            BrowserEvent::Heard(_, Heard::Told(Tell::Menu(menu))) => self.page_menu(menu),
            BrowserEvent::Heard(_, Heard::Told(Tell::Choose { tab, what, endings })) => {
                choose(tab, what, &endings)
            }
            event => self.browser_does(event),
        };
        let page = if chose {
            Task::effect(Effect::Focus(crate::ids::BROWSER_PAGE))
        } else {
            Task::none()
        };
        Task::batch([task, page, self.agents_go()])
    }

    /// Handles what isn't an agent's.
    #[expect(
        clippy::too_many_lines,
        reason = "one short arm per event, most of them a line"
    )]
    fn browser_does(&mut self, event: BrowserEvent) -> Task<Message> {
        let browser = &mut self.browser;
        match event {
            BrowserEvent::Download => return self.download_browser(),
            BrowserEvent::StopDownload => {
                // Unpacking isn't stopped: it's over in a moment.
                if browser.download.take().is_some() {
                    browser.getting = None;
                }
            }
            BrowserEvent::Downloading(Download::Progress(part)) => {
                if browser.download.is_some() {
                    browser.getting = Some(Getting::Downloading(part));
                }
            }
            BrowserEvent::Downloading(Download::Done(result)) => {
                if browser.download.take().is_none() {
                    return Task::none();
                }
                match result {
                    Ok(()) => return self.unpack_browser(),
                    Err(why) => {
                        browser.getting = None;
                        browser.error = Some(why);
                    }
                }
            }
            BrowserEvent::Unpacking(part) => {
                if matches!(browser.getting, Some(Getting::Unpacking(_))) {
                    browser.getting = Some(Getting::Unpacking(part));
                }
            }
            BrowserEvent::Unpacked(result) => {
                browser.getting = None;
                browser.ready = result.is_ok();
                browser.error = result.err();
            }
            BrowserEvent::Delete => return self.delete_browser(),
            BrowserEvent::Deleted(result) => {
                browser.ready = (browser.places.as_ref()).is_some_and(|p| p.runtime.ready());
                browser.error = result.err();
            }
            BrowserEvent::KeepsKeys(turn, keeps) => {
                if turn == browser.turn && browser.life == Life::Starting {
                    return self.launch_browser(keeps);
                }
            }
            BrowserEvent::Late(turn) => {
                if turn == browser.turn && browser.life == Life::Starting {
                    browser.stop();
                    browser.life = Life::Failed(Failure::Late);
                }
            }
            BrowserEvent::Heard(turn, heard) => {
                if turn == browser.turn {
                    browser.heard(heard);
                }
            }
            BrowserEvent::NoGpu => browser.told(Tell::NoGpu),
            BrowserEvent::New => {
                // One empty tab is enough.
                let empty = browser.tabs.iter().find(|tab| tab.is_empty());
                let tab = if let Some(empty) = empty {
                    empty.page.tab
                } else {
                    browser.opened += 1;
                    let tab = BrowserTab::new(browser.opened, String::new());
                    browser.tabs.push(tab);
                    browser.opened
                };
                browser.show(tab);
                return Task::effect(Effect::Focus(crate::ids::BROWSER_ADDRESS));
            }
            BrowserEvent::Select(tab) => {
                if browser.tabs.iter().any(|t| t.page.tab == tab) {
                    browser.show(tab);
                }
            }
            BrowserEvent::Close(tab) => {
                browser.ask(&Ask::Close(tab));
                browser.remove(tab);
            }
            BrowserEvent::CloseShown => {
                if let Some(shown) = browser.shown {
                    browser.ask(&Ask::Close(shown));
                    browser.remove(shown);
                }
                return Task::effect(Effect::Focus(if self.browser.tabs.is_empty() {
                    crate::ids::BROWSER_ADDRESS
                } else {
                    crate::ids::BROWSER_PAGE
                }));
            }
            BrowserEvent::Go(typed) => return self.browse(&typed),
            BrowserEvent::Back => self.ask_shown(Ask::Back),
            BrowserEvent::Forward => self.ask_shown(Ask::Forward),
            BrowserEvent::Reload => {
                if browser.tab().is_some_and(|tab| tab.page.loading) {
                    self.ask_shown(Ask::Stop);
                } else {
                    self.ask_shown(Ask::Reload);
                }
            }
            BrowserEvent::Outside => {
                if let Some(tab) = browser.tab()
                    && !tab.page.address.is_empty()
                {
                    let address = tab.page.address.clone();
                    return self.apply(Message::OpenLink(address));
                }
            }
            BrowserEvent::Answer(yes, text) => {
                if let Some(shown) = browser.shown
                    && let Some(tab) = browser.tab_mut(shown)
                    && tab.asking.take().is_some()
                {
                    browser.ask(&Ask::Answer {
                        tab: shown,
                        yes,
                        text,
                    });
                    return Task::effect(Effect::Focus(crate::ids::BROWSER_PAGE));
                }
            }
            BrowserEvent::Restart => {
                if browser.tabs.iter().any(|tab| !tab.is_empty()) {
                    return self.start_browser();
                }
                browser.life = Life::Off;
            }
            BrowserEvent::HideNotice => browser.notice = None,
            BrowserEvent::ShowDownload => {
                if let Some(saved) = browser.notice.take() {
                    return Task::effect(Effect::ShowInFolder(saved.path.into()));
                }
            }
            BrowserEvent::Clear => return self.clear_browser(),
            BrowserEvent::Cleared(result) => browser.cleared = Some(result),
            // Handled before this.
            BrowserEvent::Agent(_)
            | BrowserEvent::StopAgent
            | BrowserEvent::Page(_)
            | BrowserEvent::Point(_) => {}
        }
        Task::none()
    }

    fn delete_browser(&mut self) -> Task<Message> {
        let Some(runtime) = self.browser.places.as_ref().map(|p| p.runtime.clone()) else {
            return Task::none();
        };
        self.close_browser();
        let leaving = std::mem::take(&mut self.browser.leaving);
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    for thread in leaving {
                        let _ = thread.join();
                    }
                    runtime.remove()
                })
                .await
                .unwrap_or_else(|e| Err(std::io::Error::other(e)))
                .map_err(|e| format!("Couldn't delete the browser: {e}"))
            },
            |result| Message::Browser(BrowserEvent::Deleted(result)),
        )
    }

    fn clear_browser(&mut self) -> Task<Message> {
        let Some(profile) = self.browser.places.as_ref().map(|p| p.profile.clone()) else {
            return Task::none();
        };
        self.close_browser();
        self.browser.cleared = None;
        let leaving = std::mem::take(&mut self.browser.leaving);
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    for thread in leaving {
                        let _ = thread.join();
                    }
                    harlo_browser::clear(&profile)
                })
                .await
                .unwrap_or_else(|e| Err(std::io::Error::other(e)))
                .map_err(|e| e.to_string())
            },
            |result| Message::Browser(BrowserEvent::Cleared(result)),
        )
    }

    /// Has the browser rest while its panel isn't on screen.
    pub(super) fn follow_browser(&mut self) {
        let hidden = !self.panel_shown(Panel::Browser);
        if self.browser.hidden != hidden {
            self.browser.hidden = hidden;
            self.browser.ask(&Ask::Hidden(hidden));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn an_address_is_completed_and_the_rest_is_searched_for() {
        let cases = [
            ("https://example.com/a b", "https://example.com/a b"),
            ("HTTP://Example.com", "HTTP://Example.com"),
            (" example.com/path?q=1 ", "https://example.com/path?q=1"),
            ("example.com:8443", "https://example.com:8443"),
            ("localhost:5173/app", "http://localhost:5173/app"),
            ("192.168.1.4", "http://192.168.1.4"),
            ("[::1]:80", "http://[::1]:80"),
            ("about:blank", "about:blank"),
            ("file:///tmp/a.html", "file:///tmp/a.html"),
            ("rust slint", "https://duckduckgo.com/?q=rust%20slint"),
            (
                "what is 1.5?",
                "https://duckduckgo.com/?q=what%20is%201%2E5%3F",
            ),
            ("std::mem", "https://duckduckgo.com/?q=std%3A%3Amem"),
            (
                "javascript:alert(1)",
                "https://duckduckgo.com/?q=javascript%3Aalert%281%29",
            ),
            (
                "chrome://settings",
                "https://duckduckgo.com/?q=chrome%3A%2F%2Fsettings",
            ),
        ];
        for (typed, leads) in cases {
            assert_eq!(address(typed).as_deref(), Some(leads), "{typed}");
        }
        assert_eq!(address("  "), None);
    }
}
