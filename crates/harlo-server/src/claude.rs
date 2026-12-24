//! Claude Agent: Claude Code, signed in with the person's own Claude
//! login, offered as the `claude-agent` provider. Its models are what
//! Claude Code lists; a session on one of them runs its turns through
//! Claude Code.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::sync::Arc;

use harlo_engine::claude::{ClaudeTurn, PROVIDER, ProjectSettings};
use harlo_engine::{Message, ModelRef, ModelSpec, Outcome, ProviderSpec, Turn, VariantSpec};
use serde_json::Map;
use tokio_util::sync::CancellationToken;

use crate::server::{Server, lock};
use crate::store::Session;

/// The `claude` program: `HARLO_CLAUDE_PATH`, or `claude` on the path, or
/// the one an installer put in the home folder.
pub(crate) fn program() -> PathBuf {
    PathBuf::from(harlo_core::claude::program())
}

/// The setting that keeps a session's Claude Code session.
fn resume_key(session: &str) -> String {
    format!("claude/{session}")
}

/// The setting that keeps a Claude Code model's context window, which
/// Claude Code says only at the end of a turn, not in its list of models.
fn window_key(model: &str) -> String {
    format!("claude-window/{model}")
}

/// The pictures and files sent with what [`prompt`] says is new, as Claude
/// Code reads them.
fn attached(history: &[Message], told: &[String]) -> Vec<serde_json::Value> {
    let history = harlo_engine::compaction::since_summary(history);
    let named = |m: &Message| told.iter().any(|id| id == m.id());
    // (As `prompt` tells what's new: by name, or else since the last answer.)
    let by_name = history.iter().any(named);
    let from = if by_name {
        0
    } else {
        history
            .iter()
            .rposition(|m| matches!(m, Message::Assistant(_) | Message::Compaction(_)))
            .map_or(0, |i| i + 1)
    };
    history[from..]
        .iter()
        .filter(|m| !by_name || named(m))
        .filter_map(|m| match m {
            Message::User { files, .. } => Some(files),
            _ => None,
        })
        .flatten()
        .filter_map(harlo_engine::claude::attached)
        .collect()
}

/// The setting that keeps the messages of a session that Claude Code was
/// handed and never took in, as a JSON list of their IDs.
fn unheard_key(session: &str) -> String {
    format!("claude-unheard/{session}")
}

