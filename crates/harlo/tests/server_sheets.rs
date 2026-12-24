//! The stats and settings pages against a private `harlo-server` with
//! scratch `HOME`/`XDG_*` folders, never the shared service.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use std::sync::Arc;

use i_slint_backend_testing::AccessibleRole;

use harlo::app::{Load, Message};
use harlo::model::Picker;
use harlo_core::config::Experiment;
use harlo_core::server::{Connected, Update};
use server::{Sandbox, WAIT};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// The window connected to `sandbox`.
fn window(sandbox: &Sandbox) -> Ui {
    window_with(sandbox, demo::snapshot())
}

fn window_with(sandbox: &Sandbox, snapshot: harlo_core::workspace::Snapshot) -> Ui {
    let mut app = demo::new_app();
    let _ = app.update(Message::Tick(demo::now()));
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client: sandbox.client(),
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        unattended: true,
        snapshot,
    }))));
    app.new_folder = Some(sandbox.project_str());
    ui(app)
}

#[test]
fn settings_and_stats_load_from_the_server() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let ui = window(&sandbox);

    ui.press("Settings");
    ui.section("Providers");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Fake")),
        "the scripted model's provider"
    );
    assert!(ui.shows("Providers"));
    ui.section("MCP");
    assert!(ui.shows("Your servers"));
    ui.section("Skills");
    assert!(ui.shows("How to add skills"));

    ui.press("Stats");
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().sheets.stats,
            Load::Loaded(_)
        )),
        "the stats load"
    );
    assert!(ui.shows("No sessions in this time."));
    ui.press("All time");
    assert!(tasks.until(&ui, WAIT, |ui| matches!(
        ui.app().sheets.stats,
        Load::Loaded(_)
    )));
}

#[test]
fn the_model_for_new_sessions_is_set_in_harlos_config() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let folder = sandbox.root().join("config/harlo");
    let mut app = demo::new_app();
    // The sandbox's own config folder, never the real one.
    app.config_folder = Some(folder.clone());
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
    let ui = ui(app);

    ui.press("Settings");
    ui.section("General");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Fake Coder · fake")),
        "the server's default"
    );
    let mut events = tasks
        .block_on(sandbox.client().events())
        .expect("the server's events");
    ui.press("Change");
    assert_eq!(ui.app().picker, Some(Picker::DefaultModel));
    ui.fill("Filter models", "writer");
    assert!(ui.shows("Fake Writer"), "the models, over Settings");
    ui.press("Fake Writer");
    assert_eq!(ui.app().picker, None);

    // Harlo loads the models again and shows the new default; it hears
    // the server's events as the running app would meanwhile.
    let deadline = std::time::Instant::now() + WAIT;
    while !ui.shows("Fake Writer · fake") && std::time::Instant::now() < deadline {
        let next = tasks.block_on(async {
            tokio::time::timeout(std::time::Duration::from_millis(300), events.next()).await
        });
        if let Ok(Some(Ok(event))) = next {
            ui.send(Message::Server(Update::Event(event)));
        }
        let _ = tasks.until(&ui, std::time::Duration::from_millis(100), |ui| {
            ui.shows("Fake Writer · fake")
        });
    }
    assert!(ui.shows("Fake Writer · fake"), "the new default");
    assert_eq!(
        harlo_core::config::model(&folder).expect("read").as_deref(),
        Some("fake/fake-writer")
    );
    let text = std::fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("\"fake\""), "the rest of the config stays");
    assert_eq!(ui.app().sheets.model_error, None);
}

#[test]
fn another_servers_default_model_is_only_shown() {
    let ui = ui(demo::app());
    ui.press("Settings");
    ui.section("General");
    assert!(ui.shows("Model"));
    assert!(ui.find("Change").is_empty(), "nothing to change here");
}

/// The experimental features the server has on when the config says nothing.
const SERVER_DEFAULTS: [Experiment; 3] = [
    Experiment::Outline,
    Experiment::CachedInstructions,
    Experiment::RankedNotes,
];

