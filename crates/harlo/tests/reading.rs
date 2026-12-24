//! Selection across virtualized answer blocks in the opt-in transcript reader.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::Message;
use harlo::timeline::Stretch;
use harlo::ui::{Logic, Reading, ReadingStyle, State};
use harlo_core::timeline::Entry;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle as _, LogicalPosition, Model as _};
use support::{Ui, demo, ui};

const SESSION: &str = "ses_demo_03";
const SOURCE: &str = "## Heading\n\nSome **text** and café.\n\nFinal sentence.\n\n[Documentation](https://example.org)";
const PLAIN: &str = "Heading\n\nSome text and café.\n\nFinal sentence.";

fn answer(text: &str) -> Stretch {
    vec![Entry::Answer {
        key: "msg_a/text/0".into(),
        text: text.into(),
    }]
    .into()
}

fn reader() -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(SESSION.into()));
    let mut page = answer(SOURCE);
    page.earlier = Some("before".into());
    let _ = app.update(Message::Recent(SESSION.into(), 0, Ok(page)));
    let ui = ui(app);
    ui.window.global::<Reading>().set_enabled(true);
    ui.send(Message::Tick(demo::now()));
    for _ in 0..5 {
        let _ = ui.find("Heading");
        ui.wait(50);
    }
    ui
}

fn drag(ui: &Ui, reverse: bool) {
    let point = |label, offset| {
        let handle = ui.find(label).into_iter().next().expect("visible block");
        let pos = handle.absolute_position();
        LogicalPosition::new(pos.x + offset, pos.y + handle.size().height / 2.)
    };
    let start = point("Heading", 1.);
    let end = point("Final sentence.", 200.);
    let (from, to) = if reverse { (end, start) } else { (start, end) };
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
        ui.window.window().dispatch_event(event);
        ui.turn();
    }
}

#[test]
fn drag_in_either_direction_and_select_the_answer_from_the_keyboard() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    for reverse in [false, true] {
        drag(&ui, reverse);
        assert_eq!(api.get_selected(), PLAIN);
        ui.key(Key::Escape);
        assert!(api.get_selected().is_empty());
    }
    let window = ui.window.window();
    for text in [Key::Control.into(), "a".into()] {
        window.dispatch_event(WindowEvent::KeyPressed { text });
    }
    for text in ["a".into(), Key::Control.into()] {
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
    assert_eq!(
        api.get_selected().as_str(),
        format!("{PLAIN}\n\nDocumentation")
    );
    ui.send(Message::OpenSession("ses_demo_01".into()));
    assert!(api.get_selected().is_empty());
}

#[test]
fn a_numbered_heading_and_a_signed_cell_keep_their_marks() {
    let ui = reader();
    let source = "## 24. Reading a **file**\n\n| Change | Note |\n| --- | --- |\n| - 5 | > 90% |";
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
    let rows = ui.window.global::<State>().get_timeline();
    let heading = rows.iter().find(|row| row.answer).expect("the heading");
    assert_eq!(heading.label, "24. Reading a file");
    let cell = heading.reading.row_data(0).expect("its words");
    assert_eq!(cell.text, heading.label);
    let bold = cell.spans.row_data(0).expect("its bold word");
    assert_eq!((bold.start, bold.end), (14, 18));
    let table = rows
        .iter()
        .filter(|row| row.answer)
        .last()
        .expect("the table");
    assert_eq!(table.tabular, "Change\tNote\n- 5\t> 90%");
}

#[test]
fn selection_tracks_the_answer_through_prepend_reflow_and_edits() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    drag(&ui, false);
    ui.send(Message::Earlier(
        SESSION.into(),
        "before".into(),
        Ok(vec![Entry::Answer {
            key: "msg_earlier/text/0".into(),
            text: "Earlier answer".into(),
        }]
        .into()),
    ));
    ui.resize(920.);
    ui.wait(50);
    assert!(ui.shows("Earlier answer"));
    assert_eq!(api.get_selected(), PLAIN);
    ui.send(Message::Recent(
        SESSION.into(),
        0,
        Ok(answer(&format!("{SOURCE}\n\nMore."))),
    ));
    assert_eq!(api.get_selected(), PLAIN);
    ui.send(Message::Recent(
        SESSION.into(),
        0,
        Ok(answer(&SOURCE.replace("café", "milk"))),
    ));
    assert!(api.get_selected().is_empty());
}

