//! Terminals in the strip under the center: a real shell that answers what's
//! typed into the window, its colours, scrolling back, selecting, and the
//! tab closing when the shell exits.
//!
//! The shells are `/bin/sh` in a scratch folder outside the repository,
//! never the user's own shell or its startup files.

// Rust guideline compliant 2026-10-09

mod support;

use std::path::Path;
use std::time::Duration;

use alacritty_terminal::term::TermMode;
use harlo::app::{App, Message, TerminalEvent};
use harlo::term::{self, Key, Mods, Palette};
use harlo::ui::{Logic, State};
use slint::ComponentHandle as _;
use slint::Model as _;
use slint::platform::{Key as SlintKey, PointerEventButton, WindowEvent};
use slint::{LogicalPosition, SharedString};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// How long a shell gets to answer.
const ANSWER: Duration = Duration::from_secs(10);

/// The demo app, with terminals running `/bin/sh` in `folder`.
fn app(folder: &Path) -> App {
    demo::app().terminal_shell("/bin/sh", folder.to_string_lossy())
}

/// The shown terminal's visible lines.
fn lines(ui: &Ui) -> Vec<String> {
    ui.app()
        .terminals
        .active()
        .map(|shell| shell.screen.text())
        .unwrap_or_default()
}

/// Whether the shown terminal has a line that is exactly `text`.
fn has_line(ui: &Ui, text: &str) -> bool {
    lines(ui).iter().any(|line| line == text)
}

/// Clicks into the terminal, so keys go to it.
fn click_in(ui: &Ui) {
    let screen = ui
        .find("Terminal screen")
        .into_iter()
        .next()
        .expect("the terminal");
    let at = screen.absolute_position();
    let size = screen.size();
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    let window = ui.window.window();
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}

/// Presses and lets go of the key whose text is `text`.
fn key(ui: &Ui, text: impl Into<SharedString>) {
    let text = text.into();
    let window = ui.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

/// Types `text` into the window, a key at a time; `\n` is Enter.
fn type_text(ui: &Ui, text: &str) {
    for c in text.chars() {
        key(ui, SharedString::from(c.to_string()));
    }
}

/// Holds the Control key while pressing `c`, for the shell. (On a Mac the
/// key itself arrives as Meta: Control there is what Command sends.)
fn control(ui: &Ui, c: &str) {
    held(
        ui,
        if cfg!(target_os = "macos") {
            SlintKey::Meta
        } else {
            SlintKey::Control
        },
        c,
    );
}

/// Holds the key of the window's shortcuts while pressing `c`: Control,
/// or a Mac's Command.
fn command(ui: &Ui, c: &str) {
    held(ui, SlintKey::Control, c);
}

/// Holds `modifier` while pressing `c`.
fn held(ui: &Ui, modifier: SlintKey, c: &str) {
    let window = ui.window.window();
    let modifier = SharedString::from(modifier);
    window.dispatch_event(WindowEvent::KeyPressed {
        text: modifier.clone(),
    });
    key(ui, c);
    window.dispatch_event(WindowEvent::KeyReleased { text: modifier });
}

/// A window with a shell started from the rail and sized to the strip.
fn started(folder: &Path) -> (Ui, Tasks) {
    let ui = ui(app(folder));
    let mut tasks = Tasks::new();
    ui.open("Terminal");
    assert!(ui.app().terminals_shown());
    assert!(
        tasks.until(&ui, ANSWER, |ui| !lines(ui).concat().is_empty()),
        "the shell prompts"
    );
    click_in(&ui);
    (ui, tasks)
}

#[test]
fn a_shell_answers_what_is_typed_into_the_window() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(&ui, "echo $((6*7))\n");
    assert!(
        tasks.until(&ui, ANSWER, |ui| has_line(ui, "42")),
        "{:?}",
        lines(&ui)
    );
    // The reader fills the screen before its message reaches the window.
    assert!(
        tasks.until(&ui, ANSWER, |ui| ui.shows("42")),
        "the window draws it"
    );

    // The shell knows the strip's size, not the size it started at: the
    // window sends it once it has held still.
    ui.wait(100);
    type_text(&ui, "stty size\n");
    let size = |ui: &Ui| {
        lines(ui).iter().find_map(|line| {
            let (rows, columns) = line.split_once(' ')?;
            Some((rows.parse::<usize>().ok()?, columns.parse::<usize>().ok()?))
        })
    };
    assert!(tasks.until(&ui, ANSWER, |ui| size(ui).is_some()));
    let (rows, columns) = size(&ui).expect("the size");
    assert!(rows < 24, "the strip is shorter: {rows}");
    assert!(columns > 80, "and wider: {columns}");
    let shown = ui.window.global::<State>().get_term_lines().row_count();
    assert_eq!(shown, rows, "the window draws every line");
}

