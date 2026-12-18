//! The file browser's benchmark, on the real window.
//!
//! Usage: `files_bench [results.json]`
//!
//! Opens Harlo's window with a session whose folder lists 3,000 files and
//! folders of many types (`FILES_ROWS` changes the count), the Files panel
//! showing them. No server is involved: the listing is handed to the app as
//! the server would send it. It records
//!
//! - the time from the start of `main` to the first frame, and the process's
//!   memory then;
//! - after a warm-up, 10 s of scrolling the tree, a wheel turn after every
//!   frame, turning round before either end: the time between frames, how
//!   long each took to draw, and the processor time the process used for each
//!   (a display's refresh rate caps the frames, so the last two tell the cost);
//! - how long each of 20 switches between the light and the dark theme takes
//!   to present, and to the next frame;
//! - the memory after the scrolling and after the switches, and how many
//!   file icons were read on the way;
//!
//! writes them to `results.json`, and exits. Run it on a display of its own
//! with a scratch `HOME`, since choosing a theme saves the choice.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use harlo::Driver;
use harlo::app::{App, FilesEvent, Message, Panel, SettingChoice, SheetEvent};
use harlo::ui::{AppWindow, State};
use harlo_core::layout::Layout;
use harlo_core::server::{Client, Connected, Endpoint, FileMatch, Location, Update};
use harlo_core::workspace::{ServerProject, Session, Snapshot, Tokens};
use slint::platform::WindowEvent;
use slint::{ComponentHandle as _, LogicalPosition, RenderingState, Timer, TimerMode};

/// Files and folders in the tree, unless `FILES_ROWS` says otherwise.
const ROWS: usize = 3_000;

/// Pixels scrolled per frame.
const SCROLL_STEP: f32 = 40.0;

/// Frames scrolled one way before turning round: well short of the tree's end.
const TURN_AFTER: usize = 900;

/// Time before measuring, so the first layout and shaping settle.
const WARMUP: Duration = Duration::from_secs(2);

/// How long the tree is scrolled.
const SCROLLING: Duration = Duration::from_secs(10);

/// Theme switches timed, and the time between them.
const SWITCHES: usize = 20;
const SWITCH_EVERY: Duration = Duration::from_millis(250);

/// The window's size.
const WINDOW: (f32, f32) = (1280.0, 900.0);

/// The project folder and the session.
const FOLDER: &str = "/tmp/harlo-files-bench";
const SESSION: &str = "ses_files";

/// Folder names the tree cycles through.
const FOLDERS: &[&str] = &[
    "src",
    "tests",
    "docs",
    "node_modules",
    ".github",
    "assets",
    "scripts",
    "config",
    "public",
    "components",
    "utils",
    "lib",
    "dist",
    "target",
    "images",
    "styles",
    "api",
    "hooks",
    "migrations",
    "benchmarks",
    "vendor",
    "packaging",
    "tools",
    "examples",
    "plain-folder",
];

/// File names used as they are: the kinds a name alone tells.
const NAMES: &[&str] = &[
    "README.md",
    "LICENSE",
    "CHANGELOG.md",
    "Cargo.toml",
    "Cargo.lock",
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "Dockerfile",
    "Makefile",
    ".gitignore",
    ".env",
    ".editorconfig",
    "AGENTS.md",
    "CLAUDE.md",
    "CONTRIBUTING.md",
    "justfile",
    "flake.nix",
    "go.mod",
    "requirements.txt",
    "pyproject.toml",
    "vite.config.ts",
    "eslint.config.js",
    "docker-compose.yml",
    "CMakeLists.txt",
];

/// Extensions the rest of the files cycle through.
const EXTENSIONS: &[&str] = &[
    "rs",
    "py",
    "js",
    "ts",
    "tsx",
    "jsx",
    "json",
    "md",
    "toml",
    "yaml",
    "yml",
    "html",
    "css",
    "scss",
    "go",
    "java",
    "kt",
    "swift",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "rb",
    "php",
    "sh",
    "zsh",
    "fish",
    "lua",
    "vim",
    "sql",
    "xml",
    "svg",
    "png",
    "jpg",
    "gif",
    "pdf",
    "zip",
    "lock",
    "txt",
    "log",
    "ini",
    "slint",
    "vue",
    "svelte",
    "astro",
    "dart",
    "ex",
    "exs",
    "erl",
    "hs",
    "ml",
    "scala",
    "clj",
    "r",
    "jl",
    "zig",
    "nim",
    "pl",
    "ps1",
    "bat",
    "tf",
    "proto",
    "graphql",
    "prisma",
    "wasm",
    "ttf",
    "woff2",
    "mp3",
    "mp4",
    "csv",
    "tex",
    "ipynb",
    "gradle",
    "nix",
    "elm",
    "fs",
    "v",
    "sol",
    "unknown-kind",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Warmup,
    Scroll,
    Themes,
    Done,
}

