//! Settings → Local models against a private `harlo-server` among
//! stand-in engines: what the server's computer can run, an engine
//! installed, a model got and served, a search, the context, and the
//! page on a server from before it ran models.
//!
//! The server has scratch `HOME`/`XDG_*` folders; engines, models and
//! build tools are the stand-ins of `harlo-core/tests/standins`, and model
//! servers listen on ports of the test's own.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
#[path = "../../harlo-core/tests/standins/mod.rs"]
mod standins;
mod support;

use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::time::{Duration, Instant};

use harlo::app::{Message, Section, SettingChoice, SheetEvent};
use harlo_core::server::{Client, Connected, Endpoint, LocalServerState, Location, Update};
use server::Sandbox;
use standins::World;
use support::tasks::Tasks;
use support::{Ui, demo, ui_at};

/// How long a step may take.
const WAIT: Duration = Duration::from_secs(60);

/// The window's size: tall, so the whole page is in view.
const WINDOW: (f32, f32) = (1280.0, 1500.0);

/// The window on a private server among stand-in engines.
struct Page {
    /// The window's tasks.
    tasks: Tasks,
    /// The window.
    ui: Ui,
    /// The server's events, which the window hears as the running app
    /// would.
    events: harlo_client::Events,
    /// The server.
    sandbox: Sandbox,
    /// The first of the ports its model servers get.
    ports: u16,
    /// The sites and tools.
    _world: World,
}

/// The window connected to `client`, following `location`.
fn window(client: Client, location: Location) -> Ui {
    let mut app = demo::new_app();
    app.location = location;
    let _ = app.update(Message::Tick(demo::now()));
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client,
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        unattended: true,
        snapshot: demo::snapshot(),
    }))));
    ui_at(app, WINDOW)
}

impl Page {
    /// Settings → Local models, open on a server whose computer is
    /// `computer`, followed as `location`.
    fn open(computer: &str, location: Location) -> Self {
        let tasks = Tasks::new();
        let world = World::start();
        let ports = standins::free_ports();
        let sandbox = tasks.block_on(Sandbox::start_with_env(world.env(computer, ports)));
        let events = tasks
            .block_on(sandbox.client().events())
            .expect("the server's events");
        let ui = window(sandbox.client(), location);
        ui.send(Message::Sheet(SheetEvent::Open(Section::LocalModels)));
        Self {
            tasks,
            ui,
            events,
            sandbox,
            ports,
            _world: world,
        }
    }

    /// Runs the window, with the server's events, until `done` holds.
    ///
    /// # Panics
    ///
    /// Panics with `what` when it doesn't in time.
    fn until(&mut self, what: &str, done: impl Fn(&Ui) -> bool) {
        let deadline = Instant::now() + WAIT;
        loop {
            if self.tasks.until(&self.ui, Duration::from_millis(50), &done) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "waiting for {what}; the page knows {:#?}",
                self.ui.app().local
            );
            let events = &mut self.events;
            let next = self.tasks.block_on(async {
                tokio::time::timeout(Duration::from_millis(50), events.next()).await
            });
            if let Ok(Some(Ok(event))) = next {
                self.ui.send(Message::Server(Update::Event(event)));
            }
        }
    }

    /// Waits until the window shows `text`.
    fn shows(&mut self, text: &str) {
        // What the page cuts off isn't found: it's scrolled through, a
        // step at a time, and from its top again.
        let steps = std::cell::Cell::new(0);
        self.until(text, |ui| {
            if ui.shows(text) {
                return true;
            }
            let step = steps.get();
            steps.set(step + 1);
            ui.scroll_page(if step % 12 == 11 { 40 } else { -1 });
            false
        });
    }

    /// Takes the engine called `name` for the models.
    fn choose_engine(&mut self, name: &str) {
        let at = self
            .ui
            .app()
            .local
            .suited()
            .position(|engine| engine.name == name)
            .expect("an engine that suits");
        self.ui.send(Message::Sheet(SheetEvent::Choose(
            SettingChoice::LocalEngine,
            at,
        )));
    }

    /// How engine `id`'s server stands, as the page knows it.
    fn server_state(&self, id: &str) -> LocalServerState {
        self.ui
            .app()
            .local
            .engine(id)
            .map(|engine| engine.server.state)
            .unwrap_or_default()
    }

    /// The models of provider `provider` in the server's model menu.
    fn provided(&self, provider: &str) -> Vec<String> {
        let client = self.sandbox.client();
        let project = self.sandbox.project_str();
        self.tasks
            .block_on(client.models(&project))
            .expect("the models")
            .into_iter()
            .filter(|model| model.provider_id == provider)
            .map(|model| model.name)
            .collect()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // Model servers outlive the server that started them.
        standins::stop_all_in(&self.sandbox.root().join("home"));
    }
}

