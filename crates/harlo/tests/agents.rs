//! Settings → Agents against a private `harlo-server` with scratch
//! `HOME`/`XDG_*` folders: the project's agents, and an approval saved with
//! "Allow always" listed with its project and removed, and the sandbox for
//! agents' commands turned off in the scratch config, as what it sets for
//! every session is. Never the shared service.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use std::path::PathBuf;
use std::sync::Arc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};

use harlo::app::desktop_agents::DesktopEvent;
use harlo::app::{Field, Load, Message, SheetEvent};
use harlo_core::config::SessionConfig;
use harlo_core::server::{
    Connected, Delivery, Effect, Location, PermissionReply, Prompt, Rule, Update, load,
};
use server::{Sandbox, WAIT, wait_for, wait_idle};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// A subagent the project defines in a Markdown file, with its own model.
const REVIEWER: &str = "---\ndescription: Reviews what changed\nmode: subagent\n\
                        model: fake/fake-coder\n---\nReview the changes.\n";

/// Answers an edit's approval in a new session of `sandbox` with "Allow
/// always", which saves an approval for the project.
async fn allow_always(sandbox: &Sandbox) {
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    client
        .set_permissions(&session.id, &[Rule::any("edit", Effect::Ask)])
        .await
        .expect("rules");
    std::fs::write(sandbox.project().join("e.txt"), "one\ntwo\n").expect("e.txt");
    let script =
        r#"tool edit {"path":"e.txt","oldString":"two","newString":"three"} ;; say edited"#;
    client
        .prompt(&session.id, &Prompt::new(script, Delivery::Steer))
        .await
        .expect("prompt");
    let asked = wait_for("an approval", || async {
        client
            .permissions(&session.id)
            .await
            .ok()?
            .into_iter()
            .next()
    })
    .await;
    client
        .reply_permission(&session.id, &asked.id, PermissionReply::Always, None)
        .await
        .expect("reply");
    wait_idle(&client, &session.id).await;
}

#[test]
fn agents_and_saved_approvals_are_shown_and_an_approval_removed() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let agents = sandbox.project().join(".harlo/agents");
    std::fs::create_dir_all(&agents).expect("agents folder");
    std::fs::write(agents.join("reviewer.md"), REVIEWER).expect("reviewer.md");
    tasks.block_on(allow_always(&sandbox));
    let snapshot = tasks.block_on(load(&sandbox.client())).expect("snapshot");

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
    let ui = ui(app);
    ui.press("Settings");
    ui.section("Agents");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.app().catalog().is_some()
            && matches!(ui.app().sheets.approvals.list, Load::Loaded(_))),
        "the agents and approvals"
    );
    assert!(ui.shows("Build"), "a built-in agent");
    assert!(ui.shows("Primary"));
    assert!(ui.shows("reviewer"), "the project's own agent");
    assert!(ui.shows("Subagent · Fake Coder"), "its own model");
    assert!(ui.shows("Reviews what changed"));

    let approvals = match &ui.app().sheets.approvals.list {
        Load::Loaded(list) => list.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(approvals.len(), 1);
    // The approvals are a page of their own, which the row counts.
    assert_eq!(ui.described("Saved approvals"), "1 saved");
    ui.press("Saved approvals");
    let label = format!("Edit: {}", approvals[0].resource);
    assert!(ui.shows(&label), "{approvals:#?}");
    assert!(ui.shows("project"), "its project's name");
    ui.press("Remove");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("No saved approvals.")),
        "removed: {:?}",
        ui.app().sheets.approvals.error
    );
    assert_eq!(
        tasks
            .block_on(sandbox.client().saved_approvals())
            .expect("list"),
        [] as [harlo_client::SavedApproval; 0]
    );

    // Another server's approvals aren't this one's, even while it's not
    // reached yet.
    ui.send(Message::PickLocation(Location::Server {
        url: "http://127.0.0.1:9".to_owned(),
        password: None,
    }));
    assert!(matches!(ui.app().sheets.approvals.list, Load::Idle));
}

/// Settings → Agents in a window on `sandbox`, whose own config it may
/// change, never the real one.
fn agents_page(sandbox: &Sandbox) -> (Ui, PathBuf) {
    let folder = sandbox.root().join("config/harlo");
    let mut app = demo::new_app();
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
    ui.section("Agents");
    (ui, folder)
}

