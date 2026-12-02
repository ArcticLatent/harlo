//! Settings → Extensions → Plugins against a private `harlo-server` with
//! scratch `HOME`/`XDG_*` folders: a plugin from a git repository in the
//! scratch folder is added, allowed, given its token, turned off and
//! removed, and one is added from the list of published plugins.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use i_slint_backend_testing::AccessibleRole;

use harlo::app::{FilesEvent, Load, Message, PluginEvent};
use harlo::ui::{State, VideoScreen};
use harlo_core::server::{Connected, Delivery, PluginState, Prompt, PublishedPlugin, Update};
use server::{Sandbox, WAIT};
use slint::{ComponentHandle as _, Model as _};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// The field that takes where a plugin comes from.
const SOURCE: &str = "Plugin";

/// The window connected to `sandbox`.
fn window(sandbox: &Sandbox) -> Ui {
    let mut app = demo::new_app();
    let _ = app.update(Message::Tick(demo::now()));
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client: sandbox.client(),
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        snapshot: demo::snapshot(),
    }))));
    app.new_folder = Some(sandbox.project_str());
    ui(app)
}

/// Runs git in `dir` with no one's own git settings.
fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("git")
        .success();
    assert!(ok, "git {args:?}");
}

/// A plugin's repository in the sandbox's scratch folder: a skill, and
/// what waits for a yes: an MCP server, and code that reaches a host.
fn repository(sandbox: &Sandbox) -> PathBuf {
    let repo = sandbox.root().join("repos/helper");
    std::fs::create_dir_all(repo.join("skills/lint")).expect("folders");
    std::fs::write(
        repo.join("plugin.json"),
        r#"{ "description": "Helps with releases.", "version": "1.2.0",
             "mcp": { "helper-tools": { "type": "local", "command": ["true"] } },
             "tools": [{ "name": "shout", "description": "Says it louder." }],
             "settings": [{ "key": "token", "label": "API token", "secret": true }],
             "permissions": { "network": ["api.example.com"] } }"#,
    )
    .expect("the manifest");
    std::fs::write(
        repo.join("plugin.js"),
        "harlo.tool('shout', async (args) => String(args.text).toUpperCase());\n",
    )
    .expect("its code");
    std::fs::write(
        repo.join("skills/lint/SKILL.md"),
        "---\ndescription: Lints.\n---\nLint it.\n",
    )
    .expect("a skill");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

/// How the plugin named `name` stands in `ui`'s list, if it's there.
fn state(ui: &Ui, name: &str) -> Option<PluginState> {
    match &ui.app().sheets.plugins.list {
        Load::Loaded(list) => list.iter().find(|p| p.name == name).map(|p| p.state),
        _ => None,
    }
}