#[test]
fn settings_experimental_turns_the_servers_features_on_and_off_in_harlos_config() {
    use harlo_core::config;

    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let folder = sandbox.root().join("config/harlo");
    let mut app = demo::new_app();
    // The sandbox's own config, never the real one.
    app.config_folder = Some(folder.clone());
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
    let ui = ui(app);
    let switch = |ui: &Ui, name: &str| {
        ui.find(name)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
            .expect("the switch")
    };

    ui.press("Settings");
    ui.section("Experimental");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Todo list")),
        "the features, once the config is read"
    );
    // The server's defaults: outlines, cached instructions and
    // agent-marked conventions.
    assert_eq!(
        ui.app().sheets.experiments.on,
        Load::Loaded(SERVER_DEFAULTS.to_vec())
    );
    for name in [
        "File outlines",
        "Session tools in scripts",
        "Cached instructions",
        "Recent sessions",
        "Recall",
        "Agent-marked conventions",
        "Progress notes",
    ] {
        assert!(ui.shows(name), "{name} has its switch");
    }
    assert!(!ui.app().todo_tool(), "no todo tool yet");

    switch(&ui, "Todo list").invoke_accessible_default_action();
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            &ui.app().sheets.experiments.on,
            Load::Loaded(on) if on.contains(&Experiment::Todo)
        )),
        "the todo list turned on"
    );
    let text = std::fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("\"todo\": true"), "{text}");
    assert!(text.contains("\"fake\""), "the rest of the config stays");
    // The server reads the change, and agents here get the tool.
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.app().todo_tool()),
        "the server offers the todo tool"
    );

    // One that is on by default is turned off by name.
    switch(&ui, "File outlines").invoke_accessible_default_action();
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            &ui.app().sheets.experiments.on,
            Load::Loaded(on) if !on.contains(&Experiment::Outline)
        )),
        "outlines turned off"
    );
    assert_eq!(
        config::experiments(&folder).expect("read"),
        [
            Experiment::Todo,
            Experiment::CachedInstructions,
            Experiment::RankedNotes
        ]
    );

    // Back to the defaults, the settings go.
    switch(&ui, "Todo list").invoke_accessible_default_action();
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            &ui.app().sheets.experiments.on,
            Load::Loaded(on) if !on.contains(&Experiment::Todo)
        )),
        "the todo list turned off"
    );
    switch(&ui, "File outlines").invoke_accessible_default_action();
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            &ui.app().sheets.experiments.on,
            Load::Loaded(on) if on.contains(&Experiment::Outline)
        )),
        "outlines back on"
    );
    let text = std::fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(!text.contains("experimental"), "{text}");
    assert!(
        tasks.until(&ui, WAIT, |ui| !ui.app().todo_tool()),
        "the todo tool is gone again"
    );
}

#[test]
fn settings_git_reads_scratch_git_and_turns_snapshots_off_in_harlos_config() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let folder = sandbox.root().join("config/harlo");
    let gitconfig = sandbox.root().join("home/.gitconfig");
    std::fs::write(&gitconfig, "[user]\n\tname = Scratch Person\n").expect("a git config");
    let mut app = demo::new_app();
    // The sandbox's own configs, never the real ones.
    app.config_folder = Some(folder.clone());
    app.git_config = harlo_core::git::Global::new()
        .env("GIT_CONFIG_GLOBAL", gitconfig.to_string_lossy())
        .env("GIT_CONFIG_NOSYSTEM", "1");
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
    let ui = ui(app);

    ui.press("Settings");
    ui.section("Git");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Keep snapshots")
            && matches!(&ui.app().sheets.git, Load::Loaded(git) if git.name == "Scratch Person")),
        "git's name and the server's snapshots"
    );
    assert!(
        ui.shows("The server's default"),
        "no commit-message model yet"
    );
    assert!(matches!(
        ui.app().sheets.git_settings.snapshots,
        Load::Loaded(true)
    ));

    ui.find("Keep snapshots")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .expect("the switch")
        .invoke_accessible_default_action();
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().sheets.git_settings.snapshots,
            Load::Loaded(false)
        )),
        "turned off"
    );
    assert!(!harlo_core::config::snapshots(&folder).expect("read"));
    let text = std::fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("\"fake\""), "the rest of the config stays");

    // The commit-message model is Harlo's own.
    assert!(
        tasks.until(&ui, WAIT, |ui| !ui.app().models.is_empty()),
        "the models"
    );
    ui.press("Change");
    assert_eq!(ui.app().picker, Some(Picker::CommitModel));
    ui.fill("Filter models", "writer");
    ui.press("Fake Writer");
    assert_eq!(ui.app().picker, None);
    assert_eq!(
        ui.app().preferences.commit_model.as_deref(),
        Some("fake/fake-writer")
    );
    assert!(ui.shows("Fake Writer · fake"));
    ui.press("Use the default");
    assert_eq!(ui.app().preferences.commit_model, None);
}

