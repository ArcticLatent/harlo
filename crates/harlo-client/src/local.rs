//! Models run on the server's computer: the engines it can install, the
//! models they serve and the servers it starts for them.
//!
//! The server owns them, so a client following a server on another
//! computer sets up that computer's. A server from before it ran models
//! doesn't have these routes; [`Client::local_models`] then gives `None`.

// Rust guideline compliant 2026-10-09

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use crate::{Client, Error};

/// What the server's computer has to run models with.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LocalComputer {
    /// Its graphics card, or that it has none.
    #[serde(default)]
    pub graphics: String,
    /// Its memory.
    #[serde(default)]
    pub memory: String,
    /// The disk space free where models go, when known.
    #[serde(default)]
    pub disk: Option<String>,
}

/// An engine as installed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LocalInstalled {
    /// Its version; empty for one Harlo didn't install.
    #[serde(default)]
    pub version: String,
    /// Whether Harlo installed it.
    #[serde(default)]
    pub own: bool,
}

/// An engine's newest release.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LocalRelease {
    /// Its version.
    #[serde(default)]
    pub version: String,
    /// What it downloads, in bytes; 0 when unknown.
    #[serde(default)]
    pub size: u64,
}

/// What kind of work is under way on an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalJobKind {
    /// It's being installed or updated.
    #[default]
    Install,
    /// A model is being downloaded for it.
    Get,
    /// Its server is starting.
    Start,
    /// Its server is stopping.
    Stop,
}

/// What is happening to an engine.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct LocalJob {
    /// What kind of work it is.
    #[serde(default)]
    pub kind: LocalJobKind,
    /// The model it's for, when it's for one.
    #[serde(default)]
    pub model: String,
    /// What is being done.
    #[serde(default)]
    pub step: String,
    /// How far it is, from 0 to 1, when known.
    #[serde(default)]
    pub progress: Option<f64>,
    /// What it last said.
    #[serde(default)]
    pub detail: String,
}

/// How an engine's server stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalServerState {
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
    Failed,
}

/// An engine's server.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LocalServer {
    /// How it stands.
    #[serde(default)]
    pub state: LocalServerState,
    /// Why it failed, when it did.
    #[serde(default)]
    pub why: String,
    /// Where it answers, on the server's computer.
    #[serde(default)]
    pub address: String,
    /// The model it was started with, when Harlo chose one.
    #[serde(default)]
    pub model: Option<String>,
    /// The models it lists.
    #[serde(default)]
    pub models: Vec<String>,
}

/// An engine that runs models on the server's computer.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalEngine {
    /// Its ID, as requests name it.
    pub id: String,
    /// Its name.
    #[serde(default)]
    pub name: String,
    /// What it is, in a sentence.
    #[serde(default)]
    pub about: String,
    /// Whether the computer can run it.
    #[serde(default)]
    pub suits: bool,
    /// Why it can't, or what to know when it only just can.
    #[serde(default)]
    pub why: String,
    /// The engine as installed, when it is.
    #[serde(default)]
    pub installed: Option<LocalInstalled>,
    /// Its newest release, once the server asked.
    #[serde(default)]
    pub latest: Option<LocalRelease>,
    /// Why the newest release isn't known, when asking failed.
    #[serde(default)]
    pub latest_error: Option<String>,
    /// Whether the newest release is newer than what's installed.
    #[serde(default)]
    pub update: bool,
    /// What is happening to it.
    #[serde(default)]
    pub job: Option<LocalJob>,
    /// Why the last thing done to it failed.
    #[serde(default)]
    pub error: Option<String>,
    /// Its server.
    #[serde(default)]
    pub server: LocalServer,
    /// The contexts its server can be given, in tokens; 0 stands for as
    /// much as fits.
    #[serde(default)]
    pub contexts: Vec<u32>,
    /// The context its server gets the next time it starts.
    #[serde(default)]
    pub context: u32,
    /// Whether its models can be searched for.
    #[serde(default)]
    pub searches: bool,
    /// How many jobs on it have ended since the server started: when it
    /// grows, its models may stand differently.
    #[serde(default)]
    pub ended: u64,
}

/// Models run on the server's computer.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct LocalModels {
    /// The computer, once the server looked at it.
    #[serde(default)]
    pub computer: Option<LocalComputer>,
    /// Where engines and models are kept on it.
    #[serde(default)]
    pub folder: Option<String>,
    /// The engines.
    #[serde(default)]
    pub engines: Vec<LocalEngine>,
}