#[test]
fn tags_show_as_written_and_oversize_blocks_stay_native() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    let rows = ui.window.global::<State>().get_timeline();
    let mut prose = rows
        .iter()
        .find(|r| r.label == "Some text and café.")
        .expect("paragraph");
    let html = {
        let source = "Press <kbd>F1</kbd>.";
        ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
        let rows = ui.window.global::<State>().get_timeline();
        rows.iter().find(|r| r.answer).expect("HTML")
    };
    assert_eq!(html.label, "Press <kbd>F1</kbd>.");
    let style = ReadingStyle {
        width: 240.,
        size: 14.,
        scale: 2.,
        ..ReadingStyle::default()
    };
    assert!(api.invoke_draw(prose.clone(), style.clone()).height > 0.);
    assert!(api.invoke_draw(html, style.clone()).height > 0.);
    prose.label = "a".repeat(70_000).into();
    assert!(api.invoke_draw(prose, style).height <= 0.);
}

/// A Mac keeps most of these scripts' fonts in collections, several faces to
/// a file, and their bold words are in a later face than the first.
#[test]
fn every_script_is_drawn_plain_and_bold() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    let mut native = Vec::new();
    for words in [
        "漢字と仮名",
        "简体中文",
        "繁體中文",
        "한국어",
        "العربية",
        "עברית",
        "हिन्दी",
        "ไทย",
        "Ελληνικά",
        "Кириллица",
        "🎉 👩‍🚀",
        "→ ✓ ∑",
    ] {
        for source in [format!("Before {words}."), format!("Before **{words}**.")] {
            ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(&source))));
            let rows = ui.window.global::<State>().get_timeline();
            let row = rows.iter().find(|r| r.answer).expect("the answer");
            for family in ["Harlo Reading", ""] {
                let style = ReadingStyle {
                    width: 240.,
                    size: 14.,
                    scale: 2.,
                    family: family.into(),
                    ..ReadingStyle::default()
                };
                if api.invoke_draw(row.clone(), style).height <= 0. {
                    native.push(format!("{source} in {family:?}"));
                }
            }
        }
    }
    assert!(native.is_empty(), "left to the native text: {native:#?}");
}

#[test]
fn crosses_a_prompt_in_either_direction_without_copying_it() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    ui.send(Message::History(
        SESSION.into(),
        Ok(vec![
            Entry::Answer {
                key: "msg_a/text/0".into(),
                text: "## Heading\n\nFirst answer".into(),
            },
            Entry::Prompt {
                key: "msg_p".into(),
                text: "A private question".into(),
                attachments: Vec::new(),
                pictures: Vec::new(),
                skills: Vec::new(),
                agent: None,
                model: None,
            },
            Entry::Answer {
                key: "msg_b/text/0".into(),
                text: "Deuxième\n\nFinal sentence.".into(),
            },
        ]),
    ));
    for _ in 0..3 {
        assert!(ui.shows("A private question"));
        ui.wait(50);
    }
    for reverse in [false, true] {
        drag(&ui, reverse);
        assert_eq!(
            api.get_selected(),
            "Heading\n\nFirst answer\n\nDeuxième\n\nFinal sentence."
        );
        ui.key(Key::Escape);
    }
}

fn long(turns: usize) -> Vec<Entry> {
    (0..turns)
        .flat_map(|n| {
            [
                Entry::Prompt {
                    key: format!("msg_p{n}"),
                    text: format!("Question {n}"),
                    attachments: Vec::new(),
                    pictures: Vec::new(),
                    skills: Vec::new(),
                    agent: None,
                    model: None,
                },
                Entry::Answer {
                    key: format!("msg_a{n}/text/0"),
                    text: format!("Start {n}.\n\nMiddle {n}.\n\nEnd {n}."),
                },
            ]
        })
        .collect()
}

fn press(ui: &Ui, label: &str) -> LogicalPosition {
    let handle = ui.find(label).into_iter().next().expect("visible block");
    let at = handle.absolute_position();
    let position = LogicalPosition::new(at.x + 1., at.y + handle.size().height / 2.);
    let window = ui.window.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    ui.turn();
    position
}

fn move_to(ui: &Ui, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let window = ui.window.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    ui.turn();
}

#[test]
fn a_drag_held_at_the_edge_scrolls_on_after_its_block_is_recycled() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    ui.send(Message::History(SESSION.into(), Ok(long(40))));
    for _ in 0..4 {
        let _ = ui.find("End 39.");
        ui.wait(50);
    }
    let from = press(&ui, "End 39.");
    // Up to the timeline's top edge, and held there.
    move_to(&ui, from.x, from.y - 30.);
    move_to(&ui, from.x, 60.);
    for _ in 0..400 {
        ui.wait(16);
        if api.get_selected().starts_with("Start 0.") {
            break;
        }
    }
    assert!(ui.find("End 39.").is_empty(), "the pressed block is gone");
    let selected = api.get_selected();
    assert!(selected.starts_with("Start 0."), "{selected:.60}");
    assert!(selected.ends_with("Start 39.\n\nMiddle 39."), "{selected}");
    assert!(!selected.contains("Question"), "prompts are never copied");
    // Let go far from the row it began in: moves select no more.
    ui.window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: LogicalPosition::new(from.x, 60.),
            button: PointerEventButton::Left,
        });
    ui.turn();
    assert!(!api.get_dragging());
    move_to(&ui, from.x, 300.);
    assert_eq!(api.get_selected(), selected);
    // The keyboard stayed with the conversation, not the block that went.
    ui.key(Key::Escape);
    assert!(api.get_selected().is_empty());
}

