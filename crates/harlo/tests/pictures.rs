//! Pictures: thumbnails under prompts and under the tools that returned
//! them, in the composer, the session's grid, and the viewer.

// Rust guideline compliant 2026-10-09

mod support;

use std::sync::Arc;
use std::time::Duration;

use harlo::app::{Message, PictureEvent, Preview, Thumb};
use harlo::task::{Action, Effect};
use harlo_core::server::{Attachment, Picture};
use harlo_core::timeline::Entry;
use harlo_core::workspace::ToolStatus;
use slint::platform::WindowEvent;
use slint::{ComponentHandle as _, Model as _};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

const PI_UPDATE: &str = "ses_demo_03";
const WAIT: Duration = Duration::from_secs(10);

/// A PNG `width` by `height` pixels, all one colour.
fn png(width: u32, height: u32) -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 60, 40, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("a PNG");
    out.into_inner()
}

/// `data` as a picture named `name`, as the client reads one.
fn picture(name: &str, data: &[u8]) -> Picture {
    Attachment::inline("image/png", data, name)
        .picture()
        .expect("a picture")
}

/// Presses Escape.
fn escape(ui: &Ui) {
    let text = slint::SharedString::from(slint::platform::Key::Escape);
    let window = ui.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

/// The window with "pi update" open: a prompt with a picture, and a tool
/// that returned one.
fn with_pictures() -> Ui {
    shown(pictures_app())
}

/// The window showing `app`, then the history with pictures, whose
/// thumbnails the window's tasks decode.
fn shown(app: harlo::app::App) -> Ui {
    let ui = ui(app);
    ui.send(Message::History(PI_UPDATE.into(), Ok(history())));
    assert!(ui.find("Open plot.png").is_empty(), "with its step");
    ui.press("1 step");
    ui
}

/// "pi update" open, its history not yet in.
fn pictures_app() -> harlo::app::App {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    app
}

/// A prompt with a picture, and a tool that returned one.
fn history() -> Vec<Entry> {
    vec![
        Entry::Prompt {
            key: "msg_1".into(),
            text: "What's wrong here?".into(),
            attachments: vec!["shot.png".into()],
            pictures: vec![picture("shot.png", &png(30, 20))],
            skills: Vec::new(),
            agent: None,
            model: None,
        },
        Entry::Tool {
            key: "msg_2/tool/0".into(),
            name: "read".into(),
            label: "Read".into(),
            detail: "plot.png".into(),
            status: ToolStatus::Completed,
            took: None,
            files: Vec::new(),
            todos: None,
            pictures: vec![picture("plot.png", &png(60, 20))],
            error: None,
            command: None,
            script: None,
            answers: Vec::new(),
            failure: None,
        },
    ]
}

/// Runs tasks until every thumbnail is decoded.
fn decoded(ui: &Ui, tasks: &mut Tasks) {
    let ready = |ui: &Ui| {
        let app = ui.app();
        !app.pictures.thumbs.is_empty()
            && app
                .pictures
                .thumbs
                .values()
                .all(|t| matches!(t, Thumb::Ready(_)))
    };
    assert!(tasks.until(ui, WAIT, ready), "thumbnails decode");
}

#[test]
fn prompts_and_tools_show_their_pictures_as_thumbnails() {
    let ui = with_pictures();
    let mut tasks = Tasks::new();
    decoded(&ui, &mut tasks);
    for name in ["shot.png", "plot.png"] {
        assert!(!ui.find(&format!("Open {name}")).is_empty(), "{name}");
    }
    assert_eq!(
        ui.button("Open shot.png")
            .accessible_description()
            .as_deref(),
        Some("You sent it")
    );
    assert_eq!(
        ui.button("Open plot.png")
            .accessible_description()
            .as_deref(),
        Some("The agent sent it")
    );
    assert!(
        !ui.shows("shot.png"),
        "a picture shows as itself, not as a file chip"
    );
    // The thumbnails were filled in after the rows were built.
    let state = ui.window.global::<harlo::ui::State>();
    let thumbs = state.get_thumbs();
    let sizes: Vec<_> = (0..thumbs.row_count())
        .filter_map(|i| thumbs.row_data(i))
        .map(|image| (image.size().width, image.size().height))
        .collect();
    assert!(sizes.contains(&(30, 20)), "{sizes:?}");
    assert!(sizes.contains(&(60, 20)), "{sizes:?}");
}

#[test]
fn the_viewer_shows_a_picture_and_turns_and_zooms_it() {
    let ui = with_pictures();
    let mut tasks = Tasks::new();
    decoded(&ui, &mut tasks);
    ui.press("Open plot.png");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("60 × 20")),
        "the whole picture decodes and its size shows"
    );
    assert!(ui.shows("The agent sent"));
    assert!(ui.shows("plot.png"));
    assert!(
        ui.shows("Zoom 100%"),
        "a small picture opens at its own size"
    );

    ui.press("Zoom in");
    assert!(ui.shows("Zoom 125%"));
    ui.press("Zoom out");
    ui.press("Zoom out");
    assert!(ui.shows("Zoom 80%"));
    ui.press("Actual size");
    assert!(ui.shows("Zoom 100%"));

    ui.press("Turn right");
    assert!(ui.shows("20 × 60"), "turned, it's tall");
    ui.press("Turn left");
    assert!(ui.shows("60 × 20"));

    ui.press("Close the picture");
    assert!(ui.app().pictures.viewing.is_none());
    assert!(ui.find("Picture viewer").is_empty());
}

