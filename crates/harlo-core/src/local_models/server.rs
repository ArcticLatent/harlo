//! Running an engine's server on the loopback address only: how each
//! engine is started and stopped, whether it answers, what it serves, and
//! what its log says while it loads.
//!
//! A server runs in a process group of its own, so it outlives whoever
//! started it and is stopped whole, with the processes it started.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};

use super::Engine;
use super::models::{basalt_format, strata_deepseek, vllm_parsers};

/// The context llama.cpp's server keeps at least, in tokens.
const LLAMACPP_LEAST_CONTEXT: u32 = 4096;

/// The most tokens MLX's server writes in a reply that doesn't say how
/// many it wants.
const MLX_MOST_WRITTEN: &str = "32768";

/// The share of the card vLLM takes, leaving the desktop some.
const VLLM_CARD_SHARE: &str = "0.90";

/// How long a stopped server gets to end before it's killed.
const STOP_WAIT: Duration = Duration::from_secs(10);

/// How long a server's own stop command may take.
const STOP_COMMAND_WAIT: Duration = Duration::from_secs(60);

/// How much of a log's end is read for its last lines, in bytes.
const LOG_END: u64 = 16 * 1024;

/// How many ports above its usual one a server may take.
const PORT_TRIES: u16 = 200;

/// The model a server is started with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Serving {
    /// What tells it from the engine's other models, as its offer does.
    pub model: String,
    /// Its name for people.
    pub title: String,
    /// The name the server lists it under, when Harlo chooses it.
    pub served_as: String,
    /// What the server is given: a file, or a repository's folder.
    pub path: Option<PathBuf>,
    /// Its Hugging Face repository, when it has one.
    pub repo: String,
    /// Its family, as its offer has it.
    pub family: String,
    /// The context that fits beside it, in tokens, when known.
    pub fitting: u32,
}

/// How to start an engine's server, and to stop it where killing it isn't
/// the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// What its environment gets beyond the server's own.
    pub env: Vec<(String, String)>,
    /// The arguments that stop it, for a program that starts its server and
    /// ends, as Strata's does.
    pub stop: Option<Vec<String>>,
}

/// What a server is asked to start with.
#[derive(Debug, Clone, Copy)]
struct Ask<'a> {
    /// The engine.
    engine: Engine,
    /// Its program.
    program: &'a Path,
    /// The port it listens on.
    port: u16,
    /// The model it serves, when one was chosen.
    serving: Option<&'a Serving>,
    /// The context chosen, in tokens; 0 for the engine's own choice.
    context: u32,
    /// Where the settings file an engine reads is written.
    settings: &'a Path,
}

