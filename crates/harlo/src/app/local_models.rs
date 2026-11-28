//! Settings → Local models: the engines on the server's computer, their
//! servers, and the models they can serve.
//!
//! The server owns all of it: this page shows what it tells and asks it
//! to install, download, start and stop. Following a server on another
//! computer, the page sets up that computer.

// Rust guideline compliant 2026-10-09

use harlo_core::server::{
    LocalEngine, LocalJobKind, LocalModel, LocalModelState, LocalModels, LocalServerState,
};
use harlo_core::workspace::EventKind;

use super::{App, Message, Section, Sheet};
use crate::task::Task;

/// The engine models are got for unless another is chosen.
const FIRST_ENGINE: &str = "ollama";

/// Something that happened to local models.
#[derive(Debug, Clone)]
pub enum LocalEvent {
    /// Have the server look at its computer, its engines and their
    /// servers again.
    Look,
    /// What the server tells of its engines; `None` from a server that
    /// doesn't run models.
    State(Result<Option<Box<LocalModels>>, String>),
    /// The models an engine can serve, for a search.
    Offers {
        /// The engine.
        engine: String,
        /// What was searched for.
        search: String,
        /// The models, or why they couldn't be listed.
        offers: Result<Vec<LocalModel>, String>,
    },
    /// Install or update the engine numbered so.
    Install(usize),
    /// Stop what is happening to that engine.
    Cancel(usize),
    /// Start that engine's server, or stop it when it runs.
    Server(usize),
    /// Get the offered model numbered so for the chosen engine.
    Get(usize),
    /// Stop getting it.
    StopGet,
    /// Have the chosen engine serve that model.
    Serve(usize),
    /// Search the chosen engine's models for this.
    Search(String),
    /// Take the context numbered so among the chosen engine's.
    Context(usize),
    /// The server did what was asked, or why not.
    Done(Result<(), String>),
}

/// What of an engine decides how its models stand: when it changes, they
/// are listed again.
type Standing = (u64, Option<(LocalJobKind, String)>, LocalServerState, bool);

/// Local models, as the page shows them.
#[derive(Debug, Default)]
pub struct LocalPage {
    /// What the server tells; `None` until it's read.
    pub state: Option<LocalModels>,
    /// Whether the server is one from before it ran models.
    pub unsupported: bool,
    /// Why the last thing asked wasn't done.
    pub error: Option<String>,
    /// The models the chosen engine is offered.
    pub offers: Vec<LocalModel>,
    /// The engine and search those are for.
    pub offered: Option<(String, String)>,
    /// Why they couldn't be listed.
    pub offers_error: Option<String>,
    /// What the chosen engine's models are searched for.
    pub search: String,
    /// Whether the state is being read.
    reading: bool,
    /// Whether it changed while it was being read.
    stale: bool,
    /// How the engine stood when its models were listed.
    listed: Option<Standing>,
}

impl LocalPage {
    /// The engine with ID `id`.
    #[must_use]
    pub fn engine(&self, id: &str) -> Option<&LocalEngine> {
        self.state.as_ref()?.engines.iter().find(|e| e.id == id)
    }

    /// The engines the computer can run.
    pub fn suited(&self) -> impl Iterator<Item = &LocalEngine> {
        self.state
            .iter()
            .flat_map(|state| state.engines.iter())
            .filter(|engine| engine.suits)
    }
}

/// How `engine` stands, for its models.
fn standing(engine: &LocalEngine) -> Standing {
    (
        engine.ended,
        engine.job.as_ref().map(|job| (job.kind, job.model.clone())),
        engine.server.state,
        engine.installed.is_some(),
    )
}

impl App {
    /// The engine Settings gets models for: the one chosen, or the first
    /// the computer can run.
    #[must_use]
    pub fn local_engine(&self) -> String {
        let chosen = &self.preferences.local_engine;
        let mut suited = self.local.suited();
        let first = suited.next();
        if first.is_some_and(|e| e.id == *chosen) || suited.any(|e| e.id == *chosen) {
            return chosen.clone();
        }
        first.map_or_else(|| FIRST_ENGINE.to_owned(), |engine| engine.id.clone())
    }

