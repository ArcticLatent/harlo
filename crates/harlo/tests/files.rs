//! The Files panel and the editor tab: the folder's tree, opening a file,
//! editing and saving, closing with unsaved changes, and changes made on
//! disk meanwhile.
//!
//! The demo app's requests never run, so these tests hand it what the server
//! would send: listings, file contents, save results and change reports.

// Rust guideline compliant 2026-10-09

mod support;

use std::collections::HashSet;
use std::path::Path;

use harlo::app::{Document, FilesEvent, Message, OpenFile};
use harlo::ui::Content;
use harlo_core::server::{FileChange, FileMatch, FileRead, Update};
use harlo_core::workspace::{Event, EventKind};
use i_slint_backend_testing::AccessibleRole;
use slint::ComponentHandle as _;
use slint::LogicalPosition;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use support::part::{CONTENT, PANEL};
use support::{Ui, demo, ui};

const COMPOSER: &str = "Send a message to continue this session…";

/// "pi update" in the demo data.
const PI_UPDATE: &str = "ses_demo_03";

fn entry(path: &str, directory: bool) -> FileMatch {
    FileMatch {
        path: path.into(),
        directory,
    }
}

fn files(event: FilesEvent) -> Message {
    Message::Files(event)
}

/// The window with "pi update" open, the Files panel showing its folder's
/// root, and that folder's path.
fn with_tree() -> (Ui, String) {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    ui.open("Files");
    let root = ui.app().file_tree().0;
    ui.send(files(FilesEvent::Listed {
        root: root.clone(),
        folder: String::new(),
        entries: Ok(vec![
            entry("src", true),
            entry("target", true),
            entry(".git", true),
            entry("README.md", false),
            entry("logo.png", false),
        ]),
        ignored: HashSet::from(["target".to_owned()]),
    }));
    (ui, root)
}

fn key(root: &str, path: &str) -> String {
    Path::new(root).join(path).to_string_lossy().into_owned()
}

/// Opens `path` and hands it `text` as its contents; returns its key.
fn open(ui: &Ui, root: &str, path: &str, text: &str) -> String {
    ui.send(files(FilesEvent::Open(path.into())));
    let key = key(root, path);
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key: key.clone(),
        bytes: Ok(Some(FileRead::Whole(text.as_bytes().to_vec()))),
    }));
    key
}

/// Types `text` into the editor showing `path`, in place of its text.
fn type_text(ui: &Ui, path: &str, text: &str) {
    ui.fill(path, text);
}

fn dirty(ui: &Ui) -> bool {
    ui.app().shown_file().is_some_and(OpenFile::is_dirty)
}

#[test]
fn the_tree_lists_the_folder_and_opens_folders_in_place() {
    let (ui, root) = with_tree();
    for name in ["src", "target", "README.md", "logo.png"] {
        assert!(ui.shows(name), "{name}");
    }
    assert!(!ui.shows(".git"), "Git's own folder is left out");

    ui.press("src");
    ui.send(files(FilesEvent::Listed {
        root,
        folder: "src".into(),
        entries: Ok(vec![entry("src/main.rs", false)]),
        ignored: HashSet::new(),
    }));
    assert!(ui.shows("main.rs"));
    ui.press("src");
    assert!(!ui.shows("main.rs"), "closed again");
}