#[test]
fn basalt_is_built_given_a_pack_and_served_from_settings() {
    let mut page = Page::open(&standins::big_computer(), Location::Local);
    assert!(page.ui.shows("Hardware"));
    page.shows("NVIDIA GeForce RTX 5090 · 32 GB");
    page.shows("96 GB");
    // Every engine suits this computer: each has its tab.
    page.shows("Ollama");
    for name in ["llama.cpp", "vLLM", "Strata", "Basalt", "NInfer"] {
        assert!(page.ui.shows(name), "{name}");
    }
    // (Under the engine's models, further down the page.)
    page.shows("The other engines");
    page.ui.scroll_page(-80);
    assert!(!page.ui.shows("Not for this computer"));
    page.ui.scroll_page(80);

    // Basalt is built from its source: the button names the version.
    page.choose_engine("Basalt");
    assert_eq!(page.ui.app().preferences.local_engine, "basalt");
    page.shows("Install 0.3.0");
    page.ui.press("Install 0.3.0");
    page.until("Basalt installed", |ui| {
        ui.app()
            .local
            .engine("basalt")
            .is_some_and(|engine| engine.job.is_none() && engine.installed.is_some())
    });
    assert_eq!(
        page.ui
            .app()
            .local
            .engine("basalt")
            .and_then(|e| e.error.clone()),
        None
    );
    assert!(page.ui.shows("Stopped; get a model below and press Serve"));

    // Its packs, a context, then one of them got and served.
    page.shows("Qwen3.8-Flash-Next GSQ-RCO-IQ3_S");
    page.shows("Qwen3.8-Flash-Next GSQ-RCO-IQ4_XS");
    assert!(page.ui.shows("Each is tens of GB to download."));
    assert!(page.ui.shows("Context"));
    let contexts = SettingChoice::LocalContext;
    page.ui
        .send(Message::Sheet(SheetEvent::Choose(contexts, 2)));
    page.until("the context", |ui| {
        ui.app()
            .local
            .engine("basalt")
            .is_some_and(|e| e.context == 131_072)
    });

    page.ui.press("Get");
    page.until("the pack", |ui| !ui.find("Serve").is_empty());
    assert!(
        page.sandbox
            .root()
            .join("data/harlo/models/jesdga__Qwen3.8-Flash-Next-Basalt")
            .join(standins::BASALT_PACK)
            .is_file()
    );
    page.ui.press("Serve");
    let address = format!("Running at 127.0.0.1:{}", page.ports + 4);
    page.shows(&address);
    assert_eq!(page.server_state("basalt"), LocalServerState::Ready);
    assert!(page.ui.shows("Serves"));
    page.until("the pack served", |ui| {
        !ui.find("0 GB to download · runs on the card and RAM together · Served")
            .is_empty()
    });
    // It's in the model menu by itself, under the model's own name.
    assert_eq!(
        page.provided("basalt"),
        ["Qwen3.8-Flash-Next GSQ-RCO-IQ3_S"]
    );

    page.ui.press("Stop");
    page.until("the server stopped", |ui| {
        ui.app().local.engine("basalt").is_some_and(|engine| {
            engine.job.is_none() && engine.server.state == LocalServerState::Stopped
        })
    });
    assert!(page.ui.shows("Stopped"));
    assert_eq!(page.provided("basalt"), Vec::<String>::new());
}

