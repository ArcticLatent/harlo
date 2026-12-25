//! Desktop control against a real app, on a private desktop.
//!
//! Runs only on the desktop `tools/desktop/private.sh` makes, with
//! `HARLO_DESKTOP_LIVE=1`; anywhere else it passes without looking, so it
//! never reads the user's own apps:
//!
//! ```sh
//! tools/desktop/private.sh wayland env HARLO_DESKTOP_LIVE=1 target/debug/deps/live-…
//! ```

// Rust guideline compliant 2026-10-09

#[expect(
    dead_code,
    reason = "each test program uses part of the shared helpers"
)]
mod common;

use harlo_desktop::{Action, Ask, Refusal, Tell};

use common::{CHAT, Link, PROBE, allowed, number, outline};

#[test]
fn reads_acts_and_refuses_on_a_private_desktop() {
    if std::env::var_os("HARLO_DESKTOP_LIVE").is_none() {
        eprintln!("skipped: run inside tools/desktop/private.sh with HARLO_DESKTOP_LIVE=1");
        return;
    }
    let probe: u32 = std::env::var("PROBE_PID")
        .expect("private.sh sets PROBE_PID")
        .parse()
        .expect("PROBE_PID is a process id");
    let mut link = Link::new(Vec::new());

    // The probe app is listed once it has a window.
    common::wait_for_probe(&mut link);

    // Nothing without the chat's leave, and never the shell.
    let unasked = link.ask(&Ask::Read {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: Vec::new(),
    });
    assert_eq!(
        unasked,
        Tell::Refused {
            refusal: Refusal::NotAllowed
        }
    );
    let shell = link.ask(&Ask::Read {
        chat: CHAT.to_owned(),
        app: "gnome-shell".to_owned(),
        allowed: vec!["gnome-shell".to_owned()],
    });
    assert_eq!(
        shell,
        Tell::Refused {
            refusal: Refusal::OffLimits
        }
    );

    // The outline numbers the controls and hides the password.
    let first = link.read();
    eprintln!("{first}");
    assert!(first.contains("window \"Probe Target\""), "{first}");
    assert!(
        first.contains("password_field \"Password\" (contents hidden)"),
        "{first}"
    );
    assert!(
        !first.contains("hunter2") && !first.contains('•'),
        "{first}"
    );
    let numbered_password = first
        .lines()
        .any(|line| line.trim_start().starts_with('[') && line.contains("password_field"));
    assert!(!numbered_password, "{first}");

    // Pressing and typing through accessibility, the app read again after.
    let press = number(&first, "button \"Press me\"");
    let after = outline(link.act(press, Action::Press));
    assert!(after.contains("Clicked 1 times"), "{after}");
    let name = number(&after, "text_field");
    let typed = outline(link.act(name, Action::SetText("hello".to_owned())));
    assert!(typed.contains("Typed: hello"), "{typed}");
    assert_eq!(
        link.act(9999, Action::Press),
        Tell::Refused {
            refusal: Refusal::NoSuchControl
        }
    );

    // A button replaced since it was read is not pressed.
    let read = link.read();
    let old = number(&read, "button \"Press me\"");
    let mut other = Link::new(Vec::new());
    let elsewhere = other.read();
    outline(other.act(number(&elsewhere, "button \"Rebuild\""), Action::Press));
    assert_eq!(
        link.act(old, Action::Press),
        Tell::Refused {
            refusal: Refusal::Stale
        }
    );
    assert!(link.read().contains("Clicked 1 times"));

    // Another chat's reading doesn't change what this one's numbers name.
    let elsewhere = Ask::Act {
        chat: "ses_2".to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control: 1,
        action: Action::Focus,
    };
    assert_eq!(
        link.ask(&elsewhere),
        Tell::Refused {
            refusal: Refusal::NoSuchControl
        }
    );

    // Pictures, real clicks and real keys, where the desktop has them.
    pictures_clicks_and_keys(&mut link);

    // Harlo's own processes are never read.
    let mut owned = Link::new(vec![probe]);
    assert_eq!(
        owned.ask(&Ask::Read {
            chat: CHAT.to_owned(),
            app: PROBE.to_owned(),
            allowed: allowed(),
        }),
        Tell::Refused {
            refusal: Refusal::NotRunning
        }
    );
}

/// Pictures, real clicks and real keys on X11 and on a compositor that has
/// them; refused as not there on one that hasn't.
fn pictures_clicks_and_keys(link: &mut Link) {
    let sees = harlo_desktop::sees();
    assert_eq!(
        sees,
        ["x11", "umbriel"].contains(&std::env::var("MODE").expect("private.sh sets it").as_str())
    );
    let picture = link.ask(&Ask::Picture {
        app: PROBE.to_owned(),
        allowed: allowed(),
    });
    let read = link.read();
    let press = number(&read, "button \"Press me\"");
    let click = Ask::Click {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control: press,
    };
    let keys = |keys: &str| Ask::Keys {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        keys: keys.to_owned(),
    };
    let not_here = Tell::Refused {
        refusal: Refusal::NotHere,
    };
    if sees {
        match picture {
            Tell::Picture { png, width, height } => {
                assert!(width >= 200 && height >= 100, "{width}x{height}");
                assert!(png.starts_with("iVBORw0KGgo"), "not a PNG");
                // To look at it: the PNG in base64, where this says.
                if let Some(path) = std::env::var_os("HARLO_DESKTOP_PICTURE") {
                    std::fs::write(path, &png).expect("the picture is written");
                }
            }
            other => panic!("expected a picture, got {other:?}"),
        }
        let clicked = outline(link.ask(&click));
        assert!(clicked.contains("Clicked 2 times"), "{clicked}");
        outline(link.ask(&Ask::Click {
            chat: CHAT.to_owned(),
            app: PROBE.to_owned(),
            allowed: allowed(),
            control: number(&clicked, "text_field"),
        }));
        let typed = outline(link.ask(&keys("ctrl+a b y e")));
        assert!(typed.contains("Typed: bye"), "{typed}");
        // Tab moves to the password field, where keys are never typed.
        outline(link.ask(&keys("tab")));
        assert_eq!(
            link.ask(&keys("x")),
            Tell::Refused {
                refusal: Refusal::Secret
            }
        );
        assert_eq!(
            link.ask(&Ask::Keys {
                chat: CHAT.to_owned(),
                app: PROBE.to_owned(),
                allowed: Vec::new(),
                keys: "x".to_owned(),
            }),
            Tell::Refused {
                refusal: Refusal::NotAllowed
            }
        );
    } else {
        assert_eq!(picture, not_here);
        assert_eq!(link.ask(&click), not_here);
        assert_eq!(link.ask(&keys("enter")), not_here);
    }
}