#[test]
fn a_plugin_is_added_allowed_turned_off_and_removed() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = repository(&sandbox);
    let ui = window(&sandbox);

    ui.press("Settings");
    ui.press("Extensions");
    ui.press("Plugins");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("None yet.")),
        "the server's empty list"
    );

    // Something that isn't a plugin's source adds nothing and says why.
    ui.fill(SOURCE, "git@example.com:someone/thing.git");
    ui.press("Add Plugin");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Not done")),
        "the refusal shows"
    );
    assert!(ui.shows("None yet."));

    ui.fill(SOURCE, &repo.to_string_lossy());
    ui.press("Add Plugin");
    assert!(
        tasks.until(&ui, WAIT, |ui| state(ui, "helper")
            == Some(PluginState::Waiting)),
        "it's added, and waits"
    );
    assert!(ui.shows("Added helper. It waits for you to allow what it asks."));

    // Its page says how it stands, what it brings and what it asks for.
    ui.press("helper");
    assert!(ui.shows("Waits for you to allow what it asks"));
    assert!(ui.shows("Helps with releases."));
    assert!(ui.shows("It asks to"));
    assert!(ui.shows("Start the MCP server “helper-tools”: true"));
    assert!(ui.shows("helper-tools"));
    assert!(ui.shows("Run its code (plugin.js) in a sandbox, for its tools and commands"));
    assert!(ui.shows("Reach api.example.com over the network"));
    assert!(ui.shows("shout"), "its tool, by name");
    ui.press("Allow");
    assert!(
        tasks.until(&ui, WAIT, |ui| state(ui, "helper")
            == Some(PluginState::Active)),
        "allowed, it's in use"
    );
    assert!(ui.shows("helper is in use."));
    assert!(ui.shows("You allowed it to"));

    // What it asks a person to fill in: a secret is kept, not shown.
    ui.wheel("You allowed it to", -2);
    assert!(ui.shows("What you fill in"));
    ui.fill("API token", "s3cret");
    ui.press("Save API token");
    let said = |ui: &Ui, what: &str| ui.app().sheets.plugins.done.as_deref() == Some(what);
    assert!(
        tasks.until(&ui, WAIT, |ui| said(ui, "Saved API token.")
            && ui.shows("Filled in")),
        "the token is kept"
    );
    assert!(!ui.shows("s3cret"));
    ui.press("Clear");
    assert!(
        tasks.until(&ui, WAIT, |ui| said(ui, "Cleared API token.")
            && !ui.shows("Filled in")),
        "and cleared"
    );

    // The rest of its page is further down; what a step did is said at
    // its top.
    ui.wheel("What it brings", -40);
    assert!(ui.shows("1.2.0"), "the version it gives itself");
    ui.press("Update");
    assert!(
        tasks.until(&ui, WAIT, |ui| {
            ui.app().sheets.plugins.done.as_deref() == Some("helper is up to date.")
        }),
        "nothing newer to fetch"
    );
    // A step is over once the page says so: the list can show its
    // outcome sooner, read by a reload the step before it started, and a
    // press while a step is under way does nothing.
    let stands = |ui: &Ui, wanted: PluginState| {
        !ui.app().sheets.plugins.busy && state(ui, "helper") == Some(wanted)
    };
    ui.press("Turn off");
    assert!(
        tasks.until(&ui, WAIT, |ui| stands(ui, PluginState::Off)),
        "turned off"
    );
    ui.press("Turn on");
    assert!(
        tasks.until(&ui, WAIT, |ui| stands(ui, PluginState::Active)),
        "turned on again"
    );

    // Removing asks once.
    ui.press("Remove");
    assert!(ui.shows("Remove it from the server?"));
    assert_eq!(state(&ui, "helper"), Some(PluginState::Active));
    ui.press("Remove for good");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Removed helper.")
            && ui.shows("None yet.")),
        "removed, the list shows again"
    );
    assert!(!sandbox.root().join("data/harlo/plugins/helper").exists());
}

#[test]
fn a_published_plugin_is_added_from_the_list_once_its_asked_for() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = repository(&sandbox);
    let ui = window(&sandbox);

    ui.press("Settings");
    ui.press("Extensions");
    ui.press("Plugins");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Published plugins")),
        "the list is offered, not fetched"
    );
    assert!(!ui.shows("Published on GitHub"));

    // The sandbox's server reaches no GitHub: asking says so, and can be
    // asked again.
    ui.press("Browse");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Couldn't list them")),
        "the failure shows"
    );
    assert!(ui.shows("Try again"));

    // The list as the server gives it, with the scratch repository for an
    // address.
    ui.send(Message::Plugins(PluginEvent::Published(Ok(vec![
        PublishedPlugin {
            name: "someone/helper".to_owned(),
            src: repo.to_string_lossy().into_owned(),
            description: Some("Helps with releases.".to_owned()),
            stars: 3,
            updated: None,
        },
    ]))));
    assert!(ui.shows("Published on GitHub"));
    assert!(ui.shows("someone/helper") && ui.shows("3 stars"));
    assert!(ui.shows("Helps with releases."));
    ui.press("Add: someone/helper");
    assert!(
        tasks.until(&ui, WAIT, |ui| state(ui, "helper")
            == Some(PluginState::Waiting)),
        "it's added like one typed in, and waits"
    );
    // Added, it's marked and can't be added twice.
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Added")));
    assert!(ui.find("Add: someone/helper").is_empty());
}