#[test]
fn files_and_folders_show_their_types_icons_in_the_themes_flavour() {
    use harlo::app::{SettingChoice, SheetEvent};
    use harlo::file_icons::{self, Flavor};
    use harlo::ui::State;
    use slint::Model as _;

    let (ui, root) = with_tree();
    let icon = |ui: &Ui, name: &str| {
        ui.window
            .global::<State>()
            .get_file_rows()
            .iter()
            .find(|row| row.name == name)
            .expect("its row")
            .icon
    };
    // A dark theme: Mocha's drawings, a file's by its name, a folder's by its.
    assert_eq!(
        icon(&ui, "README.md"),
        file_icons::file("README.md").image(Flavor::Mocha)
    );
    assert_eq!(
        icon(&ui, "logo.png"),
        file_icons::file("logo.png").image(Flavor::Mocha)
    );
    assert_ne!(icon(&ui, "README.md"), icon(&ui, "logo.png"));
    assert_eq!(
        icon(&ui, "src"),
        file_icons::folder("src", false).image(Flavor::Mocha)
    );
    // An open folder shows its open drawing.
    ui.send(files(FilesEvent::Toggle("src".into())));
    assert_eq!(
        icon(&ui, "src"),
        file_icons::folder("src", true).image(Flavor::Mocha)
    );

    // The editor's tab shows the file's icon too.
    open(&ui, &root, "README.md", "# Demo\n");
    let tab = |ui: &Ui| {
        ui.window
            .global::<State>()
            .get_documents()
            .iter()
            .find(|tab| tab.title == "README.md")
            .expect("the file's tab")
    };
    assert!(tab(&ui).file_icon);
    assert_eq!(
        tab(&ui).icon,
        file_icons::file("README.md").image(Flavor::Mocha)
    );

    // A light window, chosen while it's open: Latte's, at once.
    ui.send(Message::Sheet(SheetEvent::Choose(
        SettingChoice::Appearance,
        1,
    )));
    assert_eq!(ui.app().mode(), harlo_core::theme::Mode::Light);
    assert_eq!(
        icon(&ui, "README.md"),
        file_icons::file("README.md").image(Flavor::Latte)
    );
    assert_eq!(
        icon(&ui, "src"),
        file_icons::folder("src", true).image(Flavor::Latte)
    );
    assert_eq!(
        tab(&ui).icon,
        file_icons::file("README.md").image(Flavor::Latte)
    );
}

#[test]
fn clicking_a_file_opens_it_in_the_editor_tab() {
    let (ui, root) = with_tree();
    ui.press("README.md");
    assert_eq!(ui.app().fs.shown, Some(key(&root, "README.md")));
    assert!(ui.shows("Opening…") || ui.shows("Opening the file…"));
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key: key(&root, "README.md"),
        bytes: Ok(Some(FileRead::Whole(b"# Demo\n".to_vec()))),
    }));
    assert_eq!(ui.tabs("README.md").len(), 1, "its tab");
    let field = ui
        .find("README.md")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the editor");
    assert_eq!(field.accessible_value().as_deref(), Some("# Demo\n"));
    // A short file fills the tab and no more: nothing hidden in the editor
    // stretches it past the window, where the keyboard would lose it.
    assert!(field.size().height < 2000.0, "{:?}", field.size());
}

#[test]
fn a_file_is_edited_and_saved() {
    let (ui, root) = with_tree();
    let key = open(&ui, &root, "README.md", "# Demo\n");
    type_text(&ui, "README.md", "# Demo\nHi\n");
    assert_eq!(ui.app().file_text(&key).as_deref(), Some("# Demo\nHi\n"));
    assert!(ui.shows("Unsaved changes"));

    ui.press("Save");
    assert!(ui.shows("Saving…"));
    // A save that fails says why, and keeps the changes.
    ui.send(files(FilesEvent::Saved {
        key: key.clone(),
        text: "# Demo\nHi\n".into(),
        result: Err("disk full".into()),
    }));
    assert!(ui.shows("Couldn't save: disk full"));
    assert!(dirty(&ui));

    // A save that lands clears the mark.
    ui.send(files(FilesEvent::Saved {
        key,
        text: "# Demo\nHi\n".into(),
        result: Ok(()),
    }));
    assert!(!ui.shows("Unsaved changes"));
    assert!(!dirty(&ui));
}

#[test]
fn ctrl_s_saves_the_file_in_the_editor() {
    let (ui, root) = with_tree();
    let key = open(&ui, &root, "README.md", "# Demo\n");
    type_text(&ui, "README.md", "# Demo\nHi\n");
    assert!(ui.shows("Unsaved changes"));

    // The keys go where the caret is, in the editor.
    let editor = ui
        .find("README.md")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the editor");
    let at = editor.absolute_position();
    let size = editor.size();
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + 8.0);
    let window = ui.window.window();
    for event in [
        WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    ] {
        window.dispatch_event(event);
    }
    let control = slint::SharedString::from(slint::platform::Key::Control);
    window.dispatch_event(WindowEvent::KeyPressed {
        text: control.clone(),
    });
    window.dispatch_event(WindowEvent::KeyPressed { text: "s".into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: "s".into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: control });
    assert!(ui.shows("Saving…"), "Ctrl+S saves");
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::Files(FilesEvent::Save(k)) if *k == key))
    );
}

