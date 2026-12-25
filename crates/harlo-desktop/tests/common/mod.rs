//! What the live desktop tests share: a link to a desktop helper, and the
//! probe app's outline read.

// Rust guideline compliant 2026-10-09

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use harlo_desktop::{Action, Ask, Desktop, How, Over, Tell, serve};

/// The probe app's name, as the system lists it.
pub const PROBE: &str = "python3";

/// A link to a desktop helper served on a thread of this test.
pub struct Link {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Link {
    pub fn new(owners: Vec<u32>) -> Self {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        let input = theirs.try_clone().expect("the socket clones");
        thread::spawn(move || {
            let mut desktop = Desktop::new(owners);
            serve(input, theirs, &mut desktop)
        });
        Self {
            reader: BufReader::new(ours.try_clone().expect("the socket clones")),
            writer: ours,
        }
    }

    pub fn ask(&mut self, ask: &Ask) -> Tell {
        let mut line = serde_json::to_vec(ask).expect("an ask is JSON");
        line.push(b'\n');
        self.writer.write_all(&line).expect("the helper reads");
        let mut answer = String::new();
        self.reader
            .read_line(&mut answer)
            .expect("the helper answers");
        serde_json::from_str(&answer).expect("the answer is a tell")
    }

    pub fn read(&mut self) -> String {
        outline(self.ask(&Ask::Read {
            chat: CHAT.to_owned(),
            app: PROBE.to_owned(),
            allowed: allowed(),
        }))
    }

    pub fn act(&mut self, control: u32, action: Action) -> Tell {
        self.ask(&Ask::Act {
            chat: CHAT.to_owned(),
            app: PROBE.to_owned(),
            allowed: allowed(),
            control,
            action,
        })
    }
}

/// A real click on control `control` of the probe.
pub fn click(control: u32, how: How) -> Ask {
    Ask::Click {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control,
        how,
    }
}

/// Control `from` of the probe dragged onto `to`.
pub fn drag(from: u32, to: u32) -> Ask {
    Ask::Drag {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        from,
        to,
    }
}

/// The mouse wheel turned over a part of the probe.
pub fn scroll(over: Over, up: bool) -> Ask {
    Ask::Scroll {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        over,
        up,
    }
}

/// What the probe says the mouse did last.
pub fn mouse(outline: &str) -> &str {
    let (_, said) = outline.split_once("Mouse: ").expect("the mouse is told of");
    said.split(['"', '\n']).next().unwrap_or_default()
}

/// Every use of the mouse on the probe, each seen by the app itself.
pub fn uses_the_mouse(link: &mut Link) {
    let read = link.read();
    let on = |name: &str| number(&read, &format!("button \"{name}\""));
    let (spot, card, tray) = (on("Spot"), on("Card"), on("Tray"));
    for (ask, does) in [
        (click(spot, How::Right), "right click"),
        (click(spot, How::Twice), "double click"),
        (drag(card, tray), "card dropped"),
        // Dropped where nothing takes it.
        (drag(card, spot), "not dropped"),
    ] {
        let after = outline(link.ask(&ask));
        assert_eq!(mouse(&after), does, "{ask:?}: {after}");
    }
    // What a right click opens can be picked from.
    let menu = click(on("More"), How::Right);
    let open = outline(link.ask(&menu));
    let paint = Ask::Act {
        chat: CHAT.to_owned(),
        app: PROBE.to_owned(),
        allowed: allowed(),
        control: number(&open, "\"Paint\""),
        action: Action::Press,
    };
    assert_eq!(mouse(&outline(link.ask(&paint))), "menu Paint");
    let open = outline(link.ask(&menu));
    match link.ask(&click(number(&open, "\"Fold\""), How::Once)) {
        // A menu's place isn't told everywhere.
        Tell::Failed { message } => eprintln!("a click in a menu: {message}"),
        clicked => assert_eq!(mouse(&outline(clicked)), "menu Fold"),
    }
    eprintln!("a menu: picked from");

    // Right after a drop the next use counts as well, be it a click...
    let press = click(on("Press me"), How::Once);
    let before = clicks(&read);
    assert_eq!(clicks(&outline(link.ask(&press))), before + 1);
    // ... or the wheel.
    outline(link.ask(&drag(card, tray)));
    let after = outline(link.ask(&scroll(Over::Window, false)));
    assert!(mouse(&after).starts_with("scrolled to"), "{after}");
    outline(link.ask(&scroll(Over::Window, true)));

    let first = on("First line");
    let mut far = 0;
    for (over, up) in [
        (Over::Window, false),
        (Over::Window, false),
        (Over::Window, true),
    ] {
        let after = outline(link.ask(&scroll(over, up)));
        let now: i32 = mouse(&after)
            .strip_prefix("scrolled to ")
            .and_then(|far| far.parse().ok())
            .unwrap_or_else(|| panic!("nothing scrolled: {after}"));
        assert_eq!(now < far, up, "from {far} to {now}");
        far = now;
    }
    outline(link.ask(&scroll(Over::Window, true)));
    outline(link.ask(&scroll(Over::Control(first), false)));

    // A place on the person's screen may be any app's.
    assert!(matches!(
        link.ask(&scroll(Over::Point(10, 10), true)),
        Tell::Refused { .. }
    ));
    // Nor is anything dragged onto itself.
    assert!(matches!(link.ask(&drag(card, card)), Tell::Failed { .. }));
}

/// The chat the asks are for.
pub const CHAT: &str = "ses_1";

pub fn allowed() -> Vec<String> {
    vec![PROBE.to_owned()]
}

pub fn outline(tell: Tell) -> String {
    match tell {
        Tell::Outline(outline) => outline.text,
        other => panic!("expected an outline, got {other:?}"),
    }
}

/// The number of the control whose line contains `part`.
pub fn number(outline: &str, part: &str) -> u32 {
    let line = outline
        .lines()
        .find(|line| line.contains(part))
        .unwrap_or_else(|| panic!("no line with {part:?} in\n{outline}"));
    let start = line.find('[').expect("a numbered line") + 1;
    let end = line.find(']').expect("a numbered line");
    line[start..end].parse().expect("a number")
}

/// Waits until the probe app is listed with its window.
pub fn wait_for_probe(link: &mut Link) {
    let started = Instant::now();
    loop {
        if let Tell::Apps { apps } = link.ask(&Ask::Apps)
            && apps
                .iter()
                .any(|app| app.name == PROBE && app.windows == ["Probe Target"])
        {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(15), "no probe app");
        thread::sleep(Duration::from_millis(250));
    }
}

/// How many times the probe's button was pressed, as `outline` shows.
pub fn clicks(outline: &str) -> u32 {
    let at = outline.find("Clicked ").expect("the count shows") + "Clicked ".len();
    outline[at..]
        .split(' ')
        .next()
        .and_then(|count| count.parse().ok())
        .expect("a count")
}
