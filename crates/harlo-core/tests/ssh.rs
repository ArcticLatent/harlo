//! Following Harlo's server on another computer over SSH, against a
//! private `sshd` on a loopback port. Its sessions get a scratch `HOME` and
//! state folder, no desktop bus, and a stand-in `harlo-server`; the client
//! uses its own config, key and known hosts, never the user's `~/.ssh` or
//! agent. The "other computer's" server is a private `harlo-server serve`.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod support;

mod remote;
mod standins;

use std::time::{Duration, Instant};

use futures_util::StreamExt;
use harlo_core::server::{Location, Update, follow};
use harlo_core::ssh;
use remote::{Remote, free_port, stand_in};
use support::Sandbox;

/// Follows `location` until it connects or is lost; gives the connected
/// server's URL, or why it was lost.
async fn connect(location: Location) -> Result<String, String> {
    let mut updates = follow(location);
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        match tokio::time::timeout(Duration::from_secs(60), updates.next()).await {
            Ok(Some(Update::Connected(connected))) => {
                return Ok(connected.client.endpoint().url().to_owned());
            }
            Ok(Some(Update::Lost { reason, .. })) => return Err(reason),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    Err("nothing happened".to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_registered_service_is_followed_through_a_tunnel() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start(scratch.path()) else {
        return;
    };
    let sandbox = Sandbox::start().await;
    assert!(
        ssh::registered(&remote.target)
            .await
            .expect("reached")
            .is_none(),
        "nothing registered yet"
    );
    remote.register(&sandbox.url, &sandbox.password);
    let service = ssh::registered(&remote.target)
        .await
        .expect("reached")
        .expect("registered");
    assert_eq!(service.endpoint.url(), sandbox.url);

    let url = connect(Location::Ssh {
        target: remote.target.clone(),
    })
    .await
    .expect("connected");
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert_ne!(url, sandbox.url, "through the tunnel's own port");
    assert_eq!(
        Location::Ssh {
            target: remote.target.clone(),
        }
        .label(),
        "harlo-remote"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_computer_says_why() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start(scratch.path()) else {
        return;
    };
    let closed = free_port();
    let why = connect(Location::Ssh {
        target: format!("-p {closed} {}", remote.target),
    })
    .await
    .expect_err("not reached");
    assert!(
        why.contains("Couldn't reach harlo-remote over SSH"),
        "{why}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_without_harlos_server_says_to_put_it_there() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(scratch.path()) else {
        return;
    };
    let location = Location::Ssh {
        target: remote.target.clone(),
    };
    let why = connect(location.clone())
        .await
        .expect_err("nothing to start");
    assert_eq!(
        why,
        "Harlo's server isn't installed on harlo-remote: put harlo-server in ~/.local/bin \
         there, and Harlo starts it"
    );

    // Once it's there, the next try starts it: nothing has to be chosen
    // again.
    let sandbox = Sandbox::start().await;
    let mut updates = follow(location);
    let mut lost = 0;
    let mut placed = false;
    let connected = loop {
        let next = tokio::time::timeout(Duration::from_secs(60), updates.next())
            .await
            .expect("an update in time");
        match next {
            Some(Update::Connected(connected)) => break connected,
            Some(Update::Lost { reason, .. }) => {
                lost += 1;
                assert!(lost < 6, "still lost: {reason}");
                if !std::mem::replace(&mut placed, true) {
                    remote.install(&sandbox.url, &sandbox.password);
                }
            }
            Some(_) => {}
            None => panic!("the updates ended"),
        }
    };
    connected
        .client
        .info()
        .await
        .expect("the server answers through the tunnel");
}

#[tokio::test(flavor = "multi_thread")]
async fn another_computers_home_folder_is_asked_over_ssh() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(scratch.path()) else {
        return;
    };
    // Its own, for a server there too old to tell it: never this one's.
    let home = harlo_core::ssh::home(&remote.target)
        .await
        .expect("its home");
    let there = remote.installed();
    assert!(there.starts_with(&home), "{home} holds {}", there.display());
    assert_ne!(Some(home), std::env::var("HOME").ok());
}

/// The next of `updates`, if one comes within `wait`.
async fn next_update(updates: &mut harlo_core::server::Updates, wait: Duration) -> Option<Update> {
    tokio::time::timeout(wait, updates.next())
        .await
        .ok()
        .flatten()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_followed_computers_engines_are_set_up_through_the_tunnel() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start(scratch.path()) else {
        return;
    };
    // The other computer's server, with stand-in sites for its engines.
    let world = standins::World::start();
    let env = world.env(&standins::big_computer(), standins::free_ports());
    let sandbox = Sandbox::start_with_env(env).await;
    remote.register(&sandbox.url, &sandbox.password);

    let mut updates = follow(Location::Ssh {
        target: remote.target.clone(),
    });
    let connected = loop {
        match next_update(&mut updates, Duration::from_secs(60)).await {
            Some(Update::Connected(connected)) => break connected,
            Some(Update::Lost { reason, .. }) => panic!("lost: {reason}"),
            Some(_) => {}
            None => panic!("never connected"),
        }
    };
    let client = connected.client.clone();
    assert_ne!(client.endpoint().url(), sandbox.url, "through the tunnel");

    // Its computer and engines are told, and one is installed from here.
    client.local_look().await.expect("looking");
    let started = Instant::now();
    // What can be installed is known once its site has been asked.
    loop {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "its newest release wasn't found in time"
        );
        let state = client.local_models().await.expect("its engines");
        let known = state.is_some_and(|state| {
            state
                .engines
                .iter()
                .any(|engine| engine.id == "llamacpp" && engine.latest.is_some())
        });
        if known {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    client.local_install("llamacpp").await.expect("installing");
    let mut heard = false;
    let installed = loop {
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "llama.cpp wasn't installed in time (heard of it: {heard})"
        );
        // The server tells of each step over the connection followed.
        if let Some(Update::Event(event)) =
            next_update(&mut updates, Duration::from_millis(200)).await
        {
            heard |= matches!(event.kind, harlo_client::EventKind::LocalChanged);
        }
        let state = client
            .local_models()
            .await
            .expect("its engines")
            .expect("a server that runs models");
        let llama = state
            .engines
            .iter()
            .find(|engine| engine.id == "llamacpp")
            .expect("llama.cpp");
        assert_eq!(llama.error, None);
        if let (true, None, Some(installed)) = (heard, &llama.job, &llama.installed) {
            assert!(state.computer.is_some(), "the other computer is described");
            break installed.version.clone();
        }
    };
    assert_eq!(installed, standins::LLAMACPP_VERSION);
}

/// The environment variables that tell the tunnel's holder what to reach.
const HELD_TARGET: &str = "HARLO_TEST_TUNNEL_TARGET";
const HELD_URL: &str = "HARLO_TEST_TUNNEL_URL";

/// What the holder prints before its tunnel's local end.
const HELD_SAYS: &str = "TUNNEL ";

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a program of its own, run and ended by a_tunnel_ends_with_the_program_holding_it"]
async fn the_tunnel_is_held_until_this_program_is_ended() {
    let target = std::env::var(HELD_TARGET).expect("the computer to reach");
    let url = std::env::var(HELD_URL).expect("the server to reach");
    let tunnel = ssh::Tunnel::open(&target, &url).await.expect("a tunnel");
    println!("{HELD_SAYS}{}", tunnel.url());
    // Until it's killed: nothing here closes the tunnel.
    std::future::pending::<()>().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_ends_with_the_program_holding_it() {
    use std::io::BufRead as _;

    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start(scratch.path()) else {
        return;
    };
    // Another program holds the tunnel: this test, run for the one test
    // that does.
    let mut holder = std::process::Command::new(std::env::current_exe().expect("this program"))
        .args([
            "--exact",
            "the_tunnel_is_held_until_this_program_is_ended",
            "--ignored",
            "--nocapture",
        ])
        .env(HELD_TARGET, &remote.target)
        .env(HELD_URL, format!("http://127.0.0.1:{}", free_port()))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the holder starts");
    let said = std::io::BufReader::new(holder.stdout.take().expect("what it says"));
    let local = said
        .lines()
        .map_while(Result::ok)
        .find_map(|line| Some(line.strip_prefix(HELD_SAYS)?.to_owned()))
        .expect("the holder opened a tunnel");
    let local = local.trim_start_matches("http://").to_owned();
    assert!(
        std::net::TcpStream::connect(&local).is_ok(),
        "open at {local}"
    );

    // Killed outright, it stops nothing itself.
    holder.kill().expect("the holder is killed");
    holder.wait().expect("it ended");
    let started = Instant::now();
    while std::net::TcpStream::connect(&local).is_ok() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the tunnel at {local} outlived the program that held it"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Installs `program` on `target`; gives how many steps told of progress,
/// and how it ended.
async fn install(target: &str, program: &std::path::Path) -> (usize, Result<(), String>) {
    sent_and_done(Box::pin(ssh::install_server(target, program))).await
}

/// Puts `program` in place of the server on `target`; how many times it
/// told how far it was, and how it ended.
async fn update(target: &str, program: &std::path::Path) -> (usize, Result<(), String>) {
    sent_and_done(Box::pin(ssh::update_server(target, program))).await
}

/// Follows `steps` to their end.
async fn sent_and_done(
    mut steps: std::pin::Pin<Box<dyn futures_util::Stream<Item = ssh::InstallStep> + Send>>,
) -> (usize, Result<(), String>) {
    let mut sent = 0;
    let mut last = 0.0;
    loop {
        let step = tokio::time::timeout(Duration::from_secs(60), steps.next())
            .await
            .expect("a step in time")
            .expect("it ends by saying how");
        match step {
            ssh::InstallStep::Sent(fraction) => {
                assert!(
                    fraction > last && fraction <= 1.0,
                    "{fraction} after {last}"
                );
                last = fraction;
                sent += 1;
            }
            ssh::InstallStep::Done(done) => {
                assert_eq!(steps.next().await, None, "nothing follows the end");
                return (sent, done);
            }
        }
    }
}

/// The names in the folder a server is installed to on `remote`.
fn in_local_bin(remote: &Remote) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(remote.root.join("home/.local/bin")) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
        .collect()
}

/// Writes `program` where Harlo installs its server on `remote`.
fn put_there(remote: &Remote, program: &[u8]) {
    use std::os::unix::fs::PermissionsExt as _;

    let there = remote.installed();
    std::fs::create_dir_all(there.parent().expect("its folder")).expect("folders");
    std::fs::write(&there, program).expect("the program");
    std::fs::set_permissions(&there, std::fs::Permissions::from_mode(0o755))
        .expect("a program that runs");
}

/// A stand-in `harlo-server` that says it is version `version`.
fn says_version(version: &str) -> String {
    format!("#!/bin/sh\n[ \"$1\" = --version ] && echo 'harlo-server {version}'\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn harlos_server_on_another_computer_is_updated_and_restarted() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(&scratch.path().join("remote")) else {
        return;
    };
    // An earlier build runs there: the real server, with something after
    // its end.
    let here = support::binary();
    let mut earlier = std::fs::read(&here).expect("this computer's server");
    earlier.extend_from_slice(b"an earlier build");
    put_there(&remote, &earlier);
    drop(earlier);
    ssh::start_service(&remote.target).await.expect("started");
    let registered = || async {
        let found = ssh::registered(&remote.target).await.expect("reached");
        found.expect("a server registered there")
    };
    let before = registered().await;
    let pid = before.pid.expect("its process");

    // It isn't this computer's, though it says the same version.
    let outdated = ssh::outdated(&remote.target, &here).await;
    let outdated = outdated.expect("compared").expect("another build");
    assert_eq!(outdated.there, outdated.here);
    assert_eq!(outdated.here, env!("CARGO_PKG_VERSION"));

    let (sent, done) = update(&remote.target, &here).await;
    assert_eq!(done, Ok(()));
    assert!(sent >= 2, "it tells how far it is: {sent}");
    // This computer's is there, nothing else, and it is what runs.
    assert_eq!(in_local_bin(&remote), ["harlo-server"]);
    assert_eq!(ssh::outdated(&remote.target, &here).await, Ok(None));
    assert!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "the earlier one stopped"
    );
    let after = registered().await;
    let new = after.pid.expect("its process");
    assert_ne!(new, pid);
    let runs = std::fs::read_link(format!("/proc/{new}/exe")).expect("it runs");
    assert_eq!(runs, remote.installed().canonicalize().expect("installed"));

    // Following that computer reaches the new one.
    let mut updates = follow(Location::Ssh {
        target: remote.target.clone(),
    });
    loop {
        match next_update(&mut updates, Duration::from_secs(60)).await {
            Some(Update::Connected(_)) => break,
            Some(Update::Lost { reason, .. }) => panic!("lost: {reason}"),
            Some(_) => {}
            None => panic!("never connected"),
        }
    }
    drop(updates);
    // The test's own server there, by its process: nothing else is it.
    let stopped = std::process::Command::new("kill")
        .arg(new.to_string())
        .status()
        .expect("kill");
    assert!(stopped.success());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_harlo_didnt_put_there_is_left_alone() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(&scratch.path().join("remote")) else {
        return;
    };
    let here = scratch.path().join("harlo-server");
    std::fs::write(&here, says_version("2.5.0")).expect("the program");
    std::fs::set_permissions(&here, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("a program that runs");

    // None in `~/.local/bin`: a package's, say, which that computer
    // updates. Nothing to compare, and nothing to put one in place of.
    assert_eq!(ssh::outdated(&remote.target, &here).await, Ok(None));
    let (_, done) = update(&remote.target, &here).await;
    let why = done.expect_err("nothing to update");
    assert!(why.contains("Harlo installed no server there"), "{why}");
    assert_eq!(in_local_bin(&remote), [] as [String; 0]);

    // A newer one there is never replaced with this computer's older one.
    put_there(&remote, says_version("2.6.0").as_bytes());
    assert_eq!(ssh::outdated(&remote.target, &here).await, Ok(None));
    // An older one is offered, with both versions.
    put_there(&remote, says_version("2.4.1").as_bytes());
    assert_eq!(
        ssh::outdated(&remote.target, &here).await,
        Ok(Some(ssh::Outdated {
            there: "2.4.1".into(),
            here: "2.5.0".into(),
        }))
    );

    // The server running there is another program than the one in
    // `~/.local/bin` (here, this test): it isn't stopped, and the one
    // there stays.
    remote.register_running("http://127.0.0.1:9", "secret", std::process::id());
    let (_, done) = update(&remote.target, &here).await;
    let why = done.expect_err("not Harlo's to restart");
    assert!(why.contains("where Harlo didn't put it"), "{why}");
    assert_eq!(
        std::fs::read_to_string(remote.installed()).expect("still there"),
        says_version("2.4.1")
    );
    assert_eq!(in_local_bin(&remote), ["harlo-server"], "nothing left");
}

#[tokio::test(flavor = "multi_thread")]
async fn harlos_server_is_installed_there_and_then_followed() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(&scratch.path().join("remote")) else {
        return;
    };
    let location = Location::Ssh {
        target: remote.target.clone(),
    };
    // Following says it isn't there, in a way a window can offer to
    // change.
    let mut updates = follow(location.clone());
    let absent = loop {
        match tokio::time::timeout(Duration::from_secs(60), updates.next()).await {
            Ok(Some(Update::Lost { absent, .. })) => break absent,
            Ok(Some(Update::Connecting { .. })) => {}
            other => panic!("neither connecting nor lost: {other:?}"),
        }
    };
    assert!(absent);
    drop(updates);

    // This computer's server: a stand-in a few chunks long.
    let sandbox = Sandbox::start().await;
    let mut program = stand_in(&sandbox.url, &sandbox.password);
    while program.len() < 700 * 1024 {
        program.push_str("# the rest of a program\n");
    }
    let here = scratch.path().join("harlo-server");
    std::fs::write(&here, &program).expect("the program");

    let (sent, done) = install(&remote.target, &here).await;
    assert_eq!(done, Ok(()));
    assert!(sent >= 2, "it tells how far it is: {sent}");
    let there = remote.installed();
    assert_eq!(std::fs::read_to_string(&there).expect("installed"), program);
    let mode = std::fs::metadata(&there).expect("it's there").permissions();
    assert_eq!(mode.mode() & 0o777, 0o755, "a program that runs");
    assert_eq!(in_local_bin(&remote), ["harlo-server"], "nothing else left");

    // Following finds it where it was put, and starts it.
    let url = connect(location).await.expect("connected");
    assert_ne!(url, sandbox.url, "through a tunnel");

    // One that's there is left as it is.
    let other = scratch.path().join("another");
    std::fs::write(&other, "#!/bin/sh\nexit 0\n").expect("another program");
    let (sent, done) = install(&remote.target, &other).await;
    assert_eq!((sent, done), (0, Ok(())));
    assert_eq!(
        std::fs::read_to_string(&there).expect("still there"),
        program
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_cant_run_there_is_not_left_there() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start_bare(&scratch.path().join("remote")) else {
        return;
    };
    // One that fails there, for whatever reason it gives.
    let here = scratch.path().join("harlo-server");
    std::fs::write(&here, "#!/bin/sh\necho \"no such\n  thing\" >&2\nexit 1\n")
        .expect("the program");
    let (_, done) = install(&remote.target, &here).await;
    assert_eq!(
        done,
        Err(
            "Couldn't install Harlo's server on harlo-remote: it doesn't run there: no such thing"
                .to_owned()
        )
    );
    assert_eq!(in_local_bin(&remote), [""; 0], "nothing is left behind");

    // One built for a newer C library than the other computer has says
    // that, in place of the loader's words.
    std::fs::write(
        &here,
        "#!/bin/sh\necho \"$0: /lib/libc.so.6: version \\`GLIBC_9.99' not found (required by $0)\" >&2\n\
         exit 1\n",
    )
    .expect("the program");
    let (_, done) = install(&remote.target, &here).await;
    assert_eq!(
        done,
        Err(
            "Couldn't install Harlo's server on harlo-remote: this computer's build of it \
             needs a newer C library (GLIBC_9.99) than harlo-remote has. Harlo's releases are \
             built for older systems."
                .to_owned()
        )
    );
    assert_eq!(in_local_bin(&remote), [""; 0], "nothing is left behind");

    // Another kind of computer isn't sent it at all.
    remote.set_platform("SunOS sparc");
    std::fs::write(&here, "#!/bin/sh\nexit 0\n").expect("a program that would run");
    let (sent, done) = install(&remote.target, &here).await;
    let why = done.expect_err("another kind of computer");
    assert!(
        why.starts_with("harlo-remote runs SunOS sparc, and this computer's server is built for"),
        "{why}"
    );
    assert_eq!(sent, 0);
    assert_eq!(in_local_bin(&remote), [""; 0]);

    // No program here to send says so.
    remote.set_platform(&format!(
        "{} {}",
        if cfg!(target_os = "macos") {
            "Darwin"
        } else {
            "Linux"
        },
        std::env::consts::ARCH
    ));
    let (_, done) = install(&remote.target, &scratch.path().join("none")).await;
    let why = done.expect_err("nothing to send");
    assert!(why.starts_with("Couldn't read "), "{why}");
}

#[tokio::test(flavor = "multi_thread")]
async fn harlos_server_is_started_there_when_none_runs() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let Some(remote) = Remote::start(scratch.path()) else {
        return;
    };
    let sandbox = Sandbox::start().await;
    remote.install(&sandbox.url, &sandbox.password);

    connect(Location::Ssh {
        target: remote.target.clone(),
    })
    .await
    .expect("connected");
    assert!(remote.root.join("state/harlo/service.json").exists());
}