#[test]
fn closing_with_unsaved_changes_asks_first() {
    let (ui, root) = with_tree();
    let _ = open(&ui, &root, "README.md", "# Demo\n");
    type_text(&ui, "README.md", "x");

    ui.send(Message::CloseActiveTab);
    let asked = "Save your changes to README.md before closing?";
    assert!(ui.shows(asked));
    ui.press("Cancel");
    assert!(!ui.shows(asked));

    ui.send(Message::CloseActiveTab);
    ui.press("Don't save");
    assert!(ui.app().shown_file().is_none(), "the session is back");
    assert!(ui.app().fs.open.is_empty());

    // A file without changes closes straight away.
    let key = open(&ui, &root, "README.md", "# Demo\n");
    ui.send(files(FilesEvent::Close(key)));
    assert!(ui.app().fs.open.is_empty());
}

#[test]
fn a_change_on_disk_reloads_or_asks() {
    let (ui, root) = with_tree();
    let key = open(&ui, &root, "README.md", "one\n");

    // No unsaved changes: the new text simply takes over.
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key: key.clone(),
        bytes: Ok(Some(FileRead::Whole(b"two\n".to_vec()))),
    }));
    assert_eq!(ui.app().file_text(&key).as_deref(), Some("two\n"));

    // With unsaved changes, the tab asks.
    type_text(&ui, "README.md", "mine two\n");
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key: key.clone(),
        bytes: Ok(Some(FileRead::Whole(b"three\n".to_vec()))),
    }));
    assert!(ui.shows("This file changed on disk while you had unsaved changes."));
    assert!(ui.app().file_text(&key).is_some_and(|t| t.contains("mine")));
    ui.press("Load the new version");
    assert_eq!(ui.app().file_text(&key).as_deref(), Some("three\n"));
    assert!(!dirty(&ui));

    // Deleted while edited: it says saving puts it back.
    type_text(&ui, "README.md", "again three\n");
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key,
        bytes: Ok(None),
    }));
    assert!(ui.shows("This file was deleted on disk. Saving puts it back."));
}

/// How far below the window's top the open file's text starts.
fn top_of_text(ui: &Ui, path: &str) -> f32 {
    ui.find(path)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the editor")
        .absolute_position()
        .y
}

#[test]
fn a_long_file_opens_at_its_start_and_a_reload_keeps_the_place() {
    let (ui, root) = with_tree();
    let long = |mark: &str| {
        (0..400).fold(String::new(), |text, n| {
            text + &format!("{mark} line {n}\n")
        })
    };
    open(&ui, &root, "src/short.rs", "x\n");
    let top = top_of_text(&ui, "src/short.rs");
    let key = open(&ui, &root, "README.md", &long("first"));
    ui.turn();
    assert!(
        (top_of_text(&ui, "README.md") - top).abs() < 1.0,
        "its start"
    );

    // Reading further down, the file changes on disk.
    let position = slint::LogicalPosition::new(700.0, top + 100.0);
    let window = ui.window.window();
    window.dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
    window.dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position,
        delta_x: 0.0,
        delta_y: -300.0,
    });
    ui.wait(400);
    let place = top_of_text(&ui, "README.md");
    assert!(place < top - 50.0, "scrolled down");
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key: key.clone(),
        bytes: Ok(Some(FileRead::Whole(long("second").into_bytes()))),
    }));
    ui.turn();
    assert!(
        ui.app()
            .file_text(&key)
            .is_some_and(|t| t.starts_with("second"))
    );
    assert!(
        (top_of_text(&ui, "README.md") - place).abs() < 1.0,
        "still there"
    );
}

