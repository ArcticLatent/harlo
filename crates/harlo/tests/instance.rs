//! A later launch handing its command to the running Harlo, over sockets in
//! scratch folders.

// Rust guideline compliant 2026-10-09

use std::io;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use harlo::instance::{self, Command, Start};

/// How long a command may take to arrive.
const WAIT: Duration = Duration::from_secs(5);

#[test]
fn a_later_launch_hands_its_command_to_the_running_one() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("harlo.sock");
    let (sent, received) = mpsc::channel();
    let listener = instance::claim(&path)
        .expect("no one has it")
        .listen(move |command| {
            let _ = sent.send(command);
        })
        .expect("listening");

    let pid = instance::forward(&path, Command::Show).expect("handed over");
    assert_eq!(pid, Some(std::process::id()), "it answers with its process");
    assert_eq!(received.recv_timeout(WAIT), Ok(Command::Show));
    instance::forward(&path, Command::Setup).expect("handed over");
    assert_eq!(received.recv_timeout(WAIT), Ok(Command::Setup));

    // Quitting removes the socket, so the next launch starts afresh.
    drop(listener);
    assert!(!path.exists());
    assert_eq!(
        instance::forward(&path, Command::Show).expect("no one there"),
        None
    );
}

#[test]
fn a_socket_left_behind_is_replaced_and_a_live_one_kept() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("harlo.sock");
    // A Harlo that ended without cleaning up.
    drop(UnixListener::bind(&path).expect("a socket"));
    assert!(path.exists());
    assert_eq!(
        instance::forward(&path, Command::Show).expect("no one answers"),
        None
    );

    let claim = instance::claim(&path).expect("no one has it");
    let _first = claim.listen(|_| {}).expect("replaces it");
    let second = instance::claim(&path).expect_err("one listens already");
    assert_eq!(second.kind(), io::ErrorKind::AddrInUse);
}

/// Of several launches at the same moment one becomes Harlo, and it gets
/// the others' commands.
#[test]
fn launches_at_the_same_moment_make_one_harlo() {
    const LAUNCHES: usize = 8;
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("harlo.sock");
    drop(UnixListener::bind(&path).expect("one left behind"));
    let (sender, asked) = mpsc::channel();
    let go = std::sync::Barrier::new(LAUNCHES);
    let here: Vec<_> = std::thread::scope(|scope| {
        let launches: Vec<_> = (0..LAUNCHES)
            .map(|_| {
                let (path, go, sender) = (&path, &go, sender.clone());
                scope.spawn(move || {
                    go.wait();
                    match instance::start(path, Command::Show).expect("settled") {
                        Start::Here(claim) => {
                            // (A window takes a moment to be made.)
                            std::thread::sleep(Duration::from_millis(200));
                            let listener = claim.listen(move |command| {
                                let _ = sender.send(command);
                            });
                            Some(listener.expect("listens"))
                        }
                        Start::There(pid) => {
                            assert_eq!(pid, std::process::id());
                            None
                        }
                    }
                })
            })
            .collect();
        launches
            .into_iter()
            .filter_map(|launch| launch.join().expect("no panic"))
            .collect()
    });
    assert_eq!(here.len(), 1);
    for _ in 1..LAUNCHES {
        let command = asked.recv_timeout(Duration::from_secs(5));
        assert_eq!(command, Ok(Command::Show));
    }
}

#[test]
fn each_state_folder_has_its_own_socket() {
    let runtime = Path::new("/run/user/1000");
    let mine = instance::socket_in(runtime, Path::new("/home/me/.local/state"));
    let scratch = instance::socket_in(runtime, Path::new("/tmp/test/state"));
    assert_ne!(mine, scratch);
    assert_eq!(
        mine,
        instance::socket_in(runtime, Path::new("/home/me/.local/state")),
        "the same every time"
    );
    assert!(mine.starts_with(runtime));
}
