//! Each model's auto-compact window: the context size a session on it is
//! summarized at. A person picks it per model in Settings → Models, and it
//! holds for every session on the server.
//!
//! Harlo's own engine summarizes a session as its context nears the
//! window, or the model's own limit when that is smaller. A Claude Code
//! session is handed the window, and Claude Code compacts its own
//! conversation there. A model without one keeps its default: Harlo's
//! engine summarizes at the configured `compaction.limit` (200k tokens
//! when none is set) or earlier for a smaller model, and Claude Code at the
//! window it picks for the model, or the one set with its `/autocompact`.

// Rust guideline compliant 2026-10-09

use serde::Serialize;

use crate::server::{Refusal, Server};

/// The settings that keep the windows, one per model.
const PREFIX: &str = "compaction-window/";

/// The smallest window a model can be given, in tokens. Claude Code turns
/// a smaller one down.
pub(crate) const SMALLEST: u64 = 100_000;

/// The setting that keeps model `model` of provider `provider`'s window.
fn key(provider: &str, model: &str) -> String {
    format!("{PREFIX}{provider}/{model}")
}

/// A model's window, as the API lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ModelWindow {
    #[serde(rename = "providerID")]
    provider: String,
    #[serde(rename = "modelID")]
    model: String,
    window: u64,
}

impl Server {
    /// Every model given a window, by provider and model.
    pub(crate) fn compaction_windows(&self) -> Vec<ModelWindow> {
        self.store
            .settings_under(PREFIX)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(key, value)| {
                let (provider, model) = key.strip_prefix(PREFIX)?.split_once('/')?;
                Some(ModelWindow {
                    provider: provider.to_owned(),
                    model: model.to_owned(),
                    window: value.parse().ok()?,
                })
            })
            .collect()
    }

    /// Model `model` of provider `provider`'s window; `None` keeps its
    /// default.
    pub(crate) fn compaction_window(&self, provider: &str, model: &str) -> Option<u64> {
        self.store
            .setting(&key(provider, model))
            .ok()
            .flatten()
            .and_then(|w| w.parse().ok())
    }

    /// Gives model `model` of provider `provider` the window `window`, or
    /// its default back for `None`, and tells the clients.
    pub(crate) fn set_compaction_window(
        &self,
        provider: &str,
        model: &str,
        window: Option<u64>,
    ) -> Result<(), Refusal> {
        if provider.is_empty() || model.is_empty() || provider.contains('/') {
            return Err(Refusal::Bad("Say which model.".to_owned()));
        }
        if window.is_some_and(|w| w < SMALLEST) {
            return Err(Refusal::Bad(format!(
                "An auto-compact window is at least {SMALLEST} tokens."
            )));
        }
        let value = window.map(|w| w.to_string()).unwrap_or_default();
        self.store.put_setting(&key(provider, model), &value)?;
        self.emit("provider.updated", serde_json::json!({}), None, None);
        Ok(())
    }
}
