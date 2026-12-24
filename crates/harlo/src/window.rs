//! Runs the window: builds the app, connects the window's callbacks to
//! messages, runs the work the app asks for, and shows the result.
//!
//! Everything about the app happens on the window's thread. A callback turns
//! into a [`Message`] and goes through [`App::update`] at once; the tasks it
//! returns run on the [`Runtime`]'s pool, and their messages and effects come
//! back over a channel. After each batch, the window shows the app as it is.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use harlo_browser::wire::{Ask, Button, Held, Place};
use harlo_core::hosting::Service;
use harlo_core::layout::Store;
use harlo_core::server::{Location, NoteScope, PermissionReply};
use slint::winit_030::{EventResult, WinitWindowAccessor as _, winit::event::WindowEvent};
use slint::{ComponentHandle as _, Model as _};

use crate::app::Load;
use crate::app::browser::{Browser, BrowserEvent, Places};
use crate::app::browser_page::PageEvent;
use crate::app::browser_points::PointEvent;
use crate::app::{
    self, App, ChangesEvent, ContextEvent, DialogEvent, DragEvent, Edge, FilesEvent, MemoryEvent,
    Message, NotesEvent, Panel, ProjectEvent, ProviderEvent, ProviderPage, RowAt, RowEvent,
    ScheduleEvent, SchedulePage, SheetEvent, TerminalEvent, UpdateEvent,
};
use crate::keys::KeyPress;
use crate::model::{self, Picker};
use crate::options::Options;
use crate::page_keys::page_key;
use crate::present::{self, Presenter};
use crate::runtime::Runtime;
use crate::task::{Action, Effect};
use crate::term::{self, Key, Mods};
use crate::text::Edit;
use crate::timeline::Event as TimelineEvent;
use crate::ui::{AppWindow, Logic, PageHeld, Requests, RowKind};

/// Why the window couldn't run.
#[derive(Debug)]
pub enum RunError {
    /// The window couldn't be made, or its event loop failed.
    Window(slint::PlatformError),
    /// The pool for background work couldn't start.
    Runtime(std::io::Error),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Window(e) => write!(f, "the window failed: {e}"),
            Self::Runtime(e) => write!(f, "couldn't start background work: {e}"),
        }
    }
}

impl std::error::Error for RunError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Window(e) => Some(e),
            Self::Runtime(e) => Some(e),
        }
    }
}

impl From<slint::PlatformError> for RunError {
    fn from(e: slint::PlatformError) -> Self {
        Self::Window(e)
    }
}

/// The app with what runs it, shared by the window's callbacks.
struct Shell {
    app: App,
    /// Runs the app's tasks; tests leave it out, and the tasks wait in
    /// `kept` for the test to run or drop.
    runtime: Option<Runtime<Message>>,
    kept: Vec<crate::task::Task<Message>>,
    presenter: Presenter,
    window: slint::Weak<AppWindow>,
    /// The tray icon, while the desktop shows one; tests have none.
    tray: Option<crate::tray::Tray>,
}

/// The shell, and messages that arrived while it was busy.
///
/// A callback can fire while the window is being updated (setting a field's
/// text moves its cursor, say). Its message waits here, and the update in
/// progress takes it before it finishes.
struct Controller {
    shell: RefCell<Shell>,
    waiting: RefCell<VecDeque<Message>>,
    /// Every message dispatched, kept only for tests.
    log: Option<RefCell<Vec<Message>>>,
}

impl Controller {
    fn close_requested(&self) -> slint::CloseRequestResponse {
        let keep = self
            .shell
            .try_borrow()
            .is_ok_and(|shell| shell.app.tray && shell.app.preferences.keep_in_tray);
        if keep {
            slint::CloseRequestResponse::HideWindow
        } else {
            // Keep the window around for a possible save question or error.
            self.dispatch(Message::Quit);
            slint::CloseRequestResponse::KeepWindowShown
        }
    }

    /// Applies `message` and every message waiting, then shows the result.
    fn dispatch(&self, message: Message) {
        if let Some(log) = &self.log {
            log.borrow_mut().push(message.clone());
        }
        self.waiting.borrow_mut().push_back(message);
        let Ok(mut shell) = self.shell.try_borrow_mut() else {
            // The update in progress takes it.
            return;
        };
        shell.drain(&self.waiting);
    }

    /// Makes a message from the app as it is, if there is one, and applies it.
    fn dispatch_with(&self, make: impl FnOnce(&App) -> Option<Message>) {
        let message = match self.shell.try_borrow() {
            Ok(shell) => make(&shell.app),
            Err(_) => None,
        };
        if let Some(message) = message {
            self.dispatch(message);
        }
    }

    /// Applies what came back from background work, then shows the result.
    fn receive(&self, actions: Vec<Action<Message>>) {
        let mut effects = Vec::new();
        for action in actions {
            match action {
                Action::Output(message) => self.waiting.borrow_mut().push_back(message),
                Action::Effect(effect) => effects.push(effect),
            }
        }
        if let Ok(mut shell) = self.shell.try_borrow_mut() {
            shell.drain(&self.waiting);
            if let Some(window) = shell.window.upgrade() {
                for effect in effects {
                    perform(&window, effect);
                }
            }
        }
    }
}

impl Shell {
    /// Applies the waiting messages, shows the app, and repeats while
    /// showing it brought more.
    fn drain(&mut self, waiting: &RefCell<VecDeque<Message>>) {
        loop {
            loop {
                let next = waiting.borrow_mut().pop_front();
                let Some(message) = next else {
                    break;
                };
                if *TRACE {
                    eprintln!("harlo: {}", kind(&message));
                }
                let task = self.app.update(message);
                if let Some(runtime) = &self.runtime {
                    runtime.spawn(task);
                } else if !task.is_none() {
                    self.kept.push(task);
                }
            }
            if let Some(window) = self.window.upgrade() {
                let began = TRACE.then(std::time::Instant::now);
                self.presenter.present(&self.app, &window);
                if let Some(began) = began {
                    eprintln!(
                        "harlo: shown in {:.1} ms",
                        began.elapsed().as_secs_f64() * 1e3
                    );
                }
            }
            if let Some(tray) = &mut self.tray {
                tray.show(
                    crate::tray::summary(&self.app),
                    self.app.preferences.tray_icon,
                );
            }
            if waiting.borrow().is_empty() {
                break;
            }
        }
    }
}

/// Whether to print each message's kind to stderr (`HARLO_TRACE=1`), and how
/// long showing the app took after it, to see what the window was doing
/// around Slint's own warnings or while it felt slow.
static TRACE: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("HARLO_TRACE").is_some_and(|v| v == "1"));

/// A message's kind: its name, without what it carries.
fn kind(message: &Message) -> String {
    let full = format!("{message:?}");
    let end = full.find(['(', ' ', '{']).unwrap_or(full.len());
    full[..end].to_owned()
}

/// Carries out an effect in the window.
fn perform(window: &AppWindow, effect: Effect) {
    let requests = window.global::<Requests>();
    match effect {
        Effect::Focus(target) => {
            requests.set_focus(target.into());
            requests.set_focus_serial(requests.get_focus_serial().wrapping_add(1));
        }
        Effect::ScrollTo { list, y } => {
            requests.set_scroll(list.into());
            requests.set_scroll_y(y);
            requests.set_scroll_serial(requests.get_scroll_serial().wrapping_add(1));
        }
        Effect::ToEnd(list) | Effect::Reveal(list) => {
            requests.set_scroll(list.into());
            requests.set_scroll_y(f32::INFINITY);
            requests.set_scroll_serial(requests.get_scroll_serial().wrapping_add(1));
        }
        Effect::Raise => raise(window),
        Effect::RevealPrompt(id) => {
            let Some(index) = window
                .global::<crate::ui::State>()
                .get_prompt_marks()
                .iter()
                .position(|mark| mark.key == id.as_str())
                .and_then(|index| i32::try_from(index).ok())
            else {
                return;
            };
            requests.set_prompt_index(index);
            requests.set_prompt(id.into());
            requests.set_prompt_serial(requests.get_prompt_serial().wrapping_add(1));
        }
        Effect::ShowInFolder(path) => {
            // A folder that can't be opened leaves nothing to show.
            if let Some(folder) = path.parent() {
                let _ = open::that_detached(folder);
            }
        }
        Effect::OpenFolder(folder) => {
            // A folder that can't be opened leaves nothing to show.
            let _ = open::that_detached(folder);
        }
        Effect::Quit => {
            // Fails only once the event loop has ended, which is the aim.
            let _ = slint::quit_event_loop();
        }
        Effect::Play(sound) => crate::sounds::play(sound),
    }
}

/// Builds the app as `options` say: the servers to follow, and the layout
/// saved last time.
fn boot(options: &Options) -> App {
    let locations = options.locations();
    // Without a saved layout the default one shows. When what was saved
    // can't be read, nothing is saved over it.
    let store = Store::user();
    let mut unread = None;
    let (layout, mut preferences) = store
        .as_ref()
        .map(|store| Ok((store.load()?, store.load_preferences()?)))
        .transpose()
        .unwrap_or_else(|e: harlo_core::layout::Error| {
            unread = Some(format!(
                "Harlo couldn't read its settings, so it shows the usual ones and saves none until it's started again: {e}."
            ));
            None
        })
        .unwrap_or_default();
    if unread.is_some() {
        // It isn't the first start: the setup guide would only cover what
        // went wrong.
        preferences.setup_done = true;
    }
    // The server given with `--server`, else Harlo's on this computer.
    let location = match locations.last() {
        Some(server @ Location::Server { .. }) => server.clone(),
        _ => Location::Local,
    };
    let mut app = App::new(location, locations, layout)
        .with_preferences(preferences)
        .notifying();
    let is_read = unread.is_none();
    app.send_error = unread;
    app.config_folder = harlo_core::config::folder();
    // Theme files the person put beside the config. The folder may hold
    // files of other kinds, which are left out without a word.
    if let Some(folder) = &app.config_folder {
        let _not_themes = app.import_themes(&folder.join(crate::app::THEMES_FOLDER));
    }
    app.ssh_config = harlo_core::ssh::config_file();
    app.server_program = harlo_core::server::server_for_others();
    app.git_config = harlo_core::git::Global::new();
    app.hosting = Some(harlo_core::hosting::Hosting::new());
    app.opens_pages = true;
    app.browser = Browser::at(Places::user());
    if app.panel == Some(Panel::Browser) && !app.browser_on() {
        // Open when Harlo last closed, and turned off or gone since.
        app.panel = None;
    }
    app.updates.kind = harlo_core::updates::InstallKind::current();
    // An AppImage's own file, not the program inside it, which is mounted
    // somewhere new each time.
    app.autostart = harlo_core::autostart::folder()
        .zip(harlo_core::updates::this_program())
        .map(|(folder, program)| app::Autostart {
            on: harlo_core::autostart::enabled(&folder),
            folder,
            program,
        });
    match store {
        Some(store) if is_read => app.saving_to(store),
        Some(store) => app.saving_notes_to(store),
        None => app,
    }
}

/// Makes the window the user sees, with its menus in the system's bar on a
/// Mac.
///
/// The menus are for this window only: a test's has no system around it to
/// show them, and would draw them inside itself.
fn real_window() -> Result<AppWindow, slint::PlatformError> {
    let window = AppWindow::new()?;
    window
        .global::<crate::ui::Keyboard>()
        .set_menu_bar(cfg!(target_os = "macos"));
    Ok(window)
}

