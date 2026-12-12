//! Settings → Local models: the server's computer, the engine chosen
//! with its install, its server and the models it can serve, and how the
//! other engines stand.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;

use harlo_core::server::{
    LocalEngine, LocalJob, LocalJobKind, LocalModel, LocalModelState, LocalServerState, Location,
};
use slint::{ModelRc, SharedString, VecModel};

use super::{field, heading, int, note, pair};
use crate::app::{App, Field, SettingChoice};
use crate::ui::SheetRow;
use crate::window;

/// The section's rows.
pub(super) fn local_rows(app: &App) -> Vec<SheetRow> {
    let local = &app.local;
    let here = matches!(app.location, Location::Local);
    if local.unsupported {
        return vec![note(if here {
            // Harlo never stops the server, which outlives the window.
            "Harlo's server on this computer was started before this update and doesn't run \
             models yet. The new one takes over the next time it starts, such as after you log \
             in again."
        } else {
            "The server Harlo is following is from before it ran models. Update Harlo on its \
             computer to set them up from here."
        })];
    }
    let mut rows = Vec::new();
    if let Some(why) = &local.error {
        rows.push(pair("Not done", why, 2));
    }
    let Some(state) = &local.state else {
        rows.push(pair("Hardware", "Looking…", 3));
        return rows;
    };
    let Some(folder) = &state.folder else {
        rows.push(note(
            "This system has no folder for app data, so nothing can be installed.",
        ));
        rows.extend(hardware_rows(app));
        return rows;
    };
    if state.computer.is_some() {
        let id = app.local_engine();
        let chosen = state
            .engines
            .iter()
            .enumerate()
            .find(|(_, engine)| engine.suits && engine.id == id);
        if let Some((index, engine)) = chosen {
            rows.push(heading("Engine"));
            let suited: Vec<&LocalEngine> = local.suited().collect();
            rows.push(choose(
                SettingChoice::LocalEngine,
                "",
                "",
                suited.iter().map(|e| e.name.clone()).collect(),
                suited.iter().position(|e| e.id == id).unwrap_or_default(),
            ));
            rows.push(note(&about(engine)));
            engine_rows(engine, int(index), &mut rows);
            model_rows(app, engine, &mut rows);
        }
        other_rows(app, &id, &mut rows);
    }
    rows.extend(hardware_rows(app));
    rows.push(note(&format!(
        "Kept in {folder}{}. A model server keeps running after Harlo closes, until it's \
         stopped here, and its models are in the model menu by themselves. Everything that \
         follows this server sees them.",
        if here { "" } else { " on that computer" }
    )));
    rows
}

/// What the server's computer has to run models with.
fn hardware_rows(app: &App) -> Vec<SheetRow> {
    let mut rows = vec![heading("Hardware")];
    match app.local.state.as_ref().and_then(|s| s.computer.as_ref()) {
        Some(computer) => {
            rows.push(pair("Graphics", &computer.graphics, 3));
            rows.push(pair("Memory", &computer.memory, 3));
            if let Some(disk) = &computer.disk {
                rows.push(pair("Free disk space", disk.trim_end_matches(" free"), 3));
            }
        }
        None => rows.push(pair("Graphics", "Looking…", 3)),
    }
    rows
}

/// The engines that aren't the one shown: how each stands in a line, then
/// the ones this computer can't run with why.
fn other_rows(app: &App, shown: &str, rows: &mut Vec<SheetRow>) {
    let Some(state) = &app.local.state else {
        return;
    };
    let mut first = true;
    for (index, engine) in state.engines.iter().enumerate() {
        if !engine.suits || engine.id == shown {
            continue;
        }
        if std::mem::take(&mut first) {
            rows.push(heading("The other engines"));
        }
        let ready = engine.server.state == LocalServerState::Ready && engine.job.is_none();
        let mut row = pair(&engine.name, &standing(engine), if ready { 1 } else { 3 });
        // A running server can be stopped without turning to its engine.
        if ready {
            row.action = "Stop".into();
            row.setting = window::ENGINE_SERVER;
            row.choice = int(index);
        }
        rows.push(row);
    }
    let unsuited: Vec<&LocalEngine> = state.engines.iter().filter(|e| !e.suits).collect();
    if !unsuited.is_empty() {
        rows.push(heading("Not for this computer"));
        for engine in unsuited {
            // The reason is a sentence or two: on a line of its own under
            // the name, where it wraps, so it doesn't squeeze the name.
            rows.push(SheetRow {
                kind: 13,
                name: engine.name.as_str().into(),
                value: engine.why.as_str().into(),
                ..SheetRow::default()
            });
        }
    }
}

