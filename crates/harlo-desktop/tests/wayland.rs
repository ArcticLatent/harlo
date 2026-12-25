//! Real clicks, keys and pictures on a Wayland desktop that works against
//! them: a panel or a window over the app, a launcher or a locked screen
//! holding the keyboard, the app minimized or on another workspace, and a
//! window kept out of pictures.
//!
//! Runs only on the desktop `tools/desktop/private.sh umbriel` makes, with
//! `HARLO_DESKTOP_LIVE=1`; anywhere else it passes without looking. Each
//! test wants a desktop to itself, so name one:
//!
//! ```sh
//! tools/desktop/private.sh umbriel env HARLO_DESKTOP_LIVE=1 target/debug/…/wayland-… NAME
//! ```

// Rust guideline compliant 2026-10-09

#![cfg(target_os = "linux")]

#[expect(
    dead_code,
    reason = "each test program uses part of the shared helpers"
)]
mod common;

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use harlo_desktop::{Ask, Refusal, Tell};
use serde_json::Value;

use common::{CHAT, Link, PROBE, allowed, clicks, number, outline, wait_for_probe};

/// Whether this is a private desktop to test on.
fn live() -> bool {
    let live = std::env::var_os("HARLO_DESKTOP_LIVE").is_some()
        && std::env::var("MODE").as_deref() == Ok("umbriel");
    if !live {
        eprintln!("skipped: run inside tools/desktop/private.sh umbriel with HARLO_DESKTOP_LIVE=1");
    }
    live
}

/// Something in the way, on until dropped.
struct Scene {
    child: Child,
    said: BufReader<ChildStdout>,
}

impl Scene {
    fn new(kind: &str) -> Self {
        Self::with(kind, &[])
    }