fn flip_memory(ui: &Ui, label: &str) {
    ui.find(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .unwrap_or_else(|| panic!("missing memory checkbox: {label}"))
        .invoke_accessible_default_action();
}

fn memory_text(ui: &Ui, label: &str) -> String {
    ui.find(label)
        .into_iter()
        .find_map(|e| e.accessible_value())
        .unwrap_or_else(|| panic!("missing memory field: {label}"))
        .to_string()
}

fn memory_ready(ui: &Ui, path: &str) -> bool {
    matches!(&ui.app().sheets.memory.file, Load::Loaded(file) if file.path == path)
}

#[test]
fn memory_without_a_project_only_offers_the_server_switch() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let ui = window_with(&sandbox, harlo_core::workspace::Snapshot::default());
    ui.press("Settings");
    ui.section("Memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Allow memory on this server")));
    assert!(!ui.shows("Use memory in this project"));
    assert!(ui.shows("Open a project to change its memory setting or add project notes."));
}

#[test]
fn project_memory_follows_the_settings_page_not_the_open_chat() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let elsewhere = sandbox.root().join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("second project");
    let first = tasks
        .block_on(client.create_session(&sandbox.project_str()))
        .expect("first session");
    let other = tasks
        .block_on(client.create_session(elsewhere.to_str().expect("folder")))
        .expect("second session");
    let ui = window_with(
        &sandbox,
        harlo_core::workspace::Snapshot {
            projects: tasks.block_on(client.projects()).expect("projects"),
            sessions: vec![first.clone(), other.clone()],
            ..Default::default()
        },
    );
    let loaded = |on| {
        move |ui: &Ui| {
            matches!(
                ui.app().sheets.projects.memory,
                Load::Loaded(settings) if settings.project_enabled == on
            )
        }
    };
    ui.send(Message::OpenSession(first.id));
    ui.open("Memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Add memory")));
    ui.press("Add memory");
    ui.fill("Note", "A draft for the first project");
    ui.press("Settings for elsewhere");
    assert!(tasks.until(&ui, WAIT, loaded(true)));
    flip_memory(&ui, "Use memory in this project");
    assert!(tasks.until(&ui, WAIT, loaded(false)));
    let settings = tasks
        .block_on(client.memory_settings(&first.project_id))
        .expect("first settings");
    assert!(!settings.enabled && settings.project_enabled);
    assert!(
        !tasks
            .block_on(client.memory_settings(&other.project_id))
            .expect("second settings")
            .project_enabled
    );
    ui.press("Close");
    assert_eq!(memory_text(&ui, "Note"), "A draft for the first project");
    ui.press("Settings");
    assert!(tasks.until(&ui, WAIT, loaded(false)));
    ui.fill("Search settings", "memory");
    assert!(ui.shows("Manage memory"));
    assert!(!ui.shows("Use memory in this project"));
    ui.fill("Search settings", "");
    // Navigate before the previous project's read finishes.
    ui.press("Back to Projects");
    ui.press("project");
    assert!(tasks.until(&ui, WAIT, loaded(true)));
    flip_memory(&ui, "Use memory in this project");
    assert!(tasks.until(&ui, WAIT, loaded(false)));
    ui.press("Close");
    assert_eq!(memory_text(&ui, "Note"), "A draft for the first project");
    assert!(matches!(&ui.app().sheets.memory.file, Load::Loaded(file) if !file.project_enabled));
    ui.press("Cancel");
    ui.press("Manage memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Allow memory on this server")));
    flip_memory(&ui, "Allow memory on this server");
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(&ui.app().sheets.memory.file,
        Load::Loaded(file) if file.enabled && !file.project_enabled))
    );
    flip_memory(&ui, "Use memory in this project");
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(&ui.app().sheets.memory.file,
        Load::Loaded(file) if file.project_enabled))
    );
    ui.section("Projects");
    assert!(tasks.until(&ui, WAIT, loaded(true)));
    assert!(matches!(ui.app().sheets.projects.memory, Load::Loaded(settings) if settings.enabled));
}