/// Opens the window and runs until it closes.
///
/// # Errors
///
/// Returns an error if the window can't be made, its event loop fails, or
/// the pool for background work can't start.
pub fn run(options: &Options) -> Result<(), RunError> {
    // A Harlo already running shows its window instead.
    let asked = if options.setup {
        crate::instance::Command::Setup
    } else {
        crate::instance::Command::Show
    };
    let start = crate::instance::socket_path().map(|path| crate::instance::start(&path, asked));
    let claim = match start {
        Some(Ok(crate::instance::Start::There(pid))) => {
            eprintln!("harlo: already running (process {pid}); showed its window.");
            return Ok(());
        }
        Some(Ok(crate::instance::Start::Here(claim))) => Some(claim),
        // One that doesn't answer, or no place for the socket.
        Some(Err(_)) | None => None,
    };
    let window = real_window()?;
    // The menu entry's name (harlo.desktop), so the desktop shows its icon.
    slint::set_xdg_app_id("harlo")?;
    let (runtime, mut actions) = Runtime::new().map_err(RunError::Runtime)?;
    // What's chosen in the tray, or asked by a later launch, arrives as
    // background work's results do.
    let sender = runtime.sender();
    let later = runtime.sender();
    let mut app = boot(options);
    let tray = crate::tray::Tray::start(app.preferences.tray_icon, move |choice| {
        let actions = match choice {
            crate::tray::Choice::Show => vec![Action::Effect(Effect::Raise)],
            crate::tray::Choice::Open(id) => vec![
                Action::Effect(Effect::Raise),
                Action::Output(Message::OpenSession(id)),
            ],
            crate::tray::Choice::Quit => vec![Action::Output(Message::Quit)],
        };
        for action in actions {
            // Fails only once the window has gone.
            let _ = sender.send(action);
        }
    })
    .ok();
    app.tray = tray.is_some();
    crate::theme::apply(&window, &app.tokens, &app.theme().id);
    let start = app.start();
    runtime.spawn(start);
    let presenter = Presenter::new(&window);
    let controller = Rc::new(Controller {
        shell: RefCell::new(Shell {
            app,
            runtime: Some(runtime),
            kept: Vec::new(),
            presenter,
            window: window.as_weak(),
            tray,
        }),
        waiting: RefCell::new(VecDeque::new()),
        log: None,
    });
    connect(&window, &controller);
    watch_focus(&window, &controller);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    connect_browser_frames(&window, &controller);
    let receiver = Rc::clone(&controller);
    slint::spawn_local(async move {
        while let Some(action) = actions.recv().await {
            let mut batch = vec![action];
            while let Ok(more) = actions.try_recv() {
                batch.push(more);
            }
            receiver.receive(batch);
        }
    })
    .map_err(|e| RunError::Window(slint::PlatformError::Other(e.to_string())))?;
    // Later launches come to this window. Without the socket Harlo still
    // runs; a later launch then starts another one.
    let _listener = claim.and_then(|claim| {
        let listener = claim.listen(move |command| {
            let mut actions = vec![Action::Effect(Effect::Raise)];
            if command == crate::instance::Command::Setup {
                actions.push(Action::Output(Message::Sheet(SheetEvent::OpenSetup)));
            }
            for action in actions {
                // Fails only once the window has gone.
                let _ = later.send(action);
            }
        });
        listener.ok()
    });
    // The guide opens on the first start, and for `--setup`.
    if options.setup || !controller.shell.borrow().app.preferences.setup_done {
        controller.dispatch(Message::Sheet(SheetEvent::OpenSetup));
    }
    // Closing the window leaves Harlo in the tray, when there is one and
    // the user wants it; otherwise it quits.
    let closing = Rc::clone(&controller);
    window
        .window()
        .on_close_requested(move || closing.close_requested());
    // Show the app before the first message arrives.
    controller.dispatch(Message::Resized(crate::fit::WINDOW.0, crate::fit::WINDOW.1));
    window.show()?;
    let result = slint::run_event_loop_until_quit();
    // Remote creations may still be waiting for their PTY IDs. Let their
    // owning tasks finish cleanup before dropping the runtime and tunnels.
    let mut shell = controller.shell.borrow_mut();
    if let Some(handle) = shell.runtime.as_ref().map(Runtime::handle) {
        handle.block_on(shell.app.terminals.shutdown());
    }
    shell.app.browser.shutdown();
    result?;
    Ok(())
}

/// Tells the app when the window gets or loses the focus.
fn watch_focus(window: &AppWindow, controller: &Rc<Controller>) {
    let focus = Rc::clone(controller);
    let weak = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        if let WindowEvent::Focused(focused) = event {
            focus.dispatch(Message::Focused(*focused));
            // A button let go while another window has the pointer is never
            // reported here: a drag must not go on scrolling by itself.
            if !focused && let Some(window) = weak.upgrade() {
                window.global::<crate::ui::Reading>().set_dragging(false);
            }
        }
        EventResult::Propagate
    });
}

/// Shows `window` again, out of the taskbar if minimized, and asks the
/// desktop to focus it (which a desktop may decline, flashing it instead).
fn raise(window: &AppWindow) {
    // Showing a shown window does nothing; a failure leaves it as it was.
    let _ = window.show();
    window.window().with_winit_window(|winit| {
        winit.set_minimized(false);
        winit.focus_window();
    });
}

/// Drives a window from an app without running the app's tasks, and keeps
/// every message the window sends: for UI tests.
///
/// The window's callbacks and the shown state are the real ones; the
/// requests to the server and the disk that the app's tasks would make
/// don't happen unless the test takes the tasks and runs them.
#[derive(Clone)]
pub struct Driver {
    controller: Rc<Controller>,
}

impl fmt::Debug for Driver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Driver").finish_non_exhaustive()
    }
}

impl Driver {
    /// Connects `window` to `app` and shows it at `size`.
    #[must_use]
    pub fn new(window: &AppWindow, app: App, size: (f32, f32)) -> Self {
        crate::theme::apply(window, &app.tokens, &app.theme().id);
        let presenter = Presenter::new(window);
        let controller = Rc::new(Controller {
            shell: RefCell::new(Shell {
                app,
                runtime: None,
                kept: Vec::new(),
                presenter,
                window: window.as_weak(),
                tray: None,
            }),
            waiting: RefCell::new(VecDeque::new()),
            log: Some(RefCell::new(Vec::new())),
        });
        connect(window, &controller);
        window
            .window()
            .set_size(slint::LogicalSize::new(size.0, size.1));
        controller.dispatch(Message::Resized(size.0, size.1));
        let driver = Self { controller };
        let _ = driver.take_messages();
        driver
    }

    /// The app as it is now.
    ///
    /// # Panics
    ///
    /// Panics if called from inside a window callback, while the app updates.
    #[must_use]
    pub fn app(&self) -> std::cell::Ref<'_, App> {
        std::cell::Ref::map(self.controller.shell.borrow(), |shell| &shell.app)
    }

    /// Applies `message` as if a task had sent it, and shows the result.
    pub fn send(&self, message: Message) {
        self.controller.dispatch(message);
    }

    /// Carries out `effect` on the window, as the window's runtime does
    /// when a task asks for it.
    pub fn perform(&self, effect: Effect) {
        let window = self.controller.shell.borrow().window.upgrade();
        if let Some(window) = window {
            perform(&window, effect);
        }
    }

    /// The tasks the app started since the last call, oldest first, for
    /// the test to run.
    #[must_use]
    pub fn take_tasks(&self) -> Vec<crate::task::Task<Message>> {
        std::mem::take(&mut self.controller.shell.borrow_mut().kept)
    }

    /// The messages sent since the last call, oldest first.
    #[must_use]
    pub fn take_messages(&self) -> Vec<Message> {
        self.controller
            .log
            .as_ref()
            .map(|log| std::mem::take(&mut *log.borrow_mut()))
            .unwrap_or_default()
    }
}

/// The center tab at `index`, as the UI numbers its tabs.
fn document(app: &App, index: i32) -> Option<app::Document> {
    app.documents()
        .into_iter()
        .nth(usize::try_from(index).ok()?)
}

/// The page over the window the UI numbers `number`.
fn sheet_of(number: i32) -> Option<app::Sheet> {
    match number {
        1 => Some(app::Sheet::Stats),
        2 => Some(app::Sheet::Settings),
        _ => None,
    }
}

/// The section of Settings the UI numbers `number`.
fn section_of(number: i32) -> Option<app::Section> {
    app::Section::ALL
        .get(usize::try_from(number).ok()?)
        .copied()
}

/// The Claude subscription step the UI numbers `number`.
fn claude_action_of(number: i32) -> Option<app::ClaudeAction> {
    match number {
        0 => Some(app::ClaudeAction::Install),
        1 => Some(app::ClaudeAction::SignIn),
        2 => Some(app::ClaudeAction::Connect),
        3 => Some(app::ClaudeAction::Disconnect),
        4 => Some(app::ClaudeAction::Check),
        _ => None,
    }
}

/// The Settings action that opens the menu of models for new sessions;
/// the Claude actions number from 0.
pub const CHOOSE_DEFAULT_MODEL: i32 = 10;

/// The Settings button that downloads the browser.
pub const BROWSER_DOWNLOAD: i32 = 125;

/// The Settings button that stops downloading it.
pub const BROWSER_STOP: i32 = 126;

/// The Settings button that deletes the browser's files.
pub const BROWSER_DELETE: i32 = 127;

/// The Settings button that removes what sites keep in the browser.
pub const BROWSER_CLEAR: i32 = 128;

/// The Settings button that opens the setup guide.
pub const OPEN_SETUP: i32 = 11;

/// The Settings button that sends a test notification.
pub const TEST_NOTICE: i32 = 13;

/// The Settings button that opens the menu of models for the shown
/// project's new sessions.
pub const CHOOSE_PROJECT_MODEL: i32 = 14;

/// The Settings button that lets the server choose the shown project's model
/// again.
pub const DEFAULT_PROJECT_MODEL: i32 = 15;

/// The Settings button that chooses an image for the shown project's icon.
pub const CHOOSE_ICON: i32 = 16;

/// The Settings button that removes the shown project's icon image.
pub const CLEAR_ICON: i32 = 17;

/// The Settings button that removes one of the shown project's worktrees,
/// by its place.
pub const REMOVE_WORKTREE: i32 = 18;

/// The Settings button that removes a worktree with changes, by its place.
pub const FORCE_REMOVE_WORKTREE: i32 = 19;

/// The Settings button that removes the shown project from Harlo.
pub const HIDE_PROJECT: i32 = 20;

/// A project in Settings → Projects' list, by its place, which shows its
/// settings.
pub const PICK_PROJECT: i32 = 21;

/// The Settings button that goes back to the list of projects.
pub const ALL_PROJECTS: i32 = 22;

/// The Settings button that chooses the model writing commit messages.
pub const CHOOSE_COMMIT_MODEL: i32 = 23;

/// The Settings button that lets the server's default write them again.
pub const DEFAULT_COMMIT_MODEL: i32 = 24;

/// The Settings button that signs in to the hosting service numbered by
/// its item.
pub const SIGN_IN: i32 = 25;

/// The Settings button that signs out of the service numbered by its item.
pub const SIGN_OUT: i32 = 26;

/// The Settings button that stops the sign-in going on.
pub const CANCEL_SIGN_IN: i32 = 27;

/// The Settings button that copies the one-time code and opens its page.
pub const OPEN_SIGN_IN_PAGE: i32 = 28;

/// The Settings button that starts a new schedule.
pub const NEW_SCHEDULE: i32 = 29;

/// The Settings button that goes back to the list of schedules.
pub const ALL_SCHEDULES: i32 = 30;

/// The Settings row that opens the schedule numbered by its item, in the
/// list's order.
pub const PICK_SCHEDULE: i32 = 31;

/// The Settings button that pauses the schedule shown.
pub const PAUSE_SCHEDULE: i32 = 32;

/// The Settings button that resumes the schedule shown.
pub const RESUME_SCHEDULE: i32 = 33;

/// The Settings button that deletes the schedule shown, asking once.
pub const DELETE_SCHEDULE: i32 = 34;

/// The Settings button that creates the new schedule.
pub const CREATE_SCHEDULE: i32 = 35;

/// The Settings button that picks the new schedule's project.
pub const CHOOSE_SCHEDULE_FOLDER: i32 = 36;

/// The Settings button that picks the session the new schedule's prompt
/// goes to.
pub const CHOOSE_SCHEDULE_SESSION: i32 = 37;

/// The Settings row that opens the sign-in page of the provider numbered
/// by its item, in the server's list of integrations.
pub const OPEN_PROVIDER: i32 = 38;

/// The Settings button that goes back to the list of providers.
pub const ALL_PROVIDERS: i32 = 39;

/// The Settings button that uses the sign-in method numbered by its item.
pub const USE_SIGN_IN_METHOD: i32 = 40;

/// The Settings button that signs in with the method in use.
pub const SIGN_IN_PROVIDER: i32 = 41;

/// The Settings button that opens a browser sign-in's page again.
pub const OPEN_PROVIDER_PAGE: i32 = 42;

/// The Settings button that finishes a browser sign-in with the code typed.
pub const FINISH_SIGN_IN: i32 = 43;

/// The Settings button that stops a sign-in that has started.
pub const CANCEL_PROVIDER_SIGN_IN: i32 = 44;