/// `path` as an argument.
fn word(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `words` as arguments.
fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// What stops `engine`'s server when its program is run with it; `None` for
/// one that stops with its process.
fn stop_arguments(engine: Engine) -> Option<Vec<String>> {
    (engine == Engine::Strata).then(|| args(&["launch", "--stop"]))
}

impl Ask<'_> {
    /// The model chosen.
    fn model(&self) -> Result<&Serving, String> {
        self.serving
            .ok_or_else(|| format!("Choose a model for {} first.", self.engine.name()))
    }

    /// The model's file or folder, which must be there.
    fn file(&self) -> Result<PathBuf, String> {
        self.model()?
            .path
            .clone()
            .filter(|path| path.exists())
            .ok_or_else(|| "Get the model first.".to_owned())
    }

    /// The context chosen, or the engine's usual one.
    fn context_or_usual(&self) -> u32 {
        if self.context > 0 {
            self.context
        } else {
            self.engine.context()
        }
    }

    /// Ollama: every model it has, on its port.
    fn ollama(&self, launch: &mut Launch) {
        launch.args = args(&["serve"]);
        launch
            .env
            .push(("OLLAMA_HOST".to_owned(), format!("127.0.0.1:{}", self.port)));
        if self.context > 0 {
            launch
                .env
                .push(("OLLAMA_CONTEXT_LENGTH".to_owned(), self.context.to_string()));
        }
    }

    /// llama.cpp: one GGUF file, all of it on the graphics card.
    fn llamacpp(&self, launch: &mut Launch) -> Result<(), String> {
        let serving = self.model()?;
        let context = if self.context > 0 {
            self.context
        } else {
            serving.fitting
        };
        launch.args = args(&[
            "--model",
            &word(&self.file()?),
            "--host",
            "127.0.0.1",
            "--port",
            &self.port.to_string(),
            // Tool calls go through the model's chat template.
            "--jinja",
            "--alias",
            &serving.served_as,
            "--n-gpu-layers",
            "999",
            "--ctx-size",
            &context.max(LLAMACPP_LEAST_CONTEXT).to_string(),
        ]);
        // The libraries it was built with sit beside it, or in the other
        // archives unpacked next to its folder.
        launch.env.push((
            "LD_LIBRARY_PATH".to_owned(),
            library_path(self.program).to_string_lossy().into_owned(),
        ));
        Ok(())
    }

    /// vLLM: a repository's folder, with the parsers its family needs.
    fn vllm(&self, launch: &mut Launch) -> Result<(), String> {
        let serving = self.model()?;
        let folder = self.file()?;
        // The family is the repository's own word on itself.
        let family = std::fs::read_to_string(folder.join("config.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|config| config["model_type"].as_str().map(str::to_owned))
            .unwrap_or_else(|| serving.family.clone());
        let (tools, thinking) = vllm_parsers(&family, &serving.repo);
        let length = if self.context > 0 {
            self.context.to_string()
        } else {
            "auto".to_owned()
        };
        launch.args = args(&[
            "serve",
            &word(&folder),
            "--served-model-name",
            &serving.served_as,
            "--host",
            "127.0.0.1",
            "--port",
            &self.port.to_string(),
            "--max-model-len",
            &length,
            "--gpu-memory-utilization",
            VLLM_CARD_SHARE,
            // Agents need its tool calls read.
            "--enable-auto-tool-choice",
            "--tool-call-parser",
            tools,
        ]);
        if let Some(thinking) = thinking {
            launch.args.extend(args(&["--reasoning-parser", thinking]));
        }
        // Everything it needs is in the folder: it asks nobody.
        for name in ["HF_HUB_OFFLINE", "VLLM_NO_USAGE_STATS", "DO_NOT_TRACK"] {
            launch.env.push((name.to_owned(), "1".to_owned()));
        }
        Ok(())
    }

    /// MLX: a repository's folder. Its server names the model by that
    /// folder and takes the model's own context.
    fn mlx(&self, launch: &mut Launch) -> Result<(), String> {
        let folder = self.file()?;
        launch.args = args(&[
            "--model",
            &word(&folder),
            "--host",
            "127.0.0.1",
            "--port",
            &self.port.to_string(),
            // Its own most is a few paragraphs: an agent's reply is cut.
            "--max-tokens",
            MLX_MOST_WRITTEN,
        ]);
        // Everything it needs is in the folder: it asks nobody. Its list
        // of models reads Hugging Face's cache, and fails without one: it
        // gets an empty one of its own, so nothing the person keeps in
        // theirs is listed as served.
        let cache = self.settings.join("mlx-cache");
        std::fs::create_dir_all(cache.join("hub"))
            .map_err(|e| format!("Couldn't make {}: {e}", cache.display()))?;
        launch.env.extend([
            ("HF_HUB_OFFLINE".to_owned(), "1".to_owned()),
            ("HF_HOME".to_owned(), word(&cache)),
        ]);
        Ok(())
    }

    /// Strata: its launcher gets the model and starts the server, then
    /// ends; its own command stops the server.
    fn strata(&self, launch: &mut Launch) -> Result<(), String> {
        let serving = self.model()?;
        launch.args = args(&["launch", "--family", &serving.family, "--model"]);
        launch.args.push(serving.model.clone());
        // Its DeepSeek sets come with 8k, too little for an agent; Qwen's
        // context is Strata's choice for the card.
        if strata_deepseek(&serving.family) {
            let context = self.context_or_usual().to_string();
            launch.args.extend(args(&["--context", &context]));
        }
        launch.args.extend(args(&[
            "--port",
            &self.port.to_string(),
            "--access",
            "local",
            "--no-api-key",
            "--yes",
            "--no-tui",
        ]));
        launch.stop = stop_arguments(self.engine);
        Ok(())
    }

    /// Basalt: a pack in the format the build reads, named in a settings
    /// file.
    fn basalt(&self, launch: &mut Launch) -> Result<(), String> {
        let serving = self.model()?;
        let pack = self.file()?;
        if let (Some(pack), Some(reads)) = (basalt_format(&pack), build_format(self.program))
            && pack != reads
        {
            return Err(format!(
                "This model is in Basalt's format {pack} and this Basalt reads {reads}: \
                 update Basalt, or get another model."
            ));
        }
        // It keeps the context on the card, 8 bits a value. A build that
        // numbers its settings takes its models as a list; one from before
        // takes the one model among the server's own settings.
        let context = self.context_or_usual();
        let text = if build_settings(self.program) >= 2 {
            json!({
                "version": 2,
                "models": [{
                    "model": word(&pack), "alias": serving.served_as,
                    "max-context": context, "kv": "int8",
                }],
                "server": { "host": "127.0.0.1", "port": self.port },
            })
        } else {
            json!({
                "server": {
                    "model": word(&pack), "host": "127.0.0.1", "port": self.port,
                    "alias": serving.served_as,
                },
                "engine": { "max-context": context, "kv": "int8" },
            })
        };
        let text = serde_json::to_string_pretty(&text).map_err(|e| e.to_string())?;
        let name = format!("basalt-{}.json", self.port);
        let config = write_settings(self.settings, &name, &text)?;
        launch.args = args(&["serve", "--config", &word(&config)]);
        Ok(())
    }

    /// `NInfer`: the deployment its model cards give for an RTX 5090, in a
    /// settings file.
    fn ninfer(&self, launch: &mut Launch) -> Result<(), String> {
        let serving = self.model()?;
        let entry = self.file()?;
        let quoted = |text: &str| Value::String(text.to_owned()).to_string();
        let text = format!(
            "[model]\npath = {}\nvision = true\n\n\
             [engine]\nmax_context = {}\nmax_concurrency = 2\n\
             kv_dtype = \"fp8\"\ncontext_capacity = \"auto\"\n\
             memory_headroom = \"256MiB\"\ncuda_graph = true\n\n\
             [speculative]\nbackend = \"mtp\"\ndraft_tokens = 3\n\
             proposal_head = \"optimized\"\n\n\
             [vision]\nmemory_budget = \"1GiB\"\n\n\
             [server]\nhost = \"127.0.0.1\"\nport = {}\nmodel_id = {}\n",
            quoted(&word(&entry)),
            self.context_or_usual(),
            self.port,
            quoted(&serving.served_as)
        );
        let name = format!("ninfer-{}.toml", self.port);
        let config = write_settings(self.settings, &name, &text)?;
        launch.args = args(&["--config", &word(&config)]);
        Ok(())
    }
}

impl Launch {
    /// Plans starting `engine`'s `program` on `port` with the model
    /// `serving` and a context of `context` tokens (0 for the engine's own
    /// choice), writing the settings file the engine reads into `settings`.
    ///
    /// # Errors
    ///
    /// When the engine needs a model and has none, a settings file can't
    /// be written, or the model is in a format the build doesn't read.
    pub fn plan(
        engine: Engine,
        program: &Path,
        port: u16,
        serving: Option<&Serving>,
        context: u32,
        settings: &Path,
    ) -> Result<Self, String> {
        let mut launch = Self {
            program: program.to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            stop: None,
        };
        let ask = Ask {
            engine,
            program,
            port,
            serving,
            context,
            settings,
        };
        match engine {
            Engine::Ollama => ask.ollama(&mut launch),
            Engine::LlamaCpp => ask.llamacpp(&mut launch)?,
            Engine::Vllm => ask.vllm(&mut launch)?,
            Engine::Mlx => ask.mlx(&mut launch)?,
            Engine::Strata => ask.strata(&mut launch)?,
            Engine::Basalt => ask.basalt(&mut launch)?,
            Engine::Ninfer => ask.ninfer(&mut launch)?,
        }
        Ok(launch)
    }

    /// Starts the server in a process group of its own, its output going
    /// to the file `log`, which starts empty.
    ///
    /// # Errors
    ///
    /// When the log can't be written or the program can't be started.
    pub fn start(&self, log: &Path) -> Result<tokio::process::Child, String> {
        if let Some(folder) = log.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let cant_log = |e: std::io::Error| format!("Couldn't write {}: {e}", log.display());
        let out = std::fs::File::create(log).map_err(cant_log)?;
        let errors = out.try_clone().map_err(cant_log)?;
        let mut command = tokio::process::Command::new(&self.program);
        command
            .args(&self.args)
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(errors)
            .process_group(0);
        if let Some(home) = dirs::home_dir() {
            command.current_dir(home);
        }
        command
            .spawn()
            .map_err(|e| format!("Couldn't start {}: {e}", self.program.display()))
    }

    /// The way to stop a server of `engine` that `program` started earlier,
    /// where that takes a command: [`Launch::stop`] is all it does.
    #[must_use]
    pub fn stopping(engine: Engine, program: &Path) -> Option<Self> {
        Some(Self {
            program: program.to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            stop: Some(stop_arguments(engine)?),
        })
    }

    /// Runs the engine's own stop command, where it has one, and waits for
    /// it.
    pub async fn stop(&self) {
        let Some(args) = &self.stop else {
            return;
        };
        let run = tokio::process::Command::new(&self.program)
            .args(args)
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status();
        let _ = tokio::time::timeout(STOP_COMMAND_WAIT, run).await;
    }
}

/// Writes the settings file `name` with `text` into `folder`.
fn write_settings(folder: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let file = folder.join(name);
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&file, text))
        .map_err(|e| format!("Couldn't write {}: {e}", file.display()))?;
    Ok(file)
}