#[test]
fn escape_ends_a_drag_though_the_button_is_held() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    let from = press(&ui, "Heading");
    move_to(&ui, from.x + 40., from.y + 40.);
    assert!(api.get_dragging() && !api.get_selected().is_empty());
    ui.key(Key::Escape);
    assert!(!api.get_dragging());
    move_to(&ui, from.x + 80., from.y + 60.);
    assert!(api.get_selected().is_empty());
}

#[test]
fn a_drag_onto_a_native_block_takes_it_whole() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    // More words than are drawn at once, with the answer's end in sight.
    let long = vec!["word"; 14_000].join(" ");
    let source = format!("{long}\n\n## Heading");
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(&source))));
    ui.wait(50);
    let from = press(&ui, "Heading");
    move_to(&ui, from.x, from.y - 60.);
    let selected = api.get_selected();
    assert_eq!(selected.trim_end().len(), long.len());
    assert!(selected.starts_with(&long));
}

#[test]
fn a_link_is_found_under_its_words_alone() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    let source =
        "See [the **notes**](https://example.org/a) now.\n\n- [`x`](https://example.org/b)";
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
    let rows = ui.window.global::<State>().get_timeline();
    let rows: Vec<_> = rows.iter().filter(|r| r.answer).collect();
    let at = |row: usize, x: f32| api.invoke_link(rows[row].clone(), style(600.), x, 12.);
    assert_eq!(at(0, 5.), "");
    assert_eq!(at(0, 45.), "https://example.org/a");
    assert_eq!(at(0, 80.), "https://example.org/a");
    assert_eq!(at(0, 130.), "");
    assert_eq!(at(0, 500.), "");
    assert_eq!(at(1, 10.), "");
    assert_eq!(at(1, 28.), "https://example.org/b");
}

#[test]
fn a_click_opens_a_link_and_a_drag_over_it_selects() {
    let ui = reader();
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = std::rc::Rc::clone(&opened);
    (ui.window.global::<Logic>()).on_link(move |url| seen.borrow_mut().push(url.to_string()));
    let release = |position| {
        let button = PointerEventButton::Left;
        (ui.window.window()).dispatch_event(WindowEvent::PointerReleased { position, button });
        ui.turn();
    };
    let at = press(&ui, "Documentation");
    release(at);
    assert_eq!(*opened.borrow(), ["https://example.org"]);
    let at = press(&ui, "Documentation");
    move_to(&ui, at.x + 300., at.y);
    release(LogicalPosition::new(at.x + 300., at.y));
    assert_eq!(opened.borrow().len(), 1);
    let selected = ui.window.global::<Reading>().get_selected();
    assert_eq!(selected, "Documentation");
}

#[test]
fn tab_goes_to_each_link_and_enter_opens_it() {
    let ui = reader();
    let source =
        "See [the **notes**](https://example.org/a) and [the plan](https://example.org/b).";
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = std::rc::Rc::clone(&opened);
    (ui.window.global::<Logic>()).on_link(move |url| seen.borrow_mut().push(url.to_string()));
    ui.f6_to(3); // the conversation
    ui.tab_to("the notes");
    ui.key(Key::Return);
    ui.key(Key::Tab);
    assert_eq!(ui.keyboard_on(), "the plan");
    ui.key(Key::Space);
    let both = ["https://example.org/a", "https://example.org/b"];
    assert_eq!(*opened.borrow(), both);
    // The outline is round the words, after the ones before them.
    let (notes, plan) = (&ui.find("the notes")[0], &ui.find("the plan")[0]);
    assert!(notes.size().width > 20. && notes.size().width < 100.);
    assert!(plan.absolute_position().x > notes.absolute_position().x + notes.size().width);
    assert_eq!(ui.described("the plan"), both[1]);
}

#[test]
fn a_lists_wrapped_words_hang_past_its_marker() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    let source = "9. Words that wrap more than once in a column this small\n10. Two\n    - nested";
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
    let rows = ui.window.global::<State>().get_timeline();
    let list = rows.iter().find(|r| r.answer).expect("list");
    let height = api.invoke_draw(list.clone(), style(200.)).height;
    api.invoke_point(0, style(200.), 0., 0., false);
    api.invoke_point(0, style(200.), 199., height, true);
    assert_eq!(api.get_selected(), list.label);
    let marks: Vec<_> = api
        .invoke_marks(0, list, style(200.), api.get_revision())
        .iter()
        .collect();
    let words = marks[1].left;
    assert!(
        marks[0].left + marks[0].width < words,
        "9. is left of its words"
    );
    assert!(
        (marks[2].left - words).abs() < 0.1,
        "a wrapped line starts under them"
    );
    let nested = marks.last().expect("the nested item's words");
    assert!(nested.left > words);
}