#[test]
fn files_change_reports_are_followed() {
    let (ui, root) = with_tree();
    let key = open(&ui, &root, "README.md", "one\n");
    // A report for an open file only asks to read it again: the tab keeps
    // its text until the new contents arrive.
    ui.send(Message::Server(Update::Event(Event {
        id: "evt".into(),
        seq: None,
        time: 1.0,
        kind: EventKind::FileChanged {
            directory: root,
            file: key.clone(),
            change: FileChange::Changed,
        },
    })));
    assert_eq!(ui.app().file_text(&key).as_deref(), Some("one\n"));
}

#[test]
fn one_editor_tab_takes_each_file_opened() {
    let (ui, root) = with_tree();
    let readme = open(&ui, &root, "README.md", "# Demo\n");
    ui.send(files(FilesEvent::Open("logo.png".into())));
    let picture = key(&root, "logo.png");
    assert_eq!(ui.app().fs.open.len(), 1, "the picture took README's tab");
    assert!(!ui.app().fs.open.iter().any(|f| f.key == readme));
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key: picture.clone(),
        bytes: Ok(Some(FileRead::Whole(vec![0x89, b'P', b'N', b'G']))),
    }));
    assert!(
        ui.app().file_text(&picture).is_none(),
        "a picture isn't edited"
    );

    // The tabs cycle: the session, the file, and round again.
    ui.send(Message::OpenSession(PI_UPDATE.into()));
    assert_eq!(ui.app().fs.shown, None, "the session shows");
    ui.send(Message::CycleTab { back: false });
    assert_eq!(ui.app().fs.shown, Some(picture));
    ui.send(Message::CycleTab { back: false });
    assert_eq!(ui.app().fs.shown, None);

    // A file that isn't text says so.
    let blob = open(&ui, &root, "data.bin", "a\0b");
    assert!(ui.shows("This file isn't text, so it can't be edited here."));
    ui.send(Message::CloseActiveTab);
    assert!(!ui.app().fs.open.iter().any(|f| f.key == blob));
}

#[test]
fn opening_another_file_asks_about_unsaved_changes() {
    let (ui, root) = with_tree();
    let readme = open(&ui, &root, "README.md", "# Demo\n");
    type_text(&ui, "README.md", "x");

    ui.send(files(FilesEvent::Open("notes.txt".into())));
    assert!(ui.shows("Save your changes to README.md before opening notes.txt?"));
    assert_eq!(
        ui.app().fs.shown,
        Some(readme.clone()),
        "the changes stay in view"
    );

    // Cancel keeps it; asking again and not saving opens the other file.
    ui.press("Cancel");
    assert!(!ui.shows("Save your changes to README.md before opening notes.txt?"));
    ui.send(files(FilesEvent::Open("notes.txt".into())));
    ui.press("Don't save");
    let notes = key(&root, "notes.txt");
    assert_eq!(ui.app().fs.shown, Some(notes.clone()));
    assert_eq!(ui.app().fs.open.len(), 1);

    // Saving first works too: the other file opens once the save lands.
    let request = ui.app().shown_file().expect("open file").request;
    ui.send(files(FilesEvent::Read {
        request,
        key: notes.clone(),
        bytes: Ok(Some(FileRead::Whole(b"n\n".to_vec()))),
    }));
    type_text(&ui, "notes.txt", "n y\n");
    ui.send(files(FilesEvent::Open("README.md".into())));
    ui.press("Save first");
    assert_eq!(
        ui.app().fs.shown,
        Some(notes.clone()),
        "waiting for the save"
    );
    ui.send(files(FilesEvent::Saved {
        key: notes,
        text: "n y\n".into(),
        result: Ok(()),
    }));
    assert_eq!(ui.app().fs.shown, Some(readme));
}

#[test]
fn a_middle_click_closes_a_tab() {
    let (ui, root) = with_tree();
    let _ = open(&ui, &root, "README.md", "# Demo\n");
    let tab = ui.tabs("README.md").into_iter().next().expect("its tab");
    let at = tab.absolute_position();
    let size = tab.size();
    let position = LogicalPosition::new(at.x + size.width / 3.0, at.y + size.height / 2.0);
    let window = ui.window.window();
    let button = PointerEventButton::Middle;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        window.dispatch_event(event);
    }
    assert!(ui.app().fs.open.is_empty());
    assert!(ui.tabs("README.md").is_empty());
}