/// A plugin that needs a program of its own, with a setup task that
/// installs it, a setting with options and one that's on or off.
fn studio(sandbox: &Sandbox) -> PathBuf {
    let repo = sandbox.root().join("repos/studio");
    std::fs::create_dir_all(&repo).expect("folders");
    std::fs::write(
        repo.join("plugin.json"),
        r#"{ "name": "studio",
             "settings": [
               { "key": "mode", "label": "Where", "type": "select", "default": "local",
                 "options": [{ "value": "local", "label": "This computer" }, { "value": "cloud", "label": "Cloud" }] },
               { "key": "fast", "label": "Fast previews", "type": "toggle" } ],
             "requires": [{ "name": "studio-mcp", "program": "${data}/bin/studio-mcp",
                            "task": "setup", "hint": "Set it up below." }],
             "tasks": [{ "name": "setup", "label": "Set up", "description": "Installs studio-mcp.",
                         "inputs": [{ "key": "gpu", "label": "Graphics", "type": "select", "default": "cpu",
                                      "options": [{ "value": "nvidia", "label": "NVIDIA" }, { "value": "cpu", "label": "None" }] }],
                         "steps": [["mkdir", "-p", "bin"],
                                   ["sh", "-c", "printf '#!/bin/sh\\n' > bin/studio-mcp && chmod +x bin/studio-mcp && echo installed for ${input.gpu}"]] }] }"#,
    )
    .expect("the manifest");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

#[test]
fn a_plugin_sets_up_what_it_needs_from_its_page() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = studio(&sandbox);
    let ui = window(&sandbox);
    ui.press("Settings");
    ui.press("Extensions");
    ui.press("Plugins");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("None yet.")));
    ui.fill(SOURCE, &repo.to_string_lossy());
    ui.press("Add Plugin");
    assert!(tasks.until(&ui, WAIT, |ui| state(ui, "studio")
        == Some(PluginState::Waiting)));
    ui.press("studio");
    let asks = ui
        .app()
        .sheets
        .plugins
        .plugin()
        .map(|p| p.asks.join("\n"))
        .unwrap_or_default();
    assert!(
        asks.contains("Run its task “Set up” when you press it: mkdir -p bin ; sh -c"),
        "{asks}"
    );
    ui.press("Allow");
    assert!(tasks.until(&ui, WAIT, |ui| state(ui, "studio")
        == Some(PluginState::Active)
        && !ui.app().sheets.plugins.busy));

    // What it needs, and that it's missing.
    assert!(ui.shows("What it needs on the server's computer"));
    assert!(ui.shows("studio-mcp isn't installed. Set it up below."));

    // Its settings: a choice, and a switch.
    let setting = |ui: &Ui, key: &str| {
        ui.app()
            .sheets
            .plugins
            .plugin()
            .and_then(|p| p.settings.iter().find(|s| s.key == key).cloned())
            .and_then(|s| s.value)
    };
    ui.wheel("What it needs on the server's computer", -3);
    assert!(ui.shows("What you fill in"));
    ui.press("Where: Cloud");
    assert!(tasks.until(&ui, WAIT, |ui| setting(ui, "mode").as_deref()
        == Some("cloud")));
    ui.find("Fast previews")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .expect("the switch")
        .invoke_accessible_default_action();
    assert!(tasks.until(&ui, WAIT, |ui| setting(ui, "fast").as_deref()
        == Some("true")
        && !ui.app().sheets.plugins.busy));

    // The task runs with what was picked, and its output shows.
    assert!(ui.shows("Tasks"));
    ui.press("Graphics: NVIDIA");
    ui.press("Run");
    let mut found = false;
    for _ in 0..40 {
        ui.send(Message::Plugins(PluginEvent::Check));
        if tasks.until(&ui, std::time::Duration::from_millis(250), |ui| {
            ui.app().sheets.plugins.plugin().is_some_and(|p| {
                p.requires.first().is_some_and(|r| r.ok)
                    && p.runs.first().is_some_and(|r| r.status == "done")
            }) && ui.shows("Done")
        }) {
            found = true;
            break;
        }
    }
    assert!(found, "the program is set up");
    assert!(ui.shows("Run again"));
    let printed = ui
        .app()
        .sheets
        .plugins
        .plugin()
        .and_then(|p| p.runs.first().cloned())
        .map(|r| r.output.join("\n"))
        .unwrap_or_default();
    assert!(printed.contains("installed for nvidia"), "{printed}");
}