#[test]
fn settings_memory_switches_scopes_and_edits_standing_notes() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let session = tasks
        .block_on(client.create_session(&sandbox.project_str()))
        .expect("session");
    let project = session.project_id.clone();
    let ui = window_with(
        &sandbox,
        harlo_core::workspace::Snapshot {
            projects: tasks.block_on(client.projects()).expect("projects"),
            sessions: vec![session],
            ..Default::default()
        },
    );
    ui.press("Settings");
    ui.section("Memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Agent: main")));
    flip_memory(&ui, "Allow memory on this server");
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(&ui.app().sheets.memory.file,
        Load::Loaded(file) if file.enabled))
    );
    flip_memory(&ui, "Use memory in this project");
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(&ui.app().sheets.memory.file,
        Load::Loaded(file) if !file.project_enabled))
    );

    // Managing the files doesn't require turning memory back on.
    ui.press("Add note");
    ui.fill("Section", "Build");
    ui.press("Project");
    flip_memory(&ui, "A standing convention");
    let draft = "a".repeat(1_001);
    ui.fill("Note", &draft);
    ui.press("Save note");
    assert!(tasks.until(&ui, WAIT, |ui| ui.app().sheets.memory.error.is_some()));
    assert_eq!(memory_text(&ui, "Note"), draft);
    assert_eq!(memory_text(&ui, "Section"), "Build");
    ui.fill("Note", "Run tests first.");
    ui.press("Save note");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Project (1)")));
    let read = || client.memory_workspace("main", "MEMORY.md", Some(&project));
    let saved = tasks.block_on(read()).expect("saved");
    assert!(saved.enabled && !saved.project_enabled);
    let entry = &saved.entries[0];
    assert!(entry.note.standing);
    assert_eq!(entry.section, "Build");
    assert_eq!(entry.project, Some(project.clone()));
    ui.press("Global (0)");
    assert!(!ui.shows("Run tests first."));
    ui.press("Project (1)");
    ui.press_on_page("Edit: Run tests first.");
    assert_eq!(memory_text(&ui, "Note"), "Run tests first.");
    ui.press("Global");
    flip_memory(&ui, "A standing convention");
    ui.fill("Note", "Run tests after each edit.");
    ui.press("Save note");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Global (1)")));
    let changed = tasks.block_on(read()).expect("edited");
    assert_eq!(changed.entries.len(), 1);
    let changed = &changed.entries[0];
    assert_eq!(changed.note.id, entry.note.id);
    assert_eq!(changed.note.text, "Run tests after each edit.");
    assert!(!changed.note.standing);
    assert_eq!(changed.project, None);
}

