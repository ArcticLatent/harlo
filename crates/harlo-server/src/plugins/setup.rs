//! What a plugin needs on the computer, and its MCP servers as a person's
//! settings shape them.
//!
//! - **Placeholders.** Text in a plugin's MCP servers and tasks may name
//!   `${data}` (a folder of the plugin's own, kept across updates),
//!   `${plugin}` (its files), `${home}`, `${settings.<key>}` and, in a
//!   task, `${input.<key>}`.
//! - **`when`.** An MCP server with `"when": {"mode": "local"}` is used
//!   only while the setting `mode` is `local` (or one of a list). A
//!   setting, requirement or task with one is listed only while it holds,
//!   and such a task runs only then.
//! - **`requires`.** Programs the plugin needs, each found on the server's
//!   `PATH` or at a path, with the version it reports when it asks one;
//!   with `"file": true`, a file that must be there, such as an app's
//!   `main.py`. A plugin's page says what's missing and how to get it.
//! - **`tasks`.** Commands a person runs from the plugin's page, such as
//!   an install: each a list of steps, each a program and its arguments
//!   (no shell). They wait for a yes with the rest of what the plugin
//!   asks, worded as they run, and run in the plugin's data folder with
//!   their output shown as it comes; a person can stop one. A task's
//!   `needs` names requirements it waits for: until they're there, it's
//!   listed with the first missing one and doesn't run.

// Rust guideline compliant 2026-10-09

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt as _};
use tokio_util::sync::CancellationToken;

use super::code::SettingSpec;
use crate::server::{Server, lock};

/// The most programs a plugin may require, or tasks it may have.
pub(super) const LISTED: usize = 8;

/// The most steps of a task.
const STEPS: usize = 16;

/// The lines of a task's output that are kept, the last ones.
const KEPT_LINES: usize = 400;

/// The longest line of a task's output that is kept whole, in characters.
const LINE: usize = 1000;

/// How long a program may take to say its version.
const VERSION_TIME: Duration = Duration::from_secs(15);

/// A program a plugin needs, as `plugin.json` names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Requirement {
    /// What people call it, such as `comfy-cli`; the program unless named.
    #[serde(default)]
    pub name: Option<String>,
    /// The program: a name found on `PATH`, or a path, with placeholders.
    pub program: String,
    /// The arguments that make it say its version, such as `["--version"]`.
    #[serde(default)]
    pub version: Vec<String>,
    /// The oldest version that will do.
    #[serde(default)]
    pub min: Option<String>,
    /// How to get it, in a line.
    #[serde(default)]
    pub hint: Option<String>,
    /// The plugin's task that installs it.
    #[serde(default)]
    pub task: Option<String>,
    /// A page about it.
    #[serde(default)]
    pub url: Option<String>,
    /// Whether it's a file that must be there rather than a program.
    #[serde(default)]
    pub file: bool,
    /// The settings it's needed with; always, unless named.
    #[serde(default)]
    pub when: Option<Map<String, Value>>,
}

impl Requirement {
    /// What people call it: its name, else the program.
    pub(super) fn called(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.program)
    }
}

/// A command a person runs from a plugin's page, as `plugin.json` names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct TaskSpec {
    /// The name it is run by: lower-case letters, digits, `-` and `_`.
    pub name: String,
    /// What its button says.
    #[serde(default)]
    pub label: Option<String>,
    /// What it does, in a line.
    #[serde(default)]
    pub description: Option<String>,
    /// Its steps, run one after another until one fails: a program and
    /// its arguments each.
    pub steps: Vec<Vec<String>>,
    /// What a person picks or fills in before it runs, as `${input.<key>}`.
    #[serde(default)]
    pub inputs: Vec<SettingSpec>,
    /// The requirements, by what people call them, that must be there
    /// before it runs.
    #[serde(default)]
    pub needs: Vec<String>,
    /// The settings it's for; always, unless named.
    #[serde(default)]
    pub when: Option<Map<String, Value>>,
}

impl TaskSpec {
    /// What its button says.
    fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

/// What a plugin's placeholders stand for.
pub(super) struct Places<'a> {
    /// Its data folder.
    pub data: &'a Path,
    /// Its files.
    pub root: &'a Path,
    /// Its settings, by key.
    pub settings: &'a BTreeMap<String, String>,
    /// A task's inputs, by key.
    pub inputs: &'a BTreeMap<String, String>,
}

