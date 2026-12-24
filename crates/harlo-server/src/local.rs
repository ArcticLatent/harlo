//! Models run on the computer the server is on: its engines, their
//! installs, the models they can serve and the servers Harlo starts for
//! them.
//!
//! The server owns all of it, so every client sees the same engines and
//! a window that follows this server from another computer sets up this
//! one. An engine's server runs in a process group of its own: it keeps
//! running when a window closes and when this server restarts, until it's
//! stopped in Settings. A server that answers is a provider of its own,
//! named after its engine, with the models it lists.
//!
//! One thing happens to an engine at a time: installing it, getting a
//! model, or starting its server. Each is a job clients follow through
//! `local.updated` events and the state they then read.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use harlo_core::download::Download;
use harlo_core::local_models::{
    Build, Card, Computer, Engine, Engines, Install, Installed, Launch, Maker, ModelFiles, Offer,
    Platform, Release, Served, Serving, Steady, Suit, answers, base_url, fetch_all, free_port,
    log_status, log_tail, ninfer_build_serves, offers, ollama_models, ollama_pull, served,
    stop_group,
};
use harlo_engine::{ModelSpec, ProviderSpec};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::server::{Refusal, Server, lock};

/// The file the servers' records are kept in, in the engines' folder.
const RECORDS: &str = "servers.json";

/// The environment variable that names a computer to offer engines and
/// models for in place of this one, as JSON, for tests: an NVIDIA `card`
/// (`name`, `vramGb`, `compute`) or none, `ramGb`, the `driver`'s major
/// version, and whether it's a `mac`.
const COMPUTER_ENV: &str = "HARLO_LOCAL_COMPUTER";

/// The environment variable that names the first of the ports model
/// servers are put on in place of their engines' usual ones, for tests, so
/// they never meet a server the person runs.
const PORTS_ENV: &str = "HARLO_LOCAL_PORT_BASE";

/// How long a server gets to answer after it starts, by how long its
/// engine takes to load a model.
const fn start_wait(engine: Engine) -> Duration {
    match engine {
        Engine::Ollama | Engine::LlamaCpp => Duration::from_mins(3),
        Engine::Vllm | Engine::Basalt | Engine::Ninfer | Engine::Mlx => Duration::from_mins(20),
        // It downloads its model, tens of GB, the first time.
        Engine::Strata => Duration::from_hours(12),
    }
}

/// How often a starting server is asked whether it answers.
const START_TICK: Duration = Duration::from_millis(500);

/// How often the running servers are asked whether they still answer.
const WATCH_TICK: Duration = Duration::from_secs(5);

/// How long the engines' newest releases stand before they're asked for
/// again.
const RELEASES_STAND: Duration = Duration::from_mins(10);

/// How an engine's server stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Standing {
    /// Not running.
    #[default]
    Stopped,
    /// Started; it hasn't answered yet.
    Starting,
    /// Harlo started it and it answers.
    Ready,
    /// It answers, but Harlo didn't start it.
    Elsewhere,
    /// It stopped, or never answered.
    Failed(String),
}

impl Standing {
    /// Its name in the API.
    fn id(&self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Elsewhere => "elsewhere",
            Self::Failed(_) => "failed",
        }
    }

    /// Whether the server answers.
    fn answers(&self) -> bool {
        matches!(self, Self::Ready | Self::Elsewhere)
    }
}

/// What is happening to an engine.
#[derive(Debug)]
struct Job {
    /// What kind of work it is: `install`, `get`, `start` or `stop`.
    kind: &'static str,
    /// The model it's for, when it's for one.
    model: String,
    /// What is being done.
    step: String,
    /// How far it is, from 0 to 1, when known.
    progress: Option<f64>,
    /// What it last said.
    detail: String,
    /// Stops it.
    cancel: CancellationToken,
}

/// What is kept of an engine's server across restarts of this server.
#[derive(Debug, Clone, Default, PartialEq)]
struct Record {
    /// Whether it's meant to run.
    on: bool,
    /// The port it was last started on; 0 before it ever was.
    port: u16,
    /// The process that leads its group; 0 when Harlo holds none.
    pid: u32,
    /// When that process started, as the kernel counts, to tell it from
    /// another that got its number since.
    born: u64,
    /// The context chosen for it, in tokens; `None` for the engine's own.
    context: Option<u32>,
    /// The model it serves.
    serving: Option<Serving>,
}

impl Record {
    /// The record as the file keeps it.
    fn json(&self) -> Value {
        let serving = self.serving.as_ref().map(|s| {
            json!({
                "model": s.model, "title": s.title, "servedAs": s.served_as,
                "path": s.path, "repo": s.repo, "family": s.family, "fitting": s.fitting,
            })
        });
        json!({
            "on": self.on, "port": self.port, "pid": self.pid, "born": self.born,
            "context": self.context, "serving": serving,
        })
    }

    /// The record the file kept as `v`.
    fn read(v: &Value) -> Self {
        let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let serving = v["serving"].as_object().map(|_| {
            let s = &v["serving"];
            Serving {
                model: text(&s["model"]),
                title: text(&s["title"]),
                served_as: text(&s["servedAs"]),
                path: s["path"].as_str().map(PathBuf::from),
                repo: text(&s["repo"]),
                family: text(&s["family"]),
                fitting: number(&s["fitting"]).unwrap_or(0),
            }
        });
        Self {
            on: v["on"] == true,
            port: v["port"]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .unwrap_or(0),
            pid: number(&v["pid"]).unwrap_or(0),
            born: v["born"].as_u64().unwrap_or(0),
            context: number(&v["context"]),
            serving,
        }
    }
}

