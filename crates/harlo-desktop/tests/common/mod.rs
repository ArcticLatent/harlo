//! What the live desktop tests share: a link to a desktop helper, and the
//! probe app's outline read.

// Rust guideline compliant 2026-10-09

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use harlo_desktop::{Action, Ask, Desktop, Tell, serve};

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