/// How `engine` stands, in a line: its program, then its server when one
/// runs.
fn standing(engine: &LocalEngine) -> String {
    let program = match (&engine.job, &engine.installed) {
        (Some(job), _) => return job_words(job),
        (None, Some(installed)) if installed.own => installed.version.clone(),
        (None, Some(_)) => "Outside Harlo".to_owned(),
        (None, None) => "Not installed".to_owned(),
    };
    let server = &engine.server;
    match server.state {
        LocalServerState::Ready => match &server.model {
            Some(model) => format!("{program} · serves {model} at {}", server.address),
            None => format!("{program} · running at {}", server.address),
        },
        LocalServerState::Elsewhere => {
            format!("Running at {}, started outside Harlo", server.address)
        }
        LocalServerState::Starting => format!("{program} · starting…"),
        LocalServerState::Failed => format!("{program} · its server stopped"),
        LocalServerState::Stopped => program,
    }
}

/// What `engine` is, with what to know when the computer only just runs
/// it.
fn about(engine: &LocalEngine) -> String {
    if engine.why.is_empty() {
        engine.about.clone()
    } else {
        format!("{} {}", engine.about, engine.why)
    }
}

/// What a job says of itself: its step, how far it is, and its last
/// words.
fn job_words(job: &LocalJob) -> String {
    let mut words = format!("{}…", job.step.trim_end_matches('…'));
    if let Some(fraction) = job.progress {
        // Writing to a `String` can't fail.
        let _ = write!(words, " {}%", percent(fraction));
    }
    if !job.detail.is_empty() {
        words.push_str(" · ");
        words.push_str(&job.detail);
    }
    words
}

/// `engine`'s install and server rows; its buttons carry `item`.
fn engine_rows(engine: &LocalEngine, item: i32, rows: &mut Vec<SheetRow>) {
    let installing = engine
        .job
        .as_ref()
        .filter(|job| job.kind == LocalJobKind::Install);
    let mut row = match (installing, &engine.installed) {
        (Some(job), _) => {
            let mut row = pair("Program", &job_words(job), 3);
            row.action = "Stop".into();
            row.setting = window::STOP_ENGINE_INSTALL;
            row
        }
        (None, Some(installed)) if !installed.own => {
            pair("Program", "Outside Harlo, on this computer", 1)
        }
        (None, Some(installed)) => match engine.latest.as_ref().filter(|_| engine.update) {
            Some(latest) => {
                let mut row = pair(
                    "Program",
                    &format!("{}, and {} is out", installed.version, latest.version),
                    4,
                );
                row.action = "Update".into();
                row.setting = window::INSTALL_ENGINE;
                row
            }
            None => pair("Program", &installed.version, 1),
        },
        (None, None) => {
            let mut row = pair("Program", "Not installed", 3);
            match &engine.latest {
                Some(latest) => {
                    row.action = if latest.size > 0 {
                        format!("Install {} MB", latest.size.div_ceil(1_000_000))
                    } else {
                        format!("Install {}", latest.version)
                    }
                    .into();
                    row.setting = window::INSTALL_ENGINE;
                }
                None if engine.latest_error.is_some() => {}
                None => row.value = "Looking for the newest release…".into(),
            }
            row
        }
    };
    row.choice = item;
    rows.push(row);
    if let Some(why) = &engine.latest_error {
        rows.push(pair("No release", why, 2));
    }
    if let Some(why) = &engine.error {
        rows.push(pair("Not done", why, 2));
    }
    if engine.installed.is_some() || engine.server.state == LocalServerState::Elsewhere {
        server_rows(engine, item, rows);
    }
}

/// `engine`'s server: how it stands, with Start or Stop.
fn server_rows(engine: &LocalEngine, item: i32, rows: &mut Vec<SheetRow>) {
    let server = &engine.server;
    let address = &server.address;
    let working = engine
        .job
        .as_ref()
        .filter(|job| matches!(job.kind, LocalJobKind::Start | LocalJobKind::Stop));
    let mut row = match (working, server.state) {
        (Some(job), _) if job.kind == LocalJobKind::Stop => pair("Server", "Stopping…", 3),
        (Some(job), _) => {
            let mut row = pair("Server", &job_words(job), 3);
            row.action = "Stop".into();
            row
        }
        (None, LocalServerState::Starting) => pair("Server", "Starting…", 3),
        (None, LocalServerState::Ready) => {
            let mut row = pair("Server", &format!("Running at {address}"), 1);
            row.action = "Stop".into();
            row
        }
        (None, LocalServerState::Elsewhere) => pair(
            "Server",
            &format!("Running at {address}, started outside Harlo"),
            1,
        ),
        (None, LocalServerState::Failed) => {
            let mut row = pair("Server", &server.why, 2);
            row.action = "Start".into();
            row
        }
        // Ollama serves all it has; the others need a model first.
        (None, LocalServerState::Stopped) if server.model.is_none() && engine.id != "ollama" => {
            pair("Server", "Stopped; get a model below and press Serve", 3)
        }
        (None, LocalServerState::Stopped) => {
            let mut row = pair("Server", "Stopped", 3);
            row.action = "Start".into();
            row
        }
    };
    if !row.action.is_empty() {
        row.setting = window::ENGINE_SERVER;
        row.choice = item;
    }
    rows.push(row);
    if let Some(model) = &server.model {
        rows.push(pair("Serves", model, 3));
    }
}

