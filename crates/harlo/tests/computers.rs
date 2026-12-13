//! Settings → Server's other computers: adding one follows Harlo's server
//! there over SSH, and removing it goes back. The "other computer" is a
//! private `sshd` on a loopback port (scratch keys, configs and `HOME`),
//! and its server a private `harlo-server serve`; nothing reaches the
//! user's `~/.ssh`, agent or background service.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-core/tests/remote/mod.rs"]
mod remote;
#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use std::time::Duration;

use harlo::app::{Message, Section, SheetEvent, Status};
use harlo_core::server::{Location, Update};
use remote::{Remote, stand_in};
use server::Sandbox;
use support::tasks::Tasks;
use support::{demo, ui};

/// The field for a computer, by its hint.
const HINT: &str = "Computer";

/// How long connecting may take.
const WAIT: Duration = Duration::from_secs(60);

#[test]
fn a_computer_is_added_followed_over_ssh_and_removed() {
    let mut tasks = Tasks::new();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start(scratch.path()) else {
        return;
    };
    let sandbox = tasks.block_on(Sandbox::start());
    remote.register(&sandbox.url, &sandbox.password);

    // Started with the sandbox itself, never the shared service here.
    let here = Location::Server {
        url: sandbox.url.clone(),
        password: Some(sandbox.password.clone()),
    };
    let mut app = demo::new_app();
    app.location = here.clone();
    app.locations = vec![here.clone()];
    let ui = ui(app);
    ui.send(Message::Sheet(SheetEvent::Open(Section::Server)));
    assert!(ui.shows("Other computers"));

    ui.fill(HINT, "\"unclosed");
    ui.press("Add and follow Computer");
    assert!(ui.shows("Not added"), "a bad target is refused");
    assert_eq!(ui.app().preferences.computers, [] as [String; 0]);

    ui.fill(HINT, &remote.target);
    ui.press("Add and follow Computer");
    let there = Location::Ssh {
        target: remote.target.clone(),
    };
    assert_eq!(ui.app().location, there);
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().status,
            Status::Connected { .. }
        )),
        "connected over SSH: {:?}",
        ui.app().status
    );
    assert_eq!(
        ui.app().preferences.computers,
        std::slice::from_ref(&remote.target)
    );
    assert!(ui.app().locations.contains(&there), "the picker offers it");
    assert!(ui.shows("Following"));
    assert!(ui.shows(&format!("ssh {}", remote.target)), "the address");
    // A session without a project runs in that computer's home folder,
    // which the server tells: this computer's may not be there at all.
    let home = sandbox.root().join("home");
    assert_eq!(ui.app().folder(), home.to_string_lossy());

    ui.press("Remove");
    assert_eq!(ui.app().location, here, "back to the first location");
    assert_eq!(ui.app().preferences.computers, [] as [String; 0]);
    assert!(!ui.app().locations.contains(&there));
    assert!(
        !ui.app()
            .locations
            .iter()
            .any(|l| matches!(l, Location::Ssh { .. })),
        "both of its servers go"
    );
}

#[test]
fn another_computers_home_folder_is_its_own_and_left_with_it() {
    let mut app = demo::new_app();
    let here = app.home.clone();
    assert_eq!(app.folder(), here, "before a server has told its own");
    let _ = app.update(demo::connected_at("/home/elsewhere", demo::snapshot()));
    assert_eq!(app.folder(), "/home/elsewhere");
    assert_eq!(app.home(), "/home/elsewhere");

    // A folder chosen there isn't one on the next computer, and nor is
    // its home, until that one's server tells its own.
    let _ = app.update(Message::NewSession(Some("/srv/chosen".into())));
    assert_eq!(app.folder(), "/srv/chosen");
    let _ = app.update(Message::PickLocation(Location::Server {
        url: "http://127.0.0.1:9".into(),
        password: None,
    }));
    assert_eq!(app.folder(), here);

    // A server from before it told its home is taken to share this one's.
    let _ = app.update(demo::connected(demo::snapshot()));
    assert_eq!(app.folder(), here);
}