#[test]
fn the_pictures_link_lists_every_picture_and_escape_closes_in_turn() {
    let ui = with_pictures();
    let mut tasks = Tasks::new();
    decoded(&ui, &mut tasks);
    assert_eq!(
        ui.button("Pictures").accessible_description().as_deref(),
        Some("2")
    );
    ui.press("Pictures");
    assert!(ui.shows("2 in this session"));
    assert_eq!(
        ui.find("Open plot.png").len(),
        2,
        "in the timeline and in the grid"
    );

    // From the grid, the viewer; Escape closes it, then the grid.
    let grid = ui.find("Open shot.png");
    assert!(!grid.is_empty());
    grid.last()
        .expect("in the grid")
        .invoke_accessible_default_action();
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("30 × 20")));
    assert!(ui.shows("You sent"));
    escape(&ui);
    assert!(ui.app().pictures.viewing.is_none(), "the viewer closes");
    assert!(ui.app().pictures.grid, "the grid stays");
    escape(&ui);
    assert!(!ui.app().pictures.grid, "then the grid closes");
}

#[test]
fn an_empty_session_offers_no_pictures_and_its_grid_says_why() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    // The header offers pictures only once there are some.
    assert!(ui.find("Pictures").is_empty());
    // Opened all the same, the grid says why it's empty.
    ui.send(Message::Pictures(PictureEvent::ToggleGrid));
    assert!(ui.shows("0 in this session"));
    assert!(ui.shows(
        "No pictures in this session yet. Paste one into your message, or ask the agent for one."
    ));
}

#[test]
fn pasted_screenshots_keep_detail_in_the_center_of_the_thumbnail() {
    let ui = ui(pictures_app());
    let mut tasks = Tasks::new();
    for (n, (width, height, side)) in [(1318, 328, 300), (328, 1318, 300), (900, 120, 120)]
        .into_iter()
        .enumerate()
    {
        let short = width.min(height);
        let start = (width.max(height) - short) / 2;
        // The square in the middle is striped, with red margins outside it.
        let screenshot = image::RgbaImage::from_fn(width, height, |x, y| {
            let along = if width > height { x } else { y };
            if (start..start + short).contains(&along) {
                image::Rgba([0, if along % 8 < 4 { 255 } else { 0 }, 0, 255])
            } else {
                image::Rgba([255, 0, 0, 255])
            }
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        screenshot
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("PNG");
        let data = bytes.into_inner();
        let screenshot = picture("screen.png", &data);
        let key = screenshot.key;
        ui.send(Message::Pasted(Some(data)));
        decoded(&ui, &mut tasks);
        let preview = |kind| {
            let Thumb::Ready(pixels) = ui.app().pictures.thumbs[&(key, kind)].clone() else {
                panic!("missing {kind:?} thumbnail");
            };
            assert!(
                pixels.rgba.as_chunks::<4>().0.iter().all(|p| p[0] == 0),
                "no red margins"
            );
            pixels
        };
        assert_eq!(preview(Preview::Draft).width, 60);
        ui.press(&format!("Open pasted-image-{}.png", n + 1));
        assert!(tasks.until(&ui, WAIT, |ui| ui.shows(&format!("{width} × {height}"))));
        escape(&ui);

        let mut rows = history();
        if let Entry::Prompt { pictures, .. } = &mut rows[0] {
            *pictures = vec![screenshot];
        }
        ui.send(Message::History(PI_UPDATE.into(), Ok(rows)));
        decoded(&ui, &mut tasks);
        let timeline = preview(Preview::Timeline);
        assert_eq!(timeline.width, side.min(220));
        assert!(
            timeline.rgba.as_chunks::<4>().0.iter().any(|p| p[1] > 240),
            "bright stripes survive"
        );
        ui.press("Pictures");
        decoded(&ui, &mut tasks);
        let grid = preview(Preview::Grid);
        assert_eq!((grid.width, grid.height), (side, side));
        escape(&ui);
    }
}

#[test]
fn a_pasted_picture_shows_as_a_thumbnail_in_the_composer() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    let mut tasks = Tasks::new();
    ui.send(Message::Pasted(Some(png(16, 16))));
    decoded(&ui, &mut tasks);
    assert!(!ui.find("Open pasted-image-1.png").is_empty());
    assert!(!ui.find("Remove pasted-image-1.png").is_empty());
    ui.press("Open pasted-image-1.png");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("16 × 16")));
    assert!(ui.shows("You sent"));
}