#[test]
fn code_in_a_lists_item_is_a_card_under_the_items_words() {
    let ui = reader();
    let source = "1. Run this:\n   ```sh\n   ls\n   ```\n   Then go on.\n2. Next";
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
    ui.wait(50);
    let rows = ui.window.global::<State>().get_timeline();
    let labels: Vec<_> = (rows.iter())
        .filter(|row| row.answer)
        .map(|row| (row.label.to_string(), row.nest))
        .collect();
    assert_eq!(
        labels,
        [
            ("1. Run this:".to_owned(), 0),
            ("ls".to_owned(), 1),
            (" Then go on.\n2. Next".to_owned(), 0),
        ]
    );
    let left = |label: &str| {
        let found = ui.find(label).into_iter().next().expect("it shows");
        found.absolute_position().x
    };
    assert!(left("ls") > left("1. Run this:"), "it starts further in");
    // The words after it stand under the first ones, without a marker.
    let after = (rows.iter().filter(|row| row.answer).last()).expect("the rest");
    let page = ui.window.global::<Reading>();
    assert!(page.invoke_draw(after, style(300.)).height > 0.);
}

fn style(width: f32) -> ReadingStyle {
    ReadingStyle {
        width,
        scale: 1.,
        size: 15.,
        code_size: 14.,
        pad_x: 8.,
        pad_y: 3.,
        radius: 8.,
        indent: 22.,
        border: slint::Color::from_rgb_u8(17, 34, 51),
        family: "Harlo Reading".into(),
        mono: "Harlo Code".into(),
        ..ReadingStyle::default()
    }
}

#[test]
fn rich_runs_color_real_pixels_without_changing_the_copy_offsets() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    let source = "Été **strong `nested`** *slanted* ~~gone~~\n\n```rust\n// é\nlet n = 42;\n```";
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
    let rows = ui.window.global::<State>().get_timeline();
    let mut seen = 0;
    for row in rows.iter().filter(|r| r.answer) {
        let image = api
            .invoke_draw(row.clone(), style(600.))
            .pixels
            .to_rgba8_premultiplied()
            .expect("reader raster");
        let colors: std::collections::BTreeSet<_> = image
            .as_slice()
            .iter()
            .filter(|p| p.a == 255)
            .map(|p| (p.r, p.g, p.b))
            .collect();
        assert!(
            colors.len() > 1,
            "multiple opaque ink colors in {}: {colors:?}",
            row.label
        );
        seen += 1;
    }
    assert_eq!(seen, 2);
    api.invoke_point(0, style(600.), 1., 1., false);
    api.invoke_all();
    assert_eq!(
        api.get_selected(),
        "Été strong nested slanted gone\n\n// é\nlet n = 42;"
    );
}

#[test]
fn table_cells_wrap_and_drag_as_tab_separated_text() {
    let ui = reader();
    let api = ui.window.global::<Reading>();
    let source = "| Key | Meaning |\n|---|---|\n| `x` | Longer words that must wrap in the small column |\n| y | Done |";
    ui.send(Message::Recent(SESSION.into(), 0, Ok(answer(source))));
    let rows = ui.window.global::<State>().get_timeline();
    let table = rows.iter().find(|r| r.answer).expect("table");
    let wide = api.invoke_draw(table.clone(), style(700.));
    let small = api.invoke_draw(table.clone(), style(220.));
    assert!(wide.height > 0. && small.height > wide.height);
    let pixels = small.pixels.to_rgba8().expect("table bitmap");
    let lines = pixels
        .as_slice()
        .as_chunks::<220>()
        .0
        .iter()
        .filter(|line| {
            line.iter()
                .filter(|p| (p.r, p.g, p.b, p.a) == (17, 34, 51, 255))
                .count()
                > 150
        })
        .count();
    assert_eq!(lines, 4, "one line per row plus the bottom edge");
    assert_eq!(pixels.as_slice()[0].a, 0, "its corners are rounded");
    api.invoke_point(0, style(220.), 1., 12., false);
    api.invoke_point(0, style(220.), 219., small.height - 12., true);
    assert_eq!(
        api.get_selected(),
        "Key\tMeaning\nx\tLonger words that must wrap in the small column\ny\tDone"
    );
    let marks = api.invoke_marks(0, table, style(220.), api.get_revision());
    assert!(marks.row_count() > 6);
    assert!(
        marks
            .iter()
            .all(|m| m.left >= 0. && m.left + m.width <= 220. && m.top + m.height <= small.height)
    );
}