/// What a message says in a conversation told as text: who, and what.
/// A summary stands for everything before it.
fn said(message: &Message) -> Option<(&'static str, String)> {
    match message {
        Message::User { text, skills, .. } => {
            // (A skill loaded with a message is read before its text.)
            let mut whole: String = skills.iter().map(|s| s.text.as_str()).collect();
            whole.push_str(text);
            Some(("Person", whole))
        }
        Message::Synthetic { text, .. } => Some(("Person", text.clone())),
        Message::Assistant(step) => {
            let text: String = step
                .content
                .iter()
                .filter_map(|p| match p {
                    harlo_engine::Part::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!text.is_empty()).then_some(("Assistant", text))
        }
        Message::Compaction(c) if c.status == "completed" => c
            .summary
            .clone()
            .map(|summary| ("Summary of the conversation before this", summary)),
        _ => None,
    }
}

/// The conversation in `history` since its last summary, as text.
fn conversation(history: &[Message]) -> String {
    let told: Vec<String> = harlo_engine::compaction::since_summary(history)
        .iter()
        .filter_map(said)
        .map(|(who, text)| format!("{who}: {text}"))
        .collect();
    told.join("\n\n")
}

/// What to send Claude Code: the messages `told` names, which this run
/// delivers, and, when it has no session yet, the conversation before
/// them, from its last summary on.
///
/// What's new is told by name, not by where it is: a message that steers a
/// run sits among its answers. With none named, it's what was said since
/// the last answer.
fn prompt(history: &[Message], fresh: bool, told: &[String]) -> String {
    let history = harlo_engine::compaction::since_summary(history);
    let named = |m: &Message| {
        matches!(m, Message::User { .. } | Message::Synthetic { .. })
            && told.iter().any(|id| id == m.id())
    };
    let by_name = history.iter().any(named);
    // Without names, what's new is what follows the last answer or summary.
    let last_answer = history
        .iter()
        .rposition(|m| matches!(m, Message::Assistant(_) | Message::Compaction(_)))
        .map_or(0, |i| i + 1);
    let is_new = |at: usize, m: &Message| {
        if by_name {
            named(m)
        } else {
            at >= last_answer && !matches!(m, Message::Compaction(_))
        }
    };
    let part = |new: bool, with_who: bool| -> Vec<String> {
        history
            .iter()
            .enumerate()
            .filter(|(at, m)| is_new(*at, m) == new)
            .filter_map(|(_, m)| said(m))
            .map(|(who, text)| {
                if with_who {
                    format!("{who}: {text}")
                } else {
                    text
                }
            })
            .collect()
    };
    let new = part(true, false).join("\n\n");
    let earlier = part(false, true);
    if !fresh || earlier.is_empty() {
        return new;
    }
    format!(
        "The conversation so far, before you joined it:\n\n{}\n\nNow: {new}",
        earlier.join("\n\n")
    )
}

impl Server {
    /// Whether Claude Agent is connected.
    pub(crate) fn claude_connected(&self) -> bool {
        self.store
            .credentials()
            .unwrap_or_default()
            .iter()
            .any(|c| c["integrationID"] == crate::credentials::CLAUDE_AGENT)
    }

    /// The `claude-agent` provider, with the models Claude Code listed,
    /// while Claude Agent is connected.
    pub(crate) fn claude_provider(&self) -> Option<ProviderSpec> {
        if !self.claude_connected() {
            return None;
        }
        Some(ProviderSpec {
            id: PROVIDER.to_owned(),
            name: "Claude Agent".to_owned(),
            base_url: String::new(),
            api_key: None,
            models: lock(&self.claude_models).clone(),
            wire: harlo_engine::catalog::Wire::Unsupported(PROVIDER.to_owned()),
            system_first: false,
            secrets: None,
        })
    }

    /// Claude's models as their maker sells them, with their prices.
    ///
    /// A session under a Claude plan is counted at these too, as one under
    /// a `ChatGPT` plan is at its maker's.
    fn claude_prices(&self) -> Vec<ModelSpec> {
        let catalog = self.catalog();
        let sold = catalog.entries.iter().find(|entry| entry.id == "anthropic");
        sold.map(|entry| entry.models.clone()).unwrap_or_default()
    }

    /// Asks Claude Code for its models again, when Claude Agent is
    /// connected.
    pub fn refresh_claude(self: &Arc<Self>) {
        if !self.claude_connected() {
            return;
        }
        let server = Arc::clone(self);
        tokio::spawn(async move {
            let home = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
            match harlo_engine::claude::models(&program(), &home).await {
                Ok(listed) => {
                    let models = listed
                        .into_iter()
                        .map(|(id, name, efforts)| ModelSpec {
                            context: server.window(&id),
                            id,
                            name,
                            variants: efforts
                                .into_iter()
                                .map(|id| VariantSpec {
                                    id,
                                    body: Map::new(),
                                    headers: Vec::new(),
                                })
                                .collect(),
                            ..ModelSpec::default()
                        })
                        .collect();
                    *lock(&server.claude_models) = models;
                    server.integrations_changed();
                }
                Err(why) => {
                    tracing::warn!(name: "claude.models.failed", error = %why, "Claude Code didn't list its models");
                }
            }
        });
    }

    /// Model `model`'s context window, as a turn on it last reported it.
    fn window(&self, model: &str) -> Option<u64> {
        self.store
            .setting(&window_key(model))
            .ok()
            .flatten()
            .and_then(|w| w.parse().ok())
    }

    /// Keeps `window` as model `model`'s context window, and tells the
    /// clients when the catalog's entry for it changes.
    fn keep_window(&self, model: &str, window: u64) {
        if self.window(model) != Some(window) {
            let _ = self
                .store
                .put_setting(&window_key(model), &window.to_string());
        }
        let mut changed = false;
        for spec in lock(&self.claude_models)
            .iter_mut()
            .filter(|m| m.id == model)
        {
            changed |= spec.context.replace(window) != Some(window);
        }
        if changed {
            self.emit("provider.updated", serde_json::json!({}), None, None);
        }
    }

    /// Claude Code's own session for session `session`, to continue; none
    /// before its first turn, or once the conversation was summarized.
    fn resume(&self, session: &str) -> Option<String> {
        self.store
            .setting(&resume_key(session))
            .ok()
            .flatten()
            .filter(|id| !id.is_empty())
    }

    /// Writes `pending`'s summary of session `session`'s conversation with
    /// Claude Code on `model`; returns how it ended, as a run does.
    ///
    /// Claude Code summarizes the session of its own that it holds, with
    /// what its tools returned. Its next turn then begins a new session
    /// from the summary: carrying on the old one would carry the whole
    /// conversation along with it.
    pub(crate) async fn compact_claude(
        self: &Arc<Self>,
        session: &Session,
        pending: harlo_engine::compaction::Compaction,
        model: ModelRef,
        history: &[Message],
        stop: &CancellationToken,
    ) -> (&'static str, Option<String>) {
        use harlo_engine::Sink as _;
        let hooks = crate::server::Hooks::new(self, &session.id, &session.location.directory);
        let mut done = pending;
        hooks.emit(harlo_engine::Event::CompactionStarted {
            id: done.id.clone(),
            reason: done.reason.clone(),
        });
        let project = self.claude_settings(session, stop).await;
        let resume = self.resume(&session.id);
        let asked = match &resume {
            Some(_) => harlo_engine::compaction::SUMMARIZE.to_owned(),
            None => format!(
                "{}\n\n{}",
                conversation(history),
                harlo_engine::compaction::SUMMARIZE
            ),
        };
        let asked = self.without_secrets(&asked);
        let wrote = harlo_engine::claude::summarize(
            &program(),
            (Path::new(&session.location.directory), project),
            &model,
            resume.as_deref(),
            &asked,
            stop,
        )
        .await;
        done.model = Some(model);
        let ended = match wrote {
            Ok(summary) => {
                "completed".clone_into(&mut done.status);
                done.summary = Some(summary);
                let _ = self.store.put_setting(&resume_key(&session.id), "");
                ("succeeded", None)
            }
            Err(_) if stop.is_cancelled() => {
                "failed".clone_into(&mut done.status);
                ("interrupted", None)
            }
            Err(why) => {
                "failed".clone_into(&mut done.status);
                done.error = Some(harlo_engine::ErrorInfo {
                    kind: "compaction".to_owned(),
                    message: why.clone(),
                });
                ("failed", Some(why))
            }
        };
        hooks.emit(harlo_engine::Event::CompactionEnded {
            compaction: Box::new(done),
        });
        ended
    }

    /// Whether Claude Code uses the settings of session `session`'s project,
    /// after asking about them where the person hasn't said.
    async fn claude_settings(
        self: &Arc<Self>,
        session: &Session,
        stop: &CancellationToken,
    ) -> ProjectSettings {
        let directory = &session.location.directory;
        let Some(held) = crate::trust::claude(Path::new(directory)) else {
            return ProjectSettings::Used;
        };
        if self.trusted(&held.key) || self.ask_trust(&session.id, directory, &held, stop).await {
            ProjectSettings::Used
        } else {
            ProjectSettings::Withheld
        }
    }

    /// Runs session `session`'s turn through Claude Code: `delivered` are
    /// the messages this run brought it, by ID.
    ///
    /// `own` is the turn as Harlo's own engine would run it: its agent,
    /// model, rules and conversation are this turn's, and its tools are
    /// offered to Claude Code where it has none of its own for the same
    /// thing. `system` is added to Claude Code's own system prompt.
    pub(crate) async fn run_claude(
        self: &Arc<Self>,
        session: &Session,
        own: Turn,
        system: String,
        delivered: &[String],
        stop: &CancellationToken,
    ) -> (&'static str, Option<String>) {
        let project = self.claude_settings(session, stop).await;
        // It reads the project's instructions with its settings, or not at
        // all.
        let system = match project {
            ProjectSettings::Used => system,
            ProjectSettings::Withheld => {
                let read = self.project_instructions(&session.location.directory).await;
                [system, read].join("\n\n").trim().to_owned()
            }
        };
        let key = resume_key(&session.id);
        let resume = self.resume(&session.id);
        // What an earlier run handed it and it never took in is said again.
        let unheard = unheard_key(&session.id);
        let mut told: Vec<String> = self
            .store
            .setting(&unheard)
            .ok()
            .flatten()
            .and_then(|list| serde_json::from_str(&list).ok())
            .unwrap_or_default();
        told.extend(delivered.iter().cloned());
        let model = own.model.model.clone();
        let turn = ClaudeTurn {
            program: program(),
            cwd: own.cwd.clone(),
            agent: own.agent.clone(),
            model: own.model.clone(),
            prompt: prompt(&own.history, resume.is_none(), &told),
            attached: attached(&own.history, &told),
            resume,
            rules: own.rules.clone(),
            steering: own.steering.clone(),
            shadow: own.shadow.clone(),
            system,
            project,
            compact_at: self.compaction_window(PROVIDER, &model),
            prices: self.claude_prices(),
            own: Some(own),
        };
        let hooks = crate::server::Hooks::new(self, &session.id, &session.location.directory);
        let ran = harlo_engine::claude::run(turn, &hooks, &hooks, stop).await;
        if let Some(claude) = &ran.session {
            let _ = self.store.put_setting(&key, claude);
        }
        if let Some(window) = ran.window {
            self.keep_window(&model, window);
        }
        let mut left = ran.unheard;
        if !ran.took_prompt {
            left.splice(0..0, told);
        }
        let _ = self
            .store
            .put_setting(&unheard, &serde_json::json!(left).to_string());
        match ran.outcome {
            Outcome::Succeeded => ("succeeded", None),
            Outcome::Interrupted => ("interrupted", None),
            Outcome::Failed(e) => ("failed", Some(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harlo_engine::Created;

    fn user(text: &str) -> Message {
        Message::User {
            id: "msg".into(),
            time: Created { created: 1 },
            text: text.into(),
            skills: Vec::new(),
            files: Vec::new(),
        }
    }

    #[test]
    fn a_fresh_session_hears_the_conversation_so_far() {
        assert_eq!(prompt(&[user("hi")], true, &[]), "hi");
        assert_eq!(prompt(&[user("a"), user("b")], false, &[]), "a\n\nb");
    }

    #[test]
    fn a_message_that_waited_in_the_queue_is_told_by_name() {
        let named = |id: &str, text: &str| Message::User {
            id: id.into(),
            time: Created { created: 1 },
            text: text.into(),
            skills: Vec::new(),
            files: Vec::new(),
        };
        let answer = |text: &str| {
            Message::Assistant(Box::new(harlo_engine::Assistant {
                id: "step".into(),
                time: harlo_engine::StepTime::default(),
                agent: "build".into(),
                model: ModelRef {
                    provider: PROVIDER.into(),
                    model: "opus".into(),
                    variant: None,
                },
                content: vec![harlo_engine::Part::Text { text: text.into() }],
                finish: None,
                raw_finish: None,
                cost: 0.0,
                tokens: harlo_engine::Tokens::default(),
                error: None,
                snapshot: None,
            }))
        };
        // Written while the first run worked, so before its answer.
        let history = [
            named("m1", "write the guide"),
            named("m2", "and count its words"),
            answer("The guide is written."),
        ];
        let told = ["m2".to_owned()];
        assert_eq!(prompt(&history, false, &told), "and count its words");
        // A session Claude Code joins late hears the rest first.
        assert_eq!(
            prompt(&history, true, &told),
            "The conversation so far, before you joined it:\n\nPerson: write the guide\n\n\
             Assistant: The guide is written.\n\nNow: and count its words"
        );
        // Nothing named falls back on what was said since the last answer.
        assert_eq!(prompt(&history, false, &[]), "");
        assert_eq!(prompt(&history, false, &["gone".to_owned()]), "");
    }

    #[test]
    fn after_a_summary_claude_code_begins_from_it() {
        let named = |id: &str, text: &str| Message::User {
            id: id.into(),
            time: Created { created: 1 },
            text: text.into(),
            skills: Vec::new(),
            files: Vec::new(),
        };
        let mut summary = harlo_engine::compaction::Compaction::pending("c1".into(), "manual");
        "completed".clone_into(&mut summary.status);
        summary.summary = Some("## Goal\n- a guide".into());
        let history = [
            named("m1", "write the guide"),
            Message::Compaction(Box::new(summary)),
            named("m2", "carry on"),
        ];
        // Its new session hears the summary, not what the summary stands for.
        let told = ["m2".to_owned()];
        let sent = prompt(&history, true, &told);
        assert!(
            sent.contains("Summary of the conversation before this: ## Goal"),
            "{sent}"
        );
        assert!(sent.ends_with("Now: carry on"), "{sent}");
        assert!(!sent.contains("write the guide"), "{sent}");
        assert_eq!(prompt(&history, true, &[]), sent, "by where it is, too");
        // Summarized as text, a conversation is told from its last summary.
        assert_eq!(
            conversation(&history),
            "Summary of the conversation before this: ## Goal\n- a guide\n\nPerson: carry on"
        );
    }
}