#[test]
fn pasted_pictures_wrap_and_scroll_inside_the_composer() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    let send = ui.button("Send");
    let right = send.absolute_position().x + send.size().width;
    let first = "Remove pasted-image-1.png";
    let sixth = "Remove pasted-image-6.png";
    let last = "Remove pasted-image-13.png";
    for n in 1..=13 {
        ui.send(Message::Pasted(Some(png(n, 16))));
        ui.turn();
        let remove = ui.button(&format!("Remove pasted-image-{n}.png"));
        assert!(remove.absolute_position().x + remove.size().width <= right);
        if n == 6 {
            assert!(
                ui.button(first).absolute_position().y < ui.button(sixth).absolute_position().y
            );
        }
    }
    let bottom = ui.button(last).absolute_position().y;
    ui.wheel(last, 3);
    assert!(ui.button(first).absolute_position().y < bottom);
    assert!(!ui.shows(last));
    ui.press(first);
    ui.turn();
    assert!(!ui.shows(first));
    ui.wheel("Remove pasted-image-2.png", -3);
    assert!(ui.shows(last));
}

#[test]
fn show_in_folder_saves_the_picture_and_opens_its_folder() {
    let scratch = tempfile::tempdir().expect("scratch folder");
    let mut app = pictures_app();
    app.pictures.folder = Some(scratch.path().to_owned());
    let ui = shown(app);
    let mut tasks = Tasks::new();
    decoded(&ui, &mut tasks);
    ui.press("Open plot.png");
    let _ = ui.driver.take_tasks();
    ui.press("Show in folder");
    // The save runs; the folder is only asked for, never opened here.
    let run = |ui: &Ui| -> Vec<Action<Message>> {
        ui.driver
            .take_tasks()
            .into_iter()
            .filter_map(harlo::task::Task::into_stream)
            .flat_map(|s| tasks.block_on(futures_util::StreamExt::collect::<Vec<_>>(s)))
            .collect()
    };
    let saved = run(&ui)
        .into_iter()
        .find_map(|a| match a {
            Action::Output(m @ Message::Pictures(PictureEvent::Saved(_))) => Some(m),
            _ => None,
        })
        .expect("saved");
    ui.send(saved);
    let path = run(&ui)
        .into_iter()
        .find_map(|a| match a {
            Action::Effect(Effect::ShowInFolder(path)) => Some(path),
            _ => None,
        })
        .expect("its folder is asked for");
    assert!(path.starts_with(scratch.path()), "{path:?}");
    assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("plot.png"));
    let saved = std::fs::read(&path).expect("saved");
    assert_eq!(
        Arc::<[u8]>::from(saved),
        picture("plot.png", &png(60, 20)).data
    );
}

#[test]
fn a_picture_a_plugin_drew_under_a_call_opens_in_the_viewer() {
    use base64::Engine as _;
    use harlo_core::server::{CallView, ScriptCall, View, ViewPart, ViewPicture};
    use harlo_core::timeline::Script;
    let data = base64::engine::general_purpose::STANDARD.encode(png(48, 32));
    let made = ScriptCall {
        tool: "comfyui.fetch_outputs".into(),
        status: ToolStatus::Completed,
        input: serde_json::Value::Null,
        progress: None,
        view: Some(CallView {
            plugin: "comfyui".into(),
            view: View {
                parts: vec![ViewPart::Image(ViewPicture {
                    src: format!("data:image/png;base64,{data}"),
                    alt: Some("cabin.png".into()),
                    action: None,
                })],
            },
        }),
    };
    let ui = ui(pictures_app());
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![Entry::Tool {
            key: "msg_2/tool/0".into(),
            name: "execute".into(),
            label: "Script".into(),
            detail: "comfyui.fetch_outputs".into(),
            status: ToolStatus::Completed,
            took: None,
            files: Vec::new(),
            todos: None,
            pictures: Vec::new(),
            error: None,
            command: None,
            script: Some(Box::new(Script {
                code: "return await tools.comfyui.fetch_outputs({});".into(),
                calls: vec![made],
            })),
            answers: Vec::new(),
            failure: None,
        }]),
    ));
    let mut tasks = Tasks::new();
    assert!(
        tasks.until(&ui, WAIT, |ui| !ui.find("cabin.png").is_empty()),
        "the call's view shows the picture"
    );
    // It does nothing of its own: pressing it opens it whole in the viewer.
    ui.press("cabin.png");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("48 × 32")),
        "the whole picture decodes and its size shows"
    );
    assert!(ui.shows("The agent sent"));
    ui.press("Close the picture");
    assert!(ui.app().pictures.viewing.is_none());
    assert!(ui.find("Picture viewer").is_empty());
}

