//! A native window that shows a browser running in a process of its own.
//!
//! It isn't linked to the browser. Commands come on standard input, one a
//! line, and what happens goes out on standard output as JSON lines, so a
//! script can drive it: see `../lab.py`.

// Rust guideline compliant 2026-10-09

mod frame;
mod helper;

use std::cell::RefCell;
use std::error::Error;
use std::io::BufRead as _;
use std::rc::Rc;
use std::time::Instant;

use browser_wire::{Ask, Tell};
use helper::Helper;
use serde_json::json;
use slint::ComponentHandle as _;

slint::slint! {
    #[edition = "1.19"]
    export component Host inherits Window {
        title: "Harlo · Browser helper lab";
        background: #111720;
        preferred-width: 1160px;
        preferred-height: 840px;
        in property <image> frame;
        in property <string> status: "No browser";
        in property <length> view-width: 720px;
        in property <length> view-height: 720px;
        callback move(int, int);
        callback button(int, int, bool);
        callback wheel(int, int, int);
        callback typed(string);
        Text { x: 24px; y: 24px; text: root.status; color: #a1dbca; font-size: 14px; }
        Rectangle {
            x: 24px; y: 60px;
            width: root.view-width; height: root.view-height;
            background: #1a2332;
            Image { width: 100%; height: 100%; source: root.frame; image-fit: fill; }
            keys := FocusScope {
                key-pressed(event) => { root.typed(event.text); return accept; }
            }
            touch := TouchArea {
                moved => { root.move(self.mouse-x / 1px, self.mouse-y / 1px); }
                pointer-event(event) => {
                    if event.kind == PointerEventKind.down {
                        keys.focus();
                        root.button(self.mouse-x / 1px, self.mouse-y / 1px, true);
                    } else if event.kind == PointerEventKind.up {
                        root.button(self.mouse-x / 1px, self.mouse-y / 1px, false);
                    }
                }
                scroll-event(event) => {
                    root.wheel(self.mouse-x / 1px, self.mouse-y / 1px, event.delta-y / 1px);
                    return accept;
                }
            }
        }
    }
}

/// The window's side of the browser.
struct Lab {
    window: slint::Weak<Host>,
    gpu: Option<frame::Gpu>,
    helper: Option<Helper>,
    /// Which helper the messages must come from; older ones are ignored.
    turn: u64,
    size: (i32, i32, f32),
    opened: Instant,
    frames: u64,
    /// How long taking each frame over took, in microseconds.
    took: Vec<u128>,
    last: Option<frame::Taken>,
}

fn say(what: &serde_json::Value) {
    println!("{what}");
}

impl Lab {
    fn open(&mut self, lab: &Rc<RefCell<Self>>) {
        self.close();
        self.turn += 1;
        self.opened = Instant::now();
        self.frames = 0;
        self.took.clear();
        self.show("Starting the browser…");
        match Helper::start(self.turn, lab) {
            Ok(helper) => {
                say(&json!({"event": "started", "pid": helper.pid()}));
                self.helper = Some(helper);
                let (width, height, scale) = self.size;
                self.ask(&Ask::Size {
                    width,
                    height,
                    scale,
                });
            }
            Err(error) => self.show(&format!("The browser didn't start: {error}")),
        }
    }

    /// Asks the browser to close and lets go of its picture. The helper is
    /// waited for on a thread of its own, and killed if it stays.
    fn close(&mut self) {
        if let Some(helper) = self.helper.take() {
            helper.close();
        }
        self.last = None;
        if let Some(ui) = self.window.upgrade() {
            ui.set_frame(slint::Image::default());
        }
        self.show("No browser");
    }

    fn show(&self, status: &str) {
        if let Some(ui) = self.window.upgrade() {
            ui.set_status(status.into());
        }
    }

    fn ask(&self, ask: &Ask) {
        if let Some(helper) = &self.helper {
            helper.ask(ask);
        }
    }

    /// Takes a message of the helper of `turn`.
    fn tell(&mut self, turn: u64, tell: Option<Tell>, buffer: Option<std::os::fd::OwnedFd>) {
        if turn != self.turn || self.helper.is_none() {
            return;
        }
        let since = self.opened.elapsed().as_millis();
        match tell {
            Some(Tell::Frame(frame)) => {
                let start = Instant::now();
                let taken = match (&self.gpu, buffer) {
                    (Some(gpu), Some(buffer)) => gpu.take(&frame, buffer),
                    _ => Err("No GPU the frames can be shared with".into()),
                };
                self.ask(&Ask::Done(frame.number));
                self.took.push(start.elapsed().as_micros());
                match taken.and_then(|taken| Ok((taken.image()?, taken))) {
                    Ok((image, taken)) => {
                        if let Some(ui) = self.window.upgrade() {
                            ui.set_frame(image);
                        }
                        self.last = Some(taken);
                    }
                    Err(error) => {
                        say(&json!({"event": "unsupported", "why": error.to_string()}));
                        self.close();
                        self.show("The browser can't share its frames on this GPU");
                        return;
                    }
                }
                self.frames += 1;
                if self.frames == 1 {
                    self.show("Live");
                    say(
                        &json!({"event": "first frame", "ms": since, "visible": frame.visible,
                        "coded": [frame.width, frame.height], "modifier": format!("{:#x}", frame.modifier)}),
                    );
                }
            }
            Some(Tell::Ready) => say(&json!({"event": "ready", "ms": since})),
            Some(Tell::NoGpu) => {
                say(&json!({"event": "unsupported", "why": "drawn on the CPU"}));
                self.close();
                self.show("The browser can't share its frames on this GPU");
            }
            Some(Tell::Title(title)) => say(&json!({"event": "title", "title": title})),
            Some(Tell::PageGone(why)) => {
                say(&json!({"event": "page gone", "why": why}));
                self.show("The page crashed");
            }
            Some(Tell::Popup(address)) => say(&json!({"event": "popup", "address": address})),
            Some(Tell::Busy) => {
                say(&json!({"event": "busy"}));
                self.close();
                self.show("Another window uses this browser profile");
            }
            Some(Tell::Closed) => say(&json!({"event": "closed"})),
            // It went away without being asked to.
            None => {
                say(&json!({"event": "helper gone"}));
                self.close();
                self.show("The browser stopped");
            }
        }
    }

    /// Does one line of the script.
    fn command(&mut self, line: &str, lab: &Rc<RefCell<Self>>) -> Result<(), Box<dyn Error>> {
        let mut words = line.split_whitespace();
        let name = words.next().unwrap_or_default();
        let rest: Vec<&str> = words.collect();
        let number = |at: usize| -> Result<i32, Box<dyn Error>> {
            Ok(rest.get(at).ok_or("a number is missing")?.parse()?)
        };
        match name {
            "open" => self.open(lab),
            "close" => self.close(),
            "size" => {
                let scale = rest.get(2).map_or(Ok(1.0), |s| s.parse())?;
                self.size = (number(0)?, number(1)?, scale);
                let (width, height, scale) = self.size;
                if let Some(ui) = self.window.upgrade() {
                    ui.set_view_width(f32::from(i16::try_from(width)?));
                    ui.set_view_height(f32::from(i16::try_from(height)?));
                }
                self.ask(&Ask::Size {
                    width,
                    height,
                    scale,
                });
            }
            "hide" => self.ask(&Ask::Hidden(true)),
            "show" => self.ask(&Ask::Hidden(false)),
            "click" => {
                let (x, y) = (number(0)?, number(1)?);
                self.ask(&Ask::Move { x, y });
                self.ask(&Ask::Button { x, y, down: true });
                self.ask(&Ask::Button { x, y, down: false });
            }
            "type" => rest
                .join(" ")
                .chars()
                .for_each(|letter| self.ask(&Ask::Char(letter))),
            "go" => self.ask(&Ask::Go(rest.join(" "))),
            "forget" => self.ask(&Ask::Forget(rest.join(" "))),
            "clear" => {
                self.close();
                helper::clear();
            }
            "crash-page" => self.ask(&Ask::CrashPage),
            "pixel" => {
                let (x, y) = (u32::try_from(number(0)?)?, u32::try_from(number(1)?)?);
                let pixel = self.last.as_ref().ok_or("no frame")?.pixel(x, y)?;
                say(&json!({"event": "pixel", "rgba": pixel}));
            }
            "stats" => {
                self.took.sort_unstable();
                let at = |part: usize| self.took.get(self.took.len() * part / 100).copied();
                let size = self.last.as_ref().map(frame::Taken::size);
                say(
                    &json!({"event": "stats", "frames": self.frames, "size": size,
                    "take_us": {"p50": at(50), "p95": at(95), "p99": at(99), "max": self.took.last()}}),
                );
                self.frames = 1;
                self.took.clear();
            }
            "quit" => {
                self.close();
                slint::quit_event_loop()?;
            }
            _ => return Err("no such command".into()),
        }
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia".into())
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::default())
        .select()?;
    let ui = Host::new()?;
    let lab = Rc::new(RefCell::new(Lab {
        window: ui.as_weak(),
        gpu: None,
        helper: None,
        turn: 0,
        size: (720, 720, 1.0),
        opened: Instant::now(),
        frames: 0,
        took: Vec::new(),
        last: None,
    }));
    helper::home(&lab);

    let own = Rc::clone(&lab);
    ui.window().set_rendering_notifier(move |state, api| {
        if let (
            slint::RenderingState::RenderingSetup,
            slint::GraphicsAPI::WGPU30 { device, queue, .. },
        ) = (state, api)
        {
            let gpu = frame::Gpu::new(device, queue);
            say(&json!({"event": "window", "gpu": gpu.as_ref().map(frame::Gpu::name)}));
            own.borrow_mut().gpu = gpu;
        }
    })?;
    let own = Rc::clone(&lab);
    ui.on_move(move |x, y| own.borrow().ask(&Ask::Move { x, y }));
    let own = Rc::clone(&lab);
    ui.on_button(move |x, y, down| own.borrow().ask(&Ask::Button { x, y, down }));
    let own = Rc::clone(&lab);
    ui.on_wheel(move |x, y, by| own.borrow().ask(&Ask::Wheel { x, y, by }));
    let own = Rc::clone(&lab);
    ui.on_typed(move |text| {
        text.chars()
            .for_each(|letter| own.borrow().ask(&Ask::Char(letter)));
    });

    std::thread::spawn(|| {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let sent = slint::invoke_from_event_loop(move || {
                helper::with_home(|lab| {
                    let done = lab.borrow_mut().command(&line, lab);
                    if let Err(error) = done {
                        say(&json!({"event": "error", "line": line, "why": error.to_string()}));
                    }
                });
            });
            if sent.is_err() {
                return;
            }
        }
        // Whoever drives it is gone.
        let _ = slint::invoke_from_event_loop(|| {
            helper::with_home(|lab| lab.borrow_mut().close());
            let _ = slint::quit_event_loop();
        });
    });
    ui.run()?;
    lab.borrow_mut().close();
    helper::wait_all();
    Ok(())
}