/// The pack format a Basalt build reads, from the reader in its source,
/// which sits beside the `bin` folder its program is in.
fn build_format(program: &Path) -> Option<u32> {
    let reader = program.parent()?.parent()?.join("tools/model_file.py");
    std::fs::read_to_string(reader)
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("VERSION = ")?.trim().parse().ok())
}

/// The settings format a Basalt build reads, from its server's source
/// beside the `bin` folder its program is in; 1 for a build from before
/// it numbered them.
fn build_settings(program: &Path) -> u32 {
    let source = program
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join("serve/config.py"));
    source
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| {
            text.lines().find_map(|line| {
                let rest = line.strip_prefix("CONFIG_VERSION = ")?;
                rest.split_whitespace().next()?.parse().ok()
            })
        })
        .unwrap_or(1)
}

/// `program`'s folder and the folders beside it, before whatever library
/// path there was.
fn library_path(program: &Path) -> std::ffi::OsString {
    let mut folders: Vec<PathBuf> = Vec::new();
    if let Some(own) = program.parent() {
        folders.push(own.to_owned());
        if let Some(Ok(entries)) = own.parent().map(std::fs::read_dir) {
            let mut beside: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && p != own)
                .collect();
            beside.sort();
            folders.extend(beside);
        }
    }
    let mut path = std::ffi::OsString::new();
    for folder in folders {
        if !path.is_empty() {
            path.push(":");
        }
        path.push(folder);
    }
    if let Some(old) = std::env::var_os("LD_LIBRARY_PATH").filter(|o| !o.is_empty()) {
        path.push(":");
        path.push(old);
    }
    path
}

