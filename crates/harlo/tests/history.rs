//! A long session's history, read a stretch at a time: the end when the
//! session opens, and what came before as the reader goes back to it.
//!
//! The timeline's own part is tested as it is; the scrolling in the real
//! window, headless.

// Rust guideline compliant 2026-10-09

mod support;

use std::collections::HashMap;

use harlo::app::Message;
use harlo::timeline::{Event as TimelineEvent, Stretch, Timeline};
use harlo_core::server::{ShellRun, ShellStatus};
use harlo_core::timeline::Entry;
use harlo_core::workspace::EventKind;
use i_slint_backend_testing::AccessibleRole;
use support::{Ui, demo, ui};

/// "pi update" in the demo data.
const PI_UPDATE: &str = "ses_demo_03";

fn prompt(n: usize) -> Entry {
    Entry::Prompt {
        key: format!("msg_p{n}"),
        text: format!("Question number {n}"),
        attachments: Vec::new(),
        pictures: Vec::new(),
        skills: Vec::new(),
        agent: None,
        model: None,
    }
}

fn answer(n: usize) -> Entry {
    Entry::Answer {
        key: format!("msg_a{n}/text/0"),
        text: "A paragraph long enough to wrap onto a second line of the \
               transcript, so rows differ in height. "
            .repeat(1 + n % 4),
    }
}

/// Questions `from..to`, each with its answer.
fn questions(from: usize, to: usize) -> Vec<Entry> {
    (from..to).flat_map(|n| [prompt(n), answer(n)]).collect()
}

/// A stretch with history before it, starting at `earlier`.
fn after(earlier: &str, entries: Vec<Entry>) -> Stretch {
    Stretch {
        entries,
        earlier: Some(earlier.to_owned()),
        earlier_prompts: Vec::new(),
        opened_by: None,
        answered_by: None,
        took: HashMap::new(),
    }
}

fn keys(timeline: &Timeline) -> Vec<&str> {
    timeline.entries().map(Entry::key).collect()
}

/// The person's own command `id`, ended.
fn ran(id: &str) -> EventKind {
    EventKind::ShellEnded {
        session_id: "ses".into(),
        run: ShellRun {
            shell_id: id.into(),
            command: "git status --short".into(),
            status: ShellStatus::Exited,
            exit: Some(0),
            output: " M src/app.js\n".into(),
            truncated: false,
        },
    }
}

/// The reply of a step that is asked for again takes the place of the one
/// that broke off; the rows around it stay.
#[test]
fn a_reply_that_starts_over_takes_its_first_rows_away() {
    let mut timeline = Timeline::new("ses");
    timeline.set_end(questions(1, 2).into());
    let says = |ordinal, delta: &str| EventKind::TextDelta {
        session_id: "ses".into(),
        message_id: "msg_a2".into(),
        ordinal,
        delta: delta.into(),
    };
    let _ = timeline.apply(&says(0, "Half of"), 1.0);
    let _ = timeline.apply(&says(1, "it"), 1.0);
    assert_eq!(keys(&timeline).len(), 4);
    let began = EventKind::FirstToken {
        session_id: "ses".into(),
        message_id: "msg_a2".into(),
    };
    assert!(!timeline.apply(&began, 2.0), "no reload needed");
    let _ = timeline.apply(&says(0, "All of it"), 2.0);
    assert_eq!(
        keys(&timeline),
        ["msg_p1", "msg_a1/text/0", "msg_a2/text/0"]
    );
    let last = timeline.entries().last();
    assert!(
        matches!(last, Some(Entry::Answer { text, .. }) if text == "All of it"),
        "{last:?}"
    );
}

