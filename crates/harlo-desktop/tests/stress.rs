//! Real clicks, keys and pictures when the desktop works against them: a
//! window kept on top over the app (as a lock screen or screen saver is on
//! X11), another window taking the keyboard, and the app's window moved.
//!
//! Runs only on the X11 desktop `tools/desktop/private.sh` makes, with
//! `HARLO_DESKTOP_LIVE=1`, with or without a window manager
//! (`HARLO_DESKTOP_WM`); anywhere else it passes without looking.

// Rust guideline compliant 2026-10-09

#![cfg(target_os = "linux")]

#[expect(
    dead_code,
    reason = "each test program uses part of the shared helpers"
)]
mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use harlo_desktop::{Ask, Refusal, Tell};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, InputFocus, Window,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;

use common::{CHAT, Link, PROBE, allowed, clicks, number, outline};

/// The colour of the window put over the app: no app draws this.
const COVER: u32 = 0x00FF_00FF;

/// A window over the whole screen that no window manager moves.
struct Cover {
    conn: RustConnection,
    window: Window,
}

impl Cover {
    fn new() -> Self {
        let (conn, number) = x11rb::connect(None).expect("the X display");
        let screen = &conn.setup().roots[number];
        let (root, width, height) = (screen.root, screen.width_in_pixels, screen.height_in_pixels);
        let window = conn.generate_id().expect("a window id");
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new()
                .background_pixel(COVER)
                .override_redirect(1),
        )
        .expect("the cover is made");
        conn.map_window(window).expect("the cover shows");
        conn.flush().expect("the X display takes it");
        thread::sleep(Duration::from_millis(300));
        Self { conn, window }
    }

    /// Takes the keyboard every few milliseconds until `stop` is set.
    fn steal_keyboard(&self, stop: &AtomicBool) {
        while !stop.load(Ordering::Relaxed) {
            let _ = self
                .conn
                .set_input_focus(InputFocus::PARENT, self.window, x11rb::CURRENT_TIME);
            let _ = self.conn.flush();
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
        thread::sleep(Duration::from_millis(300));
    }
}

/// Whether a PNG in base64 shows the cover's colour anywhere.
fn shows_cover(png: &str) -> bool {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(png)
        .expect("base64");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .expect("a PNG");
    let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
    let frame = reader.next_frame(&mut pixels).expect("a frame");
    let step = frame.color_type.samples();
    pixels[..frame.buffer_size()]
        .chunks_exact(step)
        .any(|pixel| pixel[..3] == [0xFF, 0x00, 0xFF])
}

/// Moves the probe app's window to `x`, `y` on the screen.
fn move_probe(pid: u32, x: i32, y: i32) {
    let (conn, number) = x11rb::connect(None).expect("the X display");
    let root = conn.setup().roots[number].root;
    let atom = conn
        .intern_atom(false, b"_NET_WM_PID")
        .expect("an atom")
        .reply()
        .expect("an atom")
        .atom;
    let owned = |window: Window| {
        conn.get_property(false, window, atom, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32()?.next())
            == Some(pid)
    };
    let mut windows = vec![(root, 0)];
    let mut found = None;
    while let Some((window, depth)) = windows.pop() {
        if owned(window) {
            found = Some(window);
            break;
        }
        if depth < 3 {
            let tree = conn
                .query_tree(window)
                .expect("a tree")
                .reply()
                .expect("a tree");
            windows.extend(tree.children.into_iter().map(|child| (child, depth + 1)));
        }
    }
    let window = found.expect("the probe's window");
    conn.configure_window(window, &ConfigureWindowAux::new().x(x).y(y))
        .expect("the window moves");
    conn.flush().expect("the X display takes it");
    thread::sleep(Duration::from_millis(500));
}

#[test]
fn clicks_keys_and_pictures_hold_up() {
    if std::env::var_os("HARLO_DESKTOP_LIVE").is_none()
        || std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("x11")
    {
        eprintln!("skipped: run inside tools/desktop/private.sh x11 with HARLO_DESKTOP_LIVE=1");
        return;
    }
    let probe: u32 = std::env::var("PROBE_PID")
        .expect("private.sh sets PROBE_PID")
        .parse()
        .expect("PROBE_PID is a process id");
    let mut link = Link::new(Vec::new());
    common::wait_for_probe(&mut link);
    let picture = Ask::Picture {
        app: PROBE.to_owned(),
        allowed: allowed(),
    };

    // A window kept over everything. Whatever the window manager does, a
    // picture never shows that window, and a click it refuses never lands.
    let cover = Cover::new();
    match link.ask(&picture) {
        Tell::Picture { png, .. } => assert!(!shows_cover(&png), "the picture shows the cover"),
        Tell::Refused {
            refusal: Refusal::Covered,
        } => {}
        other => panic!("expected a picture or covered, got {other:?}"),
    }
    let read = link.read();
    let before = clicks(&read);
    let click = Ask::Click {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control: number(&read, "button \"Press me\""),
    };
    match link.ask(&click) {
        Tell::Outline(after) => assert_eq!(clicks(&after.text), before + 1, "{}", after.text),
        Tell::Refused {
            refusal: Refusal::Covered,
        } => assert_eq!(clicks(&link.read()), before, "a refused click landed"),
        other => panic!("expected a click or covered, got {other:?}"),
    }
    eprintln!("cover: handled");

    // Another window takes the keyboard all the time: keys are refused or
    // stop as soon as it does.
    let name = number(&link.read(), "text_field");
    // Under a window manager the cover may keep this click off too.
    let _ = link.ask(&Ask::Click {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control: name,
    });
    let stop = Arc::new(AtomicBool::new(false));
    let typed = thread::scope(|scope| {
        scope.spawn(|| cover.steal_keyboard(&stop));
        thread::sleep(Duration::from_millis(100));
        let typed = link.ask(&Ask::Keys {
            chat: CHAT.to_owned(),
            app: PROBE.to_owned(),
            allowed: allowed(),
            keys: "a b c d e f g h".to_owned(),
        });
        stop.store(true, Ordering::Relaxed);
        typed
    });
    match &typed {
        Tell::Refused {
            refusal: Refusal::Covered,
        } => {}
        Tell::Failed { message } => assert!(message.contains("took the keyboard"), "{message}"),
        other => panic!("keys went on while another window had the keyboard: {other:?}"),
    }
    eprintln!("thief: {typed:?}");
    drop(cover);

    // The app's window elsewhere on the screen: a click still lands on the
    // button, and the picture is of the app.
    move_probe(probe, 700, 380);
    let read = link.read();
    let before = clicks(&read);
    let moved = outline(link.ask(&Ask::Click {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control: number(&read, "button \"Press me\""),
    }));
    assert_eq!(clicks(&moved), before + 1, "{moved}");
    match link.ask(&picture) {
        Tell::Picture { png, width, .. } => {
            assert!(width >= 200 && !shows_cover(&png));
        }
        other => panic!("expected a picture, got {other:?}"),
    }
}