struct Bench {
    out: String,
    /// When `main` began, and when the first frame was drawn.
    began: Instant,
    first_frame: Option<Instant>,
    phase: Phase,
    last_frame: Option<Instant>,
    /// Frames scrolled the current way, and whether that way is down.
    run: usize,
    down: bool,
    frames: Vec<f64>,
    /// When the frame being drawn began, and how long each took to draw.
    drawing: Option<Instant>,
    draws: Vec<f64>,
    /// The process's processor time when the scrolling began, and what the
    /// scrolling used of it.
    cpu_before: f64,
    cpu_ms: f64,
    /// Each switch's present, and the wait for its frame.
    presents: Vec<f64>,
    switch_frames: Vec<f64>,
    pending_switch: Option<Instant>,
    switched: usize,
    /// Resident megabytes: at the first frame, after scrolling, at the end.
    memory: [f64; 3],
    listed_ms: f64,
}

impl Bench {
    fn scroll_begins(&mut self) {
        self.phase = Phase::Scroll;
        self.last_frame = None;
        self.cpu_before = cpu_ms();
    }

    fn scroll_ends(&mut self) {
        self.phase = Phase::Themes;
        self.last_frame = None;
        self.cpu_ms = cpu_ms() - self.cpu_before;
        self.memory[1] = resident_mb();
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Files and folders in the tree.
fn rows() -> usize {
    std::env::var("FILES_ROWS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(ROWS)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let began = Instant::now();
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "files-bench.json".into());
    let window = AppWindow::new()?;
    let app = App::new(Location::Local, vec![Location::Local], Layout::default());
    let driver = Driver::new(&window, app, WINDOW);
    driver.send(Message::Tick(SystemTime::now()));
    driver.send(connected(snapshot()));
    driver.send(Message::OpenSession(SESSION.into()));
    driver.send(Message::History(SESSION.into(), Ok(Vec::new())));
    driver.send(Message::OpenPanel(Panel::Files));
    let listed = Instant::now();
    driver.send(listing(&driver));
    let listed_ms = ms(listed.elapsed());
    window.show()?;

    let bench = Rc::new(RefCell::new(Bench {
        out,
        began,
        first_frame: None,
        phase: Phase::Warmup,
        last_frame: None,
        run: 0,
        down: true,
        frames: Vec::new(),
        drawing: None,
        draws: Vec::new(),
        cpu_before: 0.0,
        cpu_ms: 0.0,
        presents: Vec::new(),
        switch_frames: Vec::new(),
        pending_switch: None,
        switched: 0,
        memory: [0.0; 3],
        listed_ms,
    }));

    // The request for the folder fails, since nothing listens; the listing
    // is handed over again once that answer is in.
    let relist = driver.clone();
    Timer::single_shot(Duration::from_millis(1_000), move || {
        relist.send(listing(&relist));
    });

    watch_frames(&window, &bench)?;
    let _nudge = keep_scrolling(&window, &bench);
    let _themes = switch_themes(&driver, &bench);
    slint::run_event_loop()?;
    Ok(())
}

/// Measures every frame, then scrolls on while the tree is scrolled.
fn watch_frames(window: &AppWindow, bench: &Rc<RefCell<Bench>>) -> Result<(), String> {
    let frames = Rc::clone(bench);
    let weak = window.as_weak();
    window
        .window()
        .set_rendering_notifier(move |state, _| {
            let now = Instant::now();
            let mut bench = frames.borrow_mut();
            if matches!(state, RenderingState::BeforeRendering) {
                bench.drawing = Some(now);
                return;
            }
            if !matches!(state, RenderingState::AfterRendering) {
                return;
            }
            let drawn = bench
                .drawing
                .take()
                .map(|began| ms(now.duration_since(began)));
            let Some(first) = bench.first_frame else {
                bench.first_frame = Some(now);
                bench.memory[0] = resident_mb();
                return;
            };
            let since = now.duration_since(first);
            if bench.phase == Phase::Warmup && since >= WARMUP {
                bench.scroll_begins();
            } else if bench.phase == Phase::Scroll && since >= WARMUP + SCROLLING {
                bench.scroll_ends();
            }
            match bench.phase {
                Phase::Scroll => {
                    if let Some(last) = bench.last_frame {
                        bench.frames.push(ms(now.duration_since(last)));
                        bench.draws.extend(drawn);
                    }
                    bench.last_frame = Some(now);
                    bench.run += 1;
                    if bench.run >= TURN_AFTER {
                        bench.run = 0;
                        bench.down = !bench.down;
                    }
                    let delta = if bench.down {
                        -SCROLL_STEP
                    } else {
                        SCROLL_STEP
                    };
                    let weak = weak.clone();
                    Timer::single_shot(Duration::ZERO, move || {
                        if let Some(window) = weak.upgrade() {
                            scroll(&window, delta);
                        }
                    });
                }
                Phase::Themes => {
                    if let Some(switched) = bench.pending_switch.take() {
                        bench.switch_frames.push(ms(now.duration_since(switched)));
                    }
                }
                Phase::Warmup | Phase::Done => {}
            }
        })
        .map_err(|e| format!("can't watch frames: {e:?}"))
}

/// Starts the scrolling, and starts it again the other way when a wheel turn
/// drew nothing: the tree was at an end.
fn keep_scrolling(window: &AppWindow, bench: &Rc<RefCell<Bench>>) -> Timer {
    let scrolling = Rc::clone(bench);
    let weak = window.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let mut bench = scrolling.borrow_mut();
        let Some(first) = bench.first_frame else {
            return;
        };
        let since = first.elapsed();
        if bench.phase == Phase::Warmup && since >= WARMUP {
            bench.scroll_begins();
        }
        if bench.phase == Phase::Scroll && since >= WARMUP + SCROLLING {
            bench.scroll_ends();
            return;
        }
        if bench.phase != Phase::Scroll {
            return;
        }
        let stalled = bench
            .last_frame
            .is_none_or(|last| last.elapsed() >= Duration::from_millis(40));
        if stalled {
            // The gap isn't a slow frame.
            if bench.last_frame.take().is_some() {
                bench.down = !bench.down;
                bench.run = 0;
            }
            let delta = if bench.down {
                -SCROLL_STEP
            } else {
                SCROLL_STEP
            };
            drop(bench);
            scroll(&window, delta);
        }
    });
    timer
}

