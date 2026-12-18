//! Settings → Schedules against a private `harlo-server` with scratch
//! `HOME`/`XDG_*` folders: allowing them in the sandbox's the server config,
//! making one, pausing, resuming and deleting it, and a time the server
//! can't read. Never the shared service or the real config.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use std::sync::Arc;

use i_slint_backend_testing::AccessibleRole;

use slint::ComponentHandle as _;
use slint::platform::{Key, WindowEvent};

use harlo::app::{Load, Message, SchedulePage};
use harlo::model::Picker;
use harlo_core::server::{AutomationStatus, Connected, Update};
use server::{Sandbox, WAIT};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// Settings → Schedules, connected to `sandbox` and writing its config.
fn schedules(sandbox: &Sandbox, tasks: &mut Tasks) -> Ui {
    let mut app = demo::new_app();
    app.config_folder = Some(sandbox.root().join("config/harlo"));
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
    ui.section("Schedules");
    assert!(
        tasks.until(&ui, WAIT, |ui| {
            let page = &ui.app().sheets.schedules;
            matches!(page.list, Load::Loaded(_)) && matches!(page.allowed, Load::Loaded(_))
        }),
        "the list and the switch"
    );
    ui
}

/// Presses and lets go of Escape in the window.
fn escape(ui: &Ui) {
    let text = slint::SharedString::from(Key::Escape);
    let window = ui.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

/// Fills a new schedule's form and creates it.
fn create(ui: &Ui, name: &str, when: &str, time: &str) {
    ui.press("New schedule");
    ui.fill("Name", name);
    ui.press(&format!("Runs: {when}"));
    ui.fill("Time", time);
    ui.scroll_page(-12);
    ui.fill("Prompt", "Check the build.");
    ui.press("Create schedule");
}

fn status(ui: &Ui) -> Option<AutomationStatus> {
    let page = &ui.app().sheets.schedules;
    let SchedulePage::Shown(id) = &page.page else {
        return None;
    };
    page.get(id).map(|a| a.status)
}

#[test]
fn a_schedule_is_allowed_made_paused_resumed_and_deleted() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let ui = schedules(&sandbox, &mut tasks);
    // The server runs automations unless its config says otherwise.
    assert_eq!(ui.app().sheets.schedules.allowed, Load::Loaded(true));
    let switch = || {
        ui.find("Allow schedules")
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
            .expect("the switch")
            .invoke_accessible_default_action();
    };
    let folder = sandbox.root().join("config/harlo");
    switch();
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.app().sheets.schedules.allowed
            == Load::Loaded(false)),
        "turned off"
    );
    assert!(!harlo_core::config::automations(&folder).expect("read"));
    assert!(tasks.until(&ui, WAIT, |ui| {
        ui.shows("No schedules yet. Turn on Allow schedules to add one.")
    }));
    assert!(ui.find("New schedule").is_empty(), "not allowed now");

    switch();
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.app().sheets.schedules.allowed
            == Load::Loaded(true)),
        "allowed"
    );
    assert!(harlo_core::config::automations(&folder).expect("read"));

    create(&ui, "Morning check", "Every", "30 minutes");
    assert_eq!(ui.app().sheets.schedules.draft.prompt, "Check the build.");
    assert!(
        tasks.until(&ui, WAIT, |ui| status(ui) == Some(AutomationStatus::Active)),
        "created: {:?}",
        ui.app().sheets.schedules.error
    );
    assert!(ui.shows("Every 30 minutes"));
    assert!(ui.shows("Check the build."));
    // Its prompt goes to a new session named after it, which waits in the
    // archive until the first run.
    assert!(ui.shows("Morning check, from its first run"));
    let sessions = tasks
        .block_on(sandbox.client().sessions(None))
        .expect("the sessions");
    assert!(
        sessions
            .iter()
            .any(|s| s.title.as_deref() == Some("Morning check") && s.archived.is_some()),
        "{sessions:?}"
    );

    // Escape closes a menu over Settings, not Settings.
    ui.press("Back to Schedules");
    ui.press("New schedule");
    ui.press("Change");
    assert_eq!(ui.app().picker, Some(Picker::ScheduleFolder));
    escape(&ui);
    assert_eq!(ui.app().picker, None);
    // Choosing from a menu closes it.
    ui.press("Change");
    let first = harlo::model::items(&ui.app(), Picker::ScheduleFolder)
        .first()
        .map(|item| item.label.clone())
        .expect("a project");
    ui.press(&first);
    assert_eq!(ui.app().picker, None);
    assert!(ui.app().sheets.open.is_some(), "Settings stays open");
    ui.press("Cancel");
    ui.press("Morning check");

    ui.press_on_page("Pause");
    assert!(tasks.until(&ui, WAIT, |ui| status(ui) == Some(AutomationStatus::Paused)));
    ui.scroll_page(40);
    assert!(ui.shows("Paused"));
    ui.press_on_page("Resume");
    assert!(tasks.until(&ui, WAIT, |ui| status(ui) == Some(AutomationStatus::Active)));

    ui.press("Back to Schedules");
    assert!(ui.shows("Morning check"), "in the list");
    ui.press("Morning check");
    ui.scroll_page(-10);
    ui.press("Delete");
    assert!(ui.shows("Delete it for good?"));
    ui.press("Delete for good");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("No schedules yet.")),
        "deleted"
    );
    assert_eq!(
        tasks
            .block_on(sandbox.client().automations())
            .expect("the list"),
        [] as [harlo_client::Automation; 0]
    );
}

