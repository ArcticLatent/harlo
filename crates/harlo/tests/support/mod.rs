//! Shared helpers for the UI tests: the real window on Slint's testing
//! backend, driven from an app connected to a demo snapshot.

// Each test binary uses some of these helpers; `expect` would fail in the
// ones that use them all.
#![allow(dead_code, reason = "shared by test binaries that each use a part")]

// Rust guideline compliant 2026-10-09

pub mod demo;
pub mod tasks;

use harlo::Driver;
use harlo::app::{App, Message};
use harlo::ui::AppWindow;
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle as _, LogicalPosition};

/// The window size the design was drawn at.
pub const WINDOW: (f32, f32) = (1588.0, 947.0);

/// The window showing an app, headless.
pub struct Ui {
    pub window: AppWindow,
    pub driver: Driver,
}

/// How long a panel, the sidebar or the terminals take to slide open or
/// closed, with room to spare: `Motion.slide` is 200 ms.
pub const SLIDE_MS: u64 = 250;

/// The parts of the window F6 goes round, as `Regions` numbers them in
/// `ui/widgets.slint`.
pub mod part {
    pub const RAIL: i32 = 0;
    pub const SIDEBAR: i32 = 1;
    pub const TABS: i32 = 2;
    pub const CONTENT: i32 = 3;
    pub const COMPOSER: i32 = 4;
    pub const CONTROLS: i32 = 5;
    pub const PANEL: i32 = 6;
    pub const PANELS: i32 = 7;
    pub const TERMINAL: i32 = 8;
}

/// Opens the window on the testing backend, showing `app`.
pub fn ui(app: App) -> Ui {
    ui_at(app, WINDOW)
}

/// Opens the window at `size`, showing `app`.
pub fn ui_at(app: App, size: (f32, f32)) -> Ui {
    // The backend is set up once per thread; a test may open several windows.
    thread_local! {
        static BACKEND: () = i_slint_backend_testing::init_no_event_loop();
    }
    BACKEND.with(|()| ());
    let window = AppWindow::new().expect("the window opens");
    let driver = Driver::new(&window, app, size);
    window.show().expect("the window shows");
    // Showing it reports its size and the composer's cursor.
    let _ = driver.take_messages();
    Ui { window, driver }
}