/// The plugin "board"'s repository: a panel its code draws every
/// second, with a button, a form and a list whose items copy.
fn board(sandbox: &Sandbox) -> PathBuf {
    let repo = sandbox.root().join("repos/board");
    std::fs::create_dir_all(&repo).expect("folders");
    std::fs::write(
        repo.join("plugin.json"),
        r#"{ "name": "board",
             "panels": [{ "name": "queue", "title": "Render queue", "icon": "images", "refresh": 1 }] }"#,
    )
    .expect("the manifest");
    std::fs::write(
        repo.join("plugin.js"),
        r#"
harlo.panel("queue", async (ctx) => {
  const jobs = (await harlo.storage.get("jobs")) || [];
  const drawn = ((await harlo.storage.get("drawn")) || 0) + 1;
  await harlo.storage.set("drawn", drawn);
  return [
    { type: "heading", text: "Queue" },
    { type: "text", text: `Drawn ${drawn} times`, tone: "muted" },
    { type: "row", children: [
      { type: "badge", text: `${jobs.length} waiting`, tone: "good" },
      { type: "button", label: "Clear", action: "clear", tone: "bad" },
    ] },
    { type: "form", action: "add", submit: "Queue it", fields: [
      { key: "prompt", label: "Prompt", type: "text", placeholder: "A cat" },
      { key: "size", label: "Size", type: "select", value: "512", options: ["512", "1024"] },
    ] },
    jobs.length
      ? { type: "list", items: jobs.map((j) => ({ text: j.prompt, detail: j.size, action: "harlo.copy", args: j.prompt })) }
      : { type: "empty", text: "Nothing queued." },
  ];
});
harlo.action("add", async (args) => {
  const jobs = (await harlo.storage.get("jobs")) || [];
  jobs.push({ prompt: args.prompt, size: args.size });
  await harlo.storage.set("jobs", jobs);
  return { type: "text", text: `Queued ${args.prompt}.`, tone: "good" };
});
harlo.action("clear", async () => {
  await harlo.storage.set("jobs", []);
});
"#,
    )
    .expect("its code");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

#[test]
fn a_plugins_panel_opens_from_the_rail_and_takes_what_is_pressed() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = board(&sandbox);
    let client = sandbox.client();
    tasks.block_on(async {
        client
            .add_plugin(&repo.to_string_lossy(), None)
            .await
            .expect("added");
        client.approve_plugin("board").await.expect("allowed");
    });
    let ui = window(&sandbox);
    // The rail lists its panel once the plugins come: connecting asks for
    // them, which the test window does here.
    ui.send(Message::Plugins(PluginEvent::Check));
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Render queue")));
    ui.open("Render queue");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Nothing queued.")));
    assert!(ui.shows("Queue"));
    assert!(ui.shows("0 waiting"));
    // It's drawn again on its own, every second while it's open.
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Drawn 3 times")));

    // The form: typed, picked, and sent to its action.
    ui.fill("Prompt", "a red fox");
    ui.press("1024");
    ui.press("Queue it");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("1 waiting")
        && ui.shows("a red fox")));
    // What the action drew shows above the panel drawn again.
    assert!(ui.shows("Queued a red fox."));
    let detail = ui
        .app()
        .view_at(&harlo::app::ViewPlace::Panel)
        .map(|view| format!("{view:?}"))
        .unwrap_or_default();
    assert!(detail.contains("\"1024\""), "{detail}");

    // A button runs its action, and the panel shows what it did.
    ui.press("Clear");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Nothing queued.")
        && ui.shows("0 waiting")));

    // The panel closes from its header, and its view goes with it.
    ui.press("Close Render queue");
    assert!(tasks.until(&ui, WAIT, |ui| ui.app().views.panel.is_none()));
}