#[test]
fn a_history_read_before_a_command_ended_keeps_the_commands_row() {
    let mut timeline = Timeline::new("ses");
    timeline.set_end(after("at-4", questions(4, 6)));
    // The history is asked for again, as when the session is opened; the
    // person's command ends before it arrives, and its message isn't in it.
    let asked = timeline.mark();
    let _ = timeline.apply(&ran("sh_1"), 1.0);
    timeline.set_end_asked(after("at-4", questions(4, 6)), asked);
    assert_eq!(keys(&timeline).last(), Some(&"sh_1"), "the command stays");
    assert_eq!(timeline.len(), 5);

    // A history asked for after it, which has it, puts it in its place.
    let mut read = questions(4, 6);
    let shown = timeline.entries().last().expect("the command").clone();
    read.insert(2, shown);
    timeline.set_end_asked(after("at-4", read), timeline.mark());
    assert_eq!(keys(&timeline)[2], "sh_1");
    assert_eq!(timeline.len(), 5);

    // One asked for after it that doesn't have it: it was taken back.
    timeline.set_end_asked(after("at-4", questions(4, 6)), timeline.mark());
    assert!(!keys(&timeline).contains(&"sh_1"));
}

#[test]
fn a_sent_prompt_that_joined_under_another_id_shows_once() {
    let mut timeline = Timeline::new("ses");
    timeline.set_end(questions(0, 1).into());
    timeline.pend(prompt(1));
    // Still on its way, it stays when a history without it arrives.
    timeline.set_end_asked(questions(0, 1).into(), timeline.mark());
    assert_eq!(keys(&timeline).last(), Some(&"msg_p1"));
    timeline.sent("msg_p1");
    let mut read = questions(0, 1);
    read.push(prompt(2));
    timeline.set_end_asked(read.into(), timeline.mark());
    assert_eq!(keys(&timeline), ["msg_p0", "msg_a0/text/0", "msg_p2"]);
}

#[test]
fn earlier_history_goes_above_the_rows_until_there_is_none() {
    let mut timeline = Timeline::new("ses");
    timeline.set_end(after("at-4", questions(4, 6)));
    assert!(timeline.has_earlier());
    assert_eq!(timeline.fetch_earlier().as_deref(), Some("at-4"));
    // On its way: asking again starts nothing.
    assert!(!timeline.has_earlier());
    assert_eq!(timeline.fetch_earlier(), None);

    timeline.add_earlier("at-4", after("at-2", questions(2, 4)));
    assert_eq!(timeline.fetch_earlier().as_deref(), Some("at-2"));
    timeline.add_earlier("at-2", questions(0, 2).into());
    let expected = questions(0, 6);
    let expected: Vec<&str> = expected.iter().map(Entry::key).collect();
    assert_eq!(keys(&timeline), expected);
    assert!(!timeline.has_earlier(), "the start is reached");
    assert_eq!(timeline.fetch_earlier(), None);
}

#[test]
fn a_prompt_answered_in_the_next_stretch_gets_its_agent() {
    let mut timeline = Timeline::new("ses");
    // The stretch opens with the answer to a prompt before it.
    timeline.set_end(Stretch {
        entries: vec![answer(1)],
        earlier: Some("at-1".to_owned()),
        earlier_prompts: Vec::new(),
        opened_by: Some("plan".to_owned()),
        answered_by: None,
        took: HashMap::new(),
    });
    timeline.add_earlier("at-1", vec![prompt(0), answer(0), prompt(1)].into());
    let agents: Vec<Option<&str>> = timeline
        .entries()
        .filter_map(|entry| match entry {
            Entry::Prompt { agent, .. } => Some(agent.as_deref()),
            _ => None,
        })
        .collect();
    // (The first prompt's answer named no agent here; the last one's is
    // in the rows that were already shown.)
    assert_eq!(agents, [None, Some("plan")]);
}

#[test]
fn a_reload_keeps_what_was_read_from_before_it() {
    let mut timeline = Timeline::new("ses");
    timeline.set_end(after("at-4", questions(4, 6)));
    timeline.add_earlier("at-4", after("at-2", questions(2, 4)));

    // The end again, one question on: it joins the rows shown.
    timeline.set_end(after("at-5", questions(5, 7)));
    let expected = questions(2, 7);
    let expected: Vec<&str> = expected.iter().map(Entry::key).collect();
    assert_eq!(keys(&timeline), expected);
    // What came before the rows still starts where it did.
    assert_eq!(timeline.fetch_earlier().as_deref(), Some("at-2"));

    // An end that joins nothing shown is all there is, with its own start;
    // the stretch asked for before it is dropped when it comes.
    timeline.set_end(after("at-40", questions(40, 42)));
    timeline.add_earlier("at-2", questions(0, 2).into());
    let expected = questions(40, 42);
    let expected: Vec<&str> = expected.iter().map(Entry::key).collect();
    assert_eq!(keys(&timeline), expected);
    assert_eq!(timeline.fetch_earlier().as_deref(), Some("at-40"));
}