/// The Settings button that removes the shown provider's connection
/// numbered by its item, asking once.
pub const REMOVE_CREDENTIAL: i32 = 45;

/// The Settings button that picks a provider to sign in to.
pub const ADD_PROVIDER: i32 = 46;

/// The Settings row that opens the page under a section numbered by its
/// item, in [`app::Under::ALL`].
pub const OPEN_UNDER: i32 = 123;

/// The Settings button that goes back from such a page to its section's.
pub const BACK_TO_SECTION: i32 = 124;

/// The Settings rows that open the pages under the list of providers: the
/// providers to connect, a Claude plan, and what accounts tell of limits.
pub const BROWSE_PROVIDERS: i32 = 120;
/// See [`BROWSE_PROVIDERS`].
pub const OPEN_CLAUDE_PLAN: i32 = 121;
/// See [`BROWSE_PROVIDERS`].
pub const OPEN_PROVIDER_USAGE: i32 = 122;

/// The Settings button that opens the shown provider's page numbered by
/// its item: 0 where keys are made, 1 its prices.
pub const OPEN_PROVIDER_LINK: i32 = 87;

/// The Settings button that removes the saved approval numbered by its item.
pub const REMOVE_APPROVAL: i32 = 47;

/// The Settings row that shows the MCP server numbered by its item, in the
/// server's list.
pub const OPEN_MCP: i32 = 48;

/// The Settings button back from an MCP server's page, or from adding one.
pub const ALL_MCP: i32 = 49;

/// The Settings button that connects the shown MCP server (item 1) or
/// disconnects it (item 0).
pub const CONNECT_MCP: i32 = 50;

/// The Settings button that turns the shown MCP server off (item 1) or on
/// (item 0) in the config.
pub const TURN_OFF_MCP: i32 = 51;

/// The Settings button that removes the shown MCP server, asking once.
pub const REMOVE_MCP: i32 = 52;

/// The Settings button that shows the catalog and the form for a new MCP
/// server.
pub const ADD_MCP: i32 = 53;

/// The Settings button that adds the catalog's MCP server numbered by its
/// item.
pub const ADD_OFFERED_MCP: i32 = 54;

/// The Settings button that adds the MCP server the form describes.
pub const SAVE_MCP: i32 = 55;

/// The Settings button that opens the sign-in of the shown MCP server.
pub const SIGN_IN_MCP: i32 = 56;

/// The Settings button that downloads dictation's speech model.
pub const DOWNLOAD_VOICE: i32 = 59;

/// The Settings button that stops the speech model's download.
pub const STOP_VOICE_DOWNLOAD: i32 = 60;

/// The Settings button that opens the menu of dictation's languages.
pub const CHOOSE_VOICE_LANGUAGE: i32 = 61;

/// The Settings button that opens the menu of microphones.
pub const CHOOSE_MICROPHONE: i32 = 92;

/// The Settings button that installs or updates the engine numbered by
/// its item.
pub const INSTALL_ENGINE: i32 = 62;

/// The Settings button that stops what is happening to the engine
/// numbered by its item, such as its install.
pub const STOP_ENGINE_INSTALL: i32 = 63;

/// The Settings button that starts or stops the server of the engine
/// numbered by its item.
pub const ENGINE_SERVER: i32 = 64;

/// The Settings button that gets the offered model numbered by its item.
pub const GET_LOCAL_MODEL: i32 = 65;

/// The Settings button that stops getting a model.
pub const STOP_LOCAL_MODEL: i32 = 66;

/// The Settings button that has the chosen engine serve the model
/// numbered by its item.
pub const SERVE_LOCAL_MODEL: i32 = 67;

/// The Settings button that forgets the other computer numbered by its
/// item.
pub const REMOVE_COMPUTER: i32 = 69;

/// The step of Settings → Phone's button that shows a new pairing code.
pub const PAIR_PHONE: i32 = 70;

/// The step of a paired phone's Remove button; the item numbers the phone.
pub const REMOVE_PHONE: i32 = 71;

/// The step of the button that sends a test notification.
pub const TEST_PHONE: i32 = 72;

/// The Settings button that opens the menu of interface fonts.
pub const CHOOSE_INTERFACE_FONT: i32 = 73;

/// The Settings button that opens the menu of code fonts.
pub const CHOOSE_CODE_FONT: i32 = 74;

/// The About button that opens the page numbered by its item in
/// [`ABOUT_LINKS`].
pub const OPEN_ABOUT_LINK: i32 = 75;

/// The About button that shows or hides the colour themes' licence.
pub const THEME_LICENCE: i32 = 76;

/// The Notifications button that shows or hides the names a template fills in.
pub const TEMPLATE_WORDS: i32 = 77;

/// The Settings button that opens the menu of sounds for the event
/// numbered by its item, in [`harlo_core::notifications::Kind::ALL`].
pub const CHOOSE_SOUND: i32 = 78;

/// The About button that shows or hides the event sounds' licence.
pub const SOUND_LICENCE: i32 = 79;

/// The Models button that lists every model, or only those the model
/// menus offer.
pub const ALL_MODELS: i32 = 109;

/// The Server button that adds and follows the SSH config's host numbered
/// by its item.
pub const FOLLOW_SSH_HOST: i32 = 80;

/// The Server button that installs this computer's `harlo-server` on the
/// computer followed.
pub const INSTALL_SERVER_THERE: i32 = 106;

/// The Server button that stops installing it.
pub const STOP_SERVER_INSTALL: i32 = 107;

/// The Server button that puts this computer's `harlo-server` in place of
/// the one on the computer followed, and restarts the server there.
pub const UPDATE_SERVER_THERE: i32 = 108;

/// The Settings button that has agents reach the shown MCP server's tools
/// through scripts (item 1) or as tools listed one by one (item 0).
pub const MCP_SCRIPTS: i32 = 81;

/// Settings → Schedules: open the shown schedule's session.
pub const OPEN_SCHEDULE_SESSION: i32 = 82;

/// The Settings row that shows the plugin numbered by its item, in the
/// server's list.
pub const OPEN_PLUGIN: i32 = 93;

/// The Settings button back from a plugin's page.
pub const ALL_PLUGINS: i32 = 94;

/// The Settings button that allows what the shown plugin asks for.
pub const APPROVE_PLUGIN: i32 = 95;

/// The Settings button that moves the shown plugin to its newest commit.
pub const UPDATE_PLUGIN: i32 = 96;

/// The Settings button that fetches the shown plugin where it's missing.
pub const INSTALL_PLUGIN: i32 = 97;

/// The Settings button that turns the shown plugin on (item 1) or off
/// (item 0); with 2 added, About's In use row has it, not the State row.
pub const SWITCH_PLUGIN: i32 = 98;

/// The Settings button that removes the shown plugin, asking once.
pub const REMOVE_PLUGIN: i32 = 99;
/// Clears what was filled in for the shown plugin's setting at the item's
/// place.
pub const CLEAR_PLUGIN_SETTING: i32 = 100;
/// Lists the plugins people have published.
pub const BROWSE_PLUGINS: i32 = 101;
/// Adds the published plugin at the item's place in their list.
pub const ADD_PUBLISHED_PLUGIN: i32 = 102;
/// Runs the shown plugin's task at the item's place.
pub const RUN_PLUGIN_TASK: i32 = 111;
/// Stops the shown plugin's task at the item's place.
pub const STOP_PLUGIN_TASK: i32 = 112;
/// Lists the plugins again, to see whether what one needs is there now.
pub const CHECK_PLUGIN: i32 = 113;
/// Shows or folds away what the shown plugin's task at the item's place
/// printed.
pub const FOLD_PLUGIN_TASK: i32 = 114;
/// Keeps the shown plugin after Remove was pressed once.
pub const KEEP_PLUGIN: i32 = 115;
/// Shows or folds away the commands the shown plugin's tasks run.
pub const SHOW_TASK_COMMANDS: i32 = 116;
/// Takes the person to the shown plugin's task at the item's place.
pub const REVEAL_PLUGIN_TASK: i32 = 117;
/// Shows or folds away what went wrong asking GitHub for the published
/// plugins.
pub const SHOW_BROWSE_DETAIL: i32 = 118;

/// The switches of the shown plugin's on-or-off settings: this, plus the
/// setting's place.
pub const PLUGIN_SWITCHES: i32 = 20_000;

/// The switches of Harlo's official plugins: this, plus the plugin's
/// place in their list.
pub const OFFICIAL_PLUGIN_SWITCHES: i32 = 22_000;

/// The choices of the shown plugin's settings, this plus the setting's
/// place, and of its tasks' inputs, [`PLUGIN_INPUTS`] plus the task's
/// place times [`INPUTS_PER_TASK`] plus the input's.
pub const PLUGIN_CHOICES: i32 = 20_000;

/// See [`PLUGIN_CHOICES`].
pub const PLUGIN_INPUTS: i32 = 21_000;

/// See [`PLUGIN_CHOICES`].
pub const INPUTS_PER_TASK: i32 = 16;

/// Search results in Settings: open the memory manager.
pub const OPEN_MEMORY: i32 = 83;

/// Settings → General: look for a new Harlo now.
pub const CHECK_UPDATE: i32 = 88;

/// Settings → General: download and install the new Harlo found.
pub const INSTALL_UPDATE: i32 = 89;

/// Settings → General: quit and start the Harlo just installed.
pub const RESTART_HARLO: i32 = 90;

/// Settings → General: restart the server on this computer, which still
/// runs the version before the update.
pub const RESTART_SERVER: i32 = 91;

/// Settings → Appearance: import a theme file.
pub const IMPORT_THEME: i32 = 119;
/// Starts a schedule recipe draft.
pub const PICK_SCHEDULE_RECIPE: i32 = 129;
/// Checks a draft's next occurrence on the server.
pub const PREVIEW_SCHEDULE: i32 = 130;
/// Opens a schedule draft's agent menu.
pub const CHOOSE_SCHEDULE_AGENT: i32 = 131;
/// Opens a schedule draft's model menu.
pub const CHOOSE_SCHEDULE_MODEL: i32 = 132;
/// Opens an exact occurrence from run history.
pub const OPEN_SCHEDULE_RUN: i32 = 133;
/// Reloads a schedule and its history.
pub const REFRESH_SCHEDULE: i32 = 134;

/// Settings search: go to Messaging.
pub(crate) const OPEN_MESSAGING: i32 = 135;
/// Settings → Messaging: disconnect the bot.
pub(crate) const DISCONNECT_TELEGRAM: i32 = 136;
/// Settings → Messaging: reload the bot's connection status.
pub(crate) const REFRESH_TELEGRAM: i32 = 137;

/// Settings → Schedules: opt this prompt schedule into Telegram notices.
pub(crate) const ENABLE_SCHEDULE_TELEGRAM: i32 = 138;
/// Settings → Schedules: stop Telegram notices for this schedule.
pub(crate) const DISABLE_SCHEDULE_TELEGRAM: i32 = 139;
/// Settings → Schedules: reload this schedule’s Telegram destination.
pub(crate) const REFRESH_SCHEDULE_TELEGRAM: i32 = 140;

/// Settings → Messaging: enable private text chat by making an invite.
pub(crate) const INVITE_TELEGRAM_CHAT: i32 = 141;
/// Settings → Messaging: open the requested invite in Telegram.
pub(crate) const OPEN_TELEGRAM_CHAT: i32 = 142;
/// Settings → Messaging: revoke private text chat or its invite.
pub(crate) const REVOKE_TELEGRAM_CHAT: i32 = 143;
/// Settings → Messaging: check whether a Telegram account has paired.
pub(crate) const REFRESH_TELEGRAM_CHAT: i32 = 144;
/// Settings → Messaging: copy the private pairing command.
pub(crate) const COPY_TELEGRAM_COMMAND: i32 = 145;
/// Settings → Desktop control: turn the desktop's accessibility switch on.
pub(crate) const TURN_ON_ACCESSIBILITY: i32 = 146;

/// The first number of Settings → Models' switches: the one for the model
/// at place `n` of [`App::models`] is numbered this plus `n`.
pub const MODEL_SWITCHES: i32 = 10_000;

/// The pages Settings links to: About's source, releases and new issue,
/// the README's part on adding skills, then the theme builder.
pub const ABOUT_LINKS: [&str; 5] = [
    env!("CARGO_PKG_REPOSITORY"),
    concat!(env!("CARGO_PKG_REPOSITORY"), "/releases"),
    concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new"),
    concat!(env!("CARGO_PKG_REPOSITORY"), "#skills"),
    THEME_BUILDER,
];

