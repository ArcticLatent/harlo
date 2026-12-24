//! Settings → Plugins against a private `harlo-server` with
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

use harlo::app::{FilesEvent, Load, Message, PluginEvent, PluginTab, SettingChoice, SheetEvent};
use harlo::ui::{State, VideoScreen};
use harlo_core::server::{
    Connected, Delivery, OfficialPlugin, PluginState, Prompt, PublishedPlugin, Update,
};
use server::{Sandbox, WAIT};
use slint::platform::Key;
use slint::{ComponentHandle as _, Model as _};
use support::part::{CONTENT, TABS};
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
        unattended: true,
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

/// Runs the window, passing it the server's `events` as the app's own
/// connection would, until `done` holds or [`WAIT`] passes; whether it held.
///
/// The test window has no event stream of its own, so without this it
/// only learns what a reload it asked for happens to bring.
fn until_heard(
    tasks: &mut Tasks,
    ui: &Ui,
    events: &mut harlo_client::Events,
    done: impl Fn(&Ui) -> bool,
) -> bool {
    /// How long each turn runs the window, then listens for an event.
    const TURN: std::time::Duration = std::time::Duration::from_millis(50);
    let deadline = std::time::Instant::now() + WAIT;
    while std::time::Instant::now() < deadline {
        if tasks.until(ui, TURN, &done) {
            return true;
        }
        let next = tasks.block_on(async { tokio::time::timeout(TURN, events.next()).await });
        if let Ok(Some(Ok(event))) = next {
            ui.send(Message::Server(Update::Event(event)));
        }
    }
    done(ui)
}