#[test]
fn the_keyboard_moves_along_the_tree_as_one_tab_stop() {
    let (ui, root) = with_tree();
    // F6 goes to the panel, and Tab on from its header to the tree.
    ui.f6_to(support::part::PANEL);
    ui.tab_to("src");
    ui.key(Key::DownArrow);
    assert_eq!(ui.keyboard_on(), "target");
    ui.key(Key::UpArrow);
    assert_eq!(ui.keyboard_on(), "src");

    // Right opens a folder and Left shuts it.
    ui.key(Key::RightArrow);
    ui.send(files(FilesEvent::Listed {
        root: root.clone(),
        folder: "src".into(),
        entries: Ok(vec![entry("src/main.rs", false)]),
        ignored: HashSet::new(),
    }));
    assert!(ui.shows("main.rs"));
    ui.key(Key::DownArrow);
    assert_eq!(ui.keyboard_on(), "src/main.rs");
    ui.key(Key::UpArrow);
    ui.key(Key::LeftArrow);
    assert!(!ui.shows("main.rs"), "shut again");

    // Enter opens a file.
    ui.key(Key::End);
    assert_eq!(ui.keyboard_on(), "README.md");
    ui.key(Key::Return);
    assert_eq!(ui.app().fs.shown, Some(key(&root, "README.md")));

    // Tab leaves the tree: no row is a stop of its own.
    ui.key(Key::Tab);
    let after = ui.keyboard_on();
    assert!(
        !["src", "target", "README.md", "logo.png"].contains(&after.as_str()),
        "{after}"
    );
}

#[test]
fn quitting_or_switching_servers_waits_for_the_editor() {
    use harlo::app::UpdateEvent;
    use harlo_core::server::Location;

    let (ui, root) = with_tree();
    let key = open(&ui, &root, "README.md", "base");
    type_text(&ui, "README.md", "mine");
    ui.send(Message::OpenSession(PI_UPDATE.into()));
    ui.send(Message::Quit);
    assert!(ui.shows("Save your changes to README.md before quitting Harlo?"));
    ui.press("Cancel");
    assert!(dirty(&ui));
    ui.send(Message::Update(UpdateEvent::Restart));
    assert!(ui.shows("Save your changes to README.md before restarting Harlo?"));
    ui.press("Cancel");
    let there = Location::Ssh {
        target: "other".into(),
    };
    ui.send(Message::PickLocation(there.clone()));
    assert!(ui.shows("Save your changes to README.md before switching servers?"));
    assert_eq!(ui.app().location, Location::Local);
    ui.press("Save first");
    ui.send(files(FilesEvent::Saved {
        key: key.clone(),
        text: "mine".into(),
        result: Err("disk full".into()),
    }));
    assert_eq!(ui.app().location, Location::Local);
    assert!(dirty(&ui));
    ui.press("Save first");
    ui.send(files(FilesEvent::Saved {
        key,
        text: "mine".into(),
        result: Ok(()),
    }));
    assert_eq!(ui.app().location, there);
    assert!(ui.app().fs.open.is_empty());
}

#[test]
fn a_cancelled_save_and_quit_cannot_close_the_editor() {
    let (ui, root) = with_tree();
    let key = open(&ui, &root, "README.md", "base");
    type_text(&ui, "README.md", "mine");
    ui.send(Message::Quit);
    ui.press("Save first");
    ui.press("Cancel");
    ui.send(files(FilesEvent::Saved {
        key: key.clone(),
        text: "mine".into(),
        result: Ok(()),
    }));
    assert_eq!(ui.app().file_text(&key).as_deref(), Some("mine"));
    assert!(!dirty(&ui));
}