#[test]
fn settings_memory_searches_sections_and_restores_only_the_version_it_deleted() {
    use harlo_core::server::MemoryChange;

    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let ui = window(&sandbox);
    ui.press("Settings");
    ui.section("Memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Edit Markdown")));
    ui.press("USER.md");
    assert!(tasks.until(&ui, WAIT, |ui| memory_ready(ui, "USER.md")));
    ui.press("Edit Markdown");
    let contents =
        "## Format\n- Show examples.\n- Keep headings short.\n\n## Language\n- Use English.\n";
    ui.fill("Markdown", contents);
    ui.press("Save Markdown");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("All (3)")));
    ui.fill("Search memory", "fOrMaT");
    assert!(!ui.shows("Use English."));
    ui.press("Select all");
    assert!(ui.shows("2 selected in this file"));
    ui.press("Delete selected");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("All (1)")));
    ui.press("Undo");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("All (3)")));
    assert!(!ui.shows("Undo"));
    let read = || client.memory_workspace("main", "USER.md", None);
    assert_eq!(tasks.block_on(read()).expect("restored").raw, contents);
    ui.press("Clear search");
    ui.fill("Search memory", "examples");
    ui.press("Select all");
    ui.press("Delete selected");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("All (2)")));
    let before = tasks.block_on(read()).expect("two notes");
    let external = "A different editor was here.";
    tasks
        .block_on(client.change_memory(
            "main",
            "USER.md",
            None,
            &before.raw,
            &MemoryChange::Write {
                content: external.into(),
            },
        ))
        .expect("external edit");
    ui.press("Undo");
    assert!(tasks.until(&ui, WAIT, |ui| ui.app().sheets.memory.error.is_some()));
    ui.press("Edit Markdown");
    let draft = "## Keep\n- My unsaved draft.";
    ui.fill("Markdown", draft);
    ui.press("Save Markdown");
    assert!(tasks.until(&ui, WAIT, |ui| ui.app().sheets.memory.error.is_some()));
    assert_eq!(memory_text(&ui, "Markdown"), draft);
    assert_eq!(tasks.block_on(read()).expect("unchanged").raw, external);
    ui.press("Cancel");
    ui.press("Refresh");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows(external)));
}

#[test]
fn settings_memory_changes_agents_and_opens_daily_journals() {
    use harlo_core::server::MemoryChange;

    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let day = "memory/2024-04-08.md";
    tasks
        .block_on(client.change_memory(
            "writer",
            day,
            None,
            "",
            &MemoryChange::Write {
                content: "- Solar eclipse".into(),
            },
        ))
        .expect("writer's journal");
    let ui = window(&sandbox);
    ui.press("Settings");
    ui.section("Memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Agent: main")));
    ui.press("Agent: main");
    ui.press("writer");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Agent: writer")));
    ui.press("Journal");
    ui.press(day);
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Solar eclipse")));
    ui.press("Today");
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(&ui.app().sheets.memory.file,
        Load::Loaded(file) if file.path.starts_with("memory/") && file.path != day))
    );
    ui.press("Add note");
    ui.fill("Note", "Do not save");
    ui.press("Cancel");
    ui.press("Add note");
    assert_eq!(memory_text(&ui, "Note"), "");
    ui.press("Cancel");
    ui.press("Agent: writer");
    ui.press("main");
    assert!(tasks.until(&ui, WAIT, |ui| memory_ready(ui, "MEMORY.md")));
    ui.press("Journal");
    assert!(!ui.shows(day));
}