/// Waits until the shown plugin's second requirement, Git, is installed
/// and new enough, then checks its page shows the version Git said.
///
/// Git's version is asked in the background; the page hears it from the
/// server's event, not from a reload that happens to come after.
fn git_shows_its_version(tasks: &mut Tasks, ui: &Ui, events: &mut harlo_client::Events) {
    let git_need = |ui: &Ui| {
        ui.app()
            .sheets
            .plugins
            .plugin()
            .and_then(|p| p.requires.get(1).cloned())
    };
    assert!(
        until_heard(tasks, ui, events, |ui| git_need(ui).is_some_and(|g| g.ok)),
        "Git's version never showed: {:?}",
        git_need(ui)
    );
    let version = git_need(ui)
        .and_then(|g| g.version)
        .expect("Git said its version");
    assert!(ui.shows(&format!("Installed · {version}")));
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

/// Shows `tab` of the shown plugin's page, as its tab button does.
fn show_tab(ui: &Ui, tab: PluginTab) {
    let at = PluginTab::ALL
        .iter()
        .position(|t| *t == tab)
        .unwrap_or_default();
    ui.send(Message::Sheet(SheetEvent::Choose(
        SettingChoice::PluginTab,
        at,
    )));
}

/// Checks that the shown plugin "helper"'s page, before it's allowed,
/// opens on what it asks for, grouped, and its About tab says what it
/// adds.
fn shows_what_it_asks_and_adds(ui: &Ui) {
    assert!(ui.shows("Waits for you to allow what it asks"));
    assert!(ui.shows("Helps with releases."));
    assert!(
        ui.shows("Before you allow it"),
        "it opens on its permissions"
    );
    assert!(ui.shows("Start the MCP server “helper-tools”"));
    assert!(ui.shows("Run its code (plugin.js) in a sandbox, for its tools and commands"));
    assert!(ui.shows("Reach these over the network"));
    assert!(ui.shows("api.example.com"));
    let rows = ui.window.global::<State>().get_sheet_rows();
    assert!(
        rows.iter().any(|row| row.name.starts_with("It asks for ")
            && row.name.contains(" permissions, listed below.")),
        "how much there is to read, before the list"
    );
    let allows = rows.iter().filter(|row| row.action == "Allow").count();
    assert_eq!(allows, 2, "Allow in the State row and after the list");
    assert!(!ui.shows("What it adds"), "a tab at a time");
    show_tab(ui, PluginTab::About);
    assert!(ui.shows("What it adds"));
    assert!(ui.shows("shout"), "its tool, by name");
    assert!(ui.shows("lint"), "its skill, by name");
    assert!(!ui.shows("Commands"), "nothing of what it doesn't bring");
    assert!(!ui.shows("Before you allow it"));
    show_tab(ui, PluginTab::Permissions);
    assert!(ui.shows("Before you allow it"));
}

#[test]
fn a_plugin_is_added_allowed_turned_off_and_removed() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = repository(&sandbox);
    let ui = window(&sandbox);

    ui.press("Settings");
    ui.section("Plugins");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("None yet.")),
        "the server's empty list"
    );

    // Something that isn't a plugin's source adds nothing and says why.
    ui.fill(SOURCE, "git@example.com:someone/thing.git");
    ui.press("Add Plugin");
    let refusal = |ui: &Ui| ui.app().sheets.plugins.error.clone();
    assert!(
        tasks.until(&ui, WAIT, |ui| refusal(ui)
            .is_some_and(|why| ui.shows(&why))),
        "the refusal shows"
    );
    let why = refusal(&ui).unwrap_or_default();
    assert!(
        !why.contains("server answered"),
        "in the server's own words: {why}"
    );
    assert!(ui.shows("None yet."));

    ui.fill(SOURCE, &repo.to_string_lossy());
    ui.press("Add Plugin");
    assert!(
        tasks.until(&ui, WAIT, |ui| state(ui, "helper")
            == Some(PluginState::Waiting)),
        "it's added, and waits"
    );
    assert!(ui.shows("Added helper."));

    // Its page says how it stands, what it brings and what it asks for.
    ui.press("helper");
    shows_what_it_asks_and_adds(&ui);
    // About agrees: it isn't in use until it's allowed, and can't be
    // turned off before.
    show_tab(&ui, PluginTab::About);
    assert!(!ui.shows("Turn off"));
    ui.scroll_page(-10);
    assert!(ui.shows("Not until you allow it"));
    assert!(!ui.shows("Turn off"));
    ui.scroll_page(10);
    ui.press("Allow");
    assert!(
        tasks.until(&ui, WAIT, |ui| state(ui, "helper")
            == Some(PluginState::Active)),
        "allowed, it's in use"
    );
    assert_eq!(
        row_value(&ui, "State").as_deref(),
        Some("helper is in use."),
        "said in the row it was allowed from"
    );

    // Allowed, it shows its setup: what it asks a person to fill in. A
    // secret is kept, not shown.
    assert!(ui.shows("API token"));
    ui.fill("API token", "s3cret");
    ui.press("Save API token");
    let said = |ui: &Ui, what: &str| ui.app().sheets.plugins.done.as_deref() == Some(what);
    assert!(
        tasks.until(&ui, WAIT, |ui| said(ui, "API token saved.")
            && row_value(ui, "API token").as_deref() == Some("API token saved.")),
        "the token is kept, said in its row"
    );
    assert!(!ui.shows("s3cret"));
    ui.press("Clear");
    assert!(
        tasks.until(&ui, WAIT, |ui| said(ui, "API token cleared.")
            && ui.shows("API token cleared.")
            && ui.find("Clear").is_empty()),
        "and cleared"
    );

    // What it was allowed, and the rest about it, are tabs of their own;
    // what a step did is said at the top.
    show_tab(&ui, PluginTab::Permissions);
    assert!(ui.shows("What you allowed"));
    show_tab(&ui, PluginTab::About);
    let commit: String = ui
        .app()
        .sheets
        .plugins
        .plugin()
        .map(|p| p.commit.chars().take(10).collect())
        .unwrap_or_default();
    assert!(
        ui.shows("1.2.0") && ui.shows(&commit),
        "the version it gives itself, and the commit kept"
    );
    ui.press("Update");
    assert!(
        tasks.until(&ui, WAIT, |ui| {
            row_value(ui, "Version").as_deref() == Some("helper is up to date.")
        }),
        "nothing newer to fetch, said in its row"
    );
    turned_off_on_and_removed(&ui, &mut tasks);
    assert!(!sandbox.root().join("data/harlo/plugins/helper").exists());
}

/// The value of the shown sheet's first row called `name`, if one is.
fn row_value(ui: &Ui, name: &str) -> Option<String> {
    ui.window
        .global::<State>()
        .get_sheet_rows()
        .iter()
        .find(|row| row.name == name)
        .map(|row| row.value.to_string())
}