    fn with(kind: &str, vars: &[(&str, &str)]) -> Self {
        let tools = std::env::var("TOOLS").expect("private.sh sets TOOLS");
        let mut child = Command::new("python3")
            .args(["-I", &format!("{tools}/scene.py"), kind])
            .envs(vars.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the scene starts");
        let said = BufReader::new(child.stdout.take().expect("its output"));
        let mut scene = Self { child, said };
        scene.ready();
        scene
    }

    fn ready(&mut self) {
        let mut line = String::new();
        self.said.read_line(&mut line).expect("the scene speaks");
        assert_eq!(line, "ready\n");
    }

    fn unlock(&mut self) {
        let mut stdin = self.child.stdin.take().expect("its input");
        stdin.write_all(b"unlock\n").expect("it listens");
        self.ready();
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        thread::sleep(Duration::from_millis(500));
    }
}

/// What `umbriel ARGS` says.
fn umbriel(args: &[&str]) -> String {
    let said = Command::new("umbriel")
        .args(args)
        .output()
        .expect("umbriel runs");
    assert!(said.status.success(), "umbriel {args:?}: {said:?}");
    String::from_utf8(said.stdout).expect("text")
}

/// The window titled `title`, as the compositor lists it.
fn window(title: &str) -> Value {
    let said = umbriel(&["windows", "--json"]);
    let windows: Value = serde_json::from_str(&said).expect("a list");
    windows
        .as_array()
        .and_then(|windows| windows.iter().find(|window| window["title"] == title))
        .unwrap_or_else(|| panic!("no window {title} in {said}"))
        .clone()
}

fn id(title: &str) -> String {
    window(title)["id"].as_str().expect("an id").to_owned()
}

fn click(link: &mut Link, control: &str) -> Tell {
    let read = link.read();
    link.ask(&Ask::Click {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control: number(&read, control),
    })
}

fn keys(link: &mut Link, keys: &str) -> Tell {
    link.ask(&Ask::Keys {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        keys: keys.to_owned(),
    })
}

fn picture(link: &mut Link) -> Tell {
    link.ask(&Ask::Picture {
        app: PROBE.to_owned(),
        allowed: allowed(),
    })
}

const COVERED: Tell = Tell::Refused {
    refusal: Refusal::Covered,
};

#[track_caller]
fn failed(tell: &Tell, part: &str) {
    match tell {
        Tell::Failed { message } => assert!(message.contains(part), "{message}"),
        other => panic!("expected a failure that says {part:?}, got {other:?}"),
    }
}

#[test]
fn a_covered_control_is_not_clicked() {
    if !live() {
        return;
    }
    let mut link = Link::new(Vec::new());
    wait_for_probe(&mut link);
    assert_eq!(clicks(&outline(click(&mut link, "\"Press me\""))), 1);

    // Under a sheet over everything, a click would land on the sheet. The
    // window's own picture is still taken.
    let panel = Scene::new("panel");
    assert_eq!(click(&mut link, "\"Press me\""), COVERED);
    assert!(matches!(picture(&mut link), Tell::Picture { .. }));
    drop(panel);
    assert_eq!(clicks(&outline(click(&mut link, "\"Press me\""))), 2);

    // A window kept above the others covers it even when it isn't in front.
    let _cover = Scene::new("cover");
    let cover = id("Cover");
    umbriel(&["msg", "window-toggle-floating", &cover]);
    thread::sleep(Duration::from_millis(600));
    // Its middle over the top middle of the app, where the button is.
    let (over, under) = (window("Cover"), window("Probe Target"));
    let place = |window: &Value, side: &str| window[side].as_i64().expect("a number");
    let middle = |window: &Value| place(window, "x") + place(window, "w") / 2;
    let right = (middle(&under) - middle(&over)).to_string();
    let down = (place(&under, "y") - place(&over, "y")).to_string();
    umbriel(&["msg", "window-move-by", &right, &down, "--window", &cover]);
    thread::sleep(Duration::from_millis(600));
    assert_eq!(click(&mut link, "\"Press me\""), COVERED);
    assert_eq!(clicks(&link.read()), 2);
}

#[test]
fn keys_go_nowhere_else() {
    if !live() {
        return;
    }
    let mut link = Link::new(Vec::new());
    wait_for_probe(&mut link);
    outline(click(&mut link, "text_field"));
    let typed = outline(keys(&mut link, "h i ! shift+a B @ ~"));
    assert!(typed.contains("Typed: hi!AB@~"), "{typed}");
    // A key repeated, and one that changes the field.
    let typed = outline(keys(&mut link, "ctrl+a backspace x x left y"));
    assert!(typed.contains("Typed: xyx"), "{typed}");

    // The desktop's own shortcuts aren't the app's.
    failed(&keys(&mut link, "a super+q"), "super");
    // Nor is a password field for an agent, even halfway.
    failed(&keys(&mut link, "tab q q q"), "After 1 of 4");
    let read = link.read();
    assert!(read.contains("Typed: xyx"), "{read}");

    // A launcher that takes every key.
    let launcher = Scene::new("launcher");
    assert_eq!(keys(&mut link, "z"), COVERED);
    assert_eq!(click(&mut link, "\"Press me\""), COVERED);
    drop(launcher);

    // Another window that keeps taking the keyboard.
    let _cover = Scene::new("cover");
    let cover = id("Cover");
    let stop = Arc::new(AtomicBool::new(false));
    let thief = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                umbriel(&["msg", "window-focus", &cover]);
                thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let stolen = keys(&mut link, "a b c d e f g h");
    stop.store(true, Ordering::Relaxed);
    thief.join().expect("the thief ends");
    assert!(
        stolen == COVERED
            || matches!(&stolen, Tell::Failed { message } if message.contains("took the keyboard")),
        "{stolen:?}"
    );
    outline(click(&mut link, "text_field"));
    let typed = outline(keys(&mut link, "ctrl+a o k"));
    assert!(typed.contains("Typed: ok"), "{typed}");
}

#[test]
fn nothing_happens_behind_a_locked_screen() {
    if !live() {
        return;
    }
    let mut link = Link::new(Vec::new());
    wait_for_probe(&mut link);
    outline(click(&mut link, "text_field"));
    let mut lock = Scene::new("lock");
    assert_eq!(picture(&mut link), COVERED);
    assert_eq!(click(&mut link, "\"Press me\""), COVERED);
    assert_eq!(keys(&mut link, "a"), COVERED);
    lock.unlock();
    thread::sleep(Duration::from_millis(500));
    assert!(matches!(picture(&mut link), Tell::Picture { .. }));
    let clicked = outline(click(&mut link, "\"Press me\""));
    assert_eq!(clicks(&clicked), 1);
    assert!(!clicked.contains("Typed: a"), "{clicked}");
}

#[test]
fn an_app_out_of_sight_is_seen_where_it_is_and_brought_back_to_click() {
    if !live() {
        return;
    }
    let mut link = Link::new(Vec::new());
    wait_for_probe(&mut link);
    let probe = id("Probe Target");
    // On another workspace, with the person at work in another window.
    umbriel(&["msg", "window-focus", &probe]);
    umbriel(&["msg", "window-move-to-workspace-silent", "--index", "2"]);
    let _cover = Scene::new("cover");
    assert_eq!(window("Probe Target")["visible"], false);
    assert!(matches!(picture(&mut link), Tell::Picture { .. }));
    // Looking at it didn't take the person away from what they were doing.
    assert_eq!(window("Probe Target")["visible"], false);
    assert_eq!(window("Cover")["active"], true);
    assert_eq!(clicks(&outline(click(&mut link, "\"Press me\""))), 1);

    // Minimized, as only a floating window can be.
    umbriel(&["msg", "window-toggle-floating", &probe]);
    umbriel(&["msg", "window-minimize", &probe]);
    thread::sleep(Duration::from_millis(400));
    assert_eq!(window("Probe Target")["visible"], false);
    outline(click(&mut link, "text_field"));
    let typed = outline(keys(&mut link, "b a c k"));
    assert!(typed.contains("Typed: back"), "{typed}");

    // Moved since the last click.
    for at in ["40", "300"] {
        umbriel(&[
            "msg",
            "window-move-to",
            "top_left",
            at,
            at,
            "--window",
            &probe,
        ]);
        let before = clicks(&link.read());
        let after = clicks(&outline(click(&mut link, "\"Press me\"")));
        assert_eq!(after, before + 1, "at {at}");
    }
}

/// Wants `HARLO_DESKTOP_RULES` to keep the probe out of pictures.
#[test]
fn a_window_kept_out_of_pictures_stays_out() {
    if !live() || std::env::var_os("HARLO_DESKTOP_RULES").is_none() {
        return;
    }
    let mut link = Link::new(Vec::new());
    wait_for_probe(&mut link);
    failed(&picture(&mut link), "keeps that window out of pictures");
    assert_eq!(clicks(&outline(click(&mut link, "\"Press me\""))), 1);
}

/// An app that draws its own title bar and shadow, and one from X11.
#[test]
fn a_window_with_a_shadow_of_its_own_is_clicked_where_it_shows() {
    if !live() {
        return;
    }
    let pid = std::env::var("PROBE_PID").expect("private.sh sets PROBE_PID");
    Command::new("kill")
        .arg(pid)
        .status()
        .expect("the probe is ended");
    thread::sleep(Duration::from_millis(500));
    for backend in ["wayland", "x11"] {
        let _old = Scene::with("old", &[("GDK_BACKEND", backend)]);
        let mut link = Link::new(Vec::new());
        let old = window("Old Probe");
        assert_eq!(old["xwayland"], backend == "x11", "{old}");
        assert_eq!(
            clicks(&outline(click(&mut link, "\"Press me\""))),
            1,
            "{backend}, tiled"
        );
        umbriel(&["msg", "window-toggle-floating", &id("Old Probe")]);
        thread::sleep(Duration::from_millis(600));
        assert_eq!(
            clicks(&outline(click(&mut link, "\"Press me\""))),
            2,
            "{backend}, floating: {}",
            window("Old Probe")
        );
        outline(click(&mut link, "text_field"));
        let typed = outline(keys(&mut link, "h e y"));
        assert!(typed.contains("\"hey\""), "{backend}: {typed}");
        assert!(
            matches!(picture(&mut link), Tell::Picture { .. }),
            "{backend}"
        );
    }
}