/// Whether the timeline shows a row reading `text`, not counting the rail's
/// mark for a prompt of the same words.
fn in_view(ui: &Ui, text: &str) -> bool {
    ui.find(text)
        .iter()
        .any(|e| e.accessible_role() != Some(AccessibleRole::Button))
}

/// How far down the window the prompt showing `text` is.
fn top_of(ui: &Ui, text: &str) -> f32 {
    ui.find(text)
        .iter()
        .find(|e| e.accessible_role() != Some(AccessibleRole::Button))
        .map(|e| e.absolute_position().y)
        .expect("the prompt in view")
}

/// Lets the list lay its rows out, as the event loop's next turns would.
fn settle(ui: &Ui, shown: &str) {
    for _ in 0..5 {
        let _ = in_view(ui, shown);
        ui.wait(50);
    }
}

/// The questions whose prompts are in view.
fn prompts_in_view(ui: &Ui) -> Vec<usize> {
    (0..120)
        .filter(|n| in_view(ui, &format!("Question number {n}")))
        .collect()
}

/// A question whose prompt is in the middle of the view: whole, so the
/// pointer can rest on it.
fn mid_view(ui: &Ui) -> usize {
    let shown = prompts_in_view(ui);
    *shown.get(shown.len() / 2).expect("a prompt in view")
}

#[test]
fn going_back_to_the_start_asks_for_what_came_before_and_keeps_the_place() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::Recent(
        PI_UPDATE.into(),
        0,
        Ok(after("at-60", questions(60, 120))),
    ));
    let ui = ui(app);
    settle(&ui, "Question number 119");
    assert!(in_view(&ui, "Question number 119"), "it opens at its end");
    let asked = |ui: &Ui| {
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::Timeline(_, TimelineEvent::NearStart)))
    };
    assert!(!asked(&ui), "nothing is asked for at the end");

    // Back to the first row shown.
    for _ in 0..200 {
        if in_view(&ui, "Question number 60") {
            break;
        }
        let shown = mid_view(&ui);
        ui.wheel(&format!("Question number {shown}"), 1);
    }
    assert!(in_view(&ui, "Question number 60"), "the first row shown");
    let before = prompts_in_view(&ui);
    // A prompt that shows whole: the first may have only a sliver in view.
    let whole = format!("Question number {}", mid_view(&ui));
    let top = top_of(&ui, &whole);
    assert!(asked(&ui), "what came before is asked for");

    // It comes, above the rows: the reader is where they were.
    ui.send(Message::Earlier(
        PI_UPDATE.into(),
        "at-60".into(),
        Ok(questions(0, 60).into()),
    ));
    // The window draws after each turn of its loop, which lays the rows
    // out; here a look at them stands for a draw. One turn acts on the rows
    // that came, the next settles on the place.
    let _ = in_view(&ui, "Question number 60");
    ui.turn();
    let _ = in_view(&ui, "Question number 60");
    settle(&ui, "Question number 60");
    // The list puts a row within a few pixels of where it's asked to, which
    // can take a sliver of a row at an edge out of view, or bring one in.
    let shown = prompts_in_view(&ui);
    let near = |now: Option<&usize>, was: Option<&usize>| {
        now.zip(was)
            .is_some_and(|(now, was)| now.abs_diff(*was) <= 1)
    };
    assert!(
        near(shown.first(), before.first()) && near(shown.last(), before.last()),
        "the place is kept: {shown:?} in view, where {before:?} were"
    );
    let moved = (top_of(&ui, &whole) - top).abs();
    assert!(moved < 6.0, "where it was, not {moved} pixels away");
    assert_eq!(ui.app().timeline_len(PI_UPDATE), Some(240));
    // And going back goes on, into what came.
    let _ = ui.messages();
    for _ in 0..40 {
        if in_view(&ui, "Question number 57") {
            break;
        }
        let shown = mid_view(&ui);
        ui.wheel(&format!("Question number {shown}"), 1);
    }
    assert!(in_view(&ui, "Question number 57"), "earlier rows show");
    assert!(
        !asked(&ui),
        "with the start read, nothing more is asked for"
    );
}

