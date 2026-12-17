//! The browser's panel: its tabs, its address and how it's doing, and the
//! frames of the page shown.
//!
//! Frames don't go through the app, as they change nothing else: they come
//! over a channel of their own, and are copied on the window's GPU.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use harlo_browser::wire::{Pointer, Question};
use harlo_browser::{Runtime, Why};
use lucide_icons::Icon;
use slint::{Image, Model as _, ModelRc, VecModel};

use super::{glyph, sync};
use crate::app::App;
use crate::app::browser::{Browser, BrowserTab, Failure, Getting, Life};
use crate::ui::{BrowserView, PointMark, State, Tab};

/// What the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows {
    /// Chromium isn't there yet.
    Getting = 0,
    /// No page.
    Nothing = 1,
    /// A page.
    Page = 2,
    /// Why there's no page.
    Problem = 3,
    /// The browser is starting.
    Starting = 4,
}

/// The panel's tabs.
pub(super) struct BrowserPanel {
    tabs: Rc<VecModel<Tab>>,
    marks: Rc<VecModel<PointMark>>,
}

impl BrowserPanel {
    pub(super) fn new(state: &State<'_>) -> Self {
        let tabs = Rc::new(VecModel::default());
        state.set_browser_tabs(ModelRc::from(Rc::clone(&tabs)));
        let marks = Rc::new(VecModel::default());
        state.set_browser_marks(ModelRc::from(Rc::clone(&marks)));
        Self { tabs, marks }
    }

    /// Shows how the browser is doing.
    pub(super) fn show(&self, app: &App, state: &State<'_>) {
        state.set_browser_on(app.browser_on());
        let browser = &app.browser;
        sync(
            &self.tabs,
            browser
                .tabs
                .iter()
                .map(|tab| entry(tab, browser.shown == Some(tab.page.tab)))
                .collect(),
        );
        sync(&self.marks, marks(app));
        let view = view(app);
        if view.shows != Shows::Page as i32 && state.get_browser_frame_tab() >= 0 {
            // A picture of a page that's gone, and the memory it takes.
            state.set_browser_frame(Image::default());
            state.set_browser_list(Image::default());
            state.set_browser_frame_tab(-1);
        }
        if state.get_browser() != view {
            state.set_browser(view);
        }
    }
}

impl std::fmt::Debug for BrowserPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserPanel")
            .field("tabs", &self.tabs.row_count())
            .field("marks", &self.marks.row_count())
            .finish()
    }
}

/// A tab's number in the UI.
fn number(tab: u32) -> i32 {
    i32::try_from(tab).unwrap_or(-1)
}

fn entry(tab: &BrowserTab, shown: bool) -> Tab {
    Tab {
        key: number(tab.page.tab),
        title: tab.title().into(),
        glyph: glyph(if tab.page.loading {
            Icon::LoaderCircle
        } else {
            Icon::Globe
        }),
        active: shown,
        closable: true,
        tooltip: tab.page.address.as_str().into(),
        ..Tab::default()
    }
}

/// A fraction as a whole percentage.
fn percent(part: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a fraction from 0 to 1 as a whole percentage"
    )]
    let percent = (part.clamp(0.0, 1.0) * 100.0).round() as u32;
    percent
}

/// What getting Chromium is called while it goes on.
#[must_use]
pub fn getting_text(getting: Getting) -> String {
    match getting {
        Getting::Downloading(part) => format!("Downloading the browser… {}%", percent(part)),
        Getting::Unpacking(part) => format!("Unpacking the browser… {}%", percent(part)),
    }
}

/// Why there's no page, and what the button offers.
fn problem(failure: &Failure) -> (&'static str, String, &'static str) {
    match failure {
        Failure::Busy => (
            "The browser is open in another Harlo window",
            "Close it there, then open it here.".to_owned(),
            "Try again",
        ),
        Failure::NoGpu => (
            "This computer can't show the browser",
            if cfg!(target_os = "macos") {
                "Harlo draws pages with the graphics card, through Metal, and here it doesn't \
                 share them that way."
            } else {
                "Harlo draws pages with the graphics card, through Vulkan, and this one doesn't \
                 share them that way."
            }
            .to_owned(),
            "Try again",
        ),
        Failure::Stopped => (
            "The browser stopped",
            "Your tabs are kept, and open again with it.".to_owned(),
            "Start again",
        ),
        Failure::Late => (
            "The browser didn't start",
            "It took too long to get ready.".to_owned(),
            "Try again",
        ),
        Failure::Lacks(Why::Library(name)) => (
            "The browser needs a library that isn't installed",
            format!("Install {name} with your system's package manager, then try again."),
            "Try again",
        ),
        Failure::Lacks(Why::Sandbox) => (
            "This system doesn't let the browser protect you",
            "Its sandbox, which keeps web pages away from your files, isn't allowed here. \
             On Ubuntu, Harlo's .deb package sets that up; the AppImage can't."
                .to_owned(),
            "Try again",
        ),
        Failure::Start(why) => ("The browser didn't start", why.clone(), "Try again"),
    }
}