impl Ui {
    /// The app as it is now.
    pub fn app(&self) -> std::cell::Ref<'_, App> {
        self.driver.app()
    }

    /// Applies `message`, as if a task had sent it.
    pub fn send(&self, message: Message) {
        self.driver.send(message);
    }

    /// Takes one turn of the event loop: timers that are due fire, then
    /// what changed is acted on.
    #[expect(
        clippy::unused_self,
        reason = "the loop is the backend's, but tests read better asking the window to turn"
    )]
    pub fn turn(&self) {
        slint::platform::update_timers_and_animations();
    }

    /// Lets `ms` milliseconds pass on the window's clock, so motion under
    /// way ends.
    #[expect(
        clippy::unused_self,
        reason = "the clock is the backend's, but tests read better asking the window to wait"
    )]
    pub fn wait(&self, ms: u64) {
        // Motion asked for since the clock last moved starts first, then
        // runs its course.
        slint::platform::update_timers_and_animations();
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    }

    /// The messages the window sent since the last call.
    pub fn messages(&self) -> Vec<Message> {
        self.driver.take_messages()
    }

    /// Every element labelled `label`, such as a text showing it.
    pub fn find(&self, label: &str) -> Vec<ElementHandle> {
        ElementHandle::find_by_accessible_label(&self.window, label).collect()
    }

    /// Whether the window shows `text`.
    pub fn shows(&self, text: &str) -> bool {
        !self.find(text).is_empty()
    }

    /// The button labelled `label`.
    ///
    /// # Panics
    ///
    /// Panics if there's none.
    pub fn button(&self, label: &str) -> ElementHandle {
        self.find(label)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .unwrap_or_else(|| panic!("no button labelled {label:?}"))
    }

    /// What the button labelled `label` says under its name, such as a
    /// row's value.
    ///
    /// # Panics
    ///
    /// Panics when no button has that label.
    pub fn described(&self, label: &str) -> String {
        self.button(label)
            .accessible_description()
            .map(|about| about.to_string())
            .unwrap_or_default()
    }

    /// Presses the button labelled `label`.
    pub fn press(&self, label: &str) {
        self.button(label).invoke_accessible_default_action();
    }

    /// Shows Settings' section titled `title`; every group is open, and
    /// the list is turned down to it when it's out of sight.
    ///
    /// # Panics
    ///
    /// Panics if Settings lists no such section.
    pub fn section(&self, title: &str) {
        assert!(
            harlo::app::Section::ALL.iter().any(|s| s.title() == title),
            "a section of Settings"
        );
        let listed = |e: &ElementHandle| e.size().height <= 30.0 && e.size().width > 100.0;
        let found = |ui: &Self| {
            ui.find(title)
                .into_iter()
                .any(|e| e.accessible_role() == Some(AccessibleRole::Button) && listed(&e))
        };
        // The list starts under the search field.
        let field = self
            .find("Search settings")
            .into_iter()
            .next()
            .expect("Settings' search field");
        let at = field.absolute_position();
        let position = LogicalPosition::new(
            at.x + field.size().width / 2.0,
            at.y + field.size().height + 200.0,
        );
        let window = self.window.window();
        // From the top of the list, down until it shows.
        if !found(self) {
            window.dispatch_event(WindowEvent::PointerMoved { position });
            window.dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: 6000.0,
            });
            self.turn();
        }
        for _ in 0..12 {
            if found(self) {
                break;
            }
            window.dispatch_event(WindowEvent::PointerMoved { position });
            window.dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: -360.0,
            });
            self.turn();
        }
        self.button_where(title, listed)
            .invoke_accessible_default_action();
    }

    /// Turns the wheel over Settings' page by `clicks`, down when
    /// negative: what a scroll view cuts off isn't found at all.
    ///
    pub fn scroll_page(&self, clicks: i32) {
        // The card is in the middle of the window, its page right of
        // its list: the window's middle is on the page.
        let size = self
            .window
            .window()
            .size()
            .to_logical(self.window.window().scale_factor());
        let position = LogicalPosition::new(size.width / 2.0, size.height / 2.0);
        let window = self.window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        for _ in 0..clicks.unsigned_abs() {
            window.dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: if clicks > 0 { 120.0 } else { -120.0 },
            });
        }
        self.turn();
    }

    /// Presses the button labelled `label` on Settings' page, scrolling
    /// the page from its top until the button is in sight.
    pub fn press_on_page(&self, label: &str) {
        if self.find(label).is_empty() {
            self.scroll_page(40);
            for _ in 0..40 {
                if !self.find(label).is_empty() {
                    break;
                }
                self.scroll_page(-1);
            }
        }
        self.press(label);
    }

    /// The button labelled `label` that `accepts`.
    ///
    /// # Panics
    ///
    /// Panics if there's none.
    pub fn button_where(
        &self,
        label: &str,
        accepts: impl Fn(&ElementHandle) -> bool,
    ) -> ElementHandle {
        self.find(label)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button) && accepts(e))
            .unwrap_or_else(|| panic!("no such button labelled {label:?}"))
    }

    /// Presses the rail button labelled `label`, such as `Changes` or
    /// `Terminal`, and lets what it opens slide fully into view.
    pub fn open(&self, label: &str) {
        self.press(label);
        self.wait(SLIDE_MS);
    }

    /// Types `text` into the field labelled `label`, replacing what's there.
    ///
    /// # Panics
    ///
    /// Panics if there's no such field.
    pub fn fill(&self, label: &str, text: &str) {
        let field = self
            .find(label)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
            .unwrap_or_else(|| panic!("no field labelled {label:?}"));
        field.set_accessible_value(text);
    }

    /// What the field labelled `label` holds, if there is such a field.
    #[must_use]
    pub fn holds(&self, label: &str) -> Option<String> {
        self.find(label)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
            .and_then(|e| e.accessible_value())
            .map(Into::into)
    }

    /// Clicks into the field labelled `label`, giving it the focus.
    ///
    /// # Panics
    ///
    /// Panics if there's no such field.
    pub fn focus(&self, label: &str) {
        let field = self
            .find(label)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
            .unwrap_or_else(|| panic!("no field labelled {label:?}"));
        let at = field.absolute_position();
        let size = field.size();
        let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
        let window = self.window.window();
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    /// Types `text` into the field labelled `label`, replacing what's there,
    /// then presses Enter in it, as a person saving it would.
    ///
    /// # Panics
    ///
    /// Panics if there's no such field.
    pub fn enter(&self, label: &str, text: &str) {
        // A click into it gives it the focus that Enter goes to.
        self.focus(label);
        self.fill(label, text);
        let window = self.window.window();
        let enter = slint::SharedString::from(slint::platform::Key::Return);
        window.dispatch_event(WindowEvent::KeyPressed {
            text: enter.clone(),
        });
        window.dispatch_event(WindowEvent::KeyReleased { text: enter });
    }

    /// Drags the element labelled `label` by `by` with the left button, from
    /// its middle, and lets go.
    ///
    /// # Panics
    ///
    /// Panics if there's no such element.
    pub fn drag(&self, label: &str, by: (f32, f32)) {
        let handle = self
            .find(label)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("nothing labelled {label:?}"));
        let at = handle.absolute_position();
        let size = handle.size();
        let from = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
        let to = LogicalPosition::new(from.x + by.0, from.y + by.1);
        let window = self.window.window();
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerMoved { position: from },
            WindowEvent::PointerPressed {
                position: from,
                button,
            },
            WindowEvent::PointerMoved { position: to },
            WindowEvent::PointerReleased {
                position: to,
                button,
            },
        ] {
            window.dispatch_event(event);
        }
    }

    /// Presses the right mouse button on the middle of the element showing
    /// `text`, and lets go, as for its menu.
    ///
    /// # Panics
    ///
    /// Panics if nothing shows it.
    pub fn right_click(&self, text: &str) {
        let position = self.middle(text);
        let window = self.window.window();
        let button = PointerEventButton::Right;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    /// Drags the element showing `from` with the left button onto the
    /// element showing `onto`, over its top edge when `upper`, else just
    /// below its bottom edge, moving in steps as a hand does; and lets go
    /// there when `drop`.
    ///
    /// # Panics
    ///
    /// Panics if nothing shows either.
    pub fn drag_onto(&self, from: &str, onto: &str, upper: bool, drop: bool) {
        let start = self.middle(from);
        let target = self
            .find(onto)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("nothing shows {onto:?}"));
        let at = target.absolute_position();
        let size = target.size();
        let end = LogicalPosition::new(
            at.x + size.width / 2.0,
            if upper {
                at.y + 1.0
            } else {
                at.y + size.height + 4.0
            },
        );
        let window = self.window.window();
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerMoved { position: start });
        window.dispatch_event(WindowEvent::PointerPressed {
            position: start,
            button,
        });
        for step in 1..=8_u8 {
            let along = f32::from(step) / 8.0;
            let position = LogicalPosition::new(
                start.x + (end.x - start.x) * along,
                start.y + (end.y - start.y) * along,
            );
            window.dispatch_event(WindowEvent::PointerMoved { position });
            self.turn();
        }
        if drop {
            window.dispatch_event(WindowEvent::PointerReleased {
                position: end,
                button,
            });
        }
    }

    /// The middle of the element showing `text`, in the window.
    fn middle(&self, text: &str) -> LogicalPosition {
        let handle = self
            .find(text)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("nothing shows {text:?}"));
        let at = handle.absolute_position();
        let size = handle.size();
        LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0)
    }

    /// Moves the pointer onto the middle of the element showing `text`.
    ///
    /// # Panics
    ///
    /// Panics if nothing shows it.
    pub fn hover(&self, text: &str) {
        let handle = self
            .find(text)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("nothing shows {text:?}"));
        let at = handle.absolute_position();
        let size = handle.size();
        let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
    }

    /// Turns the mouse wheel over the element showing `text`, `clicks` times
    /// (up when positive), letting each turn's motion end.
    ///
    /// # Panics
    ///
    /// Panics if nothing shows it.
    pub fn wheel(&self, text: &str, clicks: i32) {
        let handle = self
            .find(text)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("nothing shows {text:?}"));
        let at = handle.absolute_position();
        let size = handle.size();
        let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
        let window = self.window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        for _ in 0..clicks.unsigned_abs() {
            window.dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: if clicks > 0 { 120.0 } else { -120.0 },
            });
            self.wait(400);
        }
    }

    /// Makes the window `width` wide, at the design's height.
    pub fn resize(&self, width: f32) {
        self.window
            .window()
            .set_size(slint::LogicalSize::new(width, WINDOW.1));
        // The window reports its new size from its change handlers, which run
        // with the event loop's next turn.
        slint::platform::update_timers_and_animations();
    }

    /// Presses and lets go of `key`, with no other key held.
    pub fn key(&self, key: Key) {
        let text = slint::SharedString::from(key);
        let window = self.window.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
        // What takes the keyboard next does so in its change handlers.
        self.turn();
    }

    /// Presses `key` while `held`, such as Shift or Control, is down.
    pub fn key_with(&self, held: Key, key: Key) {
        let held = slint::SharedString::from(held);
        let window = self.window.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
        self.key(key);
        window.dispatch_event(WindowEvent::KeyReleased { text: held });
    }

    /// The part of the window F6 last went to, one of [`part`]'s.
    pub fn part(&self) -> i32 {
        self.window.global::<harlo::ui::Keyboard>().get_region()
    }

    /// Presses F6 until the keyboard is in `part`.
    ///
    /// # Panics
    ///
    /// Panics if the round never comes to it: it isn't showing.
    pub fn f6_to(&self, part: i32) {
        for _ in 0..9 {
            self.key(Key::F6);
            if self.part() == part {
                return;
            }
        }
        panic!("F6 never reached part {part}");
    }

    /// Presses Tab until the keyboard is on what is labelled `label`.
    ///
    /// # Panics
    ///
    /// Panics if a dozen stops on it still isn't.
    pub fn tab_to(&self, label: &str) {
        for _ in 0..12 {
            self.key(Key::Tab);
            if self.keyboard_on() == label {
                return;
            }
        }
        panic!(
            "Tab never reached {label:?}, last on {:?}",
            self.keyboard_on()
        );
    }

    /// The label of the button, row or tab the keyboard is on; empty when
    /// it is in a text field, on a card or nowhere.
    pub fn keyboard_on(&self) -> String {
        self.window
            .global::<harlo::ui::Keyboard>()
            .get_on()
            .to_string()
    }

    /// The tabs titled `title`, in the center or the terminals' strip.
    pub fn tabs(&self, title: &str) -> Vec<ElementHandle> {
        self.find(title)
            .into_iter()
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Tab))
            .collect()
    }
}