#[test]
fn memory_panel_follows_the_project_and_links_to_the_full_manager() {
    use harlo::app::Panel;
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let elsewhere = sandbox.root().join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("second project");
    let first = tasks
        .block_on(client.create_session(&sandbox.project_str()))
        .expect("first session");
    let other = tasks
        .block_on(client.create_session(elsewhere.to_str().expect("folder")))
        .expect("second session");
    tasks.block_on(client.set_notes_on(true)).expect("enable");
    for (project, text) in [
        (None, "Use metric units."),
        (Some(first.project_id.as_str()), "Use SQLite."),
        (Some(other.project_id.as_str()), "Use Postgres."),
    ] {
        tasks
            .block_on(client.add_note(project, text))
            .expect("save");
    }
    let ui = window_with(
        &sandbox,
        harlo_core::workspace::Snapshot {
            projects: tasks.block_on(client.projects()).expect("projects"),
            sessions: vec![first.clone(), other.clone()],
            ..Default::default()
        },
    );
    ui.send(Message::OpenSession(first.id));
    ui.open("Memory");
    assert_eq!(ui.app().panel, Some(Panel::Memory));
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Use SQLite.")));
    assert!(ui.shows("Use metric units.") && !ui.shows("Use Postgres."));
    ui.fill("Search memory", "SQLite");
    assert!(!ui.shows("Use metric units."));
    ui.press("Clear search");
    ui.press("Edit: Use SQLite.");
    ui.fill("Note", "Use SQLite locally.");
    ui.press("Save note");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Use SQLite locally.")));
    ui.press("Undo memory change");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Use SQLite.")));
    ui.send(Message::OpenSession(other.id));
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Use Postgres.")));
    assert!(!ui.shows("Use SQLite."));
    ui.press("Manage memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Use SQLite.")
        && ui.shows("Edit Markdown")));
    ui.press("Close");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Manage memory")));
    assert!(!ui.shows("Use SQLite."));
    ui.press("Memory");
    assert_eq!(ui.app().panel, None);
}

#[test]
fn memory_panel_follows_another_agent_even_during_a_save() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let main = tasks
        .block_on(client.create_session(&sandbox.project_str()))
        .expect("main session");
    let plan = tasks
        .block_on(client.create_session(&sandbox.project_str()))
        .expect("second session");
    tasks
        .block_on(client.set_agent(&plan.id, "plan"))
        .expect("plan agent");
    let ui = window_with(
        &sandbox,
        harlo_core::workspace::Snapshot {
            projects: tasks.block_on(client.projects()).expect("projects"),
            sessions: tasks.block_on(client.sessions(None)).expect("sessions"),
            ..Default::default()
        },
    );
    ui.send(Message::OpenSession(main.id));
    ui.open("Memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Agent: main")));
    ui.press("Add memory");
    ui.fill("Note", "Only for main.");
    ui.press("Save note");
    // Switch before the task driver can deliver the save result.
    ui.send(Message::OpenSession(plan.id));
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Agent: plan")));
    assert!(!ui.shows("Only for main."));
}

#[test]
fn memory_review_requires_confirmation_and_can_restore_the_original_file() {
    use harlo_core::server::MemoryChange;
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let before = "## Storage\n- Use SQLite for storage.\n- Use SQLite for data storage.\n## Travel\n- A fast car\n";
    tasks
        .block_on(client.change_memory(
            "main",
            "MEMORY.md",
            None,
            "",
            &MemoryChange::Write {
                content: before.into(),
            },
        ))
        .expect("seed file");
    let read = || client.memory_workspace("main", "MEMORY.md", None);
    let ui = window(&sandbox);
    ui.open("Memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("A fast car")));
    ui.fill("Search memory", "automobile");
    assert!(!ui.shows("A fast car"));
    ui.press("Include related");
    assert!(ui.shows("A fast car"));
    ui.press("Manage memory");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("All (3)")));
    flip_memory(&ui, "Select: Use SQLite for storage.");
    ui.press("Find similar");
    assert!(memory_text(&ui, "Note").contains("Use SQLite for data storage."));
    ui.press("Cancel");
    assert_eq!(tasks.block_on(read()).expect("unchanged").raw, before);
    flip_memory(&ui, "Select: Use SQLite for storage.");
    flip_memory(&ui, "Select: Use SQLite for data storage.");
    ui.press("Merge selected");
    ui.fill("Note", "Use SQLite locally.");
    ui.press("Merge notes");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("All (2)")));
    assert!(ui.shows("A fast car") && ui.shows("Use SQLite locally."));
    ui.press("Undo");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("All (3)")));
    assert_eq!(tasks.block_on(read()).expect("restored").raw, before);
}