#[test]
fn reconnect_keeps_edits_and_checks_for_conflicts_again_on_save() {
    let (ui, root) = with_tree();
    let key = open(&ui, &root, "README.md", "base");
    let old = ui.app().shown_file().expect("open").request;
    type_text(&ui, "README.md", "mine");
    ui.send(demo::connected(demo::snapshot()));
    let request = ui.app().shown_file().expect("still open").request;
    assert_ne!(old, request);
    let received = |request, text: &str| {
        files(FilesEvent::Read {
            key: key.clone(),
            request,
            bytes: Ok(Some(FileRead::Whole(text.as_bytes().to_vec()))),
        })
    };
    ui.send(received(request, "theirs"));
    ui.send(received(old, "base"));
    assert_eq!(ui.app().file_text(&key).as_deref(), Some("mine"));
    ui.send(files(FilesEvent::Save(key.clone())));
    assert!(ui.shows("Load the new version"));
    assert!(!ui.shows("Saving…"));
    ui.press("Keep mine");
    ui.press("Save");
    assert!(ui.shows("Saving…"));
    ui.send(files(FilesEvent::Conflict(key.clone())));
    let again = ui.app().shown_file().expect("still open").request;
    assert_ne!(request, again);
    ui.send(received(again, "newer"));
    ui.press("Load the new version");
    assert_eq!(ui.app().file_text(&key).as_deref(), Some("newer"));
    assert!(!dirty(&ui));
}

/// A picture `side` pixels wide and high, as a PNG file's bytes.
fn png(side: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(side, side, image::Rgba([1, 2, 3, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("encoded");
    bytes.into_inner()
}

#[test]
fn a_picture_shows_and_follows_its_file() {
    use support::tasks::Tasks;

    let (ui, root) = with_tree();
    let mut tasks = Tasks::new();
    let wait = std::time::Duration::from_secs(10);
    ui.send(files(FilesEvent::Open("logo.png".into())));
    drop(ui.driver.take_tasks());
    let width = |ui: &Ui| {
        let picture = ui.window.global::<harlo::ui::State>().get_editor_picture();
        picture.size().width
    };
    let read = |bytes: Vec<u8>| {
        let request = ui.app().shown_file().expect("open file").request;
        ui.send(files(FilesEvent::Read {
            request,
            key: key(&root, "logo.png"),
            bytes: Ok(Some(FileRead::Whole(bytes))),
        }));
    };
    read(png(4));
    assert!(tasks.until(&ui, wait, |ui| width(ui) == 4), "decoded");
    // The file changed: the tab shows it as it is now.
    read(png(7));
    assert!(tasks.until(&ui, wait, |ui| width(ui) == 7), "read again");
    read(vec![0x89, b'P', b'N', b'G']);
    assert!(tasks.until(&ui, wait, |ui| {
        ui.shows("Couldn't open it: The picture can't be read.")
    }));
}

/// The message box had the keyboard and went with the chat: the file takes
/// it, whatever it is, and F6 goes on from there.
#[test]
fn an_opened_file_takes_the_keyboard() {
    use support::tasks::Tasks;

    let (ui, root) = with_tree();
    let mut tasks = Tasks::new();
    let content = |ui: &Ui| ui.window.global::<harlo::ui::State>().get_content();
    for (name, bytes) in [("logo.png", png(4)), ("README.md", b"Hello".to_vec())] {
        ui.send(Message::ShowDocument(Document::Session(PI_UPDATE.into())));
        ui.focus(COMPOSER);
        ui.send(files(FilesEvent::Open(name.into())));
        drop(ui.driver.take_tasks());
        ui.turn();
        assert_eq!(content(&ui), Content::Quiet, "being read");
        ui.key(Key::F6);
        assert_eq!(ui.part(), PANEL, "F6 goes on from what's read");

        ui.send(Message::ShowDocument(Document::Session(PI_UPDATE.into())));
        ui.focus(COMPOSER);
        ui.send(files(FilesEvent::Open(name.into())));
        let request = ui.app().shown_file().expect("open file").request;
        ui.send(files(FilesEvent::Read {
            request,
            key: key(&root, name),
            bytes: Ok(Some(FileRead::Whole(bytes))),
        }));
        assert!(tasks.until(&ui, std::time::Duration::from_secs(10), |ui| {
            content(ui) == Content::Editor
        }));
        assert!(ui.shows(name), "its view is there");
        ui.turn();
        ui.key(Key::F6);
        assert_eq!(ui.part(), PANEL, "from the file, {name}");
        ui.f6_to(CONTENT);
    }
}