#[test]
fn vllm_is_installed_and_its_models_are_searched() {
    let mut page = Page::open(&standins::big_computer(), Location::Local);
    page.shows("vLLM");
    page.choose_engine("vLLM");
    page.shows("Install 0.99.1");
    page.ui.press("Install 0.99.1");
    // Its steps show while it installs, and it can be stopped.
    page.until("a step of the install", |ui| {
        ui.app()
            .local
            .engine("vllm")
            .and_then(|engine| engine.job.as_ref())
            .is_some_and(|job| job.step.contains("vLLM"))
    });
    assert!(!page.ui.find("Stop").is_empty());
    page.until("vLLM installed", |ui| {
        ui.app()
            .local
            .engine("vllm")
            .is_some_and(|engine| engine.job.is_none() && engine.installed.is_some())
    });
    page.shows("0.99.1");
    page.shows("Qwen3-8B");
    assert!(
        page.ui
            .shows("The most downloaded that fit this computer; search for any other.")
    );
    assert!(!page.ui.shows("Tiny-Chat"));
    // A search finds what isn't offered by itself.
    page.ui.enter("Search", "tiny");
    page.shows("Tiny-Chat");
    assert!(!page.ui.shows("Qwen3-8B"));
    page.ui.enter("Search", "nothing like it");
    page.shows("Nothing by that name that it can serve.");
    page.ui.enter("Search", "");
    page.shows("Qwen3-8B");

    page.ui.press("Get");
    page.until("the model", |ui| !ui.find("Serve").is_empty());
    page.ui.press("Serve");
    page.shows(&format!("Running at 127.0.0.1:{}", page.ports + 2));
    assert_eq!(page.provided("vllm"), ["Qwen3-8B"]);
    page.ui.press("Stop");
    page.until("the server stopped", |ui| {
        ui.app().local.engine("vllm").is_some_and(|engine| {
            engine.job.is_none() && engine.server.state == LocalServerState::Stopped
        })
    });
}

#[test]
fn engines_a_computer_cant_run_say_why_and_arent_offered() {
    let mut page = Page::open(&standins::plain_computer(), Location::Local);
    page.shows("Not for this computer");
    // The two that run on a processor say what to expect of it.
    assert!(page.ui.shows(
        "The easiest: it gets a model by name and does the rest. Runs on the processor \
         here: fine for small models, slow for big ones."
    ));
    // The reasons are further down the page; how far depends on the text's
    // size, so each is scrolled to from the one above it.
    let reach = |from: &str, text: &str| {
        assert!(page.ui.shows(from), "{from:?} shows first");
        for _ in 0..40 {
            if page.ui.shows(text) {
                break;
            }
            page.ui.scroll_page(-1);
        }
        assert!(page.ui.shows(text), "{text:?} shows further down");
    };
    reach("Not for this computer", "Needs an NVIDIA card.");
    reach("Needs an NVIDIA card.", "Needs an NVIDIA RTX 5090.");
    reach(
        "Needs an NVIDIA RTX 5090.",
        "Needs an NVIDIA Blackwell card (RTX 50 series).",
    );
    let suited: Vec<String> = page
        .ui
        .app()
        .local
        .suited()
        .map(|engine| engine.id.clone())
        .collect();
    assert_eq!(suited, ["ollama", "llamacpp"]);
    // An engine chosen on another computer isn't one to get models for.
    assert_eq!(page.ui.app().local_engine(), "ollama");
}

#[test]
fn a_server_on_another_computer_sets_up_that_computer() {
    let mut page = Page::open(
        &standins::big_computer(),
        Location::Ssh {
            target: "buildbox".to_owned(),
        },
    );
    page.shows("Hardware");
    page.shows("NVIDIA GeForce RTX 5090 · 32 GB");
    // Where things are kept is said last.
    page.ui.scroll_page(-80);
    let kept = page.sandbox.root().join("data/harlo");
    assert!(
        page.ui.shows(&format!(
            "Kept in {} on that computer. A model server keeps running after Harlo closes, \
             until it's stopped here, and its models are in the model menu by themselves. \
             Everything that follows this server sees them.",
            kept.display()
        )),
        "where they're kept"
    );
    page.ui.scroll_page(80);
    // The same page works it: an engine installs on the server's side.
    page.choose_engine("Strata");
    page.shows("Install 0.2.9");
    page.ui.press("Install 0.2.9");
    page.until("Strata installed", |ui| {
        ui.app()
            .local
            .engine("strata")
            .is_some_and(|engine| engine.job.is_none() && engine.installed.is_some())
    });
    assert!(page.sandbox.root().join("home/.local/bin/strata").is_file());
}

#[test]
fn a_server_from_before_it_ran_models_says_so() {
    // A server that knows none of the routes.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        for mut socket in listener.incoming().map_while(Result::ok) {
            let mut request = [0_u8; 4096];
            let _ = socket.read(&mut request);
            let body = r#"{"_tag":"NotFoundError","message":"There's no such route."}"#;
            let _ = write!(
                socket,
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let mut tasks = Tasks::new();
    let ui = window(
        Client::new(Endpoint::new(url, None)),
        Location::Ssh {
            target: "oldbox".to_owned(),
        },
    );
    ui.send(Message::Sheet(SheetEvent::Open(Section::LocalModels)));
    let note = "The server Harlo is following is from before it ran models. Update Harlo on \
                its computer to set them up from here.";
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows(note)), "the note");
    assert!(ui.find("Get").is_empty());
}