/// Says how the last download is doing.
fn show_download(view: &mut BrowserView, browser: &Browser) {
    if let Some(saved) = &browser.notice {
        let name = std::path::Path::new(&saved.path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        view.saved = saved.done == Some(true);
        view.notice = match (saved.done, saved.percent) {
            (Some(true), _) => format!("Downloaded {name}"),
            (Some(false), _) => format!("Couldn't download {name}"),
            (None, Some(percent)) => format!("Downloading {name}… {percent}%"),
            (None, None) => format!("Downloading {name}…"),
        }
        .into();
    }
}

/// Says how large the page in `tab` is shown, and what was found in it.
fn show_tools(view: &mut BrowserView, browser: &Browser, tab: &BrowserTab) {
    if !matches!(tab.page.zoom, 0 | 100) {
        view.zoom = format!("{}%", tab.page.zoom).into();
    }
    if let Some(finding) = &browser.finding {
        view.finding = true;
        view.found = match finding.count {
            Some(0) => "None".into(),
            Some(count) => format!("{} of {count}", finding.at).into(),
            None => slint::SharedString::default(),
        };
    }
}

/// The marks on the page shown: of what the message points at, by its
/// numbers there.
fn marks(app: &App) -> Vec<PointMark> {
    let pointing = &app.browser.pointing;
    let open = pointing.noting.as_ref().map(|noting| noting.point.id);
    (app.draft.points.iter().enumerate())
        .filter_map(|(at, point)| {
            let (_, place) = pointing.places.iter().find(|(id, _)| *id == point.id)?;
            Some(PointMark {
                id: i32::try_from(point.id).ok()?,
                number: i32::try_from(at + 1).ok()?,
                words: point.label().into(),
                open: open == Some(point.id),
                x: place.x,
                y: place.y,
                width: place.width,
                height: place.height,
            })
        })
        .collect()
}

/// Says how pointing at the page goes.
fn show_pointing(view: &mut BrowserView, app: &App) {
    let pointing = &app.browser.pointing;
    view.pointing = pointing.on;
    if let Some(problem) = &pointing.problem {
        view.point_problem = problem.as_str().into();
    }
    if let Some((what, place)) = &pointing.under {
        view.under = what.as_str().into();
        view.under_x = place.x;
        view.under_y = place.y;
        view.under_width = place.width;
        view.under_height = place.height;
    }
    if let Some(noting) = &pointing.noting {
        let id = noting.point.id;
        // It goes along when the page scrolls.
        let now = pointing.places.iter().find(|(at, _)| *at == id);
        let place = now.map_or(noting.place, |(_, place)| *place);
        view.note = i32::try_from(id).unwrap_or_default();
        view.note_new = noting.new;
        view.note_what = noting.point.what.as_str().into();
        view.note_text = noting.point.says.as_str().into();
        view.note_x = place.x;
        view.note_y = place.y;
        view.note_width = place.width;
        view.note_height = place.height;
    }
}

fn view(app: &App) -> BrowserView {
    let browser = &app.browser;
    let mut view = BrowserView {
        tab: -1,
        temporary: browser.temporary && browser.life == Life::On,
        pointer: pointer(browser.pointer),
        listing: browser.listing,
        ..BrowserView::default()
    };
    (view.caret_x, view.caret_y, view.caret_height) = browser.caret;
    show_download(&mut view, browser);
    if !browser.ready {
        view.shows = Shows::Getting as i32;
        view.title = if browser.getting.is_some() {
            "Getting the browser ready"
        } else {
            "The browser isn't downloaded yet"
        }
        .into();
        (view.text, view.action) = match (browser.getting, &browser.error) {
            (Some(getting @ Getting::Downloading(_)), _) => {
                (getting_text(getting).into(), "Stop".into())
            }
            (Some(getting), _) => (getting_text(getting).into(), "".into()),
            (None, Some(why)) => (why.into(), "Download again".into()),
            (None, None) => (
                format!(
                    "It's Chromium, {} MB to download.",
                    Runtime::DOWNLOAD / 1_000_000
                )
                .into(),
                "Download".into(),
            ),
        };
        view.getting = browser.getting.is_some();
        return view;
    }
    let Some(tab) = browser.tab() else {
        view.shows = Shows::Nothing as i32;
        return view;
    };
    view.tab = number(tab.page.tab);
    view.address = tab.page.address.as_str().into();
    if let Some(session) = browser.agent_shown() {
        let title = app.title(session);
        view.agent = if title.is_empty() {
            "Used by an agent".to_owned()
        } else {
            format!("Used by the agent of “{title}”")
        }
        .into();
    }
    show_tools(&mut view, browser, tab);
    view.loading = tab.page.loading;
    view.back = tab.page.back;
    view.forward = tab.page.forward;
    if tab.is_empty() {
        view.shows = Shows::Nothing as i32;
        return view;
    }
    if let Life::Failed(failure) = &browser.life {
        let (title, text, action) = problem(failure);
        view.shows = Shows::Problem as i32;
        view.title = title.into();
        view.text = text.into();
        view.action = action.into();
        return view;
    }
    if browser.life != Life::On {
        view.shows = Shows::Starting as i32;
        return view;
    }
    view.shows = Shows::Page as i32;
    show_pointing(&mut view, app);
    if let Some(why) = &tab.page.failed {
        view.failed = true;
        view.title = "This page didn't open".into();
        view.text = plainly(why).into();
        view.action = "Try again".into();
    }
    if let Some(asking) = &tab.asking {
        view.asks = match asking.kind {
            Question::Alert => 1,
            Question::Confirm => 2,
            Question::Prompt => 3,
            Question::Leave => 4,
        };
        view.ask_text = if asking.kind == Question::Leave {
            "Leave this page? What you changed on it may not be saved.".into()
        } else {
            asking.text.as_str().into()
        };
        view.ask_default = asking.default.as_str().into();
    }
    view
}

/// Why a page didn't open, for people: Chromium says it with a code.
fn plainly(why: &str) -> String {
    let said = match why {
        "ERR_NAME_NOT_RESOLVED" => "No site was found at this address.",
        "ERR_INTERNET_DISCONNECTED" | "ERR_NETWORK_CHANGED" | "ERR_ADDRESS_UNREACHABLE" => {
            "The network can't be reached."
        }
        "ERR_CONNECTION_REFUSED" => "Nothing answers at this address.",
        "ERR_CONNECTION_TIMED_OUT" | "ERR_TIMED_OUT" => "The site took too long to answer.",
        "ERR_CONNECTION_RESET" | "ERR_CONNECTION_CLOSED" | "ERR_EMPTY_RESPONSE" => {
            "The site ended the connection without an answer."
        }
        "ERR_UNSAFE_PORT" => "Pages aren't opened from this port, which is kept for other uses.",
        "ERR_TOO_MANY_REDIRECTS" => "The site keeps sending the page elsewhere.",
        _ if why.starts_with("ERR_CERT_") || why.starts_with("ERR_SSL_") => {
            return format!("The connection to the site isn't secure, so it wasn't used ({why}).");
        }
        _ => why,
    };
    said.to_owned()
}

/// A pointer's number in the UI.
fn pointer(pointer: Pointer) -> i32 {
    match pointer {
        Pointer::Arrow => 0,
        Pointer::Hand => 1,
        Pointer::Text => 2,
        Pointer::Wait => 3,
        Pointer::Forbidden => 4,
        Pointer::Grab => 5,
        Pointer::Grabbing => 6,
        Pointer::Cross => 7,
        Pointer::Columns => 8,
        Pointer::Rows => 9,
        Pointer::Hidden => 10,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use frames::connect as connect_frames;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod frames {
    //! The browser's frames, onto the window.

    use std::cell::RefCell;
    use std::error::Error;
    use std::rc::Rc;

    use harlo_browser::{Gpu, Lent};
    use slint::{ComponentHandle as _, GraphicsAPI, Image, RenderingState};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app::browser::Screen;
    use crate::ui::{AppWindow, State};

    /// Draws the browser's frames in `window` from now on, and returns
    /// where they go. `cannot` is called for one that can't be drawn.
    pub fn connect(window: &AppWindow, cannot: impl Fn() + 'static) -> Screen {
        let gpu = Rc::new(RefCell::new(None));
        let found = Rc::clone(&gpu);
        // Without it no frame can be drawn, which the first one tells.
        let _ = window
            .window()
            .set_rendering_notifier(move |when, api| match when {
                RenderingState::RenderingSetup => {
                    if let GraphicsAPI::WGPU30 { device, queue, .. } = api {
                        *found.borrow_mut() = Gpu::new(device, queue);
                    }
                }
                RenderingState::RenderingTeardown => *found.borrow_mut() = None,
                _ => {}
            });
        let (lend, frames) = unbounded_channel();
        // Fails only without the window's event loop, which is about to run.
        let _ = slint::spawn_local(draw(window.as_weak(), gpu, frames, cannot));
        Screen::new(move |frame| {
            // Fails only once the window has gone.
            let _ = lend.send(frame);
        })
    }

    async fn draw(
        window: slint::Weak<AppWindow>,
        gpu: Rc<RefCell<Option<Gpu>>>,
        mut frames: UnboundedReceiver<Lent>,
        cannot: impl Fn(),
    ) {
        while let Some(frame) = frames.recv().await {
            let Some(window) = window.upgrade() else {
                return;
            };
            if let Err(why) = put(&window, gpu.borrow().as_ref(), &frame) {
                eprintln!("harlo: couldn't draw the browser's frame: {why}");
                cannot();
            }
        }
    }

    /// Copies a frame, and shows it.
    fn put(window: &AppWindow, gpu: Option<&Gpu>, lent: &Lent) -> Result<(), Box<dyn Error>> {
        let gpu = gpu.ok_or("the window's graphics card doesn't take it")?;
        let image = Image::try_from(gpu.take(lent)?)?;
        let state = window.global::<State>();
        if let Some((x, y)) = lent.frame.list {
            state.set_browser_list(image);
            state.set_browser_list_x(x);
            state.set_browser_list_y(y);
        } else {
            state.set_browser_frame(image);
            state.set_browser_frame_tab(super::number(lent.frame.tab));
        }
        Ok(())
    }
}