#[test]
fn control_c_interrupts_and_exit_closes_the_tab() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(&ui, "sleep 30\n");
    // An interrupt that comes before `sleep` has started reaches only the
    // shell, so it's pressed again until the prompt comes back. It also
    // throws away typing the shell hasn't read yet, so the next command
    // waits for that prompt.
    let prompt_back = |ui: &Ui| lines(ui).iter().filter(|l| l.contains('$')).count() >= 2;
    let interrupted = (0..5).any(|_| {
        control(&ui, "c");
        tasks.until(&ui, std::time::Duration::from_secs(1), prompt_back)
    });
    assert!(interrupted, "the prompt comes back: {:?}", lines(&ui));
    type_text(&ui, "echo do''ne\n");
    assert!(
        tasks.until(&ui, ANSWER, |ui| has_line(ui, "done")),
        "not waiting 30 seconds: {:?}",
        lines(&ui)
    );
    // Typing before the shell reads again could be thrown away too.
    assert!(
        tasks.until(&ui, ANSWER, |ui| lines(ui)
            .iter()
            .filter(|l| l.contains('$'))
            .count()
            >= 3),
        "the prompt after it: {:?}",
        lines(&ui)
    );

    type_text(&ui, "exit\n");
    assert!(
        tasks.until(&ui, ANSWER, |ui| ui.app().terminals.shells().is_empty()),
        "the tab closes with the shell: {:?}",
        lines(&ui)
    );
    assert!(!ui.app().terminals_shown());
    assert_eq!(ui.app().send_error, None, "an exit isn't an error");

    // The keyboard goes back to the message, so window keys work again.
    // What the shell's end queued runs first.
    tasks.until(&ui, std::time::Duration::from_millis(300), |_| false);
    command(&ui, ",");
    assert!(
        tasks.until(&ui, ANSWER, |ui| ui.app().sheets.open.is_some()),
        "Ctrl+, opens Settings once the terminal is gone"
    );
}

#[test]
fn control_keys_go_to_the_shell_not_the_window() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    let documents = ui.app().documents().len();
    // Ctrl+W deletes the word before the cursor; it doesn't close a tab.
    type_text(&ui, "echo kept gone");
    control(&ui, "w");
    type_text(&ui, "\n");
    assert!(
        tasks.until(&ui, ANSWER, |ui| has_line(ui, "kept")),
        "{:?}",
        lines(&ui)
    );
    assert_eq!(ui.app().documents().len(), documents);
    assert_eq!(ui.app().terminals.shells().len(), 1);
}

#[test]
fn the_view_scrolls_back_and_typing_returns_to_the_end() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(&ui, "seq 1 300\n");
    assert!(tasks.until(&ui, ANSWER, |ui| has_line(ui, "300")));

    ui.send(Message::Terminal(TerminalEvent::Scroll(100)));
    assert!(!has_line(&ui, "300"), "scrolled back");
    assert!(ui.window.global::<State>().get_term_scrolled());

    type_text(&ui, "x");
    assert!(has_line(&ui, "300") || lines(&ui).iter().any(|l| l.ends_with('x')));
    assert!(!ui.window.global::<State>().get_term_scrolled());
}