/// Turns the shown plugin "helper" off and on, from its State row as it
/// stands, and removes it, once Remove is pressed a second time.
fn turned_off_on_and_removed(ui: &Ui, tasks: &mut Tasks) {
    // A step is over once the page says so: the list can show its
    // outcome sooner, read by a reload the step before it started, and a
    // press while a step is under way does nothing.
    let stands = |ui: &Ui, wanted: PluginState| {
        !ui.app().sheets.plugins.busy && state(ui, "helper") == Some(wanted)
    };
    ui.press_on_page("Turn off");
    assert!(
        tasks.until(ui, WAIT, |ui| stands(ui, PluginState::Off)),
        "turned off"
    );
    // Said in the row it was pressed in, not above it.
    assert_eq!(
        row_value(ui, "In use").as_deref(),
        Some("Turned helper off.")
    );
    assert_eq!(row_value(ui, "State").as_deref(), Some("Turned off"));
    // Turning it on again is at hand on every tab, by how it stands.
    ui.press_on_page("Setup");
    assert!(ui.shows("What it needs and its tasks show here while it's on."));
    ui.press_on_page("Turn on");
    assert!(
        tasks.until(ui, WAIT, |ui| stands(ui, PluginState::Active)),
        "turned on again"
    );
    assert_eq!(row_value(ui, "State").as_deref(), Some("Turned helper on."));

    // Removing asks once, and can be called off.
    show_tab(ui, PluginTab::About);
    ui.press_on_page("Remove");
    assert!(ui.shows("Remove it from the server?"));
    ui.press_on_page("Keep it");
    assert!(!ui.shows("Remove it from the server?"));
    // Escape calls it off too, and leaves Settings open.
    ui.press_on_page("Remove");
    ui.key(slint::platform::Key::Escape);
    assert!(!ui.shows("Remove it from the server?"));
    assert!(ui.app().sheets.open.is_some(), "Settings stays open");
    ui.press_on_page("Remove");
    assert_eq!(state(ui, "helper"), Some(PluginState::Active));
    ui.press_on_page("Remove for good");
    assert!(
        tasks.until(ui, WAIT, |ui| ui.shows("Removed helper.")
            && ui.shows("None yet.")),
        "removed, the list shows again"
    );
}

#[test]
fn a_published_plugin_is_added_from_the_list_once_its_asked_for() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = repository(&sandbox);
    let ui = window(&sandbox);

    ui.press("Settings");
    ui.section("Plugins");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Published plugins")),
        "the list is offered, not fetched"
    );
    assert!(!ui.shows("Published on GitHub"));

    // The sandbox's server reaches no GitHub: asking says so, and can be
    // asked again.
    ui.press("Browse");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Couldn't reach GitHub")),
        "the failure shows, in words"
    );
    assert!(ui.shows("Check that the server's computer is online, then try again."));
    assert!(!ui.find("Try again: Couldn't reach GitHub").is_empty());
    // What the server said is folded away until asked for.
    assert!(!ui.shows("Hide: What went wrong"));
    ui.press("Show: What went wrong");
    assert!(ui.shows("Hide: What went wrong"));
    ui.press("Hide: What went wrong");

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

/// The switch of the official plugin called `title`, and whether it's on.
fn official_switch(ui: &Ui, title: &str) -> (i_slint_backend_testing::ElementHandle, bool) {
    let switch = ui
        .find(title)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .expect("its switch");
    let on = switch.accessible_checked() == Some(true);
    (switch, on)
}