#[test]
fn harlos_server_is_installed_on_a_computer_without_one_and_followed() {
    let mut tasks = Tasks::new();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(&scratch.path().join("remote")) else {
        return;
    };
    let sandbox = tasks.block_on(Sandbox::start());
    // This computer's server: a stand-in that registers the sandbox when
    // it's started there.
    let program = scratch.path().join("harlo-server");
    let text = stand_in(&sandbox.url, &sandbox.password);
    std::fs::write(&program, &text).expect("the program");

    let here = Location::Server {
        url: sandbox.url.clone(),
        password: Some(sandbox.password.clone()),
    };
    let mut app = demo::new_app();
    app.location = here.clone();
    app.locations = vec![here];
    app.server_program = Some(program);
    let ui = ui(app);
    ui.send(Message::Sheet(SheetEvent::Open(Section::Server)));
    assert!(
        !ui.shows("Install Harlo's server there"),
        "not offered here"
    );

    ui.fill(HINT, &remote.target);
    ui.press("Add and follow Computer");
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().status,
            Status::Lost { absent: true, .. }
        )),
        "it has no server: {:?}",
        ui.app().status
    );
    assert!(ui.shows("Harlo's server isn't installed on harlo-remote"));
    assert!(ui.shows("Not installed"));

    assert!(!remote.installed().exists());

    ui.press("Install Harlo's server there");
    assert!(ui.shows("Copying to harlo-remote… 0%"));
    assert!(ui.shows("Stop"));
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().status,
            Status::Connected { .. }
        )),
        "installed, started and followed: {:?} {:?}",
        ui.app().status,
        ui.app().server_install
    );
    assert_eq!(
        std::fs::read_to_string(remote.installed()).expect("installed"),
        text
    );
    assert!(ui.app().server_install.is_none());
    assert!(!ui.shows("Install Harlo's server there"));
    assert!(!ui.shows("Not installed"));
    assert!(ui.shows("Following"));
}

/// Writes `text` as a program at `path`.
fn program_at(path: &std::path::Path, text: &str) {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::create_dir_all(path.parent().expect("its folder")).expect("folders");
    std::fs::write(path, text).expect("the program");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("a program that runs");
}

#[test]
fn an_earlier_server_on_another_computer_is_updated_from_settings() {
    let mut tasks = Tasks::new();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(&scratch.path().join("remote")) else {
        return;
    };
    let sandbox = tasks.block_on(Sandbox::start());
    // Stand-ins that tell their versions; started as a service, each
    // registers the sandbox.
    let stand_in = |version: &str| {
        stand_in(&sandbox.url, &sandbox.password)
            .replace("harlo-server stand-in", &format!("harlo-server {version}"))
    };
    let (earlier, newer) = (stand_in("2.4.1"), stand_in("2.5.0"));
    program_at(&remote.installed(), &earlier);
    remote.register(&sandbox.url, &sandbox.password);
    let program = scratch.path().join("harlo-server");
    program_at(&program, &newer);

    let here = Location::Server {
        url: sandbox.url.clone(),
        password: Some(sandbox.password.clone()),
    };
    let mut app = demo::new_app();
    app.location = here.clone();
    app.locations = vec![here];
    app.server_program = Some(program);
    let ui = ui(app);
    ui.send(Message::Sheet(SheetEvent::Open(Section::Server)));
    assert!(!ui.shows("Update Harlo's server there"), "not offered here");

    ui.fill(HINT, &remote.target);
    ui.press("Add and follow Computer");
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.shows("2.4.1 there, 2.5.0 here")),
        "the two are compared once connected: {:?} {:?}",
        ui.app().status,
        ui.app().sheets.server_there
    );
    assert!(ui.shows("Following"));

    ui.press("Update Harlo's server there");
    assert!(ui.shows("Copying to harlo-remote… 0%"));
    assert!(
        tasks.until(&ui, WAIT, |ui| ui.app().server_install.is_none()),
        "updated: {:?}",
        ui.app().server_install
    );
    assert_eq!(
        std::fs::read_to_string(remote.installed()).expect("installed"),
        newer
    );
    // Followed again, with nothing left to update.
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            ui.app().status,
            Status::Connected { .. }
        ) && ui.app().sheets.server_there.is_none()),
        "{:?} {:?}",
        ui.app().status,
        ui.app().sheets.server_there
    );
    assert!(!ui.shows("Update Harlo's server there"));
    assert!(!ui.shows("2.4.1 there, 2.5.0 here"));
}