/// Switches between the light and the dark theme once the scrolling is over,
/// then writes the results and quits.
/// The Appearance setting's options for a light and a dark window.
const LIGHT: usize = 1;
const DARK: usize = 2;

fn switch_themes(driver: &Driver, bench: &Rc<RefCell<Bench>>) -> Timer {
    let switching = Rc::clone(bench);
    let driver = driver.clone();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, SWITCH_EVERY, move || {
        let (phase, switched) = {
            let bench = switching.borrow();
            (bench.phase, bench.switched)
        };
        if phase != Phase::Themes {
            return;
        }
        if switched == SWITCHES {
            let mut bench = switching.borrow_mut();
            bench.phase = Phase::Done;
            bench.memory[2] = resident_mb();
            write_results(&bench);
            let _ = slint::quit_event_loop();
            return;
        }
        // Light, then dark again: a fixed appearance, so the theme does change.
        let appearance = if switched % 2 == 0 { LIGHT } else { DARK };
        let began = Instant::now();
        driver.send(Message::Sheet(SheetEvent::Choose(
            SettingChoice::Appearance,
            appearance,
        )));
        let mut bench = switching.borrow_mut();
        bench.presents.push(ms(began.elapsed()));
        bench.pending_switch = Some(began);
        bench.switched += 1;
    });
    timer
}

/// A wheel turn over the Files panel: positive goes up.
fn scroll(window: &AppWindow, delta: f32) {
    let state = window.global::<State>();
    let size = window
        .window()
        .size()
        .to_logical(window.window().scale_factor());
    let x = size.width - state.get_panel_width() / 2.0;
    let _ = window
        .window()
        .dispatch_event_with_result(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(x, size.height / 2.0),
            delta_x: 0.0,
            delta_y: delta,
        });
}

/// The process's resident memory, in megabytes.
fn resident_mb() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|kb| kb.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