/// The theme builder on Harlo's website.
pub const THEME_BUILDER: &str = "https://harlo.run/theme-builder";

/// The documentation on Harlo's website.
pub const DOCS: &str = "https://harlo.run/docs";

/// The General button that opens [`DOCS`].
pub const OPEN_DOCS: i32 = 110;

/// The documentation's part about what `app` shows.
///
/// A page of Settings has a part of its own, as the Changes panel, the
/// setup guide and a session do; anything else opens the documentation at
/// its start.
#[must_use]
pub fn docs_page(app: &App) -> String {
    use app::{Section, Sheet};
    let part = match app.sheets.open {
        Some(Sheet::Settings) => match app.sheets.section {
            Section::General | Section::Appearance => "settings",
            Section::Notifications => "notifications",
            Section::Shortcuts => "shortcuts",
            Section::Voice => "dictation",
            Section::Browser => "browser",
            Section::Desktop => "desktop-control",
            Section::Projects => "projects",
            Section::Git => "commit",
            Section::Providers => "providers",
            Section::Models => "model-menu",
            Section::LocalModels => "local-models",
            Section::Agents => "agents",
            Section::Mcp => "mcp",
            Section::Skills => "skills",
            Section::Plugins => "plugins",
            Section::Tools => "websearch",
            Section::Memory => "memory",
            Section::Experimental => "experimental",
            Section::Schedules => "schedules",
            Section::Server => "server",
            Section::Messaging => "messaging",
            Section::Phone => "iphone",
            Section::About => "help",
        },
        Some(Sheet::Setup) => "setup",
        Some(Sheet::Stats) => "",
        None => match app.panel {
            Some(Panel::Changes) => "changes-panel",
            Some(Panel::Browser) => "browser",
            Some(_) => "panels",
            None if app.active.is_some() => "sessions",
            None => "first-session",
        },
    };
    if part.is_empty() {
        DOCS.to_owned()
    } else {
        format!("{DOCS}#{part}")
    }
}

/// [`ABOUT_LINKS`]' page on adding skills.
pub const SKILLS_DOCS: i32 = 3;

/// The step a Settings button for this computer's models or other
/// computers, numbered `number`, takes for item `item`.
fn local_action(number: i32, item: i32) -> Option<Message> {
    let index = usize::try_from(item).ok();
    let event = match number {
        INSTALL_ENGINE => app::LocalEvent::Install(index?),
        STOP_ENGINE_INSTALL => app::LocalEvent::Cancel(index?),
        ENGINE_SERVER => app::LocalEvent::Server(index?),
        GET_LOCAL_MODEL => app::LocalEvent::Get(index?),
        STOP_LOCAL_MODEL => app::LocalEvent::StopGet,
        SERVE_LOCAL_MODEL => app::LocalEvent::Serve(index?),
        REMOVE_COMPUTER => {
            return Some(Message::Sheet(SheetEvent::Computer(
                app::ComputerEvent::Remove(index?),
            )));
        }
        FOLLOW_SSH_HOST => {
            return Some(Message::Sheet(SheetEvent::Computer(
                app::ComputerEvent::Follow(index?),
            )));
        }
        INSTALL_SERVER_THERE => {
            return Some(Message::Sheet(SheetEvent::Computer(
                app::ComputerEvent::Install,
            )));
        }
        STOP_SERVER_INSTALL => {
            return Some(Message::Sheet(SheetEvent::Computer(
                app::ComputerEvent::StopInstall,
            )));
        }
        UPDATE_SERVER_THERE => {
            return Some(Message::Sheet(SheetEvent::Computer(
                app::ComputerEvent::Update,
            )));
        }
        PAIR_PHONE => return Some(Message::Phone(app::PhoneEvent::Pair)),
        REMOVE_PHONE => return Some(Message::Phone(app::PhoneEvent::Remove(index?))),
        TEST_PHONE => return Some(Message::Phone(app::PhoneEvent::Test)),
        _ => return None,
    };
    Some(Message::Local(event))
}

/// The step an MCP server's Settings button numbered `number` takes for
/// item `item`.
fn mcp_action(app: &App, number: i32, item: i32) -> Option<Message> {
    use app::McpEvent;
    let event = match number {
        OPEN_MCP => {
            let Load::Loaded(setup) = &app.sheets.setup else {
                return None;
            };
            let server = setup.mcp.as_ref().ok()?.get(usize::try_from(item).ok()?)?;
            McpEvent::Show(server.name.clone())
        }
        ALL_MCP => McpEvent::Back,
        CONNECT_MCP if item == 1 => McpEvent::Connect,
        CONNECT_MCP => McpEvent::Disconnect,
        TURN_OFF_MCP => McpEvent::TurnOff(item == 1),
        MCP_SCRIPTS => McpEvent::Scripts(item == 1),
        REMOVE_MCP => McpEvent::Remove,
        ADD_MCP => McpEvent::Add,
        ADD_OFFERED_MCP => McpEvent::AddOffered(usize::try_from(item).ok()?),
        SAVE_MCP => McpEvent::Save,
        SIGN_IN_MCP => {
            // The server signs in through the server's integration for it,
            // on Models' sign-in page.
            let Load::Loaded(setup) = &app.sheets.setup else {
                return None;
            };
            let name = app.sheets.mcp.shown()?;
            let server = setup.mcp.as_ref().ok()?.iter().find(|s| s.name == name)?;
            let id = server.integration.clone()?;
            return Some(Message::Sheet(SheetEvent::Provider(
                app::ProviderEvent::OpenFrom(id),
            )));
        }
        _ => return None,
    };
    Some(Message::Sheet(SheetEvent::Mcp(event)))
}

/// The step a provider's Settings button numbered `number` takes for item
/// `item`.
fn provider_action(app: &App, number: i32, item: i32) -> Option<Message> {
    let event = match number {
        OPEN_PROVIDER => {
            let Load::Loaded(list) = &app.sheets.providers.list else {
                return None;
            };
            let id = list.get(usize::try_from(item).ok()?)?.id.clone();
            ProviderEvent::Open(id)
        }
        ALL_PROVIDERS => ProviderEvent::Back,
        USE_SIGN_IN_METHOD => ProviderEvent::Method(usize::try_from(item).ok()?),
        SIGN_IN_PROVIDER => ProviderEvent::SignIn,
        OPEN_PROVIDER_PAGE => ProviderEvent::OpenPage,
        FINISH_SIGN_IN => ProviderEvent::Finish,
        CANCEL_PROVIDER_SIGN_IN => ProviderEvent::Cancel,
        REMOVE_CREDENTIAL => {
            let integration = app.sheets.providers.integration()?;
            let connection = integration.connections.get(usize::try_from(item).ok()?)?;
            ProviderEvent::Remove(connection.credential.clone()?)
        }
        ADD_PROVIDER => ProviderEvent::Pick,
        BROWSE_PROVIDERS => ProviderEvent::Show(ProviderPage::Directory),
        OPEN_CLAUDE_PLAN => ProviderEvent::Show(ProviderPage::Claude),
        OPEN_PROVIDER_USAGE => ProviderEvent::Show(ProviderPage::Usage),
        OPEN_PROVIDER_LINK => ProviderEvent::OpenLink(crate::known_providers::link(
            &app.sheets.providers.shown.clone()?,
            item,
        )?),
        _ => return None,
    };
    Some(Message::Sheet(SheetEvent::Provider(event)))
}

/// The step a button of Appearance, Notifications or About numbered `number`
/// takes for item `item`: a font menu, a link, the themes' licence, a theme
/// file to import or export, or the names a template fills in.
fn look_action(number: i32, item: i32) -> Option<Message> {
    match number {
        CHOOSE_INTERFACE_FONT => Some(Message::TogglePicker(Picker::InterfaceFont)),
        CHOOSE_CODE_FONT => Some(Message::TogglePicker(Picker::CodeFont)),
        OPEN_ABOUT_LINK => ABOUT_LINKS
            .get(usize::try_from(item).ok()?)
            .map(|url| Message::OpenLink((*url).to_owned())),
        THEME_LICENCE => Some(Message::Sheet(SheetEvent::ThemeLicence)),
        IMPORT_THEME => Some(Message::Sheet(SheetEvent::ThemeFile(
            app::ThemeFileEvent::Import,
        ))),
        BACK_TO_SECTION => Some(Message::Sheet(SheetEvent::Under(None))),
        OPEN_UNDER => app::Under::ALL
            .get(usize::try_from(item).ok()?)
            .map(|under| Message::Sheet(SheetEvent::Under(Some(*under)))),
        TEMPLATE_WORDS => Some(Message::Sheet(SheetEvent::TemplateWords)),
        SOUND_LICENCE => Some(Message::Sheet(SheetEvent::SoundLicence)),
        CHOOSE_SOUND => {
            let kind = harlo_core::notifications::Kind::ALL.get(usize::try_from(item).ok()?)?;
            Some(Message::TogglePicker(Picker::Sound(*kind)))
        }
        _ => None,
    }
}

fn messaging_action(number: i32) -> Option<Message> {
    let chat = |event| {
        Some(Message::Sheet(SheetEvent::Telegram(
            app::TelegramEvent::Chat(event),
        )))
    };
    match number {
        OPEN_MESSAGING => Some(Message::Sheet(SheetEvent::Section(app::Section::Messaging))),
        DISCONNECT_TELEGRAM => Some(Message::Sheet(SheetEvent::Telegram(
            app::TelegramEvent::Disconnect,
        ))),
        REFRESH_TELEGRAM => Some(Message::Sheet(SheetEvent::Telegram(
            app::TelegramEvent::Refresh,
        ))),
        INVITE_TELEGRAM_CHAT => chat(app::TelegramChatEvent::Invite),
        OPEN_TELEGRAM_CHAT => chat(app::TelegramChatEvent::Open),
        COPY_TELEGRAM_COMMAND => chat(app::TelegramChatEvent::CopyCommand),
        REVOKE_TELEGRAM_CHAT => chat(app::TelegramChatEvent::Revoke),
        REFRESH_TELEGRAM_CHAT => chat(app::TelegramChatEvent::Refresh),
        _ => None,
    }
}