#[test]
fn installing_says_when_this_computer_has_no_server_to_copy() {
    let there = Location::Ssh {
        target: "buildbox".into(),
    };
    let app = harlo::app::App::new(
        there.clone(),
        vec![there],
        harlo_core::layout::Layout::default(),
    );
    let ui = ui(app);
    // Following would run `ssh`; the test stops short of it.
    drop(ui.driver.take_tasks());
    ui.send(Message::Server(Update::Lost {
        reason: "Harlo's server isn't installed on buildbox".into(),
        retry_in: Duration::from_secs(4),
        absent: true,
    }));
    assert!(ui.shows(
        "Harlo's server isn't installed on buildbox.\nSettings → Server can install it there."
    ));
    ui.send(Message::Sheet(SheetEvent::Open(Section::Server)));
    assert!(ui.shows("Install Harlo's server there"));

    // The next tries go on quietly: the page stays as it is, button
    // included, where it would flicker between two states.
    ui.send(Message::Server(Update::Connecting { attempt: 2 }));
    assert!(matches!(ui.app().status, Status::Lost { absent: true, .. }));
    assert!(ui.shows("Harlo's server isn't installed on buildbox"));
    assert!(ui.shows("Install Harlo's server there"));
    assert!(!ui.shows("Connecting…"));

    ui.press("Install Harlo's server there");
    assert!(ui.shows("There's no harlo-server on this computer to copy."));
    assert!(ui.shows("Install Harlo's server there"), "still offered");

    // Another failure isn't one the button changes.
    ui.send(Message::Server(Update::Lost {
        reason: "Couldn't reach buildbox over SSH: no route to host".into(),
        retry_in: Duration::from_secs(4),
        absent: false,
    }));
    assert!(!ui.shows("Install Harlo's server there"));
    // Any other failure shows each try.
    ui.send(Message::Server(Update::Connecting { attempt: 3 }));
    assert!(matches!(ui.app().status, Status::Connecting { attempt: 3 }));
}

#[test]
fn the_ssh_configs_hosts_are_offered_and_one_click_follows() {
    let scratch = tempfile::tempdir().expect("a scratch home");
    let ssh = scratch.path().join(".ssh");
    std::fs::create_dir_all(&ssh).expect("the folder");
    std::fs::write(
        ssh.join("config"),
        "Host buildbox\n    User me\nHost nano\nHost *\n    ServerAliveInterval 30\n",
    )
    .expect("a scratch config");
    let mut app = demo::new_app();
    app.ssh_config = Some(ssh.join("config"));
    app.preferences.computers = vec!["buildbox".into()];
    let ui = ui(app);
    let mut tasks = Tasks::new();
    ui.send(Message::Sheet(SheetEvent::Open(Section::Server)));
    assert!(
        tasks.until(&ui, Duration::from_secs(5), |ui| ui.shows("nano")),
        "the config's hosts"
    );
    assert!(!ui.shows("Follow: buildbox"), "added already");
    assert!(!ui.shows("*"), "patterns name no computer");

    ui.press("Follow: nano");
    // Following would run `ssh`; the test stops short of it.
    drop(ui.driver.take_tasks());
    assert_eq!(ui.app().preferences.computers, ["buildbox", "nano"]);
    assert_eq!(
        ui.app().location,
        Location::Ssh {
            target: "nano".into(),
        },
        "Harlo's server there, as chosen"
    );
    assert!(!ui.shows("Follow: nano"));
}