/// `text` with its placeholders filled in; `None` when it names one with
/// no value.
pub(super) fn filled_in(text: &str, places: &Places<'_>) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let end = after.find('}')?;
        let name = &after[..end];
        let value = match name {
            "data" => places.data.to_string_lossy().into_owned(),
            "plugin" => places.root.to_string_lossy().into_owned(),
            "home" => dirs::home_dir()?.to_string_lossy().into_owned(),
            _ => {
                if let Some(key) = name.strip_prefix("settings.") {
                    places.settings.get(key)?.clone()
                } else {
                    places.inputs.get(name.strip_prefix("input.")?)?.clone()
                }
            }
        };
        out.push_str(&value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// The placeholders `text` names that a plugin can't fill: not one of
/// its settings (or, in a task, its inputs).
fn unknown_places<'a>(text: &'a str, settings: &[&str], inputs: &[&str]) -> Vec<&'a str> {
    let mut unknown = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        let after = &rest[at + 2..];
        let Some(end) = after.find('}') else {
            unknown.push(after);
            break;
        };
        let name = &after[..end];
        let known = matches!(name, "data" | "plugin" | "home")
            || name
                .strip_prefix("settings.")
                .is_some_and(|key| settings.contains(&key))
            || name
                .strip_prefix("input.")
                .is_some_and(|key| inputs.contains(&key));
        if !known {
            unknown.push(name);
        }
        rest = &after[end + 1..];
    }
    unknown
}

/// Whether `when` holds for `settings`.
///
/// Each setting it names has the value it names, or one of a list; no
/// `when` always holds.
pub(super) fn holds(
    when: Option<&Map<String, Value>>,
    settings: &BTreeMap<String, String>,
) -> bool {
    when.is_none_or(|when| {
        when.iter().all(|(key, wanted)| {
            let have = settings.get(key).map(String::as_str);
            // (A toggle is kept as `true` or `false`, and may be named so.)
            let is = |w: &Value| match w {
                Value::Bool(b) => have == Some(if *b { "true" } else { "false" }),
                other => other.as_str() == have,
            };
            match wanted {
                Value::Array(any) => any.iter().any(is),
                one => is(one),
            }
        })
    })
}

/// A plugin's MCP servers `mcp` as they are used: those whose `when`
/// holds, their placeholders filled in, each program started in the
/// plugin's folder unless it names one. An environment variable or header
/// that names a setting with no value is left out.
pub(super) fn servers(mcp: &Map<String, Value>, places: &Places<'_>) -> Map<String, Value> {
    let text = |value: &Value| {
        value
            .as_str()
            .map(|t| filled_in(t, places).unwrap_or_default())
    };
    mcp.iter()
        .filter(|(_, spec)| holds(spec["when"].as_object(), places.settings))
        .map(|(name, spec)| {
            let mut spec = spec.clone();
            if let Some(entry) = spec.as_object_mut() {
                entry.remove("when");
                for key in ["url", "cwd"] {
                    if let Some(filled) = entry.get(key).and_then(text) {
                        entry.insert(key.to_owned(), json!(filled));
                    }
                }
                if let Some(Value::Array(parts)) = entry.get_mut("command") {
                    for part in parts.iter_mut() {
                        if let Some(filled) = text(part) {
                            *part = json!(filled);
                        }
                    }
                }
                for key in ["environment", "headers"] {
                    if let Some(Value::Object(pairs)) = entry.get_mut(key) {
                        *pairs = pairs
                            .iter()
                            .filter_map(|(k, v)| {
                                let v = v.as_str().and_then(|t| filled_in(t, places))?;
                                Some((k.clone(), json!(v)))
                            })
                            .collect();
                    }
                }
                if entry.get("url").is_none() && entry.get("cwd").is_none() {
                    entry.insert("cwd".to_owned(), json!(places.root));
                }
            }
            (name.clone(), spec)
        })
        .collect()
}