#[test]
fn a_time_the_server_cant_read_says_why_and_leaves_no_session() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    harlo_core::config::set_automations(&sandbox.root().join("config/harlo"), true)
        .expect("allowed");
    let ui = schedules(&sandbox, &mut tasks);
    assert_eq!(ui.app().sheets.schedules.allowed, Load::Loaded(true));
    // Nothing filled in yet: the form says what's missing.
    ui.press("New schedule");
    ui.press_on_page("Create schedule");
    assert!(ui.shows("Give it a name."));

    ui.scroll_page(40);
    ui.fill("Name", "Bad one");
    ui.fill("Time", "tomorrow-ish");
    ui.scroll_page(-12);
    ui.fill("Prompt", "Check the build.");
    ui.press("Create schedule");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows(
            "Invalid time \"tomorrow-ish\": say \"in 10 minutes\", \"17:30\", \"tomorrow 9am\" or \
             2026-10-27 09:00."
        )),
        "the server's reason: {:?}",
        ui.app().sheets.schedules.error
    );
    let sessions = tasks
        .block_on(sandbox.client().root_sessions())
        .expect("the sessions");
    assert!(
        !sessions
            .iter()
            .any(|s| s.title.as_deref() == Some("Bad one")),
        "the session made for it is archived: {sessions:?}"
    );
}

/// A schedule that runs once can take a one-click time or an everyday one,
/// and the form shows when the server would run it.
#[test]
fn a_once_schedule_takes_a_one_click_or_everyday_time() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    harlo_core::config::set_automations(&sandbox.root().join("config/harlo"), true)
        .expect("allowed");
    let ui = schedules(&sandbox, &mut tasks);
    ui.press("New schedule");
    ui.fill("Name", "Everyday time");
    assert!(ui.shows("Check the server's next run"));
    let next = |ui: &Ui| match &ui.app().sheets.schedules.timing {
        Load::Loaded(timing) => Some(timing.next_due_at),
        _ => None,
    };

    ui.press("Tomorrow 09:00");
    assert_eq!(ui.app().sheets.schedules.draft.time, "tomorrow 09:00");
    assert!(
        tasks.until(&ui, WAIT, |ui| next(ui).is_some()),
        "{:?}",
        ui.app().sheets.schedules.timing
    );
    let tomorrow = next(&ui).expect("a time");
    let now = now_ms();
    assert!(
        tomorrow > now && tomorrow <= now + 48 * 3_600_000,
        "{tomorrow} from {now}"
    );

    ui.press("In 10 minutes");
    assert!(tasks.until(&ui, WAIT, |ui| next(ui).is_some_and(|at| at < tomorrow)));
    let soon = next(&ui).expect("a time") - now_ms();
    assert!((9 * 60_000..=10 * 60_000).contains(&soon), "{soon}");

    // A time of its own picks no choice; Check timing reads it.
    ui.fill("Time", "17:30");
    ui.press("Check timing");
    assert!(tasks.until(&ui, WAIT, |ui| next(ui).is_some_and(|at| at != tomorrow)));
    ui.scroll_page(-12);
    ui.fill("Prompt", "Check the build.");
    ui.press("Create schedule");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("Everyday time")
            && ui.app().sheets.schedules.error.is_none()
            && !ui.shows("Create schedule")),
        "made: {:?}",
        ui.app().sheets.schedules.error
    );
    // Its session waits, out of the sidebar, for the run at 17:30.
    assert!(ui.shows("Everyday time, from its first run"));
    let sessions = tasks
        .block_on(sandbox.client().root_sessions())
        .expect("the sessions");
    assert!(
        !sessions
            .iter()
            .any(|s| s.title.as_deref() == Some("Everyday time")),
        "{sessions:?}"
    );
}