/// An engine, as the server knows it.
#[derive(Debug, Default)]
struct Known {
    /// Whether the computer can run it, once looked at.
    suit: Option<Suit>,
    /// The engine as installed.
    installed: Option<Installed>,
    /// Its newest release, once asked.
    latest: Option<Result<Release, String>>,
    /// What is happening to it.
    job: Option<Job>,
    /// Why the last job failed.
    error: Option<String>,
    /// How its server stands.
    standing: Standing,
    /// The server's process, when this server started it.
    child: Option<tokio::process::Child>,
    /// The engine's own way to stop its server, when it has one.
    stopper: Option<Launch>,
    /// What is kept of its server.
    record: Record,
    /// The models its server lists.
    models: Vec<Served>,
    /// Every model it has been offered, by any search, each as it was
    /// last listed.
    ///
    /// Not the last list alone: two lists asked for one after the other
    /// can end in the other order, and a model shown from the first must
    /// still be one that can be got.
    offered: Vec<Offer>,
    /// The models Ollama has, by name.
    pulled: Vec<String>,
    /// How many jobs on it have ended: a client that listed its models
    /// before lists them again.
    ended: u64,
}

/// Local models' state.
#[derive(Debug, Default)]
struct State {
    /// Where engines are installed; `None` without a data folder.
    engines: Option<Engines>,
    /// Where models are kept.
    files: Option<ModelFiles>,
    /// The computer, once looked at.
    computer: Option<Computer>,
    /// Whether it's being looked at.
    looking: bool,
    /// Each engine.
    known: HashMap<Engine, Known>,
    /// When the newest releases were last asked for.
    asked: Option<Instant>,
    /// Whether the servers are being watched.
    watched: bool,
    /// Whether the records were read from their file.
    read: bool,
    /// The first of the ports to use in place of the engines' usual ones.
    ports: Option<u16>,
}

/// Models run on the server's computer.
#[derive(Debug, Default)]
pub(crate) struct Local {
    /// Everything known of them.
    state: Mutex<State>,
}

impl State {
    /// `engine`, as known.
    fn of(&mut self, engine: Engine) -> &mut Known {
        self.known.entry(engine).or_default()
    }

    /// The port `engine`'s server is on, or would start on.
    fn port(&mut self, engine: Engine) -> u16 {
        match self.of(engine).record.port {
            0 => self.usual_port(engine),
            port => port,
        }
    }

    /// The port `engine`'s server starts on unless it's taken.
    fn usual_port(&self, engine: Engine) -> u16 {
        let place = Engine::ALL.iter().position(|e| *e == engine);
        self.ports
            .zip(place.and_then(|place| u16::try_from(place).ok()))
            .map_or_else(
                || engine.port(),
                |(first, place)| first.saturating_add(place),
            )
    }

    /// Reads the folders and the servers' records, the first time.
    fn open(&mut self) {
        if self.read {
            return;
        }
        self.read = true;
        self.ports = std::env::var(PORTS_ENV).ok().and_then(|p| p.parse().ok());
        self.engines = Engines::user();
        self.files = ModelFiles::user();
        let Some(engines) = &self.engines else {
            return;
        };
        let kept: Value = std::fs::read_to_string(engines.folder().join(RECORDS))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let engines = engines.clone();
        for engine in Engine::ALL {
            let known = self.of(engine);
            known.record = Record::read(&kept[engine.id()]);
            known.installed = engines.installed(engine);
        }
    }

    /// Writes the servers' records to their file.
    fn keep(&self) {
        let Some(engines) = &self.engines else {
            return;
        };
        let records: serde_json::Map<String, Value> = Engine::ALL
            .iter()
            .filter_map(|engine| {
                let known = self.known.get(engine)?;
                (known.record != Record::default())
                    .then(|| (engine.id().to_owned(), known.record.json()))
            })
            .collect();
        let file = engines.folder().join(RECORDS);
        let written = std::fs::create_dir_all(engines.folder()).and_then(|()| {
            // In one step: a half-written file would lose every record.
            let mut part = tempfile::NamedTempFile::new_in(engines.folder())?;
            let text = serde_json::to_string_pretty(&records).unwrap_or_default();
            std::io::Write::write_all(&mut part, text.as_bytes())?;
            part.persist(&file)?;
            Ok(())
        });
        if let Err(e) = written {
            tracing::warn!(name: "local.records.failed", file = %file.display(), error = %e, "couldn't keep the model servers' records in {{file}}: {{error}}");
        }
    }

    /// Where `engine`'s server's output goes.
    fn log(&self, engine: Engine) -> PathBuf {
        let logs = self.engines.as_ref().map_or_else(
            || PathBuf::from("logs"),
            |engines| {
                engines
                    .folder()
                    .parent()
                    .map_or_else(|| engines.folder().join("logs"), |data| data.join("logs"))
            },
        );
        logs.join(format!("{}.log", engine.id()))
    }
}

/// The computer `HARLO_LOCAL_COMPUTER` describes, when it names one.
fn stand_in_computer() -> Option<Computer> {
    let text = std::env::var(COMPUTER_ENV).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let card = v["card"].as_object().map(|_| Card {
        name: v["card"]["name"].as_str().unwrap_or_default().to_owned(),
        vram_gb: v["card"]["vramGb"].as_f64().unwrap_or(0.0),
        compute: v["card"]["compute"].as_str().unwrap_or_default().to_owned(),
    });
    let driver = v["driver"].as_u64().and_then(|d| u32::try_from(d).ok());
    let mut computer = Computer::with_card(
        card,
        v["ramGb"].as_f64().unwrap_or(16.0),
        driver.unwrap_or(0),
    );
    computer.disk_free_gb = v["diskGb"].as_f64();
    if v["mac"].as_bool() == Some(true) {
        // A Mac with an Apple processor, whose graphics share its memory.
        computer.mac = true;
        computer.arm = true;
        computer.maker = Maker::Apple;
        computer.build = Build::Metal;
        computer.gpu = Some("Apple M4 Max".to_owned());
        computer.vram_gb = Some(computer.ram_gb);
    }
    Some(computer)
}