/// Why a plugin's `requires`, `tasks` and the placeholders of its `mcp`
/// can't be used as written, with `settings` its settings' keys; none
/// when they can.
pub(super) fn fault(
    requires: &[Requirement],
    tasks: &[TaskSpec],
    mcp: &Map<String, Value>,
    settings: &[&str],
) -> Option<String> {
    if requires.len() > LISTED || tasks.len() > LISTED {
        return Some(format!(
            "It names more than {LISTED} programs it requires, or tasks."
        ));
    }
    let named = |name: &str| {
        !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c))
    };
    if let Some(bad) = tasks.iter().find(|t| !named(&t.name)) {
        return Some(format!(
            "\"{}\" can't name a task: lower-case letters, digits, - and _ only.",
            bad.name
        ));
    }
    if let Some(bad) = tasks
        .iter()
        .find(|t| t.steps.is_empty() || t.steps.len() > STEPS || t.steps.iter().any(Vec::is_empty))
    {
        return Some(format!(
            "The task \"{}\" needs 1 to {STEPS} steps, each a program.",
            bad.name
        ));
    }
    if let Some(bad) = requires.iter().find(|r| {
        r.task
            .as_ref()
            .is_some_and(|task| !tasks.iter().any(|t| t.name == *task))
    }) {
        return Some(format!("{} names a task it doesn't have.", bad.called()));
    }
    if let Some((task, need)) = tasks.iter().find_map(|t| {
        t.needs
            .iter()
            .find(|need| !requires.iter().any(|r| r.called() == need.as_str()))
            .map(|need| (t, need))
    }) {
        return Some(format!(
            "The task \"{}\" needs {need}, which it doesn't require.",
            task.name
        ));
    }
    let mut texts: Vec<(&str, Vec<&str>)> = Vec::new();
    for requirement in requires {
        texts.push((&requirement.program, Vec::new()));
    }
    for task in tasks {
        let inputs: Vec<&str> = task.inputs.iter().map(|i| i.key.as_str()).collect();
        for part in task.steps.iter().flatten() {
            texts.push((part, inputs.clone()));
        }
    }
    let mut strings = Vec::new();
    for spec in mcp.values() {
        collect_strings(spec, &mut strings);
    }
    texts.extend(strings.into_iter().map(|s| (s, Vec::new())));
    texts.iter().find_map(|(text, inputs)| {
        let unknown = unknown_places(text, settings, inputs);
        unknown
            .first()
            .map(|name| format!("It names ${{{name}}}, which isn't one of its settings."))
    })
}

/// Every string in `value`, into `out`.
fn collect_strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Array(items) => items.iter().for_each(|v| collect_strings(v, out)),
        Value::Object(pairs) => pairs.values().for_each(|v| collect_strings(v, out)),
        _ => {}
    }
}

/// What a plugin's tasks and version checks ask of a person, each as
/// (the line shown, what's fingerprinted).
pub(super) fn asks(requires: &[Requirement], tasks: &[TaskSpec]) -> Vec<(String, Vec<u8>)> {
    let mut asks = Vec::new();
    for requirement in requires.iter().filter(|r| !r.version.is_empty()) {
        let line = format!(
            "Run {} {} to see its version",
            requirement.program,
            requirement.version.join(" ")
        );
        asks.push((line.clone(), line.into_bytes()));
    }
    for task in tasks {
        let steps: Vec<String> = task.steps.iter().map(|step| step.join(" ")).collect();
        asks.push((
            format!(
                "Run its task “{}” when you press it: {}",
                task.label(),
                steps.join(" ; ")
            ),
            format!("{}\n{}", task.name, steps.join("\n")).into_bytes(),
        ));
    }
    asks
}

/// The first requirement `task` needs that's missing, among `requires` (by
/// what people call them, as clients see them); none when it may run.
///
/// One whose version is still being asked doesn't hold it back, nor one
/// that isn't for the settings as they are.
pub(super) fn waits<'a>(task: &TaskSpec, requires: &[(&'a str, Value)]) -> Option<&'a str> {
    task.needs.iter().find_map(|need| {
        let (called, shown) = requires.iter().find(|(called, _)| called == need)?;
        let missing = shown["ok"] == json!(false) && shown["checking"] != json!(true);
        missing.then_some(*called)
    })
}