#[test]
fn a_selection_is_copied_as_text() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(&ui, "echo alpha beta\n");
    assert!(tasks.until(&ui, ANSWER, |ui| has_line(ui, "alpha beta")));
    let line = lines(&ui)
        .iter()
        .position(|l| l == "alpha beta")
        .expect("the answer");

    // A drag from the first cell's left half to the fifth cell's right half.
    ui.send(Message::Terminal(TerminalEvent::SelectFrom {
        line,
        column: 0.2,
        words: false,
    }));
    ui.send(Message::Terminal(TerminalEvent::SelectTo(line, 4.8)));
    let copied = ui.window.global::<Logic>().invoke_terminal_selection();
    assert_eq!(copied, "alpha");

    // A double click takes the word.
    ui.send(Message::Terminal(TerminalEvent::SelectFrom {
        line,
        column: 7.5,
        words: true,
    }));
    ui.send(Message::Terminal(TerminalEvent::SelectTo(line, 7.5)));
    let copied = ui.window.global::<Logic>().invoke_terminal_selection();
    assert_eq!(copied, "beta");

    // Typing drops it.
    type_text(&ui, " ");
    assert_eq!(ui.window.global::<Logic>().invoke_terminal_selection(), "");
}

/// The colour the window draws the run `text` in, once it shows it: the
/// window takes a screen's lines a moment after the app has them.
fn shown(ui: &Ui, text: &str) -> Option<slint::Color> {
    ui.window
        .global::<State>()
        .get_term_lines()
        .iter()
        .flat_map(|line| line.runs.iter().collect::<Vec<_>>())
        .find(|run| run.text == text)
        .map(|run| run.color)
}

/// The colour the window draws the run `text` in.
fn drawn(ui: &Ui, text: &str) -> slint::Color {
    shown(ui, text).unwrap_or_else(|| panic!("the run {text}"))
}

/// A program's sixteen named colours are the theme's, the bright ones apart
/// from the normal ones; a colour asked for by number or as red, green and
/// blue is the one every terminal gives.
#[test]
fn colours_come_from_the_theme() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(
        &ui,
        "printf '\\033[31mred\\033[0m \\033[91mlit\\033[0m \\033[38;5;196mcube\\033[0m \
         \\033[38;2;1;2;3mtrue\\033[0m \\033[1mbold\\033[0m\\n'\n",
    );
    assert!(tasks.until(&ui, ANSWER, |ui| has_line(ui, "red lit cube true bold")));
    let app = ui.app();
    let t = app.tokens;
    let palette = Palette::new(&t);
    let view = app
        .terminals
        .active()
        .expect("the terminal")
        .screen
        .view(&palette);
    let runs: Vec<_> = view.lines.iter().flatten().collect();
    let run = |text: &str| {
        *runs
            .iter()
            .find(|r| r.text == text)
            .unwrap_or_else(|| panic!("the run {text}"))
    };
    assert_eq!(run("red").style.fg, t.terminal_red, "the theme's red");
    assert_eq!(
        run("lit").style.fg,
        t.terminal_bright_red,
        "the theme's bright red"
    );
    assert_ne!(
        t.terminal_red, t.terminal_bright_red,
        "Harlo's own theme has a bright red of its own"
    );
    assert_eq!(
        run("cube").style.fg.to_string(),
        "#ff0000",
        "196 of the 256 is xterm's red in every theme"
    );
    assert_eq!(run("true").style.fg.to_string(), "#010203", "as asked for");
    assert!(run("bold").style.bold);
    assert!(!run("red").style.bold);
}

/// Changing the theme recolours what the terminal already shows.
#[test]
fn a_theme_change_recolours_the_terminal() {
    use harlo::app::{SettingChoice, SheetEvent};
    use harlo::theme::color;

    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(
        &ui,
        "printf '\\033[32mgreen\\033[0m \\033[92mlime\\033[0m\\n'\n",
    );
    assert!(tasks.until(&ui, ANSWER, |ui| has_line(ui, "green lime")));
    let dark = ui.app().tokens;
    assert!(
        tasks.until(&ui, ANSWER, |ui| shown(ui, "green")
            == Some(color(dark.terminal_green))),
        "the dark theme's green"
    );
    assert_eq!(drawn(&ui, "lime"), color(dark.terminal_bright_green));

    // Light, in Settings → Appearance.
    ui.send(Message::Sheet(SheetEvent::Choose(
        SettingChoice::Appearance,
        1,
    )));
    let light = ui.app().tokens;
    assert_ne!(dark.terminal_green, light.terminal_green);
    assert_eq!(drawn(&ui, "green"), color(light.terminal_green));
    assert_eq!(drawn(&ui, "lime"), color(light.terminal_bright_green));
    assert_eq!(
        ui.window.global::<State>().get_term_background(),
        color(light.background_base)
    );
}