/// The step the Settings button numbered `number` takes for item `item`.
fn settings_action(app: &App, number: i32, item: i32) -> Option<Message> {
    let project = |event| Some(Message::Sheet(SheetEvent::Project(event)));
    let worktree = || {
        let folder = app.sheets.projects.shown.as_deref()?;
        let project = app.projects.iter().find(|p| p.directory == folder)?;
        Some(
            project
                .worktrees
                .get(usize::try_from(item).ok()?)?
                .directory
                .clone(),
        )
    };
    match number {
        CHOOSE_DEFAULT_MODEL => Some(Message::TogglePicker(Picker::DefaultModel)),
        OPEN_SETUP => Some(Message::Sheet(SheetEvent::OpenSetup)),
        OPEN_MESSAGING
        | DISCONNECT_TELEGRAM
        | REFRESH_TELEGRAM
        | INVITE_TELEGRAM_CHAT
        | OPEN_TELEGRAM_CHAT
        | COPY_TELEGRAM_COMMAND
        | REVOKE_TELEGRAM_CHAT
        | REFRESH_TELEGRAM_CHAT => messaging_action(number),
        OPEN_DOCS => Some(Message::OpenLink(DOCS.to_owned())),
        TURN_ON_ACCESSIBILITY => Some(Message::Desktop(app::desktop_agents::DesktopEvent::TurnOn)),
        ALL_MODELS => Some(Message::Sheet(SheetEvent::AllModels)),
        CHECK_UPDATE => Some(Message::Update(UpdateEvent::Check { asked: true })),
        INSTALL_UPDATE => Some(Message::Update(UpdateEvent::Install)),
        RESTART_HARLO => Some(Message::Update(UpdateEvent::Restart)),
        RESTART_SERVER => Some(Message::Update(UpdateEvent::RestartServer)),
        TEST_NOTICE => Some(Message::Sheet(SheetEvent::TestNotice)),
        CHOOSE_PROJECT_MODEL => Some(Message::TogglePicker(Picker::ProjectModel)),
        DEFAULT_PROJECT_MODEL => project(ProjectEvent::Model(None)),
        CHOOSE_ICON => project(ProjectEvent::ChooseIcon),
        CLEAR_ICON => project(ProjectEvent::ClearIcon),
        REMOVE_WORKTREE | FORCE_REMOVE_WORKTREE => project(ProjectEvent::RemoveWorktree {
            directory: worktree()?,
            force: number == FORCE_REMOVE_WORKTREE,
        }),
        HIDE_PROJECT => project(ProjectEvent::Hide),
        PICK_PROJECT => project(ProjectEvent::Pick(Some(
            app.projects
                .get(usize::try_from(item).ok()?)?
                .directory
                .clone(),
        ))),
        ALL_PROJECTS => project(ProjectEvent::Pick(None)),
        CHOOSE_COMMIT_MODEL => Some(Message::TogglePicker(Picker::CommitModel)),
        DEFAULT_COMMIT_MODEL => Some(Message::Sheet(SheetEvent::GitSettings(
            app::GitEvent::CommitModel(None),
        ))),
        SIGN_IN | SIGN_OUT => {
            let service = *Service::ALL.get(usize::try_from(item).ok()?)?;
            Some(Message::Sheet(SheetEvent::Hosting(if number == SIGN_IN {
                app::HostingEvent::SignIn(service)
            } else {
                app::HostingEvent::SignOut(service)
            })))
        }
        CANCEL_SIGN_IN => Some(Message::Sheet(SheetEvent::Hosting(
            app::HostingEvent::Cancel,
        ))),
        OPEN_SIGN_IN_PAGE => Some(Message::Sheet(SheetEvent::Hosting(
            app::HostingEvent::OpenPage,
        ))),
        NEW_SCHEDULE..=CHOOSE_SCHEDULE_FOLDER
        | OPEN_SCHEDULE_SESSION
        | PICK_SCHEDULE_RECIPE..=REFRESH_SCHEDULE
        | ENABLE_SCHEDULE_TELEGRAM..=REFRESH_SCHEDULE_TELEGRAM => {
            schedule_action(app, number, item)
        }
        OPEN_PROVIDER..=ADD_PROVIDER
        | BROWSE_PROVIDERS..=OPEN_PROVIDER_USAGE
        | OPEN_PROVIDER_LINK => provider_action(app, number, item),
        REMOVE_APPROVAL => Some(Message::Sheet(SheetEvent::Approval(
            app::ApprovalEvent::Remove(usize::try_from(item).ok()?),
        ))),
        OPEN_MCP..=SIGN_IN_MCP | MCP_SCRIPTS => mcp_action(app, number, item),
        BROWSER_DOWNLOAD => Some(Message::Browser(BrowserEvent::Download)),
        BROWSER_STOP => Some(Message::Browser(BrowserEvent::StopDownload)),
        BROWSER_DELETE => Some(Message::Browser(BrowserEvent::Delete)),
        BROWSER_CLEAR => Some(Message::Browser(BrowserEvent::Clear)),
        DOWNLOAD_VOICE => Some(Message::Voice(app::VoiceEvent::Download)),
        STOP_VOICE_DOWNLOAD => Some(Message::Voice(app::VoiceEvent::StopDownload)),
        CHOOSE_VOICE_LANGUAGE => Some(Message::TogglePicker(Picker::VoiceLanguage)),
        CHOOSE_MICROPHONE => Some(Message::TogglePicker(Picker::Microphone)),
        INSTALL_ENGINE..=TEST_PHONE
        | FOLLOW_SSH_HOST
        | INSTALL_SERVER_THERE
        | STOP_SERVER_INSTALL
        | UPDATE_SERVER_THERE => local_action(number, item),
        CHOOSE_SCHEDULE_SESSION => Some(Message::TogglePicker(Picker::ScheduleSession)),
        OPEN_MEMORY => Some(Message::Sheet(SheetEvent::Section(app::Section::Memory))),
        OPEN_PLUGIN..=ADD_PUBLISHED_PLUGIN | RUN_PLUGIN_TASK..=SHOW_BROWSE_DETAIL => {
            plugin_action(number, item)
        }
        // Appearance, Notifications and About, then Claude's buttons.
        _ => look_action(number, item).or_else(|| {
            claude_action_of(number).map(|action| Message::Claude(app::ClaudeEvent::Act(action)))
        }),
    }
}

/// The step a plugin's Settings button numbered `number` takes for item
/// `item`.
fn plugin_action(number: i32, item: i32) -> Option<Message> {
    use app::PluginEvent;
    let event = match number {
        OPEN_PLUGIN => PluginEvent::Show(usize::try_from(item).ok()?),
        ALL_PLUGINS => PluginEvent::Back,
        APPROVE_PLUGIN => PluginEvent::Approve,
        UPDATE_PLUGIN => PluginEvent::Update,
        INSTALL_PLUGIN => PluginEvent::Install,
        // (Its first bit turns it on; the second says About's In use row
        // took it, not the State row.)
        SWITCH_PLUGIN => PluginEvent::Switch(
            item & 1 == 1,
            if item & 2 == 0 {
                app::SaidAt::State
            } else {
                app::SaidAt::InUse
            },
        ),
        REMOVE_PLUGIN => PluginEvent::Remove,
        CLEAR_PLUGIN_SETTING => PluginEvent::Clear(usize::try_from(item).ok()?),
        BROWSE_PLUGINS => PluginEvent::Browse,
        ADD_PUBLISHED_PLUGIN => PluginEvent::AddPublished(usize::try_from(item).ok()?),
        RUN_PLUGIN_TASK => PluginEvent::RunTask(usize::try_from(item).ok()?),
        STOP_PLUGIN_TASK => PluginEvent::StopTask(usize::try_from(item).ok()?),
        CHECK_PLUGIN => PluginEvent::Check,
        FOLD_PLUGIN_TASK => PluginEvent::Fold(usize::try_from(item).ok()?),
        KEEP_PLUGIN => PluginEvent::Keep,
        SHOW_TASK_COMMANDS => PluginEvent::Commands,
        REVEAL_PLUGIN_TASK => PluginEvent::Reveal(usize::try_from(item).ok()?),
        SHOW_BROWSE_DETAIL => PluginEvent::BrowseDetail,
        _ => return None,
    };
    Some(Message::Plugins(event))
}

/// What a Settings → Schedules button does.
fn schedule_action(app: &App, number: i32, item: i32) -> Option<Message> {
    let schedule = |event| Some(Message::Sheet(SheetEvent::Schedule(event)));
    match number {
        NEW_SCHEDULE => schedule(ScheduleEvent::New),
        PICK_SCHEDULE_RECIPE => schedule(ScheduleEvent::Recipe(
            *app::ScheduleRecipe::ALL.get(usize::try_from(item).ok()?)?,
        )),
        PREVIEW_SCHEDULE => schedule(ScheduleEvent::Preview),
        CHOOSE_SCHEDULE_AGENT => Some(Message::TogglePicker(Picker::ScheduleAgent)),
        CHOOSE_SCHEDULE_MODEL => Some(Message::TogglePicker(Picker::ScheduleModel)),
        REFRESH_SCHEDULE => schedule(ScheduleEvent::Refresh),
        ENABLE_SCHEDULE_TELEGRAM => schedule(ScheduleEvent::EnableTelegram),
        DISABLE_SCHEDULE_TELEGRAM => schedule(ScheduleEvent::DisableTelegram),
        REFRESH_SCHEDULE_TELEGRAM => schedule(ScheduleEvent::RefreshTelegram),
        OPEN_SCHEDULE_RUN => {
            let Load::Loaded(runs) = &app.sheets.schedules.runs else {
                return None;
            };
            let run = runs.get(usize::try_from(item).ok()?)?;
            schedule(ScheduleEvent::OpenRun(
                run.session_id.clone(),
                run.message_id.clone()?,
            ))
        }
        ALL_SCHEDULES => schedule(ScheduleEvent::Back),
        CREATE_SCHEDULE => schedule(ScheduleEvent::Create),
        PICK_SCHEDULE => {
            let Load::Loaded(list) = &app.sheets.schedules.list else {
                return None;
            };
            let id = list.get(usize::try_from(item).ok()?)?.id.clone();
            schedule(ScheduleEvent::Open(id))
        }
        PAUSE_SCHEDULE | RESUME_SCHEDULE | DELETE_SCHEDULE => {
            let SchedulePage::Shown(id) = &app.sheets.schedules.page else {
                return None;
            };
            let id = id.clone();
            schedule(match number {
                PAUSE_SCHEDULE => ScheduleEvent::Pause(id),
                RESUME_SCHEDULE => ScheduleEvent::Resume(id),
                _ => ScheduleEvent::Delete(id),
            })
        }
        CHOOSE_SCHEDULE_FOLDER => Some(Message::TogglePicker(Picker::ScheduleFolder)),
        OPEN_SCHEDULE_SESSION => {
            let SchedulePage::Shown(id) = &app.sheets.schedules.page else {
                return None;
            };
            let automation = app.sheets.schedules.get(id)?;
            let session = app::schedule_session(automation)?.to_owned();
            schedule(ScheduleEvent::OpenSession(session))
        }
        _ => None,
    }
}

/// The setting the UI numbers `number`.
fn setting_of(number: i32) -> Option<app::Setting> {
    app::Setting::ALL
        .get(usize::try_from(number).ok()?)
        .copied()
}

/// The stats' range the UI numbers `number`.
fn range_of(number: i32) -> Option<app::Range> {
    match number {
        0 => Some(app::Range::Week),
        1 => Some(app::Range::Month),
        2 => Some(app::Range::All),
        _ => None,
    }
}

/// The edge the UI numbers `number`.
fn edge_of(number: i32) -> Option<Edge> {
    match number {
        0 => Some(Edge::Sidebar),
        1 => Some(Edge::Panel),
        2 => Some(Edge::Terminal),
        _ => None,
    }
}

/// Connects the shown terminal's keys, clipboard, mouse and size.
fn connect_terminal(logic: &Logic<'_>, controller: &Rc<Controller>) {
    let c = Rc::clone(controller);
    logic.on_terminal_key(move |text, ctrl, alt, shift| {
        let Some(key) = Key::from_text(&text) else {
            return false;
        };
        // Ctrl+Tab and Ctrl+Page Up/Down switch tabs instead.
        if ctrl && matches!(key, Key::Tab | Key::PageUp | Key::PageDown) {
            return false;
        }
        let mods = Mods { ctrl, alt, shift };
        let bytes = c.shell.try_borrow().ok().and_then(|shell| {
            let active = shell.app.terminals.active()?;
            term::encode(&key, mods, active.screen.mode())
        });
        let Some(bytes) = bytes else {
            return false;
        };
        c.dispatch(Message::Terminal(TerminalEvent::Typed(bytes)));
        true
    });
    let c = Rc::clone(controller);
    logic.on_terminal_selection(move || {
        c.shell
            .try_borrow()
            .ok()
            .and_then(|shell| shell.app.terminals.active()?.screen.selected())
            .unwrap_or_default()
            .into()
    });
    let c = Rc::clone(controller);
    logic.on_terminal_paste(move |text| {
        c.dispatch(Message::Terminal(TerminalEvent::Paste(text.to_string())));
    });
    let c = Rc::clone(controller);
    logic.on_terminal_resized(move |columns, lines| {
        let count = |n: i32| usize::try_from(n).unwrap_or(1);
        c.dispatch(Message::Terminal(TerminalEvent::Resized(
            count(columns),
            count(lines),
        )));
    });
    let c = Rc::clone(controller);
    logic.on_terminal_scroll(move |lines| {
        c.dispatch(Message::Terminal(TerminalEvent::Scroll(lines)));
    });
    let c = Rc::clone(controller);
    logic.on_terminal_select_from(move |line, column, words| {
        c.dispatch(Message::Terminal(TerminalEvent::SelectFrom {
            line: usize::try_from(line).unwrap_or(0),
            column,
            words,
        }));
    });
    let c = Rc::clone(controller);
    logic.on_terminal_select_to(move |line, column| {
        c.dispatch(Message::Terminal(TerminalEvent::SelectTo(
            usize::try_from(line).unwrap_or(0),
            column,
        )));
    });
}

/// The browser's tab the UI numbers `number`.
fn tab_of(number: i32) -> Option<u32> {
    u32::try_from(number).ok()
}