    /// Whether Settings shows local models now.
    fn local_shown(&self) -> bool {
        self.sheets.open == Some(Sheet::Settings) && self.sheets.section == Section::LocalModels
    }

    /// Follows the server's event `kind`: a change to local models is
    /// read while the page shows.
    pub(super) fn local_follow(&mut self, kind: &EventKind) -> Task<Message> {
        if !matches!(kind, EventKind::LocalChanged) || !self.local_shown() {
            return Task::none();
        }
        self.read_local()
    }

    /// Reads what the server tells of its engines; one read at a time.
    fn read_local(&mut self) -> Task<Message> {
        if self.local.reading {
            self.local.stale = true;
            return Task::none();
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        self.local.reading = true;
        Task::perform(
            async move {
                client
                    .local_models()
                    .await
                    .map(|state| state.map(Box::new))
                    .map_err(|e| e.to_string())
            },
            |state| Message::Local(LocalEvent::State(state)),
        )
    }

    /// Has the server look at its computer and engines, and reads what it
    /// knows already.
    pub(super) fn look(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        self.local.error = None;
        // What it finds follows as events; a server from before it ran
        // models says so when its state is read.
        let asked = Task::perform(async move { client.local_look().await }, |_| {
            Message::Local(LocalEvent::Done(Ok(())))
        });
        Task::batch([asked, self.read_local()])
    }

    /// Lists the chosen engine's models when they aren't listed, or the
    /// engine stands differently than when they were.
    fn list_offers(&mut self, anyway: bool) -> Task<Message> {
        let id = self.local_engine();
        let Some(engine) = self.local.engine(&id) else {
            return Task::none();
        };
        let computer = self
            .local
            .state
            .as_ref()
            .is_some_and(|s| s.computer.is_some());
        if !computer || !engine.suits {
            return Task::none();
        }
        let now = standing(engine);
        let wanted = (id.clone(), self.local.search.clone());
        let same = self.local.offered.as_ref() == Some(&wanted)
            && self.local.listed.as_ref() == Some(&now);
        if same && !anyway {
            return Task::none();
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        if self.local.offered.as_ref() != Some(&wanted) {
            self.local.offers.clear();
        }
        self.local.offered = Some(wanted.clone());
        self.local.listed = Some(now);
        self.local.offers_error = None;
        let (engine, search) = wanted;
        Task::perform(
            async move {
                let offers = client.local_offers(&engine, &search).await.map_err(|e| {
                    e.server_message()
                        .map_or_else(|| e.to_string(), str::to_owned)
                });
                (engine, search, offers)
            },
            |(engine, search, offers)| {
                Message::Local(LocalEvent::Offers {
                    engine,
                    search,
                    offers,
                })
            },
        )
    }

    /// Asks the server for something, by `ask`; why it refused shows.
    fn ask_local<F, Fut>(&mut self, ask: F) -> Task<Message>
    where
        F: FnOnce(harlo_core::server::Client) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), harlo_core::server::Error>> + Send + 'static,
    {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        self.local.error = None;
        Task::perform(
            async move {
                ask(client).await.map_err(|e| {
                    e.server_message()
                        .map_or_else(|| e.to_string(), str::to_owned)
                })
            },
            |done| Message::Local(LocalEvent::Done(done)),
        )
    }

    /// The ID of the engine numbered `index`, as the server lists them.
    fn engine_at(&self, index: usize) -> Option<String> {
        let engine = self.local.state.as_ref()?.engines.get(index)?;
        Some(engine.id.clone())
    }

    /// Handles `event` on local models.
    pub(super) fn local_event(&mut self, event: LocalEvent) -> Task<Message> {
        match event {
            LocalEvent::Look => self.look(),
            LocalEvent::State(read) => self.local_state(read),
            LocalEvent::Offers {
                engine,
                search,
                offers,
            } => {
                // An answer for an engine or search since left is dropped.
                if self.local.offered == Some((engine, search)) {
                    match offers {
                        Ok(offers) => self.local.offers = offers,
                        Err(why) => self.local.offers_error = Some(why),
                    }
                }
                Task::none()
            }
            LocalEvent::Install(index) => match self.engine_at(index) {
                Some(id) => self.ask_local(move |c| async move { c.local_install(&id).await }),
                None => Task::none(),
            },
            LocalEvent::Cancel(index) => match self.engine_at(index) {
                Some(id) => self.ask_local(move |c| async move { c.local_cancel(&id).await }),
                None => Task::none(),
            },
            LocalEvent::Server(index) => {
                let Some(engine) = self
                    .local
                    .state
                    .as_ref()
                    .and_then(|state| state.engines.get(index))
                else {
                    return Task::none();
                };
                let starting = engine
                    .job
                    .as_ref()
                    .is_some_and(|job| job.kind == LocalJobKind::Start);
                let on = !starting
                    && !matches!(
                        engine.server.state,
                        LocalServerState::Ready | LocalServerState::Starting
                    );
                let id = engine.id.clone();
                self.ask_local(move |c| async move { c.local_switch(&id, on).await })
            }
            LocalEvent::Get(index) | LocalEvent::Serve(index) => {
                let serve = matches!(event, LocalEvent::Serve(_));
                let Some(model) = self.local.offers.get(index).map(|offer| offer.id.clone()) else {
                    return Task::none();
                };
                let id = self.local_engine();
                self.ask_local(move |c| async move {
                    if serve {
                        c.local_serve(&id, &model).await
                    } else {
                        c.local_get(&id, &model).await
                    }
                })
            }
            LocalEvent::StopGet => {
                let id = self.local_engine();
                self.ask_local(move |c| async move { c.local_cancel(&id).await })
            }
            LocalEvent::Search(text) => {
                text.trim().clone_into(&mut self.local.search);
                self.list_offers(false)
            }
            LocalEvent::Context(option) => {
                let id = self.local_engine();
                let Some(context) = self
                    .local
                    .engine(&id)
                    .and_then(|engine| engine.contexts.get(option).copied())
                else {
                    return Task::none();
                };
                self.ask_local(move |c| async move { c.local_context(&id, context).await })
            }
            LocalEvent::Done(Ok(())) => Task::none(),
            LocalEvent::Done(Err(why)) => {
                self.local.error = Some(why);
                Task::none()
            }
        }
    }

    /// Takes what the server tells of its engines.
    fn local_state(&mut self, read: Result<Option<Box<LocalModels>>, String>) -> Task<Message> {
        self.local.reading = false;
        let again = std::mem::take(&mut self.local.stale);
        match read {
            Ok(Some(state)) => {
                self.local.unsupported = false;
                self.local.state = Some(*state);
            }
            Ok(None) => {
                self.local.unsupported = true;
                self.local.state = None;
            }
            Err(why) => self.local.error = Some(why),
        }
        let offers = self.list_offers(false);
        if again && self.local_shown() {
            return Task::batch([offers, self.read_local()]);
        }
        offers
    }

    /// The engine chosen changed: its models are listed, with no search.
    pub(super) fn local_engine_chosen(&mut self) -> Task<Message> {
        self.local.search.clear();
        self.list_offers(false)
    }

    /// Forgets what was read of another server's computer.
    pub(super) fn forget_local(&mut self) {
        self.local = LocalPage::default();
    }

    /// Whether the offered model `offer` can be got: it fits, isn't here,
    /// and its engine downloads models through Harlo.
    #[must_use]
    pub fn local_gets(offer: &LocalModel) -> bool {
        offer.fits && offer.state == LocalModelState::None
    }
}