/// The switch called `name`, scrolled to from the top of the page.
fn switch(ui: &Ui, name: &str) -> ElementHandle {
    ui.scroll_page(40);
    for _ in 0..40 {
        let mut found = ui.find(name).into_iter();
        if let Some(switch) = found.find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        {
            return switch;
        }
        ui.scroll_page(-1);
    }
    panic!("no switch {name}");
}

#[test]
fn secrets_are_shown_and_spending_is_limited_in_harlos_config() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let (ui, folder) = agents_page(&sandbox);
    let mut becomes = |ui: &Ui, hide_secrets, spending_limit| {
        let wanted = SessionConfig {
            hide_secrets,
            spending_limit,
            hidden_desktop: false,
        };
        let page = |ui: &Ui| ui.app().sheets.approvals.session_config == Load::Loaded(wanted);
        assert!(
            tasks.until(ui, WAIT, page),
            "{wanted:?}, not {:?}",
            ui.app().sheets.approvals
        );
        assert_eq!(SessionConfig::read(&folder).expect("read"), wanted);
    };
    becomes(&ui, true, None);
    ui.scroll_page(-40);
    assert!(!ui.shows("Dollars per session"), "no limit, no amount");

    switch(&ui, "Hide secrets").invoke_accessible_default_action();
    becomes(&ui, false, None);
    switch(&ui, "Spending limit").invoke_accessible_default_action();
    becomes(&ui, false, Some(5.0));
    ui.scroll_page(-40);
    assert!(ui.shows("Dollars per session"));

    let type_in = |amount: &str| {
        ui.send(Message::Sheet(SheetEvent::Text(
            Field::SpendingLimit,
            amount.to_owned(),
        )));
    };
    ui.enter("Dollars per session", "$2.50");
    becomes(&ui, false, Some(2.5));
    for wrong in ["a lot", "0", "-3", "inf"] {
        type_in(wrong);
        let said = ui.app().sheets.approvals.session_config_error.clone();
        assert!(
            said.is_some_and(|why| why.contains("such as 5 or 2.50")),
            "{wrong}"
        );
    }
    becomes(&ui, false, Some(2.5));

    switch(&ui, "Spending limit").invoke_accessible_default_action();
    becomes(&ui, false, None);
    switch(&ui, "Hide secrets").invoke_accessible_default_action();
    becomes(&ui, true, None);
    let text = std::fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("\"fake\""), "the rest of the config stays");
}

#[cfg(target_os = "linux")]
#[test]
fn the_hidden_desktop_is_turned_on_in_harlos_config() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let (ui, folder) = agents_page(&sandbox);
    ui.section("Desktop control");
    let mut becomes = |ui: &Ui, on: bool| {
        let page = |ui: &Ui| {
            let read = &ui.app().sheets.approvals.session_config;
            matches!(read, Load::Loaded(set) if set.hidden_desktop == on)
        };
        assert!(tasks.until(ui, WAIT, page), "{on}");
        let set = SessionConfig::read(&folder).expect("read");
        assert_eq!((set.hidden_desktop, set.hide_secrets), (on, true));
    };
    becomes(&ui, false);
    switch(&ui, "Hidden desktop").invoke_accessible_default_action();
    becomes(&ui, true);

    // What it needs is said only while it is on.
    let needs = "Install Xvfb (a package) for it.";
    ui.send(Message::Desktop(DesktopEvent::Checked(
        harlo_desktop::Access::On,
        vec!["Xvfb (a package)".to_owned()],
    )));
    assert!(ui.shows(needs));
    switch(&ui, "Hidden desktop").invoke_accessible_default_action();
    becomes(&ui, false);
    assert!(!ui.shows(needs));
}

#[test]
fn the_sandbox_for_agents_commands_is_turned_off_in_harlos_config() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let (ui, folder) = agents_page(&sandbox);
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().sheets.approvals.sandbox,
            Load::Loaded(true)
        )),
        "on unless the config turns it off"
    );
    assert!(ui.shows("Permissions"));

    ui.find("Sandbox commands")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .expect("the switch")
        .invoke_accessible_default_action();
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().sheets.approvals.sandbox,
            Load::Loaded(false)
        )),
        "turned off: {:?}",
        ui.app().sheets.approvals.sandbox_error
    );
    assert!(!harlo_core::config::sandbox(&folder).expect("read"));
    let text = std::fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("\"fake\""), "the rest of the config stays");
}