#[test]
fn the_first_small_scroll_leaves_the_end_even_as_more_arrives() {
    use slint::{ComponentHandle as _, LogicalPosition, platform::WindowEvent};

    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(questions(0, 60))));
    let ui = ui(app);
    settle(&ui, "Question number 59");
    let middle = format!("Question number {}", mid_view(&ui));
    let before = top_of(&ui, &middle);
    let scroll = |delta_y| {
        let position = LogicalPosition::new(850.0, 420.0);
        let window = ui.window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        });
        ui.wait(16);
    };
    scroll(2.0);
    assert!(top_of(&ui, &middle) > before);
    assert!(ui.shows("Jump to the end"));
    ui.send(Message::History(PI_UPDATE.into(), Ok(questions(0, 64))));
    settle(&ui, &middle);
    assert!((top_of(&ui, &middle) - before - 2.0).abs() < 0.5);
    scroll(-2000.0);
    assert!(in_view(&ui, "Question number 63"));
    assert!(!ui.shows("Jump to the end"));
    ui.send(Message::History(PI_UPDATE.into(), Ok(questions(0, 68))));
    settle(&ui, "Question number 67");
    assert!(in_view(&ui, "Question number 67"));
}

#[test]
fn the_rail_opens_complete_and_a_mark_fetches_only_as_far_as_its_prompt() {
    use harlo_core::workspace::PromptPreview;

    // Only one question in each page, with many steps between prompts.
    let page = |n| {
        let mut rows = vec![prompt(n)];
        rows.extend((n * 50..(n + 1) * 50).map(answer));
        after(&format!("at-{n}"), rows)
    };
    let end = || {
        let mut end = page(3);
        end.earlier_prompts = (0..3)
            .map(|n| PromptPreview {
                id: format!("msg_p{n}"),
                text: format!("Question number {n}"),
            })
            .collect();
        end
    };
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::Recent(PI_UPDATE.into(), 0, Ok(end())));
    let ui = ui(app);
    let label = "Prompt 2 of 4: Question number 1";
    settle(&ui, label);
    let top = ui.button(label).absolute_position().y;
    let asked = || {
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::Timeline(_, TimelineEvent::NearStart)))
    };
    assert!(!asked());
    assert!(!in_view(&ui, "Question number 1"));
    ui.press(label);
    assert!(asked());
    ui.send(Message::Earlier(
        PI_UPDATE.into(),
        "at-3".into(),
        Ok(page(2)),
    ));
    settle(&ui, label);
    assert!(asked(), "one more page to the second prompt");
    ui.send(Message::Earlier(
        PI_UPDATE.into(),
        "at-2".into(),
        Ok(page(1)),
    ));
    settle(&ui, label);
    assert!(!asked(), "no need for the oldest page");
    assert!(in_view(&ui, "Question number 1"));
    assert!((ui.button(label).absolute_position().y - top).abs() < 0.5);

    // The end overlaps the rows already loaded. No duplicate marks.
    ui.send(Message::Recent(PI_UPDATE.into(), 0, Ok(end())));
    settle(&ui, label);
    assert!(ui.shows("Prompt 4 of 4: Question number 3"));
    assert!(ui.shows("Prompt 1 of 4: Question number 0"));
    ui.press("Prompt 1 of 4: Question number 0");
    assert!(asked());
    ui.press("Jump to the end");
    ui.send(Message::Earlier(
        PI_UPDATE.into(),
        "at-1".into(),
        Ok(questions(0, 1).into()),
    ));
    settle(&ui, label);
    assert!(
        !in_view(&ui, "Question number 0"),
        "End superseded the jump"
    );
    assert!(!ui.shows("Jump to the end"));
}