/// More contrast changes the window's text, not a program's output: the
/// terminal's named colours stay the scheme's own.
#[test]
fn more_contrast_leaves_the_terminals_colours_alone() {
    use harlo::app::{SettingChoice, SheetEvent};
    use harlo::theme::color;

    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(
        &ui,
        "printf '\\033[31mred\\033[0m \\033[94msky\\033[0m\\n'\n",
    );
    assert!(tasks.until(&ui, ANSWER, |ui| has_line(ui, "red sky")));
    let standard = ui.app().tokens;
    assert!(
        tasks.until(&ui, ANSWER, |ui| shown(ui, "red")
            == Some(color(standard.terminal_red))),
        "the theme's red"
    );

    // More, in Settings → Appearance.
    ui.send(Message::Sheet(SheetEvent::Choose(
        SettingChoice::Contrast,
        1,
    )));
    let more = ui.app().tokens;
    assert_eq!(more.contrast, harlo_core::theme::Contrast::More);
    assert_ne!(
        standard.text_weak, more.text_weak,
        "the window's own text is lifted"
    );
    assert_eq!(standard.terminal(), more.terminal());
    assert_eq!(drawn(&ui, "red"), color(standard.terminal_red));
    assert_eq!(drawn(&ui, "sky"), color(standard.terminal_bright_blue));
}

#[test]
fn the_rail_button_hides_and_shows_the_running_shell() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (ui, mut tasks) = started(scratch.path());
    type_text(&ui, "echo kept\n");
    assert!(tasks.until(&ui, ANSWER, |ui| has_line(ui, "kept")));
    ui.press("Hide terminals");
    assert!(!ui.app().terminals_shown());
    ui.open("Terminal");
    assert!(ui.app().terminals_shown());
    assert_eq!(ui.app().terminals.shells().len(), 1, "the same shell");
    assert!(
        tasks.until(&ui, ANSWER, |ui| ui.shows("kept")),
        "its screen is drawn again"
    );
}

// Keys, as the terminal sends them.

fn sent(key: &Key, mods: Mods) -> Vec<u8> {
    term::encode(key, mods, TermMode::empty()).expect("the key sends something")
}

const CTRL: Mods = Mods {
    ctrl: true,
    alt: false,
    shift: false,
};

#[test]
fn keys_send_what_shells_expect() {
    let none = Mods::default();
    assert_eq!(sent(&Key::Text("c".into()), CTRL), [3]);
    assert_eq!(sent(&Key::Text("C".into()), CTRL), [3], "shifted too");
    assert_eq!(
        sent(&Key::Text("x".into()), Mods { alt: true, ..none }),
        b"\x1bx"
    );
    assert_eq!(sent(&Key::Enter, none), b"\r");
    assert_eq!(sent(&Key::Backspace, none), [0x7f]);
    assert_eq!(
        sent(
            &Key::Tab,
            Mods {
                shift: true,
                ..none
            }
        ),
        b"\x1b[Z"
    );
    assert_eq!(sent(&Key::Up, none), b"\x1b[A");
    assert_eq!(sent(&Key::Up, CTRL), b"\x1b[1;5A");
    assert_eq!(
        term::encode(&Key::Up, none, TermMode::APP_CURSOR),
        Some(b"\x1bOA".to_vec()),
        "a full-screen program's cursor keys"
    );
    assert_eq!(sent(&Key::F(1), none), b"\x1bOP");
    assert_eq!(sent(&Key::F(5), none), b"\x1b[15~");
    assert_eq!(sent(&Key::Delete, none), b"\x1b[3~");
    assert_eq!(sent(&Key::Text("é".into()), none), "é".as_bytes());
}

#[test]
fn the_windows_key_text_names_the_keys() {
    let named = |key: SlintKey| Key::from_text(&SharedString::from(key));
    assert_eq!(named(SlintKey::UpArrow), Some(Key::Up));
    assert_eq!(named(SlintKey::Return), Some(Key::Enter));
    assert_eq!(named(SlintKey::F12), Some(Key::F(12)));
    assert_eq!(named(SlintKey::PageDown), Some(Key::PageDown));
    assert_eq!(
        named(SlintKey::Shift),
        None,
        "a modifier alone sends nothing"
    );
    assert_eq!(named(SlintKey::Menu), None);
    assert_eq!(Key::from_text("a"), Some(Key::Text("a".into())));
}