/// What the browser panel's button numbered `number` does.
fn browser_action(app: &App, number: i32) -> Option<BrowserEvent> {
    Some(match number {
        0 => BrowserEvent::New,
        1 => BrowserEvent::Back,
        2 => BrowserEvent::Forward,
        3 => BrowserEvent::Reload,
        4 => BrowserEvent::Outside,
        // The button of what shows in place of a page.
        5 if !app.browser.ready && app.browser.getting.is_some() => BrowserEvent::StopDownload,
        5 if !app.browser.ready => BrowserEvent::Download,
        5 if app.browser.life == app::browser::Life::On => BrowserEvent::Reload,
        5 => BrowserEvent::Restart,
        6 => BrowserEvent::HideNotice,
        7 => BrowserEvent::ShowDownload,
        8 => BrowserEvent::CloseShown,
        9 => BrowserEvent::StopAgent,
        10 => BrowserEvent::Page(PageEvent::Larger),
        11 => BrowserEvent::Page(PageEvent::Smaller),
        12 => BrowserEvent::Page(PageEvent::OwnSize),
        13 => BrowserEvent::Page(PageEvent::Find),
        14 => BrowserEvent::Page(PageEvent::Next(true)),
        15 => BrowserEvent::Page(PageEvent::Next(false)),
        16 => BrowserEvent::Page(PageEvent::EndFind),
        17 => BrowserEvent::Point(PointEvent::Toggle),
        18 => BrowserEvent::Point(PointEvent::Keep),
        19 => BrowserEvent::Point(PointEvent::Cancel),
        20 => BrowserEvent::Point(PointEvent::Remove),
        _ => return None,
    })
}

/// Draws the browser's frames in the window.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn connect_browser_frames(window: &AppWindow, controller: &Rc<Controller>) {
    let c = Rc::downgrade(controller);
    let screen = present::browser::connect_frames(window, move || {
        if let Some(controller) = c.upgrade() {
            controller.dispatch(Message::Browser(BrowserEvent::NoGpu));
        }
    });
    controller.shell.borrow_mut().app.browser.screen = Some(screen);
}

/// How long after a click another one at the same place belongs to it.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(400);

/// The last press of a button on a page, to count clicks in a row.
#[derive(Debug, Clone, Copy)]
struct Click {
    at: std::time::Instant,
    place: (i32, i32),
    button: Button,
    count: i32,
}

impl Click {
    /// The click that a press at `place` is, after `before`.
    fn after(before: Option<Self>, place: (i32, i32), button: Button) -> Self {
        let at = std::time::Instant::now();
        let count = before
            .filter(|b| {
                b.button == button
                    && at.duration_since(b.at) < DOUBLE_CLICK
                    && (b.place.0 - place.0).abs() <= 4
                    && (b.place.1 - place.1).abs() <= 4
            })
            // After a third click, a line selected, it starts over.
            .map_or(1, |b| b.count % 3 + 1);
        Self {
            at,
            place,
            button,
            count,
        }
    }
}

/// `length` in whole logical pixels, as the browser counts them.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a place in the window, far within the range"
)]
fn whole(length: f32) -> i32 {
    length.round() as i32
}

/// Connects the page in the browser's panel: its size, pointer and keys.
///
/// They go to the browser without going through the app, which they don't
/// change.
fn connect_browser(logic: &Logic<'_>, controller: &Rc<Controller>) {
    let c = Rc::clone(controller);
    logic.on_browser_resized(move |width, height, scale| {
        if let Ok(mut shell) = c.shell.try_borrow_mut() {
            let (width, height) = (whole(width.floor()), whole(height.floor()));
            shell.app.browser.resize(width, height, scale);
        }
    });
    let c = Rc::clone(controller);
    logic.on_browser_focus(move |focused| {
        if let Ok(mut shell) = c.shell.try_borrow_mut() {
            shell.app.browser.focus(focused);
        }
    });
    let held = |held: PageHeld| Held {
        shift: held.shift,
        control: held.control,
        alt: held.alt,
        meta: held.meta,
        pressed: held.pressed,
    };
    let c = Rc::clone(controller);
    let ask = move |ask: Ask| {
        if let Ok(shell) = c.shell.try_borrow() {
            shell.app.browser.ask(&ask);
        }
    };
    let moved = ask.clone();
    logic.on_browser_moved(move |x, y, keys, left| {
        moved(Ask::Move {
            x: whole(x),
            y: whole(y),
            held: held(keys),
            left,
        });
    });
    let pressed = ask.clone();
    let last = std::cell::Cell::new(None);
    logic.on_browser_pressed(move |x, y, button, down, keys| {
        let (x, y) = (whole(x), whole(y));
        let button = match button {
            0 => Button::Left,
            1 => Button::Middle,
            _ => Button::Right,
        };
        if down {
            last.set(Some(Click::after(last.get(), (x, y), button)));
        }
        pressed(Ask::Press {
            x,
            y,
            button,
            down,
            clicks: last.get().map_or(1, |click| click.count),
            held: held(keys),
        });
    });
    let wheeled = ask.clone();
    let ask_compose = ask.clone();
    // A touchpad goes by less than a pixel at a time: what's left over counts
    // with the next.
    let rest = std::cell::Cell::new((0.0, 0.0));
    logic.on_browser_wheeled(move |x, y, across, by, keys| {
        let (across, by) = (across + rest.get().0, by + rest.get().1);
        rest.set((across - across.round(), by - by.round()));
        wheeled(Ask::Wheel {
            x: whole(x),
            y: whole(y),
            across: whole(across),
            by: whole(by),
            held: held(keys),
        });
    });
    logic.on_browser_key(move |text, down, keys| {
        let Some(key) = page_key(&text) else {
            return false;
        };
        ask(Ask::Key {
            code: key.code,
            writes: key.writes,
            down,
            held: held(keys),
        });
        true
    });
    let composing = std::cell::Cell::new(false);
    let compose = ask_compose;
    logic.on_browser_compose(move |text| {
        // Once it's written there's nothing left to give up.
        if composing.replace(!text.is_empty()) || !text.is_empty() {
            compose(Ask::Compose(text.to_string()));
        }
    });
    let c = Rc::clone(controller);
    logic.on_browser_over(move |x, y, left| {
        if let Ok(mut shell) = c.shell.try_borrow_mut() {
            let over = (!left).then(|| (whole(x), whole(y)));
            shell.app.browser.point_over(over);
        }
    });
    connect_browser_text(logic, controller);
}

/// Connects what the page in the browser's panel copies and pastes.
fn connect_browser_text(logic: &Logic<'_>, controller: &Rc<Controller>) {
    let c = Rc::clone(controller);
    logic.on_browser_paste(move |text| {
        if let Ok(shell) = c.shell.try_borrow() {
            shell.app.browser.paste(&text);
        }
    });
    let c = Rc::clone(controller);
    logic.on_browser_copying(move || {
        c.shell
            .try_borrow()
            .map(|shell| shell.app.browser.copying.as_str().into())
            .unwrap_or_default()
    });
    let c = Rc::clone(controller);
    logic.on_browser_selection(move || {
        c.shell
            .try_borrow()
            .map(|shell| shell.app.browser.selected.as_str().into())
            .unwrap_or_default()
    });
}

/// Connects the videos' controls to their players. A video's controls
/// change only its player, not the app.
fn connect_videos(logic: &Logic<'_>, controller: &Rc<Controller>) {
    let Ok(videos) = controller.shell.try_borrow().map(|s| s.presenter.videos()) else {
        return;
    };
    let toggle = videos.clone();
    logic.on_video_toggle(move |slot| toggle.toggle(slot));
    let seek = videos.clone();
    logic.on_video_seek(move |slot, seconds| seek.seek(slot, seconds));
    logic.on_video_mute(move |slot| videos.mute(slot));
}