#[test]
fn an_official_plugin_shows_off_and_is_turned_on_and_off_by_its_switch() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let repo = repository(&sandbox);
    let ui = window(&sandbox);

    ui.press("Settings");
    ui.section("Plugins");
    // The server lists its official plugins from the start, asking no one.
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Harlo Official Plugins")),
        "the official plugins show before anything is added: {:?} {:?}",
        ui.app().sheets.plugins.official,
        ui.app().sheets.plugins.list
    );
    assert!(ui.shows("ComfyUI"));
    assert!(!official_switch(&ui, "ComfyUI").1, "off until turned on");

    // The same list, with the scratch repository for an address.
    ui.send(Message::Plugins(PluginEvent::Official(Ok(vec![
        OfficialPlugin {
            name: "helper".to_owned(),
            title: "Helper".to_owned(),
            src: repo.to_string_lossy().into_owned(),
            description: Some("Helps with releases.".to_owned()),
        },
    ]))));
    assert!(ui.shows("Helper") && ui.shows("Helps with releases."));
    assert!(!official_switch(&ui, "Helper").1);
    official_switch(&ui, "Helper")
        .0
        .invoke_accessible_default_action();
    // Added, its page shows what it asks for, waiting for a yes.
    assert!(
        tasks.until(&ui, WAIT, |ui| state(ui, "helper")
            == Some(PluginState::Waiting)
            && ui.app().sheets.plugins.shown.as_deref() == Some("helper")),
        "turning it on adds it and opens its page"
    );
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Before you allow it")));
    ui.press("Allow");
    assert!(tasks.until(&ui, WAIT, |ui| state(ui, "helper")
        == Some(PluginState::Active)));

    // Back on the list, it's under its switch, which is on, and not among
    // the others.
    ui.press("Back to Plugins");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Harlo Official Plugins")));
    assert!(official_switch(&ui, "Helper").1);
    assert!(ui.shows("None yet."), "it's not listed twice");
    official_switch(&ui, "Helper")
        .0
        .invoke_accessible_default_action();
    // The switch shows it off at once, and nothing comes and goes under it
    // while the server turns it off.
    assert!(!official_switch(&ui, "Helper").1, "off at once");
    assert!(!ui.shows("Working…") && !ui.shows("Fetching it to the server…"));
    assert!(
        tasks.until(&ui, WAIT, |ui| state(ui, "helper")
            == Some(PluginState::Off)
            && !ui.app().sheets.plugins.busy),
        "turned off, it stays added"
    );
    assert!(!official_switch(&ui, "Helper").1);
    assert!(ui.app().sheets.plugins.shown.is_none(), "the list stays");
    assert!(!ui.shows("Turned helper off."), "the switch says it");
    // Flipped again and again, it follows each press and ends as pressed.
    for on in [true, false, true] {
        official_switch(&ui, "Helper")
            .0
            .invoke_accessible_default_action();
        assert_eq!(official_switch(&ui, "Helper").1, on);
        assert!(!ui.shows("Working…") && !ui.shows("Fetching it to the server…"));
        assert!(
            ui.shows("Add Plugin") && !ui.shows("Fetching… Plugin"),
            "the field's Add button stays as it is"
        );
        let want = if on {
            PluginState::Active
        } else {
            PluginState::Off
        };
        assert!(
            tasks.until(&ui, WAIT, |ui| state(ui, "helper") == Some(want)
                && !ui.app().sheets.plugins.busy)
        );
        assert_eq!(official_switch(&ui, "Helper").1, on);
    }
    // Pressed three times before the server answers the first: the switch
    // follows each press, and the last one is what the server ends with.
    for _ in 0..3 {
        official_switch(&ui, "Helper")
            .0
            .invoke_accessible_default_action();
    }
    assert!(!official_switch(&ui, "Helper").1, "off, as last pressed");
    assert!(
        tasks.until(&ui, WAIT, |ui| !ui.app().sheets.plugins.busy
            && ui.app().sheets.plugins.flip.is_none()),
        "both steps ended"
    );
    assert_eq!(state(&ui, "helper"), Some(PluginState::Off));
    assert!(!official_switch(&ui, "Helper").1);
}