/// A tool entry `key` whose script called `tool`, under which the
/// `comfyui` plugin drew `parts`.
fn drew(key: &str, tool: &str, parts: Vec<harlo_core::server::ViewPart>) -> Entry {
    use harlo_core::server::{CallView, ScriptCall, View};
    use harlo_core::timeline::Script;
    Entry::Tool {
        key: key.into(),
        name: "execute".into(),
        label: "Script".into(),
        detail: tool.into(),
        status: ToolStatus::Completed,
        took: None,
        files: Vec::new(),
        todos: None,
        pictures: Vec::new(),
        error: None,
        command: None,
        script: Some(Box::new(Script {
            code: format!("return await tools.{tool}({{}});"),
            calls: vec![ScriptCall {
                tool: tool.into(),
                status: ToolStatus::Completed,
                input: serde_json::Value::Null,
                progress: None,
                view: Some(CallView {
                    plugin: "comfyui".into(),
                    view: View { parts },
                }),
            }],
        })),
        answers: Vec::new(),
        failure: None,
    }
}

/// How many pictures labelled `name` the window shows.
fn pictures_named(ui: &Ui, name: &str) -> usize {
    ui.find(name)
        .into_iter()
        .filter(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Image))
        .count()
}

#[test]
fn a_result_two_calls_drew_shows_once_in_a_turn() {
    use base64::Engine as _;
    use harlo_core::server::{ViewPart, ViewPicture};
    let src = |w: u32| {
        let data = base64::engine::general_purpose::STANDARD.encode(png(w, 20));
        format!("data:image/png;base64,{data}")
    };
    let picture = |w: u32, name: &str| ViewPicture {
        src: src(w),
        alt: Some(name.into()),
        action: None,
    };
    let badge = |text: &str| ViewPart::Badge {
        text: text.into(),
        tone: harlo_core::server::Tone::Muted,
    };
    let prompt = |key: &str, text: &str| Entry::Prompt {
        key: key.into(),
        text: text.into(),
        attachments: Vec::new(),
        pictures: Vec::new(),
        skills: Vec::new(),
        agent: None,
        model: None,
    };
    let ui = ui(pictures_app());
    // Tall enough that every row of the history is built.
    ui.window
        .window()
        .set_size(slint::LogicalSize::new(1400.0, 4000.0));
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![
            prompt("msg_1", "Make a lake."),
            // Waiting for the job draws what it made; saving it draws it again.
            drew(
                "msg_2/tool/0",
                "comfyui.job",
                vec![badge("Job 1"), ViewPart::Image(picture(40, "lake.png"))],
            ),
            drew(
                "msg_2/tool/1",
                "comfyui.fetch_outputs",
                vec![
                    badge("Saved job 1"),
                    ViewPart::Image(picture(40, "lake.png")),
                ],
            ),
            // A job that made two: the one already shown goes, the new one stays.
            drew(
                "msg_2/tool/2",
                "comfyui.fetch_outputs",
                vec![ViewPart::Gallery(vec![
                    picture(40, "lake.png"),
                    picture(44, "lake-2.png"),
                ])],
            ),
            prompt("msg_3", "Show it again."),
            drew(
                "msg_4/tool/0",
                "comfyui.fetch_outputs",
                vec![ViewPart::Image(picture(40, "lake.png"))],
            ),
        ]),
    ));
    let mut tasks = Tasks::new();
    assert!(
        tasks.until(&ui, WAIT, |ui| pictures_named(ui, "lake-2.png") == 1),
        "the job's second picture shows"
    );
    assert_eq!(pictures_named(&ui, "lake.png"), 2, "once in each turn");
    // The calls that drew it again are kept, folded with the rest.
    assert!(!ui.shows("Saved job 1"), "folded away");
    let group = i_slint_backend_testing::ElementQuery::from_root(&ui.window)
        .match_descendants()
        .match_accessible_role(i_slint_backend_testing::AccessibleRole::Button)
        .match_predicate(|e| {
            e.accessible_label()
                .is_some_and(|label| label.ends_with(" steps") || label.ends_with(" step"))
        })
        .find_first()
        .expect("the first turn's calls, folded");
    group.invoke_accessible_default_action();
    ui.press("Ran comfyui.fetch_outputs");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Saved job 1")),
        "the saving call's record, opened"
    );
    assert_eq!(
        pictures_named(&ui, "lake.png"),
        2,
        "still once in each turn"
    );
    assert_eq!(pictures_named(&ui, "lake-2.png"), 1);
}