/// What the API calls `engine` unknown by.
fn engine_of(id: &str) -> Result<Engine, Refusal> {
    Engine::from_id(id).ok_or_else(|| Refusal::NotFound(format!("There's no engine {id}.")))
}

impl Server {
    /// Tells clients something about local models changed.
    fn local_changed(&self) {
        self.emit("local.updated", json!({}), None, None);
    }

    /// Tells clients the providers changed: a model server came or went.
    fn local_providers_changed(&self) {
        self.emit("provider.updated", json!({}), None, None);
    }

    /// Changes what is known of `engine`'s job, if it has one, and tells
    /// clients.
    fn local_job(&self, engine: Engine, change: impl FnOnce(&mut Job)) {
        if let Some(job) = &mut lock(&self.local.state).of(engine).job {
            change(job);
        }
        self.local_changed();
    }

    /// Ends `engine`'s job, with why it failed when it did.
    fn local_job_over(&self, engine: Engine, failed: Option<String>) {
        let mut state = lock(&self.local.state);
        let known = state.of(engine);
        known.job = None;
        known.error = failed;
        known.ended += 1;
        drop(state);
        self.local_changed();
    }

    /// Starts a job of `kind` on `engine` for `model`; refuses while it
    /// has another.
    fn local_begin(
        &self,
        engine: Engine,
        kind: &'static str,
        model: &str,
        step: &str,
    ) -> Result<CancellationToken, Refusal> {
        let cancel = CancellationToken::new();
        let mut state = lock(&self.local.state);
        let known = state.of(engine);
        if known.job.is_some() {
            return Err(Refusal::Settled(format!(
                "{} is busy; wait for that or stop it.",
                engine.name()
            )));
        }
        known.error = None;
        known.job = Some(Job {
            kind,
            model: model.to_owned(),
            step: step.to_owned(),
            progress: None,
            detail: String::new(),
            cancel: cancel.clone(),
        });
        drop(state);
        self.local_changed();
        Ok(cancel)
    }

    /// Looks at the computer the first time, and at what's installed, what
    /// answers and what's newest each time. Clients hear when more is
    /// known.
    pub(crate) fn local_look(self: &Arc<Self>) {
        let detect = {
            let mut state = lock(&self.local.state);
            state.open();
            let detect = state.computer.is_none() && !state.looking;
            state.looking |= detect;
            if let Some(engines) = state.engines.clone() {
                for engine in Engine::ALL {
                    state.of(engine).installed = engines.installed(engine);
                }
            }
            detect
        };
        let server = Arc::clone(self);
        tokio::spawn(async move {
            if detect {
                let looked = tokio::task::spawn_blocking(|| {
                    let computer = stand_in_computer().unwrap_or_else(Computer::detect);
                    let suits = Engine::ALL.map(|engine| (engine, engine.suits(&computer)));
                    (computer, suits)
                })
                .await;
                let mut state = lock(&server.local.state);
                state.looking = false;
                if let Ok((computer, suits)) = looked {
                    // Releases are picked for the computer looked at: a
                    // stand-in is a PC or a Mac, whatever this one is. A
                    // PC's processor stays this one's, which runs them.
                    let platform = Platform {
                        mac: computer.mac,
                        arm: if computer.mac {
                            computer.arm
                        } else {
                            Platform::this().arm
                        },
                    };
                    state.engines = state.engines.take().map(|engines| engines.on(platform));
                    state.computer = Some(computer);
                    for (engine, suit) in suits {
                        state.of(engine).suit = Some(suit);
                    }
                }
            }
            server.local_changed();
            server.local_ask_releases().await;
            for engine in Engine::ALL {
                server.local_check(engine).await;
            }
            server.local_changed();
        });
    }

    /// Asks for the newest release of every engine that suits the
    /// computer, unless that was asked a short while ago.
    async fn local_ask_releases(self: &Arc<Self>) {
        let (engines, build, wanted) = {
            let mut state = lock(&self.local.state);
            let fresh = state.asked.is_some_and(|at| at.elapsed() < RELEASES_STAND);
            let (Some(engines), Some(computer)) = (state.engines.clone(), &state.computer) else {
                return;
            };
            let build = computer.build;
            let wanted: Vec<Engine> = Engine::ALL
                .into_iter()
                .filter(|engine| {
                    let known = state.known.get(engine);
                    let suits = known.and_then(|k| k.suit.as_ref()).is_some_and(Suit::runs);
                    let failed = known.is_some_and(|k| matches!(k.latest, Some(Err(_)) | None));
                    suits && (!fresh || failed)
                })
                .collect();
            if !wanted.is_empty() {
                state.asked = Some(Instant::now());
            }
            (engines, build, wanted)
        };
        let asked = wanted.into_iter().map(|engine| {
            let engines = engines.clone();
            async move { (engine, engines.latest(engine, build).await) }
        });
        for (engine, latest) in futures_util::future::join_all(asked).await {
            lock(&self.local.state).of(engine).latest = Some(latest);
        }
    }