/// Where `program` is: the file it names when it's a path, else the
/// first match on the server's `PATH`. With `file`, any file at its path
/// will do, a program or not.
fn found(program: &str, file: bool) -> Option<PathBuf> {
    let runnable = |path: &Path| {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .is_ok_and(|m| m.is_file() && (file || m.permissions().mode() & 0o111 != 0))
    };
    if file && !program.contains('/') {
        return None;
    }
    if program.contains('/') {
        let path = PathBuf::from(program);
        return runnable(&path).then_some(path);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|path| runnable(path))
}

/// The first version number in `said`, such as `1.29.0` in
/// `comfy-cli version 1.29.0`.
fn version_in(said: &str) -> Option<semver::Version> {
    said.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|word| word.contains('.'))
        .find_map(|word| {
            let parts: Vec<&str> = word.trim_matches('.').split('.').take(3).collect();
            if parts.len() < 2 || parts.iter().any(|p| p.is_empty()) {
                return None;
            }
            let mut full = parts.join(".");
            if parts.len() == 2 {
                full.push_str(".0");
            }
            semver::Version::parse(&full).ok()
        })
}

/// Versions programs said, by path and the time the file last changed.
#[derive(Debug, Default)]
pub(crate) struct Versions {
    said: HashMap<(PathBuf, Option<SystemTime>), Option<String>>,
    /// Those being asked now.
    asking: Vec<PathBuf>,
}

/// A task run, as clients see it.
#[derive(Debug)]
pub(crate) struct Run {
    id: String,
    plugin: String,
    task: String,
    /// `running`, `done`, `failed` or `stopped`.
    status: &'static str,
    /// Why it failed.
    error: Option<String>,
    lines: VecDeque<String>,
    started: i64,
    ended: Option<i64>,
    stop: CancellationToken,
}

impl Run {
    fn shown(&self) -> Value {
        json!({
            "id": self.id, "plugin": self.plugin, "task": self.task, "status": self.status,
            "error": self.error, "output": self.lines, "started": self.started, "ended": self.ended,
        })
    }
}

/// The task runs kept: the last of each task.
#[derive(Debug, Default)]
pub(crate) struct Runs {
    runs: Vec<Run>,
}

impl Server {
    /// The data folder of plugin `name`: kept across its updates, removed
    /// with it.
    pub(super) fn plugin_data(&self, name: &str) -> PathBuf {
        self.plugins_dir().join(name).join("data")
    }

    /// How program `requirement` stands for a plugin, with `places` its
    /// placeholders: whether it's found, where, and its version when it
    /// was asked. The version of one found is asked in the background when
    /// `may_run` and it isn't known yet; clients hear when it is.
    pub(super) fn requirement_shown(
        self: &Arc<Self>,
        requirement: &Requirement,
        places: &Places<'_>,
        may_run: bool,
    ) -> Value {
        let name = requirement.called();
        let mut shown = json!({
            "name": name, "program": requirement.program, "min": requirement.min,
            "hint": requirement.hint, "task": requirement.task, "url": requirement.url,
        });
        let path = filled_in(&requirement.program, places)
            .as_deref()
            .and_then(|program| found(program, requirement.file));
        let Some(path) = path else {
            shown["ok"] = json!(false);
            shown["why"] = json!(format!("{name} isn't installed."));
            return shown;
        };
        shown["path"] = json!(path);
        if requirement.version.is_empty() || !may_run {
            shown["ok"] = json!(requirement.min.is_none() || requirement.version.is_empty());
            return shown;
        }
        let changed = path.metadata().and_then(|m| m.modified()).ok();
        let key = (path.clone(), changed);
        let known = lock(&self.plugins).versions.said.get(&key).cloned();
        let Some(said) = known else {
            shown["ok"] = json!(false);
            shown["checking"] = json!(true);
            self.ask_version(key, requirement.version.clone());
            return shown;
        };
        let version = said.as_deref().and_then(version_in);
        shown["version"] = json!(version.as_ref().map(ToString::to_string));
        let needed = requirement.min.as_deref().and_then(version_in);
        match (version, needed) {
            (None, Some(_)) => {
                shown["ok"] = json!(false);
                shown["why"] = json!(format!("{name} didn't say its version."));
            }
            (Some(have), Some(needed)) if have < needed => {
                shown["ok"] = json!(false);
                shown["why"] = json!(format!(
                    "{name} {have} is installed; {needed} or newer is needed."
                ));
            }
            _ => shown["ok"] = json!(true),
        }
        shown
    }