/// Sends `signal`, such as `TERM`, to the process group led by `pid`.
pub(super) fn signal_group(pid: u32, signal: &str) {
    let _ = std::process::Command::new("kill")
        .arg(format!("-{signal}"))
        .arg("--")
        .arg(format!("-{pid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Stops the process group led by `pid`: asks it to end, and kills it if
/// it hasn't in a while.
pub async fn stop_group(pid: u32) {
    signal_group(pid, "TERM");
    let gone = async {
        while crate::process::running(pid) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    if tokio::time::timeout(STOP_WAIT, gone).await.is_err() {
        signal_group(pid, "KILL");
    }
}

/// The first port from `from` up that nothing listens on, on this
/// computer; `from` itself when none of the next ones is free.
#[must_use]
pub fn free_port(from: u16) -> u16 {
    (from..from.saturating_add(PORT_TRIES))
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .unwrap_or(from)
}

/// The server's address on this computer.
#[must_use]
pub fn base_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// A client for a server on this computer, which no proxy could reach; it
/// gives up on one that doesn't answer in `wait`.
fn client(wait: Duration) -> Option<reqwest::Client> {
    (reqwest::Client::builder().timeout(wait).no_proxy())
        .build()
        .ok()
}

/// Whether `engine`'s server on `port` answers and is ready.
pub async fn answers(engine: Engine, port: u16) -> bool {
    let path = match engine {
        Engine::Ollama => "/api/version",
        // 503 while the model loads.
        Engine::LlamaCpp => "/health",
        Engine::Vllm | Engine::Strata | Engine::Basalt | Engine::Ninfer | Engine::Mlx => {
            "/v1/models"
        }
    };
    let Some(client) = client(Duration::from_secs(2)) else {
        return false;
    };
    client
        .get(format!("{}{path}", base_url(port)))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

/// A model a server serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    /// Its ID, as requests name it.
    pub id: String,
    /// Its context in tokens, when the server tells.
    pub context: Option<u64>,
}

/// The models in what a server answers to `/v1/models`, each with its
/// context where one of the fields servers use for it is there.
fn models_in(answer: &Value) -> Vec<Served> {
    const CONTEXT: [&str; 5] = [
        "max_model_len",
        "context_length",
        "context_window",
        "max_context_length",
        "loaded_context_length",
    ];
    let mut models: Vec<Served> = answer["data"]
        .as_array()
        .or(answer["models"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"]
                .as_str()
                .or(m["model"].as_str())
                .or(m["name"].as_str())?;
            let context = CONTEXT
                .iter()
                .find_map(|key| m[*key].as_u64())
                .or_else(|| m["meta"]["n_ctx"].as_u64())
                .filter(|n| *n > 0);
            (!id.trim().is_empty()).then(|| Served {
                id: id.trim().to_owned(),
                context,
            })
        })
        .collect();
    models.dedup_by(|a, b| a.id == b.id);
    models
}

/// The models `engine`'s server on `port` serves; none when it doesn't
/// answer.
pub async fn served(engine: Engine, port: u16) -> Vec<Served> {
    let Some(client) = client(Duration::from_secs(5)) else {
        return Vec::new();
    };
    let base = base_url(port);
    let ask = |path: &'static str| {
        let request = client.get(format!("{base}{path}")).send();
        async move { request.await.ok()?.json::<Value>().await.ok() }
    };
    let Some(answer) = ask("/v1/models").await else {
        return Vec::new();
    };
    let mut models = models_in(&answer);
    // MLX's server names its model by its folder and tells no context:
    // the model's own is in the folder.
    if engine == Engine::Mlx {
        for model in &mut models {
            model.context = model.context.or_else(|| own_context(Path::new(&model.id)));
        }
    }
    // llama.cpp tells the context it was started with elsewhere.
    if engine == Engine::LlamaCpp && models.iter().any(|m| m.context.is_none()) {
        let context = ask("/props")
            .await
            .and_then(|props| props["default_generation_settings"]["n_ctx"].as_u64());
        for model in &mut models {
            model.context = model.context.or(context);
        }
    }
    models
}

/// The context the model in `folder` was made with, from its
/// `config.json`.
fn own_context(folder: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(folder.join("config.json")).ok()?;
    let config: Value = serde_json::from_str(&text).ok()?;
    config["max_position_embeddings"]
        .as_u64()
        .filter(|n| *n > 0)
}

/// What a server's log says while it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// Its last line.
    pub line: String,
    /// How far the line says it is, from 0 to 1.
    pub progress: Option<f64>,
}

/// How far a starting server's log has said it is, kept from going back.
///
/// A progress bar is redrawn out of order at times; a line that tells of
/// something else starts over.
#[derive(Debug, Default)]
pub struct Steady {
    /// What the bar is of, and the most it has told.
    bar: Option<(String, f64)>,
}

impl Steady {
    /// How far `status` says the server is: never less than the same bar
    /// said before.
    pub fn take(&mut self, status: &Status) -> Option<f64> {
        let Some(now) = status.progress else {
            self.bar = None;
            return None;
        };
        // What a line is of comes before its first number.
        let of: String = status
            .line
            .chars()
            .take_while(|c| !c.is_ascii_digit())
            .collect();
        let most = match &self.bar {
            Some((same, most)) if *same == of => most.max(now),
            _ => now,
        };
        self.bar = Some((of, most));
        Some(most)
    }
}

/// The end of the file `log`, as text.
fn log_end(log: &Path) -> String {
    use std::io::{Read as _, Seek as _};
    let Ok(mut file) = std::fs::File::open(log) else {
        return String::new();
    };
    let length = file.metadata().map_or(0, |m| m.len());
    let _ = file.seek(std::io::SeekFrom::Start(length.saturating_sub(LOG_END)));
    let mut bytes = Vec::new();
    let _ = file.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The amount a log line says it's at, as in `10.1 of 84.5 GB`, as a
/// fraction.
fn amount_in(line: &str) -> Option<f64> {
    let (head, tail) = line.split_once(" of ")?;
    let done: f64 = head
        .rsplit(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next()?
        .parse()
        .ok()?;
    let mut words = tail.split_whitespace();
    let total: f64 = words.next()?.parse().ok()?;
    let unit = words
        .next()?
        .trim_end_matches(|c: char| !c.is_ascii_alphabetic());
    let sized = ["GB", "MB", "KB", "GiB", "MiB", "KiB"].contains(&unit);
    (sized && total > 0.0).then(|| (done / total).clamp(0.0, 1.0))
}

/// What the log at `log` last said: its last line, and how far that says
/// the server is, as a progress bar's percent or an amount of an amount.
#[must_use]
pub fn log_status(log: &Path) -> Option<Status> {
    let text = log_end(log);
    // A progress bar redraws its line with carriage returns: the latest
    // drawing is the line.
    let line = text
        .split(['\n', '\r'])
        .map(str::trim)
        .rfind(|line| !line.is_empty())?;
    let percent = line
        .contains("%|")
        .then(|| {
            let head = line.split('%').next()?;
            head.rsplit(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<f64>()
                .ok()
        })
        .flatten()
        .filter(|p| *p <= 100.0)
        .map(|p| p / 100.0);
    Some(Status {
        line: line.chars().take(120).collect(),
        progress: percent.or_else(|| amount_in(line)),
    })
}

/// Why a server didn't start, from the end of its log at `log`: its error
/// where it names one, said plainly where the engine's words don't.
#[must_use]
pub fn log_tail(log: &Path) -> String {
    let text = log_end(log);
    if text.contains("Device budget cannot hold") {
        return "The model and this context don't fit on the graphics card together. Choose a \
                smaller context, or stop what else is using the card."
            .to_owned();
    }
    let lines: Vec<&str> = text
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail = &lines[lines.len().saturating_sub(3)..];
    let from = tail
        .iter()
        .position(|line| line.to_lowercase().contains("error"))
        .unwrap_or(0);
    tail[from..].join(" ").chars().take(400).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Status, Steady, amount_in, models_in};

    #[test]
    fn a_bar_never_goes_back_and_another_starts_over() {
        let told = |line: &str, progress: Option<f64>| Status {
            line: line.to_owned(),
            progress,
        };
        let mut steady = Steady::default();
        let shards = "Loading checkpoint shards:";
        let first = steady.take(&told(&format!("{shards} 40%|####"), Some(0.4)));
        assert_eq!(first, Some(0.4));
        // Redrawn out of order, it stays where it was.
        let back = steady.take(&told(&format!("{shards} 30%|###"), Some(0.3)));
        assert_eq!(back, Some(0.4));
        let on = steady.take(&told(&format!("{shards} 70%|#######"), Some(0.7)));
        assert_eq!(on, Some(0.7));
        // Another bar is at what it says.
        let other = steady.take(&told("Fetched 10 of 100 MiB", Some(0.1)));
        assert_eq!(other, Some(0.1));
        // A line that tells no amount ends a bar: the same one starts over.
        assert_eq!(steady.take(&told("Compiling the graph", None)), None);
        let again = steady.take(&told("Fetched 5 of 100 MiB", Some(0.05)));
        assert_eq!(again, Some(0.05));
    }

    #[test]
    fn an_amount_of_an_amount_is_a_fraction() {
        assert_eq!(
            amount_in("Downloading the model files: 21.0 of 84.0 GB"),
            Some(0.25)
        );
        assert_eq!(amount_in("Fetched 512 of 1024 MiB"), Some(0.5));
        assert_eq!(amount_in("Loading 3 of 7 shards"), None);
        assert_eq!(amount_in("Ready"), None);
    }

    #[test]
    fn a_servers_models_come_with_the_context_it_tells() {
        let models = models_in(&json!({ "data": [
            { "id": "Qwen3-8B", "max_model_len": 40960 },
            { "id": "tiny", "meta": { "n_ctx": 8192 } },
            { "id": "plain" },
        ]}));
        let read: Vec<(&str, Option<u64>)> =
            models.iter().map(|m| (m.id.as_str(), m.context)).collect();
        assert_eq!(
            read,
            [
                ("Qwen3-8B", Some(40960)),
                ("tiny", Some(8192)),
                ("plain", None)
            ]
        );
    }
}