/// Unix milliseconds now.
fn now_ms() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970");
    i64::try_from(since.as_millis()).expect("in range")
}

#[test]
fn a_shell_command_runs_on_time_in_a_session_that_allows_just_it() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let ui = schedules(&sandbox, &mut tasks);
    ui.press("New schedule");
    ui.fill("Name", "Where am I");
    ui.fill("Time", "in 2 seconds");
    ui.scroll_page(-12);
    ui.press("Does: A shell command");
    // No session to choose: it gets one of its own.
    assert!(ui.find("Goes to").is_empty());
    assert!(ui.shows(
        "Runs in the project's folder with no model, in a session of its own that allows \
         exactly this command. Its output shows on the schedule's page."
    ));
    ui.press("Create schedule");
    assert!(ui.shows("Write the command it runs."));
    ui.fill("Command", "pwd");
    ui.press("Create schedule");
    assert!(
        tasks.until(&ui, WAIT, |ui| status(ui).is_some()),
        "created: {:?}",
        ui.app().sheets.schedules.error
    );
    assert!(ui.shows("A shell command, with no model"));
    assert!(ui.shows("Where am I"), "its session, named after it");

    // The session allows exactly that command.
    let client = sandbox.client();
    let sessions = tasks
        .block_on(client.root_sessions())
        .expect("the sessions");
    let session = sessions
        .iter()
        .find(|s| s.title.as_deref() == Some("Where am I"))
        .expect("its session");
    let ran = tasks.block_on(async {
        for _ in 0..100 {
            let list = client.automations().await.expect("the list");
            if let Some(done) = list
                .into_iter()
                .find(|a| a.status == AutomationStatus::Done)
            {
                return done;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        panic!("it never ran")
    });
    assert_eq!(ran.session_id.as_deref(), Some(session.id.as_str()));
    ui.send(Message::Sheet(harlo::app::SheetEvent::Schedule(
        harlo::app::ScheduleEvent::Refresh,
    )));
    assert!(
        tasks.until(&ui, WAIT, |ui| status(ui) == Some(AutomationStatus::Done)),
        "reloaded"
    );
    assert!(
        ui.shows(&format!("{}/project", sandbox.root().display())),
        "its output"
    );

    // Its session opens from its page, closing Settings, once the
    // sidebar has it as the server announced it.
    ui.send(Message::Server(Update::Event(
        harlo_core::workspace::Event {
            id: "evt_new".into(),
            seq: None,
            time: 1.0,
            kind: harlo_core::workspace::EventKind::SessionCreated {
                session_id: session.id.clone(),
            },
        },
    )));
    assert!(
        tasks.until(&ui, WAIT, |ui| ui
            .app()
            .projects
            .iter()
            .flat_map(|p| &p.sessions)
            .any(|s| s.id == session.id)),
        "in the sidebar"
    );
    ui.press("Open");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.app().active.as_deref()
            == Some(session.id.as_str())),
        "opened"
    );
    assert!(ui.app().sheets.open.is_none());
}