/// Where a model an engine is offered stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalModelState {
    /// Not on the computer.
    #[default]
    None,
    /// Being downloaded.
    Getting,
    /// On the computer.
    Ready,
    /// The engine's server serves it, or is starting with it.
    Served,
}

/// A model an engine can serve on the server's computer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LocalModel {
    /// What requests name it by.
    pub id: String,
    /// Its name.
    #[serde(default)]
    pub title: String,
    /// What to know before getting it: its size and how it fits.
    #[serde(default)]
    pub about: String,
    /// Whether it fits the computer.
    #[serde(default)]
    pub fits: bool,
    /// Where it stands.
    #[serde(default)]
    pub state: LocalModelState,
}

impl Client {
    /// The engines on the server's computer; `None` from a server that
    /// doesn't run models.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or rejects the password.
    pub async fn local_models(&self) -> Result<Option<LocalModels>, Error> {
        match Self::json(self.request(Method::GET, "/harlo/local")).await {
            Ok(v) => Ok(Some(serde_json::from_value(v["data"].clone())?)),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The models engine `engine` can serve on the server's computer;
    /// those matching `search`, for an engine whose models are searched.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached, hasn't looked at its
    /// computer yet, or can't reach the site that lists the models.
    pub async fn local_offers(&self, engine: &str, search: &str) -> Result<Vec<LocalModel>, Error> {
        let request = self
            .request(Method::GET, "/harlo/local/models")
            .query(&[("engine", engine), ("search", search)]);
        let v = Self::json(request).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// Has the server do `what` for local models, with `body`.
    async fn local_act(&self, what: &str, body: serde_json::Value) -> Result<(), Error> {
        let request = self
            .request(Method::POST, &format!("/harlo/local/{what}"))
            .json(&body);
        Self::send(request).await.map(drop)
    }

    /// Has the server look at its computer, at what's installed and at
    /// the engines' newest releases; what it finds follows as events.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or doesn't run models.
    pub async fn local_look(&self) -> Result<(), Error> {
        self.local_act("look", json!({})).await
    }

    /// Installs engine `engine`'s newest release on the server's
    /// computer, or updates to it.
    ///
    /// # Errors
    ///
    /// Fails when the engine is busy, doesn't suit the computer, or its
    /// newest release isn't known.
    pub async fn local_install(&self, engine: &str) -> Result<(), Error> {
        self.local_act("install", json!({ "engine": engine })).await
    }

    /// Stops what is happening to engine `engine`: an install, a model
    /// being downloaded, or its server starting.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or knows no such engine.
    pub async fn local_cancel(&self, engine: &str) -> Result<(), Error> {
        self.local_act("cancel", json!({ "engine": engine })).await
    }

    /// Downloads model `model` for engine `engine`.
    ///
    /// # Errors
    ///
    /// Fails when the engine is busy or wasn't offered that model.
    pub async fn local_get(&self, engine: &str, model: &str) -> Result<(), Error> {
        self.local_act("get", json!({ "engine": engine, "model": model }))
            .await
    }

    /// Has engine `engine` serve model `model`: its server starts with
    /// it, again if it runs with another.
    ///
    /// # Errors
    ///
    /// Fails when the engine is busy, wasn't offered that model, or the
    /// model isn't on the computer.
    pub async fn local_serve(&self, engine: &str, model: &str) -> Result<(), Error> {
        self.local_act("serve", json!({ "engine": engine, "model": model }))
            .await
    }

    /// Starts engine `engine`'s server, or stops it.
    ///
    /// # Errors
    ///
    /// Fails when the engine is busy, isn't installed, or has no model
    /// to serve.
    pub async fn local_switch(&self, engine: &str, on: bool) -> Result<(), Error> {
        self.local_act("server", json!({ "engine": engine, "on": on }))
            .await
    }

    /// Chooses the context engine `engine`'s server gets the next time
    /// it starts, in tokens; 0 leaves it to the engine.
    ///
    /// # Errors
    ///
    /// Fails when the engine doesn't take that context.
    pub async fn local_context(&self, engine: &str, context: u32) -> Result<(), Error> {
        self.local_act("context", json!({ "engine": engine, "context": context }))
            .await
    }
}