/// The processor time the process has used, in milliseconds, in user and
/// system mode and on every thread.
fn cpu_ms() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    // After the command's name, which may hold spaces: fields 14 and 15 of
    // the line are the 12th and 13th here.
    let fields: Vec<&str> = stat
        .rsplit_once(')')
        .map_or("", |(_, rest)| rest)
        .split_whitespace()
        .collect();
    let ticks = |at: usize| {
        fields
            .get(at)
            .and_then(|f| f.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    // Linux counts in hundredths of a second on every platform Harlo runs on.
    (ticks(11) + ticks(12)) * 10.0
}

/// The folder's entries, as the server would list them: folders, files known
/// by their names, and files of every extension in turn.
fn listing(driver: &Driver) -> Message {
    let root = driver.app().file_tree().0;
    let count = rows();
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let (path, directory) = match i % 10 {
            0 => (format!("{}-{i}", FOLDERS[i / 10 % FOLDERS.len()]), true),
            1 => (
                FOLDERS[i / 10 % FOLDERS.len()].to_owned() + &format!("{i}"),
                true,
            ),
            2 if i / 10 < NAMES.len() => (NAMES[i / 10].to_owned(), false),
            _ => (
                format!("file_{i}.{}", EXTENSIONS[i % EXTENSIONS.len()]),
                false,
            ),
        };
        entries.push(FileMatch { path, directory });
    }
    // The folders' own names, once each, so their icons are in the tree too.
    for folder in FOLDERS {
        entries.push(FileMatch {
            path: (*folder).to_owned(),
            directory: true,
        });
    }
    Message::Files(FilesEvent::Listed {
        root,
        folder: String::new(),
        entries: Ok(entries),
        ignored: HashSet::new(),
    })
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// One project with the one session.
fn snapshot() -> Snapshot {
    let now = now_ms();
    Snapshot {
        projects: vec![ServerProject {
            id: "p_files".into(),
            directory: FOLDER.into(),
            name: None,
            git: true,
            color: None,
            icon: None,
            start: None,
            active: 0,
        }],
        worktrees: HashMap::from([("p_files".to_owned(), vec![FOLDER.to_owned()])]),
        sessions: vec![Session {
            id: SESSION.into(),
            title: Some("Files".into()),
            directory: FOLDER.into(),
            project_id: "p_files".into(),
            parent_id: None,
            agent: Some("build".into()),
            model: None,
            created: now,
            updated: now,
            archived: None,
            idle: None,
            outcome: None,
            revert: None,
            permissions: Vec::new(),
            cost: 0.0,
            tokens: Tokens::default(),
        }],
        active: Vec::new(),
        permissions: Vec::new(),
        forms: Vec::new(),
    }
}

/// The update a connection sends once it has loaded `snapshot`; nothing listens at its address.
fn connected(snapshot: Snapshot) -> Message {
    Message::Server(Update::Connected(Arc::new(Connected {
        client: Client::new(Endpoint::new("http://127.0.0.1:9", None)),
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        unattended: true,
        snapshot,
    })))
}

fn write_results(bench: &Bench) {
    let first = bench
        .first_frame
        .map_or(0.0, |at| ms(at.duration_since(bench.began)));
    #[expect(clippy::cast_precision_loss, reason = "a few thousand frames")]
    let frames = bench.frames.len().max(1) as f64;
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"rows\":{},\"first_frame_ms\":{first:.1},\"listing_ms\":{:.2},\
         \"memory_mb\":{{\"first_frame\":{:.1},\"after_scroll\":{:.1},\"after_themes\":{:.1}}},\
         \"scroll_frame_ms\":{},\"scroll_draw_ms\":{},\"scroll_cpu_ms_per_frame\":{:.3},\
         \"theme_present_ms\":{},\"theme_to_frame_ms\":{},\"icons_read\":{}}}",
        rows(),
        bench.listed_ms,
        bench.memory[0],
        bench.memory[1],
        bench.memory[2],
        stats(&bench.frames),
        stats(&bench.draws),
        bench.cpu_ms / frames,
        stats(&bench.presents),
        stats(&bench.switch_frames),
        harlo::file_icons::read_count(),
    );
    println!("{out}");
    if let Err(e) = std::fs::write(&bench.out, out) {
        eprintln!("could not write results: {e}");
    }
}

fn stats(values: &[f64]) -> String {
    if values.is_empty() {
        return "null".into();
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let pick = |q: f64| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a small positive index from a quantile"
        )]
        let i = ((v.len() - 1) as f64 * q).round() as usize;
        v[i]
    };
    #[expect(clippy::cast_precision_loss, reason = "a few thousand samples")]
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    format!(
        "{{\"n\":{},\"mean\":{mean:.3},\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.2}}}",
        v.len(),
        pick(0.5),
        pick(0.95),
        pick(0.99),
        pick(1.0),
    )
}