/// Turns the window's callbacks into messages.
#[expect(clippy::too_many_lines, reason = "one short registration per callback")]
fn connect(window: &AppWindow, controller: &Rc<Controller>) {
    window
        .global::<crate::ui::Keyboard>()
        .set_mac(cfg!(target_os = "macos"));
    let logic = window.global::<Logic>();
    // Each callback holds its own handle on the controller.
    macro_rules! send {
        ($register:ident, || $message:expr) => {{
            let c = Rc::clone(controller);
            logic.$register(move || c.dispatch($message));
        }};
        ($register:ident, |$($arg:ident),*| $message:expr) => {{
            let c = Rc::clone(controller);
            logic.$register(move |$($arg),*| c.dispatch($message));
        }};
    }
    macro_rules! send_with {
        ($register:ident, |$app:ident $(, $arg:ident)*| $message:expr) => {{
            let c = Rc::clone(controller);
            logic.$register(move |$($arg),*| c.dispatch_with(|$app| $message));
        }};
    }

    send!(on_resized, |width, height| Message::Resized(width, height));
    send!(on_toggle_sidebar, || Message::ToggleSidebar);
    send_with!(on_view_picture, |_app, key| key
        .parse()
        .ok()
        .map(|key| Message::Pictures(crate::app::PictureEvent::View(key))));
    send!(on_close_pictures, || Message::Pictures(
        crate::app::PictureEvent::Close
    ));
    send!(on_toggle_pictures, || Message::Pictures(
        crate::app::PictureEvent::ToggleGrid
    ));
    send!(on_turn_picture, |clockwise| Message::Pictures(
        crate::app::PictureEvent::Turn(clockwise)
    ));
    send!(on_show_picture_in_folder, || Message::Pictures(
        crate::app::PictureEvent::ShowInFolder
    ));
    send!(on_toggle_phone_pause, || Message::Phone(
        crate::app::PhoneEvent::TogglePause
    ));
    send!(on_pin_meter, |provider| Message::Meter(
        crate::app::MeterEvent::Pin(provider.to_string())
    ));
    send_with!(on_retry_aside, |_app, index| usize::try_from(index)
        .ok()
        .map(|index| Message::Aside(crate::app::AsideEvent::Retry(index))));
    send_with!(on_toggle_panel, |_app, number| present::panel_of(number)
        .map(Message::TogglePanel));
    send!(on_toggle_terminal, || Message::Terminal(
        TerminalEvent::Toggle
    ));
    send!(on_new_terminal, || Message::Terminal(TerminalEvent::New));
    send_with!(on_toggle_sheet, |_app, number| sheet_of(number)
        .map(|sheet| Message::Sheet(SheetEvent::Toggle(sheet))));
    send!(on_manage_memory, || Message::Sheet(SheetEvent::Open(
        app::Section::Memory
    )));
    send!(on_memory_refresh, || Message::Memory(MemoryEvent::Refresh));
    send!(on_memory_agent, |agent| Message::Memory(
        MemoryEvent::Agent(agent.to_string())
    ));
    send!(on_memory_file, |path| Message::Memory(MemoryEvent::File(
        path.to_string()
    )));
    send!(on_memory_search, |query| Message::Memory(
        MemoryEvent::Search(query.to_string())
    ));
    send!(on_memory_filter, |filter| Message::Memory(
        MemoryEvent::Scope(match filter.as_str() {
            "global" => Some(NoteScope::User),
            "project" => Some(NoteScope::Project),
            _ => None,
        })
    ));
    send_with!(on_memory_select, |_app, index| Some(Message::Memory(
        MemoryEvent::Select(usize::try_from(index).ok()?)
    )));
    send!(on_memory_select_all, || Message::Memory(
        MemoryEvent::SelectAll
    ));
    send!(on_memory_semantic, || Message::Memory(
        MemoryEvent::Semantic
    ));
    send!(on_memory_review, || Message::Memory(MemoryEvent::Review));
    send!(on_memory_delete, || Message::Memory(MemoryEvent::Delete));
    send!(on_memory_undo, || Message::Memory(MemoryEvent::Undo));
    send!(on_memory_add, || Message::Memory(MemoryEvent::Note(None)));
    send_with!(on_memory_edit, |_app, index| Some(Message::Memory(
        MemoryEvent::Note(Some(usize::try_from(index).ok()?))
    )));
    send!(on_memory_markdown, || Message::Memory(
        MemoryEvent::Markdown
    ));
    send!(on_memory_cancel, || Message::Memory(MemoryEvent::Cancel));
    send!(on_memory_save, |text, section, project, standing| {
        Message::Memory(MemoryEvent::Save {
            text: text.to_string(),
            section: section.to_string(),
            scope: if project {
                NoteScope::Project
            } else {
                NoteScope::User
            },
            standing,
        })
    });
    send!(on_close_sheet, || Message::Sheet(SheetEvent::Close));
    send_with!(on_open_section, |_app, number| section_of(number)
        .map(|section| Message::Sheet(SheetEvent::Open(section))));
    send!(on_open_limits, || Message::Sheet(SheetEvent::Provider(
        ProviderEvent::Limits
    )));
    send!(on_open_about, || Message::Sheet(SheetEvent::Open(
        app::Section::About
    )));
    send_with!(on_pick_section, |_app, number| section_of(number)
        .map(|section| Message::Sheet(SheetEvent::Section(section))));
    send!(on_settings_search, |text| Message::Sheet(
        SheetEvent::Query(text.to_string())
    ));
    send_with!(on_switch_setting, |app, number| match number
        .checked_sub(MODEL_SWITCHES)
        .and_then(|n| usize::try_from(n).ok())
    {
        _ if (OFFICIAL_PLUGIN_SWITCHES..OFFICIAL_PLUGIN_SWITCHES + 64).contains(&number) => {
            usize::try_from(number - OFFICIAL_PLUGIN_SWITCHES)
                .ok()
                .map(|at| Message::Plugins(app::PluginEvent::SwitchOfficial(at)))
        }
        _ if (PLUGIN_SWITCHES..PLUGIN_SWITCHES + 64).contains(&number) => {
            usize::try_from(number - PLUGIN_SWITCHES)
                .ok()
                .map(|at| Message::Plugins(app::PluginEvent::Flip(at)))
        }
        Some(n) => app.models.get(n).map(|model| {
            Message::Sheet(SheetEvent::ToggleModel(
                model.provider_id.clone(),
                model.id.clone(),
            ))
        }),
        None => setting_of(number).map(|setting| Message::Sheet(SheetEvent::Switch(setting))),
    });
    send_with!(on_settings_action, |app, number, item| settings_action(
        app, number, item
    ));
    send_with!(on_setup_step, |_app, number| usize::try_from(number)
        .ok()
        .and_then(|i| app::Step::ALL.get(i).copied())
        .map(|step| Message::Sheet(SheetEvent::Step(step))));
    send!(on_setup_next, || Message::Sheet(SheetEvent::Next));
    send!(on_setup_back, || Message::Sheet(SheetEvent::Back));
    send_with!(on_settings_typing, |_app, number, text| usize::try_from(
        number
    )
    .ok()
    .and_then(|i| app::Field::ALL.get(i).copied())
    .map(|field| Message::Sheet(SheetEvent::Typing(
        field,
        text.to_string()
    ))));
    send_with!(on_settings_text, |_app, number, text| usize::try_from(
        number
    )
    .ok()
    .and_then(|i| app::Field::ALL.get(i).copied())
    .map(|field| Message::Sheet(SheetEvent::Text(field, text.to_string()))));
    send_with!(on_connect_telegram, |_app, scope, token| scope
        .parse()
        .ok()
        .map(|epoch| {
            Message::Sheet(SheetEvent::Telegram(app::TelegramEvent::Connect(
                epoch,
                app::BotToken::from(token.to_string()),
            )))
        }));
    send!(on_pick_theme, |id| Message::Sheet(SheetEvent::Theme(
        id.to_string()
    )));
    send_with!(on_update_card, |_app, button| match button {
        0 => Some(Message::Update(UpdateEvent::Install)),
        1 => Some(Message::Update(UpdateEvent::Restart)),
        2 => Some(Message::Update(UpdateEvent::NoticeClicked)),
        3 => Some(Message::Update(UpdateEvent::HideCard)),
        _ => None,
    });
    send_with!(on_choose, |_app, choice, option| {
        let option_at = usize::try_from(option).ok();
        if choice >= PLUGIN_INPUTS {
            let (task, input) = (
                (choice - PLUGIN_INPUTS) / INPUTS_PER_TASK,
                (choice - PLUGIN_INPUTS) % INPUTS_PER_TASK,
            );
            return Some(Message::Plugins(app::PluginEvent::Input(
                usize::try_from(task).ok()?,
                usize::try_from(input).ok()?,
                option_at?,
            )));
        }
        if choice >= PLUGIN_CHOICES {
            return Some(Message::Plugins(app::PluginEvent::Choose(
                usize::try_from(choice - PLUGIN_CHOICES).ok()?,
                option_at?,
            )));
        }
        let choice = usize::try_from(choice)
            .ok()
            .and_then(|i| app::SettingChoice::ALL.get(i).copied());
        let option = usize::try_from(option).ok();
        choice
            .zip(option)
            .map(|(choice, option)| Message::Sheet(SheetEvent::Choose(choice, option)))
    });
    send!(on_system_dark, |dark| Message::SystemDark(dark));
    // The desktop's scheme as the window opens; changes come by the callback.
    controller.dispatch(Message::SystemDark(window.get_system_dark()));
    send_with!(on_stats_range, |_app, number| range_of(number)
        .map(|range| Message::Sheet(SheetEvent::Range(range))));
    send_with!(on_maximize, |_app, number| present::panel_of(number)
        .map(Message::Maximize));
    send!(on_restore, || Message::Restore);
    send!(on_close_panel, || Message::ClosePanel);
    send!(on_clear_subagents, || Message::ClearSubagents);
    send_with!(on_view_press, |_app, key, place, line, item| {
        let place = crate::app::ViewPlace::of(&key, place)?;
        let (line, item) = (usize::try_from(line).ok()?, usize::try_from(item).ok()?);
        Some(Message::Views(crate::app::ViewEvent::Press(
            place, line, item,
        )))
    });
    send_with!(on_view_field, |_app, key, place, line, value| {
        let place = crate::app::ViewPlace::of(&key, place)?;
        let line = usize::try_from(line).ok()?;
        Some(Message::Views(crate::app::ViewEvent::Field(
            place,
            line,
            value.to_string(),
        )))
    });
    send_with!(on_refresh, |_app, number| present::panel_of(number)
        .and_then(refresh));

    send!(on_toggle_locations, || Message::ToggleLocations);
    send_with!(on_pick_location, |app, index| usize::try_from(index)
        .ok()
        .and_then(|i| app.locations.get(i))
        .cloned()
        .map(Message::PickLocation));
    send!(on_add_project, || Message::AddProject);
    send!(on_project_settings, |folder| Message::Sheet(
        SheetEvent::Project(ProjectEvent::Open(folder.to_string()))
    ));
    send!(on_new_session, |folder| Message::NewSession(
        (!folder.is_empty()).then(|| folder.to_string())
    ));
    send!(on_filter_edited, |text| Message::Filter(text.to_string()));
    send!(on_toggle_more, |folder| Message::ToggleMore(
        folder.to_string()
    ));
    send!(on_open_session, |id| Message::OpenSession(id.to_string()));
    send!(on_project_menu, |folder| Message::Row(
        RowEvent::ProjectMenu(folder.to_string())
    ));
    send!(on_session_row_menu, |id| Message::Row(
        RowEvent::SessionMenu(id.to_string())
    ));
    logic.on_drag_data(|folder| slint::SharedString::from(format!("{DRAGGED}{folder}")).into());
    logic.on_dragged_folder(|data| {
        data.plain_text()
            .ok()
            .and_then(|text| text.strip_prefix(DRAGGED).map(Into::into))
            .unwrap_or_default()
    });
    send_with!(on_drag_over, |_app, folder, row, kind, id, upper| {
        let row = usize::try_from(row).ok()?;
        Some(Message::Drag(DragEvent::Over {
            folder: folder.to_string(),
            row,
            at: row_at(kind, &id, upper),
        }))
    });
    send_with!(on_drag_left, |_app, row| usize::try_from(row)
        .ok()
        .map(|row| Message::Drag(DragEvent::Left(row))));
    send!(on_drop_project, |folder, kind, id, upper| Message::Drag(
        DragEvent::Dropped {
            folder: folder.to_string(),
            at: row_at(kind, &id, upper),
        }
    ));
    send!(on_dialog_name, |name| Message::Dialog(DialogEvent::Name(
        name.to_string()
    )));
    send!(on_dialog_for_good, || Message::Dialog(DialogEvent::ForGood));
    send!(on_dialog_confirm, || Message::Dialog(DialogEvent::Confirm));
    send!(on_dialog_cancel, || Message::Dialog(DialogEvent::Cancel));

    send_with!(on_tab_selected, |app, index| document(app, index)
        .map(Message::ShowDocument));
    send_with!(on_tab_closed, |app, index| document(app, index)
        .map(Message::CloseDocument));
    send_with!(on_terminal_selected, |_app, id| u32::try_from(id)
        .ok()
        .map(|id| Message::Terminal(TerminalEvent::Select(id))));
    send_with!(on_terminal_closed, |_app, id| u32::try_from(id)
        .ok()
        .map(|id| Message::Terminal(TerminalEvent::Close(id))));
    connect_terminal(&logic, controller);
    connect_videos(&logic, controller);
    connect_browser(&logic, controller);
    send_with!(on_browser_selected, |_app, tab| tab_of(tab)
        .map(|tab| Message::Browser(BrowserEvent::Select(tab))));
    send_with!(on_browser_closed, |_app, tab| tab_of(tab)
        .map(|tab| Message::Browser(BrowserEvent::Close(tab))));
    send_with!(on_browser_go, |_app, address| Some(Message::Browser(
        BrowserEvent::Go(address.to_string())
    )));
    send_with!(on_browser_find, |_app, text| Some(Message::Browser(
        BrowserEvent::Page(PageEvent::Finding(text.to_string()))
    )));
    send_with!(on_browser_pick, |_app, x, y, width, height| Some(
        Message::Browser(BrowserEvent::Point(PointEvent::Pick(Place {
            x: whole(x),
            y: whole(y),
            width: whole(width),
            height: whole(height),
        })))
    ));
    send_with!(on_browser_note, |_app, text| Some(Message::Browser(
        BrowserEvent::Point(PointEvent::Says(text.to_string()))
    )));
    send_with!(on_browser_mark, |_app, id| u64::try_from(id).ok().map(
        |id| Message::Browser(BrowserEvent::Point(PointEvent::Edit(id)))
    ));
    send_with!(on_browser_do, |app, action| browser_action(app, action)
        .map(Message::Browser));
    send_with!(on_browser_answer, |_app, yes, text| Some(Message::Browser(
        BrowserEvent::Answer(yes, text.to_string())
    )));
    send_with!(on_resize, |_app, edge, by| edge_of(edge)
        .map(|edge| Message::Resize { edge, by }));
    send!(on_resize_done, || Message::ResizeEnd);

    send_with!(on_notes_edited, |app, text, cursor, anchor| Some(
        Message::Notes(NotesEvent::Edit(
            app.note_key(),
            Edit {
                text: text.to_string(),
                cursor: usize::try_from(cursor).unwrap_or(0),
                anchor: usize::try_from(anchor).unwrap_or(0),
            }
        ))
    ));
    send!(on_toggle_todo, || Message::Notes(NotesEvent::ToggleTodo));
    send!(on_add_todo, || Message::Notes(NotesEvent::AddTodo));
    send!(on_insert_note, || Message::Notes(NotesEvent::Insert));
    send!(on_note_again, || Message::Notes(NotesEvent::Again));
    send!(on_file_toggle, |path| Message::Files(FilesEvent::Toggle(
        path.to_string()
    )));
    send!(on_file_open, |path| Message::Files(FilesEvent::Open(
        path.to_string()
    )));
    send_with!(on_editor_edited, |app, text, cursor, anchor| editing(app)
        .map(|key| Message::Files(FilesEvent::Editor(
            key,
            Edit {
                text: text.to_string(),
                cursor: usize::try_from(cursor).unwrap_or(0),
                anchor: usize::try_from(anchor).unwrap_or(0),
            }
        ))));
    send_with!(on_file_save, |app| editing(app)
        .map(|key| Message::Files(FilesEvent::Save(key))));
    send_with!(on_file_save_and_close, |app| editing(app)
        .map(|key| Message::Files(FilesEvent::SaveAndClose(key))));
    send_with!(on_file_discard, |app| editing(app)
        .map(|key| Message::Files(FilesEvent::Discard(key))));
    send_with!(on_file_keep_open, |app| editing(app)
        .map(|key| Message::Files(FilesEvent::KeepOpen(key))));
    send_with!(on_file_reload, |app| editing(app)
        .map(|key| Message::Files(FilesEvent::Reload(key))));
    send_with!(on_file_keep_mine, |app| editing(app)
        .map(|key| Message::Files(FilesEvent::KeepMine(key))));
    send!(on_change_toggle, |key| Message::Changes(
        ChangesEvent::Toggle(key.to_string())
    ));
    send!(on_change_select, |key| Message::Changes(
        ChangesEvent::Select(key.to_string())
    ));
    send!(on_change_whole, |key| Message::Changes(
        ChangesEvent::Whole(key.to_string())
    ));
    send_with!(on_change_hunk, |_app, hunk| usize::try_from(hunk)
        .ok()
        .map(|hunk| Message::Changes(ChangesEvent::Hunk(hunk))));
    send!(on_end_review, || Message::Changes(ChangesEvent::EndReview));
    send!(on_show_uncommitted, |uncommitted| Message::Changes(
        ChangesEvent::Show(if uncommitted {
            app::List::Tree
        } else {
            app::List::Session
        })
    ));
    send!(on_diff_columns, |whole, columns| Message::Changes(
        ChangesEvent::Columns {
            whole,
            columns: usize::try_from(columns).unwrap_or_default(),
        }
    ));
    send!(on_commit_message_edited, |text| Message::Changes(
        ChangesEvent::Message(text.to_string())
    ));
    send!(on_commit, || Message::Changes(ChangesEvent::Commit));
    send!(on_write_commit_message, || Message::Changes(
        ChangesEvent::WriteMessage
    ));
    send!(on_push, || Message::Changes(ChangesEvent::Push));
    send_with!(on_change_comment, |_app, key, at| usize::try_from(at)
        .ok()
        .map(|at| Message::Changes(ChangesEvent::CommentOn(
            key.to_string(),
            at
        ))));
    send!(on_change_comment_typed, |text| Message::Changes(
        ChangesEvent::TypeComment(text.to_string())
    ));
    send!(on_change_comment_add, |text| Message::Changes(
        ChangesEvent::AddComment(text.to_string())
    ));
    send!(on_change_comment_cancel, || Message::Changes(
        ChangesEvent::CancelComment
    ));
    send_with!(on_change_comment_remove, |_app, index| usize::try_from(
        index
    )
    .ok()
    .map(|index| Message::Changes(ChangesEvent::RemoveComment(index))));
    send!(on_change_comments_send, || Message::Changes(
        ChangesEvent::SendComments
    ));
    send!(on_change_comments_discard, || Message::Changes(
        ChangesEvent::DiscardComments
    ));

    send!(on_composer_menu_pick, |index| Message::MenuPick(
        usize::try_from(index).ok()
    ));
    send!(on_composer_edited, |text, cursor, anchor| Message::Compose(
        Edit {
            text: text.to_string(),
            cursor: usize::try_from(cursor).unwrap_or(0),
            anchor: usize::try_from(anchor).unwrap_or(0),
        }
    ));
    send!(on_send, || Message::Send);
    send!(on_retry_send, |id| Message::Recover(
        id.to_string(),
        app::Recovery::Retry
    ));
    send!(on_edit_send, |id| Message::Recover(
        id.to_string(),
        app::Recovery::Edit
    ));
    send!(on_copy_send, |id| Message::Recover(
        id.to_string(),
        app::Recovery::Copy
    ));
    send!(on_discard_send, |id| Message::Recover(
        id.to_string(),
        app::Recovery::Discard
    ));
    send!(on_next_send, |id| Message::Recover(
        id.to_string(),
        app::Recovery::Next
    ));
    send!(on_stop, || Message::Stop);
    send!(on_attach, || Message::Attach);
    send!(on_dictate, || Message::Voice(app::VoiceEvent::Toggle));
    send_with!(on_detach, |_app, index| usize::try_from(index)
        .ok()
        .map(Message::Detach));

    send_with!(on_toggle_picker, |_app, number| Picker::from_index(number)
        .map(Message::TogglePicker));
    send!(on_close_picker, || Message::ClosePicker);
    send_with!(on_pick, |app, index| app.picker.and_then(|picker| {
        model::items(app, picker)
            .into_iter()
            .nth(usize::try_from(index).ok()?)
            .map(|item| item.message)
    }));
    send!(on_menu_filter_edited, |text| Message::PickerFilter(
        text.to_string()
    ));
    send!(on_menu_action, || Message::AddProject);

    // The open session's timeline and the lines above its composer.
    send_with!(on_open_panel, |_app, number| present::panel_of(number)
        .map(Message::OpenPanel));
    send_with!(on_toggle_row, |app, key| in_session(
        app,
        TimelineEvent::Toggle(key.to_string())
    ));
    // Shown once more, for how long the work has gone on.
    send!(on_live_tick, || Message::Settled);
    send_with!(on_timeline_near_start, |app| in_session(
        app,
        TimelineEvent::NearStart
    ));
    send_with!(on_undo, |app, key| in_session(
        app,
        TimelineEvent::Undo(key.to_string())
    ));
    send_with!(on_review, |app, key, file| in_session(
        app,
        TimelineEvent::Review {
            tool: key.to_string(),
            file: usize::try_from(file).unwrap_or_default(),
        }
    ));
    send!(on_continue_run, || Message::ContinueRun);
    send!(on_link, |url| Message::OpenLink(url.to_string()));
    send!(on_steer_queued, |id| Message::SteerQueued(id.to_string()));
    send!(on_cancel_queued, |id| Message::CancelQueued(id.to_string()));
    send!(on_fork_from, |key| Message::SessionMenu(
        crate::app::SessionAction::ForkBefore(key.to_string())
    ));
    send!(on_stop_job, |id| Message::Job(crate::app::JobEvent::Stop(
        id.to_string()
    )));
    send!(on_stop_desktop, |id| Message::Desktop(
        crate::app::desktop_agents::DesktopEvent::Stop(id.to_string())
    ));
    send!(on_move_command, |call| Message::Job(
        crate::app::JobEvent::Move(call.to_string())
    ));
    send_with!(on_goal_command, |_app, word| crate::app::GoalAction::named(
        &word
    )
    .map(|action| Message::Goal(crate::app::GoalEvent::Act(action))));

    // The cards for what the open session waits on.
    send!(on_undo_keep, |session| Message::UndoKeep(
        session.to_string()
    ));
    send!(on_undo_cancel, |session| Message::UndoCancel(
        session.to_string()
    ));
    send_with!(on_approve, |_app, request, reply| reply_of(reply).map(
        |reply| Message::Approve {
            request: request.to_string(),
            reply,
        }
    ));
    send!(on_show_whole, |card| Message::ShowWhole(card.to_string()));
    send!(on_refuse, |request| Message::Refuse(request.to_string()));
    send!(on_refuse_reason, |reason| Message::RefuseReason(
        reason.to_string()
    ));
    send!(on_refuse_send, || Message::RefuseSend);
    send!(on_refuse_cancel, || Message::RefuseCancel);
    send!(on_form_choose, |form, key, value| Message::FormChoose {
        form: form.to_string(),
        key: key.to_string(),
        value: value.to_string(),
    });
    send!(on_form_type, |form, key, text| Message::FormType {
        form: form.to_string(),
        key: key.to_string(),
        text: text.to_string(),
    });
    send!(on_form_flag, |form, key, flag| Message::FormFlag {
        form: form.to_string(),
        key: key.to_string(),
        flag,
    });
    send!(on_form_send, |form| Message::FormSend(form.to_string()));
    send!(on_form_dismiss, |form| Message::FormDismiss(
        form.to_string()
    ));

    let keys = Rc::clone(controller);
    logic.on_key(move |text, command, shift, alt, repeat| {
        let press = KeyPress::new(&text, command, shift, alt).repeated(repeat);
        let message = keys
            .shell
            .try_borrow()
            .ok()
            .and_then(|shell| window_key(&shell.app, &press));
        message.is_some_and(|message| {
            keys.dispatch(message);
            true
        })
    });
    let paste = Rc::clone(controller);
    logic.on_composer_paste(move |text| {
        if !text.is_empty() && crate::clipboard::image_path(&text).is_none() {
            return false;
        }
        paste.dispatch(Message::PasteImage(text.to_string()));
        true
    });
    let composer = Rc::clone(controller);
    logic.on_composer_key(move |text, command, shift, alt, repeat| {
        let press = KeyPress::new(&text, command, shift, alt).repeated(repeat);
        let message = composer.shell.try_borrow().ok().and_then(|shell| {
            let menu_open = shell.app.menu.as_ref().is_some_and(|m| !m.items.is_empty());
            // The approval keys work while typing too.
            shell
                .app
                .approval_key(&press)
                .or_else(|| app::compose_key(&press, menu_open))
        });
        message.is_some_and(|message| {
            composer.dispatch(message);
            true
        })
    });
}