/// A plugin that needs a program of its own, with a setup task that
/// installs it, a setting with options and one that's on or off.
fn studio(sandbox: &Sandbox) -> PathBuf {
    let repo = sandbox.root().join("repos/studio");
    std::fs::create_dir_all(&repo).expect("folders");
    std::fs::write(
        repo.join("plugin.json"),
        r#"{ "name": "studio", "title": "Studio",
             "settings": [
               { "key": "mode", "label": "Where", "type": "select", "default": "local",
                 "options": [{ "value": "local", "label": "This computer" }, { "value": "cloud", "label": "Cloud" }] },
               { "key": "fast", "label": "Fast previews", "type": "toggle" } ],
             "requires": [{ "name": "studio-mcp", "program": "${data}/bin/studio-mcp",
                            "task": "setup", "hint": "Set it up below." },
                          { "name": "Git", "program": "git", "version": ["--version"], "min": "1.0",
                            "hint": "Install Git." }],
             "tasks": [{ "name": "setup", "label": "Set up", "description": "Installs studio-mcp.",
                         "inputs": [{ "key": "gpu", "label": "Graphics", "type": "select", "default": "cpu",
                                      "options": [{ "value": "nvidia", "label": "NVIDIA" }, { "value": "cpu", "label": "None" }] }],
                         "steps": [["mkdir", "-p", "bin"],
                                   ["sh", "-c", "printf '#!/bin/sh\\n' > bin/studio-mcp && chmod +x bin/studio-mcp && echo installed for ${input.gpu}"]] },
                       { "name": "link", "label": "Link", "description": "Links a folder of yours.",
                         "inputs": [{ "key": "folder", "label": "Your folder", "type": "path" }],
                         "needs": ["studio-mcp"],
                         "steps": [["echo", "linked ${input.folder}"]] }] }"#,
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
    let mut events = tasks
        .block_on(sandbox.client().events())
        .expect("the server's events");
    let ui = window(&sandbox);
    ui.press("Settings");
    ui.section("Plugins");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("None yet.")));
    ui.fill(SOURCE, &repo.to_string_lossy());
    ui.press("Add Plugin");
    assert!(tasks.until(&ui, WAIT, |ui| state(ui, "studio")
        == Some(PluginState::Waiting)));
    // (By its title.)
    ui.press("Studio");
    // Before it's allowed, its setup doesn't show; its tasks are one ask.
    assert!(!ui.shows("What it needs"));
    ui.press("Setup");
    assert!(ui.shows("What it needs and its tasks show here once you allow it."));
    tasks_are_described(&ui);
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

    // What it needs: one missing, with the task that installs it, and one
    // installed, with its version.
    assert!(ui.shows("What it needs"));
    assert!(
        ui.shows("studio-mcp isn't installed."),
        "the button says where"
    );
    // Its task asks for a graphics card: the button takes the person there.
    assert!(ui.shows("Set up…: studio-mcp"), "the task that installs it");
    let revealed = ui.window.global::<State>().get_sheet_revealed();
    ui.press("Set up…: studio-mcp");
    ui.turn();
    assert_eq!(
        ui.window.global::<State>().get_sheet_revealed(),
        revealed + 1,
        "the page scrolls to the task"
    );
    assert!(!ui.find("Run: Set up").is_empty(), "the task in view");
    git_shows_its_version(&mut tasks, &ui, &mut events);

    // The task runs with what was picked, and its output shows.
    assert!(ui.shows("Tasks"));
    // A task waits for what it needs, without a button.
    let waits = "Needs studio-mcp first. Links a folder of yours.";
    ui.wheel("Tasks", -2);
    assert!(ui.shows(waits));
    assert!(ui.find("Run: Link").is_empty());
    ui.wheel(waits, 2);
    if ui.find("Graphics: NVIDIA").is_empty() {
        ui.scroll_page(-3);
    }
    ui.press("Graphics: NVIDIA");
    ui.press("Run: Set up");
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
    assert!(ui.shows("Run again: Set up"));
    assert!(
        !ui.shows("Set up…: studio-mcp"),
        "installed, it asks nothing"
    );
    let printed = ui
        .app()
        .sheets
        .plugins
        .plugin()
        .and_then(|p| p.runs.first().cloned())
        .map(|r| r.output.join("\n"))
        .unwrap_or_default();
    assert!(printed.contains("installed for nvidia"), "{printed}");
    output_folds(&ui);
    typed_inputs_are_asked_for(&ui, &mut tasks);
    settings_are_kept(&ui, &mut tasks);
}

/// Runs the shown plugin's task "Link", whose folder is typed in: first
/// without one, which it says under the task, then with one.
fn typed_inputs_are_asked_for(ui: &Ui, tasks: &mut Tasks) {
    assert!(ui.shows("Your folder"), "a field for what's typed in");
    let idle = |ui: &Ui| {
        ui.window
            .global::<State>()
            .get_sheet_rows()
            .iter()
            .any(|row| row.name == "Link" && row.idle)
    };
    assert!(idle(ui), "Run waits for the folder");
    ui.press("Run: Link");
    assert!(
        ui.app()
            .sheets
            .plugins
            .plugin()
            .is_some_and(|p| p.runs.iter().all(|r| r.task != "link"))
    );
    ui.fill("Your folder", "/srv/models");
    assert!(!idle(ui), "filled in, it can run");
    ui.press("Run: Link");
    let linked = |ui: &Ui| {
        ui.app().sheets.plugins.plugin().is_some_and(|p| {
            p.runs.iter().any(|r| {
                r.task == "link"
                    && r.status == "done"
                    && r.output.iter().any(|l| l == "linked /srv/models")
            })
        })
    };
    let mut found = false;
    for _ in 0..40 {
        ui.send(Message::Plugins(PluginEvent::Check));
        if tasks.until(ui, std::time::Duration::from_millis(250), linked) {
            found = true;
            break;
        }
    }
    assert!(found, "it ran with the folder typed");
    assert!(!ui.shows("Fill in Your folder first."));
}