    /// Sees whether `engine`'s server answers, when no job is starting or
    /// stopping it: one that answers is running, started here or not.
    async fn local_check(self: &Arc<Self>, engine: Engine) {
        let (port, ours, busy, seen) = {
            let mut state = lock(&self.local.state);
            let port = state.port(engine);
            let known = state.of(engine);
            let record = &known.record;
            let ours =
                record.pid != 0 && harlo_core::process::born(record.pid) == Some(record.born);
            let seen = (record.pid, record.on);
            (port, ours || record.on, known.job.is_some(), seen)
        };
        if busy {
            return;
        }
        // Only Ollama and llama.cpp are told by their port alone: another
        // program may listen where a different engine's server would.
        if !ours && !engine.known_by_port() {
            return;
        }
        let up = answers(engine, port).await;
        let models = if up {
            served(engine, port).await
        } else {
            Vec::new()
        };
        let pulled = if up && engine == Engine::Ollama {
            ollama_models(&base_url(port)).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let changed = {
            let mut state = lock(&self.local.state);
            let log = state.log(engine);
            let known = state.of(engine);
            // It was started or stopped while this asked: what was found
            // is of the server before.
            if known.job.is_some() || (known.record.pid, known.record.on) != seen {
                return;
            }
            let before = known.standing.answers();
            known.standing = match (up, ours) {
                (true, true) => Standing::Ready,
                (true, false) => Standing::Elsewhere,
                (false, _) if matches!(known.standing, Standing::Failed(_)) => {
                    known.standing.clone()
                }
                // It was running and nobody stopped it.
                (false, true) if known.standing == Standing::Ready => {
                    let tail = log_tail(&log);
                    Standing::Failed(if tail.is_empty() {
                        "It stopped.".to_owned()
                    } else {
                        format!("It stopped: {tail}")
                    })
                }
                (false, _) => Standing::Stopped,
            };
            // Its models are the provider's: a change in them is one too.
            let same = known.models == models;
            known.models = models;
            known.pulled = pulled;
            before != up || !same
        };
        if up {
            self.local_watch();
        }
        if changed {
            self.local_providers_changed();
        }
    }

    /// Watches the servers that answer, so one that stops is noticed.
    fn local_watch(self: &Arc<Self>) {
        let mut state = lock(&self.local.state);
        if state.watched {
            return;
        }
        state.watched = true;
        drop(state);
        let server = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(WATCH_TICK).await;
                let Some(server) = server.upgrade() else {
                    return;
                };
                let running: Vec<Engine> = {
                    let state = lock(&server.local.state);
                    Engine::ALL
                        .into_iter()
                        .filter(|e| state.known.get(e).is_some_and(|k| k.standing.answers()))
                        .collect()
                };
                if running.is_empty() {
                    lock(&server.local.state).watched = false;
                    return;
                }
                for engine in running {
                    let before = lock(&server.local.state).of(engine).standing.clone();
                    server.local_check(engine).await;
                    let now = lock(&server.local.state).of(engine).standing.clone();
                    if before != now {
                        server.local_changed();
                    }
                }
            }
        });
    }

    /// Starts again the servers that were running when this server last
    /// stopped and don't answer any more, and finds the ones started
    /// outside Harlo, so their models are in the model menu before
    /// Settings is ever opened.
    pub fn start_local_models(self: &Arc<Self>) {
        let checked: Vec<(Engine, bool)> = {
            let mut state = lock(&self.local.state);
            state.open();
            Engine::ALL
                .into_iter()
                .map(|engine| (engine, state.of(engine).record.on))
                .filter(|(engine, on)| *on || engine.known_by_port())
                .collect()
        };
        let server = Arc::clone(self);
        tokio::spawn(async move {
            for (engine, on) in checked {
                server.local_check(engine).await;
                let answers = lock(&server.local.state).of(engine).standing.answers();
                // One that was still loading its model is there without an
                // answer: it's stopped first, or both would load it.
                if on
                    && !answers
                    && let Err(why) = server.local_start(engine, true)
                {
                    tracing::warn!(name: "local.resume.failed", engine = engine.id(), reason = %why, "couldn't start {{engine}}'s server again: {{reason}}");
                }
            }
        });
    }

    /// The state of local models: the computer, and every engine with its
    /// install, its job and its server.
    pub(crate) fn local_state(&self) -> Value {
        let mut state = lock(&self.local.state);
        state.open();
        let computer = state.computer.as_ref().map(|c| {
            json!({
                "graphics": c.gpu_words(),
                "memory": format!("{:.0} GB", c.ram_gb),
                "disk": c.disk_free_gb.map(|gb| format!("{gb:.0} GB free")),
            })
        });
        let folder = state.engines.as_ref().map(|e| {
            e.folder()
                .parent()
                .unwrap_or(e.folder())
                .display()
                .to_string()
        });
        // Only the engines Harlo sets up on the computer's system: before
        // it's looked at, a stand-in's, or else this program's.
        let mac = state.computer.as_ref().map_or_else(
            || stand_in_computer().map_or(cfg!(target_os = "macos"), |computer| computer.mac),
            |computer| computer.mac,
        );
        let engines: Vec<Value> = Engine::ALL
            .into_iter()
            .filter(|engine| engine.listed(mac))
            .map(|engine| {
                let port = state.port(engine);
                let known = state.of(engine);
                let installed = known.installed.as_ref();
                let latest = known.latest.as_ref().and_then(|l| l.as_ref().ok());
                let update = installed.zip(latest).is_some_and(|(installed, latest)| {
                    installed.own && engine.updates(&latest.version, &installed.version)
                });
                let job = known.job.as_ref().map(|job| {
                    json!({
                        "kind": job.kind, "model": job.model, "step": job.step,
                        "progress": job.progress, "detail": job.detail,
                    })
                });
                let why = match &known.standing {
                    Standing::Failed(why) => why.as_str(),
                    _ => "",
                };
                json!({
                    "id": engine.id(),
                    "name": engine.name(),
                    "about": engine.about(),
                    "suits": known.suit.as_ref().is_none_or(Suit::runs),
                    "why": known.suit.as_ref().map_or("", Suit::why),
                    "installed": installed.map(|i| json!({ "version": i.version, "own": i.own })),
                    "latest": latest.map(|l| json!({
                        "version": l.version,
                        // Only where the download is the engine itself:
                        // an installer or source is a fraction of it.
                        "size": if engine.known_by_port() {
                            l.assets.iter().map(|a| a.size).sum::<u64>()
                        } else {
                            0
                        },
                    })),
                    "latestError": known.latest.as_ref().and_then(|l| l.as_ref().err()),
                    "update": update,
                    "job": job,
                    "error": known.error,
                    "server": {
                        "state": known.standing.id(),
                        "why": why,
                        "address": format!("127.0.0.1:{port}"),
                        "model": known.record.serving.as_ref().map(|s| s.title.clone()),
                        "models": known.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
                    },
                    "contexts": engine.contexts(),
                    "context": known.record.context.unwrap_or_else(|| engine.context()),
                    "searches": matches!(engine, Engine::Vllm | Engine::Mlx),
                    "ended": known.ended,
                })
            })
            .collect();
        json!({ "computer": computer, "folder": folder, "engines": engines })
    }

    /// The model servers that answer, each as a provider named after its
    /// engine, unless the configuration has one by that ID already.
    pub(crate) fn local_providers(&self, configured: &[ProviderSpec]) -> Vec<ProviderSpec> {
        let mut state = lock(&self.local.state);
        Engine::ALL
            .into_iter()
            .filter(|engine| !configured.iter().any(|p| p.id == engine.id()))
            .filter_map(|engine| {
                let port = state.port(engine);
                let known = state.of(engine);
                if !known.standing.answers() || known.models.is_empty() {
                    return None;
                }
                let title = known.record.serving.as_ref().map(|s| s.title.clone());
                let one = known.models.len() == 1;
                let models = known
                    .models
                    .iter()
                    .map(|model| ModelSpec {
                        id: model.id.clone(),
                        // A server with one model serves the one chosen.
                        name: title
                            .clone()
                            .filter(|_| one)
                            .unwrap_or_else(|| model.id.clone()),
                        context: model
                            .context
                            .or_else(|| known.record.context.filter(|c| *c > 0).map(u64::from)),
                        ..ModelSpec::default()
                    })
                    .collect();
                Some(ProviderSpec {
                    id: engine.id().to_owned(),
                    name: format!("{} on this computer", engine.name()),
                    base_url: format!("{}/v1", base_url(port)),
                    api_key: None,
                    models,
                    wire: harlo_engine::catalog::Wire::Chat,
                    system_first: false,
                    secrets: None,
                })
            })
            .collect()
    }

    /// Installs `engine`'s newest release, or updates to it.
    ///
    /// # Errors
    ///
    /// When the engine is busy, doesn't suit the computer, or its newest
    /// release isn't known.
    pub(crate) fn local_install(self: &Arc<Self>, engine: Engine) -> Result<(), Refusal> {
        let (engines, release, running) = {
            let mut state = lock(&self.local.state);
            state.open();
            let engines = state.engines.clone().ok_or_else(|| {
                Refusal::Bad("This system has no folder for app data.".to_owned())
            })?;
            let known = state.of(engine);
            if let Some(Suit::No(why)) = &known.suit {
                return Err(Refusal::Bad(why.clone()));
            }
            let Some(Ok(release)) = known.latest.clone() else {
                return Err(Refusal::Bad(format!(
                    "{}'s newest release isn't known yet.",
                    engine.name()
                )));
            };
            let running = matches!(known.standing, Standing::Ready | Standing::Starting);
            (engines, release, running)
        };
        let cancel = self.local_begin(engine, "install", "", "Downloading")?;
        let server = Arc::clone(self);
        tokio::spawn(async move {
            // The program a running server uses is about to change.
            if running {
                server.local_stop(engine, true).await;
            }
            let mut steps = Box::pin(engines.install(engine, release));
            let outcome = loop {
                let step = tokio::select! {
                    step = steps.next() => step,
                    () = cancel.cancelled() => break Err(String::new()),
                };
                match step {
                    Some(Install::Downloading(fraction)) => server.local_job(engine, |job| {
                        "Downloading".clone_into(&mut job.step);
                        job.progress = Some(fraction);
                    }),
                    Some(Install::Unpacking) => server.local_job(engine, |job| {
                        "Unpacking".clone_into(&mut job.step);
                        job.progress = None;
                    }),
                    Some(Install::Step {
                        what,
                        progress,
                        detail,
                    }) => {
                        server.local_job(engine, |job| {
                            job.step = what;
                            job.progress = progress;
                            job.detail = detail;
                        });
                    }
                    Some(Install::Done(result)) => break result,
                    None => break Err("The install stopped.".to_owned()),
                }
            };
            drop(steps);
            let failed = match outcome {
                Ok(installed) => {
                    lock(&server.local.state).of(engine).installed = Some(installed);
                    None
                }
                // Stopped by the person: nothing to say.
                Err(why) if why.is_empty() => None,
                Err(why) => Some(why),
            };
            let failed_now = failed.is_some();
            server.local_job_over(engine, failed);
            if running && !failed_now {
                let _ = server.local_switch(engine, true);
            }
        });
        Ok(())
    }

    /// Stops what is happening to `engine`: its install, a model it's
    /// getting, or its server starting.
    pub(crate) fn local_cancel(&self, engine: Engine) {
        if let Some(job) = &lock(&self.local.state).of(engine).job {
            job.cancel.cancel();
        }
    }

    /// The models `engine` can serve on this computer, those matching
    /// `search` for an engine that searches, each with whether it's here.
    ///
    /// # Errors
    ///
    /// When the computer hasn't been looked at yet, or the list comes from
    /// a site that can't be reached.
    pub(crate) async fn local_models(
        self: &Arc<Self>,
        engine: Engine,
        search: &str,
    ) -> Result<Value, Refusal> {
        let (computer, sources, port, running) = {
            let mut state = lock(&self.local.state);
            state.open();
            let computer = state
                .computer
                .clone()
                .ok_or_else(|| Refusal::Bad("The computer is still being looked at.".to_owned()))?;
            let sources = state.engines.as_ref().map(|e| e.sources().clone());
            let port = state.port(engine);
            let running = state.of(engine).standing.answers();
            (computer, sources.unwrap_or_default(), port, running)
        };
        let mut listed = offers(engine, &computer, &sources, search)
            .await
            .map_err(Refusal::Bad)?;
        let pulled = if running && engine == Engine::Ollama {
            ollama_models(&base_url(port)).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut state = lock(&self.local.state);
        let files = state.files.clone();
        let known = state.of(engine);
        known.pulled = pulled;
        if let (Engine::Ninfer, Some(installed)) = (engine, &known.installed) {
            ninfer_build_serves(&mut listed, &installed.program);
        }
        let rows: Vec<Value> = listed
            .iter()
            .map(|offer| {
                let served = known
                    .record
                    .serving
                    .as_ref()
                    .is_some_and(|s| s.model == offer.id)
                    && matches!(known.standing, Standing::Ready | Standing::Starting);
                let here = match engine {
                    Engine::Ollama => known
                        .pulled
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(&offer.id)),
                    // It gets its model itself when it starts with it.
                    Engine::Strata => true,
                    _ => files.as_ref().is_some_and(|f| f.have(engine, offer)),
                };
                let getting = known
                    .job
                    .as_ref()
                    .is_some_and(|job| job.kind == "get" && job.model == offer.id);
                let state = if getting {
                    "getting"
                } else if served {
                    "served"
                } else if here {
                    "ready"
                } else {
                    "none"
                };
                json!({
                    "id": offer.id, "title": offer.title, "about": offer.about,
                    "fits": offer.fits, "state": state,
                })
            })
            .collect();
        for offer in listed {
            match known.offered.iter_mut().find(|had| had.id == offer.id) {
                Some(had) => *had = offer,
                None => known.offered.push(offer),
            }
        }
        Ok(Value::Array(rows))
    }

    /// The offer `model` among those listed for `engine`.
    fn local_offer(&self, engine: Engine, model: &str) -> Result<Offer, Refusal> {
        lock(&self.local.state)
            .of(engine)
            .offered
            .iter()
            .find(|offer| offer.id == model)
            .cloned()
            .ok_or_else(|| Refusal::NotFound(format!("{} isn't offered {model}.", engine.name())))
    }

    /// Gets `model` for `engine`: Ollama pulls it, the others' files are
    /// downloaded.
    ///
    /// # Errors
    ///
    /// When the engine is busy, the model isn't one it was offered, or
    /// Ollama isn't installed.
    pub(crate) fn local_get(self: &Arc<Self>, engine: Engine, model: &str) -> Result<(), Refusal> {
        let offer = self.local_offer(engine, model)?;
        let (files, port, running) = {
            let mut state = lock(&self.local.state);
            let port = state.port(engine);
            (
                state.files.clone(),
                port,
                state.of(engine).standing.answers(),
            )
        };
        // Ollama pulls through its own server, which starts first when it
        // doesn't run.
        let start = if engine == Engine::Ollama && !running {
            Some(self.local_program(engine)?)
        } else {
            None
        };
        if engine == Engine::Strata {
            return Err(Refusal::Bad(
                "Strata gets a model itself when it starts with it.".to_owned(),
            ));
        }
        let files = files
            .ok_or_else(|| Refusal::Bad("This system has no folder for app data.".to_owned()))?;
        let step = if start.is_some() {
            "Starting the server"
        } else {
            "Downloading"
        };
        let cancel = self.local_begin(engine, "get", model, step)?;
        let server = Arc::clone(self);
        tokio::spawn(async move {
            let mut port = port;
            if let Some(program) = start {
                if let Err(why) = server.local_run(engine, &program, None, &cancel).await {
                    server.local_stop(engine, false).await;
                    // An empty reason is the person stopping it.
                    server.local_job_over(engine, Some(why).filter(|why| !why.is_empty()));
                    return;
                }
                server.local_check(engine).await;
                server.local_providers_changed();
                port = lock(&server.local.state).port(engine);
                server.local_job(engine, |job| {
                    "Downloading".clone_into(&mut job.step);
                    job.progress = None;
                    job.detail.clear();
                });
            }
            let outcome = async {
                let mut steps = if engine == Engine::Ollama {
                    ollama_pull(&base_url(port), &offer.id).boxed()
                } else {
                    fetch_all(files.fetches(engine, &offer).await?).boxed()
                };
                while let Some(step) = steps.next().await {
                    match step {
                        Download::Progress(fraction) => {
                            server.local_job(engine, |job| job.progress = Some(fraction));
                        }
                        Download::Done(result) => return result,
                    }
                }
                Err("The download stopped.".to_owned())
            };
            let failed = tokio::select! {
                outcome = outcome => outcome.err(),
                () = cancel.cancelled() => None,
            };
            if failed.is_none() && !cancel.is_cancelled() && engine != Engine::Ollama {
                files.mark_whole(&offer);
            }
            server.local_job_over(engine, failed);
            if engine == Engine::Ollama {
                // What it pulled is in the model menu at once.
                server.local_check(engine).await;
            }
        });
        Ok(())
    }

    /// Has `engine` serve `model`: its server starts with it, again if it
    /// runs with another.
    ///
    /// # Errors
    ///
    /// When the engine is busy, or the model isn't one it was offered or
    /// isn't here yet.
    pub(crate) fn local_serve(
        self: &Arc<Self>,
        engine: Engine,
        model: &str,
    ) -> Result<(), Refusal> {
        let offer = self.local_offer(engine, model)?;
        let mut state = lock(&self.local.state);
        let files = state.files.clone();
        let path = files.as_ref().and_then(|f| f.path(engine, &offer));
        let here =
            engine == Engine::Strata || files.as_ref().is_some_and(|f| f.have(engine, &offer));
        if engine == Engine::Ollama {
            return Err(Refusal::Bad("Ollama serves every model it has.".to_owned()));
        }
        if !here {
            return Err(Refusal::Bad("Get the model first.".to_owned()));
        }
        if !offer.fits {
            // Why not is the last of what the offer says of itself.
            let why = offer.about.rsplit(" · ").next().unwrap_or_default();
            return Err(Refusal::Bad(format!("{}: {why}.", offer.title)));
        }
        let known = state.of(engine);
        if known.job.is_some() {
            return Err(Refusal::Settled(format!(
                "{} is busy; wait for that or stop it.",
                engine.name()
            )));
        }
        known.record.serving = Some(Serving {
            served_as: offer.served_as(engine),
            model: offer.id,
            title: offer.title,
            path,
            repo: offer.repo,
            family: offer.family,
            fitting: offer.context,
        });
        state.keep();
        drop(state);
        self.local_start(engine, true)
    }

    /// Chooses the context `engine`'s server gets the next time it starts,
    /// in tokens; 0 leaves it to the engine.
    ///
    /// # Errors
    ///
    /// When the engine doesn't take that context.
    pub(crate) fn local_context(&self, engine: Engine, context: u32) -> Result<(), Refusal> {
        if !engine.contexts().contains(&context) {
            return Err(Refusal::Bad(format!(
                "{} doesn't take a context of {context} tokens.",
                engine.name()
            )));
        }
        let mut state = lock(&self.local.state);
        state.open();
        state.of(engine).record.context = Some(context);
        state.keep();
        drop(state);
        self.local_changed();
        Ok(())
    }

    /// Starts `engine`'s server, or stops it.
    ///
    /// # Errors
    ///
    /// When the engine is busy, isn't installed, or has no model to serve.
    pub(crate) fn local_switch(self: &Arc<Self>, engine: Engine, on: bool) -> Result<(), Refusal> {
        if on {
            return self.local_start(engine, false);
        }
        // Stopping also stops a start under way, and is kept at once: a
        // server stopped is never one to start again.
        self.local_cancel(engine);
        let mut state = lock(&self.local.state);
        state.of(engine).record.on = false;
        state.keep();
        let free = state.of(engine).job.is_none();
        drop(state);
        // A job of its own, so nothing takes the server ending for one
        // that failed.
        let stopping = free
            .then(|| {
                self.local_begin(engine, "stop", "", "Stopping the server")
                    .ok()
            })
            .flatten();
        let server = Arc::clone(self);
        tokio::spawn(async move {
            server.local_stop(engine, false).await;
            if stopping.is_some() {
                server.local_job_over(engine, None);
            }
        });
        Ok(())
    }

    /// Stops `engine`'s server, however it runs; `keep_on` leaves it
    /// marked to run, for one that starts again right after.
    async fn local_stop(self: &Arc<Self>, engine: Engine, keep_on: bool) {
        let (child, stopper, pid) = {
            let mut state = lock(&self.local.state);
            let known = state.of(engine);
            let record = &known.record;
            let pid = (record.pid != 0
                && harlo_core::process::born(record.pid) == Some(record.born))
            .then_some(record.pid);
            // One started before this server was has no launcher at hand.
            let stopper = known.stopper.take().or_else(|| {
                let program = &known.installed.as_ref()?.program;
                (record.port != 0)
                    .then(|| Launch::stopping(engine, program))
                    .flatten()
            });
            (known.child.take(), stopper, pid)
        };
        if let Some(stopper) = stopper {
            stopper.stop().await;
        }
        if let Some(pid) = pid {
            stop_group(pid).await;
        }
        if let Some(mut child) = child {
            // Reaped, so no trace of it stays behind.
            let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        }
        self.local_stopped(engine, keep_on);
        self.local_changed();
        self.local_providers_changed();
    }

    /// Notes that `engine`'s server is stopped; `keep_on` leaves it marked
    /// to run.
    fn local_stopped(&self, engine: Engine, keep_on: bool) {
        let mut state = lock(&self.local.state);
        let known = state.of(engine);
        known.standing = Standing::Stopped;
        known.models.clear();
        known.pulled.clear();
        known.record.pid = 0;
        known.record.born = 0;
        known.record.port = 0;
        known.record.on = keep_on;
        state.keep();
    }

    /// Notes that `engine`'s server was started on `port` as `child`, by
    /// `launch`.
    fn local_started(
        &self,
        engine: Engine,
        port: u16,
        child: tokio::process::Child,
        launch: &Launch,
    ) {
        // A launcher that starts its server and ends holds no process to
        // stop: its own command does that.
        let detaches = launch.stop.is_some();
        let mut state = lock(&self.local.state);
        let known = state.of(engine);
        let pid = child.id().filter(|_| !detaches).unwrap_or(0);
        known.record.port = port;
        known.record.pid = pid;
        known.record.born = harlo_core::process::born(pid).unwrap_or(0);
        known.record.on = true;
        known.standing = Standing::Starting;
        known.child = Some(child);
        known.stopper = detaches.then(|| launch.clone());
        state.keep();
    }

    /// `engine`'s program, as installed now.
    ///
    /// # Errors
    ///
    /// When the engine isn't installed.
    fn local_program(&self, engine: Engine) -> Result<PathBuf, Refusal> {
        let mut state = lock(&self.local.state);
        state.open();
        if let Some(engines) = state.engines.clone() {
            state.of(engine).installed = engines.installed(engine);
        }
        let installed = state.of(engine).installed.clone();
        installed
            .map(|installed| installed.program)
            .ok_or_else(|| Refusal::Bad(format!("Install {} first.", engine.name())))
    }

    /// Starts `engine`'s server and waits for it to answer, as a job;
    /// `again` first stops one that runs.
    fn local_start(self: &Arc<Self>, engine: Engine, again: bool) -> Result<(), Refusal> {
        let program = self.local_program(engine)?;
        let serving = {
            let mut state = lock(&self.local.state);
            let known = state.of(engine);
            if engine != Engine::Ollama && known.record.serving.is_none() {
                return Err(Refusal::Bad("Get a model and press Serve.".to_owned()));
            }
            if !again && matches!(known.standing, Standing::Ready | Standing::Elsewhere) {
                return Ok(());
            }
            known.record.serving.clone()
        };
        let what = serving
            .as_ref()
            .map_or_else(String::new, |s| s.model.clone());
        let cancel = self.local_begin(engine, "start", &what, "Starting the server")?;
        let server = Arc::clone(self);
        tokio::spawn(async move {
            if again {
                server.local_stop(engine, true).await;
            }
            let started = server
                .local_run(engine, &program, serving.as_ref(), &cancel)
                .await;
            match started {
                Ok(()) => {
                    server.local_job_over(engine, None);
                    server.local_check(engine).await;
                    server.local_changed();
                    server.local_providers_changed();
                }
                Err(why) => {
                    server.local_stop(engine, false).await;
                    if !why.is_empty() {
                        lock(&server.local.state).of(engine).standing = Standing::Failed(why);
                    }
                    server.local_job_over(engine, None);
                }
            }
        });
        Ok(())
    }

    /// Runs `engine`'s `program` with `serving` and waits until its server
    /// answers. An empty error is one the person stopped.
    async fn local_run(
        self: &Arc<Self>,
        engine: Engine,
        program: &std::path::Path,
        serving: Option<&Serving>,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let (mut port, context, settings, log) = {
            let mut state = lock(&self.local.state);
            // From its usual port each time, not where it last ended up.
            let port = state.usual_port(engine);
            let context = state
                .of(engine)
                .record
                .context
                .unwrap_or_else(|| engine.context());
            let settings = state
                .engines
                .as_ref()
                .map_or_else(PathBuf::new, |e| e.home(engine).join("servers"));
            (port, context, settings, state.log(engine))
        };
        if answers(engine, port).await {
            // Something serves there already: Ollama's or llama.cpp's own
            // is used as it is, another program's port is left to it.
            if engine.known_by_port() {
                lock(&self.local.state).of(engine).standing = Standing::Elsewhere;
                return Ok(());
            }
            port = free_port(port.saturating_add(1));
        } else if std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
            port = free_port(port.saturating_add(1));
        }
        let launch = Launch::plan(engine, program, port, serving, context, &settings)?;
        let child = launch.start(&log)?;
        let detaches = launch.stop.is_some();
        self.local_started(engine, port, child, &launch);
        self.local_changed();

        let started = Instant::now();
        let limit = start_wait(engine);
        let mut launched = false;
        let mut steady = Steady::default();
        loop {
            tokio::select! {
                () = tokio::time::sleep(START_TICK) => {}
                () = cancel.cancelled() => return Err(String::new()),
            }
            // How its process ended, if it did.
            let ended = {
                let mut state = lock(&self.local.state);
                let known = state.of(engine);
                match known.child.as_mut().map(tokio::process::Child::try_wait) {
                    Some(Ok(Some(status))) => {
                        known.child = None;
                        Some(status)
                    }
                    _ => None,
                }
            };
            if let Some(status) = ended {
                if detaches && status.success() {
                    launched = true;
                } else {
                    let tail = log_tail(&log);
                    return Err(if tail.is_empty() {
                        format!("It stopped ({status}).")
                    } else {
                        tail
                    });
                }
            }
            if answers(engine, port).await {
                return Ok(());
            }
            if started.elapsed() > limit {
                return Err(format!(
                    "It hasn't answered in {} minutes; its log is {}.",
                    limit.as_secs() / 60,
                    log.display()
                ));
            }
            if let Some(status) = log_status(&log) {
                let waited = started.elapsed().as_secs();
                let progress = steady.take(&status);
                self.local_job(engine, |job| {
                    job.progress = progress;
                    job.detail = format!("{} · {}:{:02}", status.line, waited / 60, waited % 60);
                    if launched {
                        "Waiting for the server".clone_into(&mut job.step);
                    }
                });
            }
        }
    }
}