    /// Asks the program at `key`'s path its version with `args`, in the
    /// background, keeps what it said, and tells clients.
    fn ask_version(self: &Arc<Self>, key: (PathBuf, Option<SystemTime>), args: Vec<String>) {
        let mut plugins = lock(&self.plugins);
        if plugins.versions.asking.contains(&key.0) {
            return;
        }
        plugins.versions.asking.push(key.0.clone());
        drop(plugins);
        let server = Arc::clone(self);
        tokio::spawn(async move {
            let asked = tokio::process::Command::new(&key.0)
                .args(&args)
                .stdin(std::process::Stdio::null())
                .kill_on_drop(true)
                .output();
            let said = match tokio::time::timeout(VERSION_TIME, asked).await {
                Ok(Ok(out)) => Some(format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                )),
                _ => None,
            };
            let mut plugins = lock(&server.plugins);
            plugins.versions.asking.retain(|p| *p != key.0);
            plugins.versions.said.insert(key, said);
            drop(plugins);
            server.emit("plugin.updated", json!({}), None, None);
        });
    }

    /// The task runs of plugin `plugin`, as clients see them.
    pub(super) fn task_runs(&self, plugin: &str) -> Vec<Value> {
        lock(&self.plugins)
            .runs
            .runs
            .iter()
            .filter(|run| run.plugin == plugin)
            .map(Run::shown)
            .collect()
    }

    /// Starts task `spec` of plugin `plugin` with `inputs` and `places`;
    /// returns the run as clients see it.
    ///
    /// # Errors
    ///
    /// When it's running already, an input isn't one it takes or doesn't
    /// fit, or a step names a placeholder with no value.
    pub(super) fn start_task(
        self: &Arc<Self>,
        plugin: &str,
        spec: &TaskSpec,
        inputs: &Map<String, Value>,
        places: &Places<'_>,
    ) -> Result<Value, String> {
        let mut given = BTreeMap::new();
        for (key, value) in inputs {
            let Some(input) = spec.inputs.iter().find(|i| i.key == *key) else {
                return Err(format!("The task {} takes no input {key}.", spec.name));
            };
            if let Some(text) = input.text_of(value)? {
                given.insert(key.clone(), text);
            }
        }
        for input in &spec.inputs {
            if !given.contains_key(&input.key)
                && let Some(default) = input
                    .default
                    .as_ref()
                    .and_then(|d| input.text_of(d).ok().flatten())
            {
                given.insert(input.key.clone(), default);
            }
        }
        let filled = Places {
            inputs: &given,
            ..*places
        };
        let steps: Vec<Vec<String>> = spec
            .steps
            .iter()
            .map(|step| {
                step.iter()
                    .map(|part| {
                        filled_in(part, &filled).ok_or_else(|| {
                            format!("“{part}” names something that isn't filled in yet.")
                        })
                    })
                    .collect()
            })
            .collect::<Result<_, _>>()?;
        let stop = CancellationToken::new();
        let id = harlo_engine::ascending_id("tsk");
        let shown = {
            let mut plugins = lock(&self.plugins);
            let runs = &mut plugins.runs.runs;
            if runs
                .iter()
                .any(|r| r.plugin == plugin && r.task == spec.name && r.status == "running")
            {
                return Err(format!("“{}” is running already.", spec.label()));
            }
            runs.retain(|r| !(r.plugin == plugin && r.task == spec.name));
            let run = Run {
                id: id.clone(),
                plugin: plugin.to_owned(),
                task: spec.name.clone(),
                status: "running",
                error: None,
                lines: VecDeque::new(),
                started: harlo_engine::now(),
                ended: None,
                stop: stop.clone(),
            };
            let shown = run.shown();
            runs.push(run);
            shown
        };
        self.emit("plugin.task", shown.clone(), None, None);
        let server = Arc::clone(self);
        let data = places.data.to_path_buf();
        tokio::spawn(async move {
            let ended = server.run_steps(&id, &steps, &data, &stop).await;
            let shown = {
                let mut plugins = lock(&server.plugins);
                let Some(run) = plugins.runs.runs.iter_mut().find(|r| r.id == id) else {
                    return;
                };
                (run.status, run.error) = match ended {
                    Ok(()) => ("done", None),
                    Err(_) if stop.is_cancelled() => ("stopped", None),
                    Err(why) => ("failed", Some(why)),
                };
                run.ended = Some(harlo_engine::now());
                run.shown()
            };
            server.emit("plugin.task", shown, None, None);
            // What it installed shows on the plugin's page.
            server.emit("plugin.updated", json!({}), None, None);
        });
        Ok(shown)
    }

    /// Stops the run of task `task` of plugin `plugin`.
    ///
    /// # Errors
    ///
    /// When it isn't running.
    pub(super) fn stop_task(&self, plugin: &str, task: &str) -> Result<(), String> {
        let plugins = lock(&self.plugins);
        let run = plugins
            .runs
            .runs
            .iter()
            .find(|r| r.plugin == plugin && r.task == task && r.status == "running")
            .ok_or_else(|| format!("{task} isn't running."))?;
        run.stop.cancel();
        Ok(())
    }

    /// Runs `steps` one after another in `data` until one fails or `stop`,
    /// keeping their output on run `id`.
    async fn run_steps(
        &self,
        id: &str,
        steps: &[Vec<String>],
        data: &Path,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        std::fs::create_dir_all(data).map_err(|e| format!("Its data folder can't be made: {e}"))?;
        for step in steps {
            let Some((program, args)) = step.split_first() else {
                continue;
            };
            self.task_line(id, format!("$ {}", step.join(" ")));
            let mut child = tokio::process::Command::new(program)
                .args(args)
                .current_dir(data)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .process_group(0)
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| format!("{program} can't be started: {e}"))?;
            let group = child.id().and_then(|pid| i32::try_from(pid).ok());
            let (out, err) = (child.stdout.take(), child.stderr.take());
            let read = async {
                tokio::join!(self.task_output(id, out), self.task_output(id, err));
                child.wait().await
            };
            let status = tokio::select! {
                status = read => status.map_err(|e| e.to_string())?,
                () = stop.cancelled() => {
                    harlo_engine::tools::shell::end_group(group).await;
                    return Err("Stopped.".to_owned());
                }
            };
            if !status.success() {
                let code = status
                    .code()
                    .map_or_else(|| "a signal".to_owned(), |c| format!("code {c}"));
                return Err(format!("{program} ended with {code}."));
            }
        }
        Ok(())
    }

    /// Adds each line `reader` gives to run `id`'s output, until it ends.
    async fn task_output<R: tokio::io::AsyncRead + Unpin>(&self, id: &str, reader: Option<R>) {
        if let Some(reader) = reader {
            let reader = tokio::io::BufReader::new(reader);
            each_line(reader, |line| self.task_line(id, line)).await;
        }
    }

    /// Adds `line` to run `id`'s output and tells clients.
    fn task_line(&self, id: &str, line: String) {
        let line = if line.chars().count() > LINE {
            line.chars().take(LINE).chain("…".chars()).collect()
        } else {
            line
        };
        let told = {
            let mut plugins = lock(&self.plugins);
            let Some(run) = plugins.runs.runs.iter_mut().find(|r| r.id == id) else {
                return;
            };
            if run.lines.len() == KEPT_LINES {
                run.lines.pop_front();
            }
            run.lines.push_back(line.clone());
            json!({ "id": id, "plugin": run.plugin, "task": run.task, "line": line })
        };
        self.emit("plugin.task.output", told, None, None);
    }
}

