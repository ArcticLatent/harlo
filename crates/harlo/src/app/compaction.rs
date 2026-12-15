//! The auto-compact windows: the context size sessions on each model are
//! summarized at, kept on the server for every session and every app
//! following it. The context bar over the composer shows the open
//! session's and offers the windows for the model its next prompt uses.

// Rust guideline compliant 2026-10-09

use harlo_core::server::CompactionWindow;

use super::{App, Load, Message, Task};
use crate::model::Picker;

/// The windows the menu offers, in tokens: fine steps where most models'
/// windows end, wider ones above.
const STEPS: [u64; 7] = [
    100_000, 200_000, 300_000, 400_000, 500_000, 750_000, 1_000_000,
];

/// A million tokens, for the labels.
const MILLION: u64 = 1_000_000;

/// The windows the server keeps, and what became of the last choice.
#[derive(Debug, Default)]
pub struct Windows {
    /// The windows kept for models; loaded again when the server's models
    /// change.
    pub kept: Load<Vec<CompactionWindow>>,
    /// Why the last window chosen couldn't be kept.
    pub error: Option<String>,
    /// The server's models changed since they were loaded, and a window
    /// may have with them.
    pub stale: bool,
}

/// What happened to the windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactionEvent {
    /// The server's windows arrived, or why they couldn't.
    Loaded(Result<Vec<CompactionWindow>, String>),
    /// The model the next prompt uses was given this window, or its
    /// default back for `None`.
    Choose(Option<u64>),
    /// A window was kept, or why it couldn't be.
    Saved(Result<(), String>),
}

/// The windows a model with a context of `context` tokens can be given.
///
/// `None` keeps its default; then each step up to its context, or every
/// step when its context isn't known, with `kept` among them when it's one
/// the menu doesn't offer.
#[must_use]
pub fn window_steps(context: Option<u64>, kept: Option<u64>) -> Vec<Option<u64>> {
    let top = context.unwrap_or(u64::MAX);
    let mut steps: Vec<Option<u64>> = std::iter::once(None)
        .chain(STEPS.into_iter().filter(|&w| w <= top).map(Some))
        .collect();
    if let Some(kept) = kept
        && !steps.contains(&Some(kept))
    {
        steps.push(Some(kept));
        steps[1..].sort_unstable();
    }
    steps
}

/// A window as the menu says it: "Auto", "300k", "1M".
#[must_use]
pub fn window_label(window: Option<u64>) -> String {
    match window {
        None => "Auto".to_owned(),
        Some(w) if w >= MILLION && w % MILLION == 0 => format!("{}M", w / MILLION),
        Some(w) if w % 1_000 == 0 => format!("{}k", w / 1_000),
        Some(w) => format!("{w}"),
    }
}

impl App {
    /// The window kept for model `id` of provider `provider`, if any.
    #[must_use]
    pub fn compaction_window(&self, provider: &str, id: &str) -> Option<u64> {
        let Load::Loaded(kept) = &self.windows.kept else {
            return None;
        };
        kept.iter()
            .find(|w| w.provider_id == provider && w.model_id == id)
            .map(|w| w.window)
    }

    /// The window kept for the model the next prompt uses, if any.
    #[must_use]
    pub fn next_window(&self) -> Option<u64> {
        let model = self.current_model_choice()?;
        self.compaction_window(&model.provider_id, &model.id)
    }

    /// The context window, in tokens, of the model the next prompt uses.
    #[must_use]
    pub fn next_model_context(&self) -> Option<u64> {
        let model = self.current_model_choice()?;
        self.model_context(&model.provider_id, &model.id)
    }

    /// The windows the menu offers for the model the next prompt uses.
    #[must_use]
    pub fn next_window_steps(&self) -> Vec<Option<u64>> {
        window_steps(self.next_model_context(), self.next_window())
    }

    /// Asks the server for the models' windows while a session is open,
    /// when they haven't been asked for or may have changed.
    pub(super) fn follow_windows(&mut self) -> Task<Message> {
        let due = matches!(self.windows.kept, Load::Idle) || self.windows.stale;
        if self.active.is_none() || !due {
            return Task::none();
        }
        self.windows.stale = false;
        self.load_windows()
    }

    /// Asks the server for the models' windows.
    fn load_windows(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        if !matches!(self.windows.kept, Load::Loaded(_)) {
            self.windows.kept = Load::Loading;
        }
        self.requests.latest(
            super::Read::Windows,
            Task::perform(
                async move { client.compaction_windows().await.map_err(|e| e.to_string()) },
                |result| Message::Compaction(CompactionEvent::Loaded(result)),
            ),
        )
    }

    /// Takes `event` about the windows.
    pub(super) fn compaction_event(&mut self, event: CompactionEvent) -> Task<Message> {
        match event {
            CompactionEvent::Loaded(result) => {
                self.windows.kept = match result {
                    Ok(kept) => Load::Loaded(kept),
                    // (A server from before windows were kept.)
                    Err(why) => Load::Failed(why),
                };
                Task::none()
            }
            CompactionEvent::Choose(window) => self.choose_window(window),
            CompactionEvent::Saved(result) => {
                self.windows.error = result.err();
                self.load_windows()
            }
        }
    }

    /// Gives the model the next prompt uses the window `window`.
    fn choose_window(&mut self, window: Option<u64>) -> Task<Message> {
        if self.picker == Some(Picker::Context) {
            self.picker = None;
        }
        let (Some(model), Some(client)) = (self.current_model_choice(), self.client.clone()) else {
            return Task::none();
        };
        let (provider, id) = (model.provider_id, model.id);
        if window == self.compaction_window(&provider, &id) {
            return Task::none();
        }
        // Shown at once; the server's list follows.
        if let Load::Loaded(kept) = &mut self.windows.kept {
            kept.retain(|w| !(w.provider_id == provider && w.model_id == id));
            if let Some(window) = window {
                kept.push(CompactionWindow {
                    provider_id: provider.clone(),
                    model_id: id.clone(),
                    window,
                });
            }
        }
        self.requests.scoped(Task::perform(
            async move {
                client
                    .set_compaction_window(&provider, &id, window)
                    .await
                    .map_err(|e| e.to_string())
            },
            |result| Message::Compaction(CompactionEvent::Saved(result)),
        ))
    }
}