/// A one-second clip, 64 by 48 pixels, written to `path`.
fn clip(path: &Path) {
    use gstreamer::prelude::*;
    gstreamer::init().expect("GStreamer starts");
    let description = format!(
        "videotestsrc num-buffers=30 ! video/x-raw,width=64,height=48,framerate=30/1 ! \
         vp8enc deadline=1 ! webmmux ! filesink location={}",
        path.display()
    );
    let pipeline = gstreamer::parse::launch(&description).expect("the clip's pipeline");
    pipeline
        .set_state(gstreamer::State::Playing)
        .expect("the clip is written");
    let bus = pipeline.bus().expect("a pipeline has a bus");
    let done = bus.timed_pop_filtered(
        gstreamer::ClockTime::from_seconds(20),
        &[gstreamer::MessageType::Eos, gstreamer::MessageType::Error],
    );
    assert!(
        done.as_ref()
            .is_some_and(|m| matches!(m.view(), gstreamer::MessageView::Eos(_))),
        "the clip was written: {done:?}"
    );
    pipeline
        .set_state(gstreamer::State::Null)
        .expect("the clip's pipeline stops");
}

/// The plugin "reel"'s repository: a panel showing a clip from the folder
/// it's drawn for, playing at once without sound, over and over.
fn reel(sandbox: &Sandbox) -> PathBuf {
    let repo = sandbox.root().join("repos/reel");
    std::fs::create_dir_all(&repo).expect("folders");
    std::fs::write(
        repo.join("plugin.json"),
        r#"{ "name": "reel", "panels": [{ "name": "reel", "title": "Reel", "icon": "film" }] }"#,
    )
    .expect("the manifest");
    std::fs::write(
        repo.join("plugin.js"),
        r#"
harlo.panel("reel", (ctx) => [
  { type: "video", src: `${ctx.directory}/clip.webm`, caption: "A test clip", autoplay: true, loop: true },
]);
"#,
    )
    .expect("its code");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

/// The video at `slot` as the window shows it, after a showing of the app
/// has taken its players' news.
fn screen(ui: &Ui, slot: i32) -> VideoScreen {
    ui.send(Message::Tick(demo::now()));
    let videos = ui.window.global::<State>().get_videos();
    usize::try_from(slot)
        .ok()
        .and_then(|slot| videos.row_data(slot))
        .unwrap_or_default()
}

/// The place in `State.videos` of the panel's first video.
fn panel_video(ui: &Ui) -> Option<i32> {
    let rows = ui.window.global::<State>().get_view_rows();
    rows.iter().find(|row| row.kind == 18).map(|row| row.video)
}

#[test]
fn a_video_plays_in_a_panel_and_in_the_editor_tab() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    clip(&sandbox.project().join("clip.webm"));
    let repo = reel(&sandbox);
    let client = sandbox.client();
    tasks.block_on(async {
        client
            .add_plugin(&repo.to_string_lossy(), None)
            .await
            .expect("added");
        client.approve_plugin("reel").await.expect("allowed");
    });
    let ui = window(&sandbox);
    ui.send(Message::Plugins(PluginEvent::Check));
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Reel")));
    ui.open("Reel");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("A test clip")));

    // It plays at once, without sound, its frames streamed by the server.
    let slot = panel_video(&ui).expect("the panel has a video");
    assert!(tasks.until(&ui, WAIT, |ui| {
        let video = screen(ui, slot);
        video.playback == 2 && video.muted && video.frame.size().width == 64
    }));
    assert!((screen(&ui, slot).aspect - 0.75).abs() < 0.01);
    ui.press("Pause");
    assert!(tasks.until(&ui, WAIT, |ui| screen(ui, slot).playback == 1));

    // Closing the panel stops it.
    ui.press("Close Reel");
    assert!(tasks.until(&ui, WAIT, |ui| {
        let video = screen(ui, slot);
        video.playback == 0 && video.frame.size().width == 0
    }));

    // A video file opens in the editor tab, showing its first frame and
    // waiting to be played.
    ui.send(Message::Files(FilesEvent::Open("clip.webm".into())));
    let card = ui.window.global::<State>().get_editor_card();
    assert_eq!(card.body, 3);
    assert!(tasks.until(&ui, WAIT, |ui| {
        let video = screen(ui, card.video);
        video.playback == 1 && video.frame.size().width == 64
    }));
    ui.press("Play");
    assert!(tasks.until(&ui, WAIT, |ui| screen(ui, card.video).playback == 2));
}