/// Gives `on` each line of `reader`, until it ends.
///
/// Whatever the program writes: bytes that aren't text become `�`, and what
/// a line has past the most that's shown is dropped as it comes.
async fn each_line(mut reader: impl AsyncBufRead + Unpin, mut on: impl FnMut(String)) {
    /// More than [`LINE`] characters take.
    const MOST: usize = 4 * (LINE + 1);
    let mut line: Vec<u8> = Vec::new();
    let text = |line: &[u8]| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        String::from_utf8_lossy(line).into_owned()
    };
    while let Ok(read) = reader.fill_buf().await
        && !read.is_empty()
    {
        let end = read.iter().position(|b| *b == b'\n');
        let part = &read[..end.unwrap_or(read.len())];
        line.extend(part.iter().take(MOST.saturating_sub(line.len())));
        let used = part.len() + usize::from(end.is_some());
        reader.consume(used);
        if end.is_some() {
            on(text(&line));
            line.clear();
        }
    }
    if !line.is_empty() {
        on(text(&line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_tasks_output_is_read_to_its_end_whatever_it_holds() {
        let long = "x".repeat(20_000);
        let mut output = b"one\r\n50% \xff\xfe done\n\n".to_vec();
        output.extend(long.as_bytes());
        output.extend(b"\nlast");
        let mut lines = Vec::new();
        each_line(output.as_slice(), |line| lines.push(line)).await;
        assert_eq!(lines.len(), 5, "{}", lines.len());
        assert_eq!(lines[..3], ["one", "50% \u{fffd}\u{fffd} done", ""]);
        assert!(lines[3].len() > LINE && lines[3].len() < long.len());
        assert_eq!(lines[4], "last");
    }

    fn places<'a>(
        settings: &'a BTreeMap<String, String>,
        inputs: &'a BTreeMap<String, String>,
    ) -> Places<'a> {
        Places {
            data: Path::new("/data/comfy"),
            root: Path::new("/plugins/comfy/abc"),
            settings,
            inputs,
        }
    }

    #[test]
    fn placeholders_are_filled_or_the_text_is_refused() {
        let settings = BTreeMap::from([("url".to_owned(), "http://box:8188".to_owned())]);
        let inputs = BTreeMap::from([("gpu".to_owned(), "nvidia".to_owned())]);
        let p = places(&settings, &inputs);
        assert_eq!(
            filled_in("${data}/venv/bin/comfy --url=${settings.url}", &p).as_deref(),
            Some("/data/comfy/venv/bin/comfy --url=http://box:8188")
        );
        assert_eq!(filled_in("--${input.gpu}", &p).as_deref(), Some("--nvidia"));
        assert_eq!(filled_in("${settings.key}", &p), None);
        assert_eq!(filled_in("${what}", &p), None);
        assert_eq!(filled_in("${data", &p), None);
        assert_eq!(filled_in("plain $HOME", &p).as_deref(), Some("plain $HOME"));
    }

    #[test]
    fn a_servers_when_and_placeholders_follow_the_settings() {
        let mcp = json!({
            "comfyui": {
                "type": "local", "command": ["${data}/venv/bin/comfy-mcp"],
                "environment": { "COMFYUI_URL": "${settings.url}", "COMFY_BIN": "${data}/venv/bin/comfy" },
                "when": { "mode": "local" },
            },
            "comfy-cloud": {
                "type": "remote", "url": "https://cloud.comfy.org/mcp",
                "headers": { "X-API-Key": "${settings.key}" },
                "when": { "mode": ["cloud"] },
            },
        });
        let mcp = mcp.as_object().expect("servers");
        let none = BTreeMap::new();
        let local = BTreeMap::from([("mode".to_owned(), "local".to_owned())]);
        let used = servers(mcp, &places(&local, &none));
        assert_eq!(used.keys().collect::<Vec<_>>(), ["comfyui"]);
        let comfy = &used["comfyui"];
        assert_eq!(comfy["command"][0], "/data/comfy/venv/bin/comfy-mcp");
        assert_eq!(comfy["cwd"], "/plugins/comfy/abc");
        assert!(comfy.get("when").is_none());
        // No address set: the variable is left out, not set empty.
        assert_eq!(
            comfy["environment"],
            json!({ "COMFY_BIN": "/data/comfy/venv/bin/comfy" })
        );
        let cloud = BTreeMap::from([
            ("mode".to_owned(), "cloud".to_owned()),
            ("key".to_owned(), "comfyui-123".to_owned()),
        ]);
        let used = servers(mcp, &places(&cloud, &none));
        assert_eq!(used.keys().collect::<Vec<_>>(), ["comfy-cloud"]);
        assert_eq!(used["comfy-cloud"]["headers"]["X-API-Key"], "comfyui-123");
        assert!(used["comfy-cloud"].get("cwd").is_none());
    }

    #[test]
    fn what_a_plugin_names_must_be_something_it_has() {
        let task = |name: &str, steps: Vec<Vec<&str>>| TaskSpec {
            name: name.to_owned(),
            label: None,
            description: None,
            steps: steps
                .into_iter()
                .map(|s| s.into_iter().map(str::to_owned).collect())
                .collect(),
            inputs: Vec::new(),
            needs: Vec::new(),
            when: None,
        };
        let mcp = Map::new();
        let fine = task("setup", vec![vec!["python3", "-m", "venv", "${data}/venv"]]);
        assert_eq!(fault(&[], std::slice::from_ref(&fine), &mcp, &[]), None);
        let unknown = task(
            "setup",
            vec![vec!["comfy", "--workspace=${settings.where}"]],
        );
        assert!(
            fault(&[], &[unknown], &mcp, &["url"])
                .is_some_and(|why| why.contains("${settings.where}"))
        );
        assert!(fault(&[], &[task("Set Up", vec![vec!["x"]])], &mcp, &[]).is_some());
        assert!(fault(&[], &[task("empty", vec![])], &mcp, &[]).is_some());
        let orphan = Requirement {
            name: None,
            program: "comfy".to_owned(),
            version: Vec::new(),
            min: None,
            hint: None,
            task: Some("install".to_owned()),
            url: None,
            file: false,
            when: None,
        };
        assert!(
            fault(
                std::slice::from_ref(&orphan),
                std::slice::from_ref(&fine),
                &mcp,
                &[]
            )
            .is_some()
        );
        let mut needy = fine.clone();
        needy.needs = vec!["ComfyUI".to_owned()];
        assert!(
            fault(&[], std::slice::from_ref(&needy), &mcp, &[])
                .is_some_and(|why| why.contains("needs ComfyUI")),
            "a need is one of its requirements"
        );
        let comfyui = Requirement {
            name: Some("ComfyUI".to_owned()),
            task: None,
            ..orphan
        };
        assert_eq!(fault(&[comfyui], &[needy], &mcp, &[]), None);
    }

    #[test]
    fn a_task_waits_for_what_it_needs_that_is_missing() {
        let task: TaskSpec = serde_json::from_value(json!({
            "name": "start", "steps": [["comfy", "launch"]], "needs": ["comfy-cli", "ComfyUI"]
        }))
        .expect("a task");
        let stands = |ok: bool, checking: bool| json!({ "ok": ok, "checking": checking });
        assert_eq!(
            waits(
                &task,
                &[
                    ("comfy-cli", stands(true, false)),
                    ("ComfyUI", stands(false, false))
                ]
            ),
            Some("ComfyUI")
        );
        assert_eq!(
            waits(
                &task,
                &[
                    ("comfy-cli", stands(false, true)),
                    ("ComfyUI", stands(true, false))
                ]
            ),
            None,
            "a version still asked doesn't hold it back"
        );
        assert_eq!(waits(&task, &[]), None, "nor what isn't for these settings");
    }

    #[test]
    fn a_file_requirement_is_any_file_at_its_path() {
        let folder = tempfile::tempdir().expect("a folder");
        let main = folder.path().join("main.py");
        std::fs::write(&main, "print()").expect("main.py");
        let path = main.to_string_lossy();
        assert_eq!(found(&path, true), Some(main.clone()));
        assert_eq!(found(&path, false), None, "not a program");
        assert_eq!(
            found("main.py", true),
            None,
            "a file isn't looked for on PATH"
        );
    }

    #[test]
    fn versions_are_read_from_what_programs_say() {
        let v = |said: &str| version_in(said).map(|v| v.to_string());
        assert_eq!(v("comfy-cli version 1.29.0").as_deref(), Some("1.29.0"));
        assert_eq!(v("Python 3.12").as_deref(), Some("3.12.0"));
        assert_eq!(v("v2.0.1-beta").as_deref(), Some("2.0.1"));
        assert_eq!(v("no number here"), None);
    }
}
