//! The sidebar's right-click menus against a private `harlo-server` with
//! scratch `HOME`/`XDG_*` folders: renaming a session, archiving it,
//! deleting it for good, and deleting a project's sessions from the server.
//! Never the shared service.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use harlo::app::Message;
use harlo_core::layout::Layout;
use harlo_core::server::{Client, Connected, Update};
use i_slint_backend_testing::AccessibleRole;
use server::{Sandbox, WAIT};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// What `check` finds on the server once it finds something, while the
/// window's own requests keep running.
fn on_server<T>(tasks: &mut Tasks, ui: &Ui, mut check: impl FnMut(&mut Tasks) -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + WAIT;
    loop {
        tasks.until(ui, Duration::from_millis(100), |_| false);
        if let Some(found) = check(tasks) {
            return found;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "not on the server in time: {:?}",
            ui.app().send_error
        );
    }
}

/// Makes a session in `folder` titled `title` and returns its ID.
fn session(tasks: &mut Tasks, client: &Client, folder: &str, title: &str) -> String {
    tasks.block_on(async {
        let session = client.create_session(folder).await.expect("session");
        client.set_title(&session.id, title).await.expect("titled");
        session.id
    })
}

/// The window, following the sandbox's server, with the sandbox's project
/// in the sidebar.
fn window(tasks: &mut Tasks, sandbox: &Sandbox) -> Ui {
    let client = sandbox.client();
    let snapshot = tasks
        .block_on(harlo_core::server::load(&client))
        .expect("the server's sessions");
    let mut app = demo::new_app_with(Layout {
        order: vec![sandbox.project_str()],
        ..Layout::default()
    });
    let _ = app.update(Message::Tick(demo::now()));
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client,
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        unattended: true,
        snapshot,
    }))));
    ui(app)
}

/// Ticks or clears the box labelled `label`.
fn tick(ui: &Ui, label: &str) {
    ui.find(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .unwrap_or_else(|| panic!("no box labelled {label:?}"))
        .invoke_accessible_default_action();
}

#[test]
fn a_sessions_menu_renames_archives_and_deletes_it_on_the_server() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let project = sandbox.project_str();
    let lexer = session(&mut tasks, &client, &project, "Lexer");
    let parser = session(&mut tasks, &client, &project, "Parser");
    let ui = window(&mut tasks, &sandbox);

    // Renamed, for every app on the server.
    ui.right_click("Lexer");
    ui.press("Rename…");
    ui.enter("Name", "Tokenizer");
    on_server(&mut tasks, &ui, |tasks| {
        let title = tasks.block_on(client.session(&lexer)).ok()?.title;
        (title.as_deref() == Some("Tokenizer")).then_some(())
    });

    // Deleted with the box clear, it's archived and kept.
    ui.right_click("Parser");
    ui.press("Delete…");
    ui.press("Remove");
    on_server(&mut tasks, &ui, |tasks| {
        tasks
            .block_on(client.session(&parser))
            .ok()?
            .archived
            .map(|_| ())
    });

    // Ticked, it's deleted for good. This window doesn't follow the
    // server's events, so its row keeps the name it had.
    ui.right_click("Lexer");
    ui.press("Delete…");
    tick(&ui, "Also delete it from the server");
    ui.press("Delete for good");
    on_server(&mut tasks, &ui, |tasks| {
        tasks
            .block_on(client.session(&lexer))
            .is_err()
            .then_some(())
    });
}

#[test]
fn deleting_a_project_for_good_deletes_its_sessions_and_no_others() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let client = sandbox.client();
    let project = sandbox.project_str();
    let elsewhere_folder = sandbox.root().join("elsewhere");
    std::fs::create_dir_all(&elsewhere_folder).expect("a second folder");
    let elsewhere_folder = elsewhere_folder.to_string_lossy().into_owned();

    let lexer = session(&mut tasks, &client, &project, "Lexer");
    let archived = session(&mut tasks, &client, &project, "Old parser");
    tasks
        .block_on(client.set_archived(&archived, true))
        .expect("archived");
    let elsewhere = session(&mut tasks, &client, &elsewhere_folder, "Elsewhere");
    let ui = window(&mut tasks, &sandbox);

    let name = Path::new(&project)
        .file_name()
        .and_then(|n| n.to_str())
        .expect("the project's name")
        .to_owned();
    ui.right_click(&name);
    ui.press("Delete…");
    tick(&ui, "Also delete its sessions from the server");
    ui.press("Delete for good");
    assert!(
        ui.app().hidden_projects().contains(&project),
        "out of the sidebar"
    );

    let left = on_server(&mut tasks, &ui, |tasks| {
        let ids: Vec<String> = tasks
            .block_on(client.sessions(None))
            .ok()?
            .into_iter()
            .map(|s| s.id)
            .collect();
        (!ids.contains(&lexer) && !ids.contains(&archived)).then_some(ids)
    });
    assert!(left.contains(&elsewhere), "another folder's session stays");
    assert!(Path::new(&project).is_dir(), "the folder stays");
    assert_eq!(ui.app().send_error, None);
}