#[test]
fn a_recipe_can_be_reviewed_and_edited_without_enabling_it() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let ui = schedules(&sandbox, &mut tasks);
    for name in [
        "Daily repository brief",
        "Weekly changelog draft",
        "Project health report",
    ] {
        ui.press(name);
        assert_eq!(ui.app().sheets.schedules.draft.name, name);
        let prompt = ui.app().sheets.schedules.draft.prompt.clone();
        assert!(!prompt.contains("  "), "{prompt:?}");
        assert_eq!(
            ui.app().sheets.schedules.draft.folder,
            Some(sandbox.project_str())
        );
        assert!(tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().sheets.schedules.timing,
            Load::Loaded(_)
        )));
        assert!(ui.shows("Next run if enabled now"));
        ui.scroll_page(-10);
        assert!(ui.shows("Choose agent"));
        assert!(ui.shows("Choose model"));
        ui.fill(
            "Prompt",
            "Summarize the last five commits, without editing files.",
        );
        ui.scroll_page(10);
        ui.fill("Time", "0 11 * * 5");
        ui.fill("Time zone", "Mars/Olympus");
        assert!(
            ui.shows("Not a time zone"),
            "an unknown zone is said at once"
        );
        ui.fill("Time zone", "America/Toronto");
        assert!(!ui.shows("Not a time zone"));
        assert_eq!(ui.app().sheets.schedules.timing, Load::Idle);
        ui.press("Check timing");
        assert!(tasks.until(&ui, WAIT, |ui| matches!(
            &ui.app().sheets.schedules.timing, Load::Loaded(t) if t.time_zone == "America/Toronto"
        )));
        ui.press("Cancel");
    }
    let client = sandbox.client();
    assert_eq!(
        tasks.block_on(client.automations()).expect("schedules"),
        [] as [harlo_client::Automation; 0]
    );
    assert_eq!(
        tasks.block_on(client.root_sessions()).expect("sessions"),
        [] as [harlo_core::workspace::Session; 0]
    );
}

#[test]
fn history_and_notification_open_their_exact_transcript_prompts() {
    use harlo_core::server::AutomationTrigger::At;
    use harlo_core::server::{Location, NewAction, NewAutomation, ScheduledRunStatus};

    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let (session, old, new) = tasks.block_on(async {
        let session = client
            .create_session(&sandbox.project_str())
            .await
            .expect("session");
        let schedule = |name: &str, time: &str| NewAutomation {
            name: name.to_owned(),
            session_id: Some(session.id.clone()),
            directory: None,
            trigger: At(time.to_owned()),
            action: NewAction::Prompt("say Exactly the same.".to_owned()),
        };
        let old = client
            .create_automation(&schedule("Older run", "in 1 second"))
            .await
            .expect("old schedule");
        let new = client
            .create_automation(&schedule("Newer run", "in 3 seconds"))
            .await
            .expect("new schedule");
        let completion = async |id: &str| {
            loop {
                let runs = client.scheduled_runs(id).await.expect("runs");
                if let Some(run) = runs
                    .into_iter()
                    .find(|r| r.status == ScheduledRunStatus::Succeeded)
                {
                    return run;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        };
        let (old, new) = tokio::time::timeout(WAIT, async {
            (completion(&old.id).await, completion(&new.id).await)
        })
        .await
        .expect("the two turns complete");
        (session, old, new)
    });
    let ui = schedules(&sandbox, &mut tasks);
    ui.press("Older run");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Open run")));
    ui.press("Open run");
    let old_prompt = old.message_id.expect("older prompt");
    let new_prompt = new.message_id.expect("newer prompt");
    assert_ne!(old_prompt, new_prompt);
    let request = || {
        ui.window
            .global::<harlo::ui::Requests>()
            .get_prompt()
            .to_string()
    };
    assert!(tasks.until(&ui, WAIT, |_| request() == old_prompt));
    assert_eq!(ui.app().active.as_deref(), Some(session.id.as_str()));
    assert!(ui.app().sheets.open.is_none());

    ui.send(Message::ScheduledNoticeOpened(
        Location::Local,
        session.id.clone(),
        new_prompt.clone(),
    ));
    assert!(tasks.until(&ui, WAIT, |_| request() == new_prompt));
    ui.send(Message::ScheduledNoticeOpened(
        Location::Local,
        session.id,
        "msg_missing".to_owned(),
    ));
    assert!(tasks.until(&ui, WAIT, |ui| ui.app().send_error.as_deref()
        == Some("That scheduled run is no longer in the transcript.")));
    assert_eq!(
        request(),
        new_prompt,
        "a missing run must not move the transcript"
    );
}