/// Picks the shown plugin's choice setting and turns its switch on, and
/// waits for the server to keep them.
fn settings_are_kept(ui: &Ui, tasks: &mut Tasks) {
    let setting = |ui: &Ui, key: &str| {
        ui.app()
            .sheets
            .plugins
            .plugin()
            .and_then(|p| p.settings.iter().find(|s| s.key == key).cloned())
            .and_then(|s| s.value)
    };
    // (At the top of the setup, before what it needs.)
    for _ in 0..20 {
        if !ui.find("Where: Cloud").is_empty() {
            break;
        }
        ui.wheel("Tasks", 1);
    }
    ui.press("Where: Cloud");
    assert!(tasks.until(ui, WAIT, |ui| setting(ui, "mode").as_deref()
        == Some("cloud")));
    ui.find("Fast previews")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .expect("the switch")
        .invoke_accessible_default_action();
    assert!(tasks.until(ui, WAIT, |ui| setting(ui, "fast").as_deref()
        == Some("true")
        && !ui.app().sheets.plugins.busy));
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
    // F6 comes to it and goes on, though it has no text to type in.
    ui.f6_to(CONTENT);
    ui.key(Key::F6);
    assert_ne!(ui.part(), TABS, "round, not back to the tabs");
    ui.f6_to(CONTENT);
    ui.key(Key::Tab);
    assert_eq!(ui.keyboard_on(), "Play");
    // The arrow keys move it along, Home and End to its ends.
    let at = |ui: &Ui| screen(ui, card.video).position;
    ui.tab_to("Position");
    ui.key(Key::End);
    assert!(tasks.until(&ui, WAIT, |ui| at(ui) > 0.8), "{}", at(&ui));
    ui.key(Key::Home);
    assert!(tasks.until(&ui, WAIT, |ui| at(ui) < 0.1), "{}", at(&ui));
    ui.key(Key::RightArrow);
    assert!(tasks.until(&ui, WAIT, |ui| at(ui) > 0.8), "{}", at(&ui));
    ui.key(Key::Home);
    assert!(tasks.until(&ui, WAIT, |ui| at(ui) < 0.1), "{}", at(&ui));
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
        unattended: true,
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

/// The output of the shown plugin's finished task "Set up" is folded away
/// until it's asked for.
fn output_folds(ui: &Ui) {
    assert!(
        ui.find("What Set up printed").is_empty(),
        "a finished run's output is folded away"
    );
    ui.press("Show: What it printed");
    // (Rows show once they're scrolled into view.)
    ui.wheel("What it printed", -3);
    assert!(!ui.find("What Set up printed").is_empty());
    ui.press("Hide: What it printed");
}

/// The shown plugin "studio"'s permissions: its version checks, and a row
/// for each task that says what it does and, asked for, what it runs.
fn tasks_are_described(ui: &Ui) {
    show_tab(ui, PluginTab::Permissions);
    assert!(ui.shows("Run its tasks when you press their buttons"));
    assert!(ui.shows("Run these to see their versions"));
    assert!(ui.shows("git --version"));
    assert!(
        ui.shows("Installs studio-mcp.") && ui.shows("Links a folder of yours."),
        "what each task does, a row each"
    );
    ui.press("Show commands: Run its tasks when you press their buttons");
    assert!(
        ui.shows("mkdir -p bin\nsh -c printf '#!/bin/sh\\n' > bin/studio-mcp && chmod +x bin/studio-mcp && echo installed for cpu"),
        "and, asked for, what each runs, a step a line, with what's chosen"
    );
    assert!(ui.shows("echo linked ‹Your folder›"));
}