/// What a dragged project carries before its folder, so a drag from
/// another program is told apart.
const DRAGGED: &str = "harlo-project:";

/// What a sidebar row showing `kind` `id` is, to a drag over it; `upper`
/// while over its top half.
fn row_at(kind: RowKind, id: &str, upper: bool) -> RowAt {
    match kind {
        RowKind::Project => RowAt::Project {
            folder: id.to_owned(),
            upper,
        },
        RowKind::Session => RowAt::Session(id.to_owned()),
        RowKind::More => RowAt::More(id.to_owned()),
    }
}

/// What a key press means anywhere in the window: closing or moving
/// through an open menu, restoring a maximized panel, the documentation,
/// saving the file in the editor, or a shortcut.
#[must_use]
pub fn window_key(app: &App, press: &KeyPress) -> Option<Message> {
    use crate::keys::Key;
    // The dialog waits for an answer; Escape is "Cancel".
    if app.dialog.is_some() && press.key == Key::Escape {
        return Some(Message::Dialog(app::DialogEvent::Cancel));
    }
    // A menu over a sheet closes before the sheet.
    if app.picker.is_some() && press.key == Key::Escape {
        return Some(Message::ClosePicker);
    }
    // Escape takes back a plugin's Remove pressed once before it closes
    // Settings.
    if app.sheets.open.is_some() && press.key == Key::Escape && app.sheets.plugins.removing {
        return Some(Message::Plugins(app::PluginEvent::Keep));
    }
    if app.sheets.open.is_some() && press.key == Key::Escape {
        return Some(Message::Sheet(app::SheetEvent::Close));
    }
    if app.pictures_shown() && press.key == Key::Escape {
        return Some(Message::Pictures(app::PictureEvent::Close));
    }
    if let Some(message) = app.approval_key(press) {
        return Some(message);
    }
    if app.picking_location && press.key == Key::Escape {
        return Some(Message::ToggleLocations);
    }
    if app.picker.is_some() {
        if press.key == Key::Escape {
            return Some(Message::ClosePicker);
        }
        if let Some(message) = app::menu_key(press) {
            return Some(message);
        }
    } else if app.maximized.is_some()
        && let Some(message) = app::restore_key(press)
    {
        return Some(message);
    }
    if app.voice.listening == app::Listening::Recording && press.key == Key::Escape {
        return Some(Message::Voice(app::VoiceEvent::Cancel));
    }
    // F1 opens the documentation, at the part about what's in view.
    if press.key == Key::F1 && !(press.command || press.shift || press.alt) {
        return Some(Message::OpenLink(docs_page(app)));
    }
    // Ctrl+S saves the file whose editor is showing.
    if press.command
        && !press.shift
        && press.key == Key::Character('s')
        && let Some(key) = app.fs.shown.clone()
    {
        return Some(Message::Files(FilesEvent::Save(key)));
    }
    app::shortcut(press)
}

/// The key of the file in the editor tab, if one's open.
fn editing(app: &App) -> Option<String> {
    app.fs.open.first().map(|f| f.key.clone())
}

/// Sends `event` to the open session's timeline.
fn in_session(app: &App, event: TimelineEvent) -> Option<Message> {
    app.active.clone().map(|id| Message::Timeline(id, event))
}

/// An approval's answer by the UI's number: allow once, always, deny, or
/// allow for the rest of the script.
fn reply_of(number: i32) -> Option<PermissionReply> {
    match number {
        0 => Some(PermissionReply::Once),
        1 => Some(PermissionReply::Always),
        2 => Some(PermissionReply::Reject),
        3 => Some(PermissionReply::Script),
        _ => None,
    }
}

/// What a panel's Refresh button does.
fn refresh(panel: Panel) -> Option<Message> {
    match panel {
        Panel::Context => Some(Message::Context(ContextEvent::Refresh)),
        Panel::Changes => Some(Message::Changes(ChangesEvent::Refresh)),
        Panel::Files => Some(Message::Files(FilesEvent::Refresh)),
        Panel::Plugin(_) => Some(Message::Views(crate::app::ViewEvent::Refresh)),
        Panel::Todos
        | Panel::Subagents
        | Panel::Notes
        | Panel::Memory
        | Panel::Asides
        | Panel::Browser => None,
    }
}