/// A context in tokens, as Settings names it.
fn context_name(tokens: u32) -> String {
    if tokens == 0 {
        "As much as fits".to_owned()
    } else {
        format!("{}k", tokens / 1024)
    }
}

/// A row that chooses among `options`, `chosen` of them taken, for
/// `choice`.
fn choose(
    choice: SettingChoice,
    name: &str,
    what: &str,
    options: Vec<String>,
    chosen: usize,
) -> SheetRow {
    let options: Vec<SharedString> = options.into_iter().map(Into::into).collect();
    SheetRow {
        kind: 4,
        name: name.into(),
        value: what.into(),
        setting: int(chosen),
        options: ModelRc::new(VecModel::from(options)),
        choice: int(SettingChoice::ALL
            .iter()
            .position(|c| *c == choice)
            .unwrap_or_default()),
        ..SheetRow::default()
    }
}

/// The models `engine`, the one shown, can serve, with the context its
/// server gets.
fn model_rows(app: &App, engine: &LocalEngine, rows: &mut Vec<SheetRow>) {
    let local = &app.local;
    let id = &engine.id;
    rows.push(heading("Models"));
    if engine.contexts.len() > 1 {
        rows.push(choose(
            SettingChoice::LocalContext,
            "Context",
            "How much its server keeps in mind, from the next time it starts.",
            engine.contexts.iter().map(|c| context_name(*c)).collect(),
            engine
                .contexts
                .iter()
                .position(|c| *c == engine.context)
                .unwrap_or_default(),
        ));
    }
    if engine.searches {
        rows.push(field(
            Field::LocalSearch,
            "Search",
            &local.search,
            "A model's name on Hugging Face",
        ));
    }
    if let Some(why) = &local.offers_error {
        rows.push(pair("No list", why, 2));
        return;
    }
    let listed = local
        .offered
        .as_ref()
        .is_some_and(|(engine, search)| engine == id && *search == local.search);
    if !listed {
        rows.push(pair("", "Looking…", 3));
        return;
    }
    if local.offers.is_empty() {
        rows.push(note(if local.search.is_empty() {
            "None of its models fit this computer's memory."
        } else {
            "Nothing by that name that it can serve."
        }));
        return;
    }
    rows.push(note(match engine.id.as_str() {
        "strata" => "It downloads a model itself the first time it starts with it.",
        "vllm" | "mlx" => "The most downloaded that fit this computer; search for any other.",
        "basalt" | "ninfer" => "Each is tens of GB to download.",
        _ => "Most capable first, each in the largest size that fits.",
    }));
    for (index, offer) in local.offers.iter().enumerate() {
        rows.push(offer_row(engine, index, offer));
    }
}

/// An offered model, with Get, its progress, or Serve.
fn offer_row(engine: &LocalEngine, index: usize, offer: &LocalModel) -> SheetRow {
    let about = &offer.about;
    let mut row = pair(&offer.title, about, 3);
    row.choice = int(index);
    let job = engine.job.as_ref().filter(|job| job.model == offer.id);
    let getting = job.filter(|job| job.kind == LocalJobKind::Get);
    if let Some(job) = getting {
        // Ollama's server starts first when it doesn't run.
        let words = if job.step.starts_with("Downloading") {
            format!("Downloading… {}%", job.progress.map_or(0, percent))
        } else {
            format!("{}…", job.step.trim_end_matches('…'))
        };
        row.value = format!("{about} · {words}").into();
        row.action = "Stop".into();
        row.setting = window::STOP_LOCAL_MODEL;
        return row;
    }
    if job.is_some_and(|job| job.kind == LocalJobKind::Start) {
        row.value = format!("{about} · Starting…").into();
        return row;
    }
    match offer.state {
        LocalModelState::None | LocalModelState::Getting => {
            if App::local_gets(offer) {
                row.action = "Get".into();
                row.setting = window::GET_LOCAL_MODEL;
            }
        }
        LocalModelState::Served => {
            row.tone = 1;
            row.value = format!("{about} · Served").into();
        }
        // Ollama serves whatever it has.
        LocalModelState::Ready if engine.id == "ollama" => {
            row.tone = 1;
            row.value = format!("{about} · Ready").into();
        }
        LocalModelState::Ready => {
            // Strata's models aren't here until it gets them itself.
            if engine.id != "strata" {
                row.tone = 1;
                row.value = format!("{about} · Downloaded").into();
            }
            if engine.installed.is_some() && engine.job.is_none() && offer.fits {
                row.action = "Serve".into();
                row.setting = window::SERVE_LOCAL_MODEL;
            }
        }
    }
    row
}

/// A fraction from 0 to 1 as a whole percentage.
fn percent(fraction: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a fraction from 0 to 1 as a whole percentage"
    )]
    let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
    percent
}