/// The plugin "tally"'s repository: a tool that answers with a view, whose
/// button draws another in its place.
fn tally(sandbox: &Sandbox) -> PathBuf {
    let repo = sandbox.root().join("repos/tally");
    std::fs::create_dir_all(&repo).expect("folders");
    std::fs::write(
        repo.join("plugin.json"),
        r#"{ "name": "tally",
             "tools": [{ "name": "count", "description": "Counts." }] }"#,
    )
    .expect("the manifest");
    std::fs::write(
        repo.join("plugin.js"),
        r#"
harlo.tool("count", async () => ({
  result: { n: 1 },
  view: [
    { type: "text", text: "Counted 1" },
    { type: "button", label: "Count again", action: "again", args: { n: 2 } },
  ],
}));
harlo.action("again", async (args) => ({ type: "badge", text: `Counted ${args.n}`, tone: "good" }));
"#,
    )
    .expect("its code");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

#[test]
fn a_tools_view_shows_under_its_call_and_its_button_draws_another() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = tally(&sandbox);
    let client = sandbox.client();
    let project = sandbox.project_str();
    let id = tasks.block_on(async {
        client
            .add_plugin(&repo.to_string_lossy(), None)
            .await
            .expect("added");
        client.approve_plugin("tally").await.expect("allowed");
        let session = client.create_session(&project).await.expect("session");
        let script = r#"tool execute {"code":"return await tools.tally.count({})"} ;; say Done."#;
        client
            .prompt(&session.id, &Prompt::new(script, Delivery::Steer))
            .await
            .expect("prompt");
        server::wait_idle(&client, &session.id).await;
        session.id
    });

    // The sandbox's session, in the demo's sidebar, open in the window.
    let mut snapshot = demo::snapshot();
    let mut session = snapshot.sessions[0].clone();
    session.id.clone_from(&id);
    session.directory.clone_from(&project);
    snapshot.sessions.push(session);
    let mut app = demo::new_app();
    let _ = app.update(Message::Tick(demo::now()));
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client: client.clone(),
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        snapshot,
    }))));
    let ui = ui(app);
    ui.send(Message::OpenSession(id));
    // The view shows under the call, the script folded away.
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Counted 1")),
        "the call's view"
    );
    assert!(!ui.shows("Hide the script"));
    ui.press("Count again");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Counted 2")),
        "the view its button drew: {:?}",
        ui.app().views.failures
    );
    assert!(!ui.shows("Counted 1"), "in the first one's place");
}