/// Handles `POST /harlo/local/<what>` with the request's `body`.
///
/// # Errors
///
/// When the body names no engine the server knows, or the engine refuses.
pub(crate) fn act(server: &Arc<Server>, what: &str, body: &Value) -> Result<(), Refusal> {
    let text = |key: &str| body[key].as_str().unwrap_or_default();
    if what == "look" {
        server.local_look();
        return Ok(());
    }
    let engine = engine_of(text("engine"))?;
    match what {
        "install" => server.local_install(engine),
        "cancel" => {
            server.local_cancel(engine);
            Ok(())
        }
        "get" => server.local_get(engine, text("model")),
        "serve" => server.local_serve(engine, text("model")),
        "server" => server.local_switch(engine, body["on"] == true),
        "context" => {
            let context = body["context"].as_u64().and_then(|c| u32::try_from(c).ok());
            server.local_context(engine, context.unwrap_or(0))
        }
        _ => Err(Refusal::NotFound(format!(
            "There's no {what} for local models."
        ))),
    }
}

/// Handles `GET /harlo/local/models` for the engine `id` and `search`.
///
/// # Errors
///
/// As [`Server::local_models`] does.
pub(crate) async fn models(server: &Arc<Server>, id: &str, search: &str) -> Result<Value, Refusal> {
    server.local_models(engine_of(id)?, search).await
}

#[cfg(test)]
mod tests {
    use harlo_core::local_models::Serving;
    use serde_json::json;

    use super::Record;

    #[test]
    fn a_servers_record_reads_back_as_it_was_kept() {
        let record = Record {
            on: true,
            port: 8000,
            pid: 4242,
            born: 987_654,
            context: Some(65_536),
            serving: Some(Serving {
                model: "Qwen/Qwen3-8B".to_owned(),
                title: "Qwen3-8B".to_owned(),
                served_as: "Qwen3-8B".to_owned(),
                path: Some("/models/Qwen__Qwen3-8B".into()),
                repo: "Qwen/Qwen3-8B".to_owned(),
                family: "qwen3".to_owned(),
                fitting: 0,
            }),
        };
        assert_eq!(Record::read(&record.json()), record);
        // Nothing kept is a server that never ran.
        assert_eq!(Record::read(&json!(null)), Record::default());
    }
}
