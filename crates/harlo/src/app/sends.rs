//! A submitted message stays separate from the next draft until it succeeds or is discarded.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use harlo_core::composer::{self as compose, Draft, Outgoing};
use harlo_core::notes;
use harlo_core::server::{self, Catalog, Client, Delivery, Location};
use harlo_core::timeline::Entry;
use harlo_core::workspace::{Fetch, InboxItem, ModelRef, Session};

use super::{App, Message, When, settle};
use crate::task::{Effect, Task};
use crate::timeline::Timeline;

/// An action on a failed message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// Submit the original request again.
    Retry,
    /// Move the message to the composer if it is free.
    Edit,
    /// Copy its text, or filenames for an attachment-only message.
    Copy,
    /// Remove this failed message only.
    Discard,
    /// Show another failure for the same destination.
    Next,
}

#[derive(Debug, Default)]
pub(super) struct Outbox {
    failed: Vec<Failed>,
    // Still in flight when the user switched servers. Their replies must
    // never consume a send made on the new server.
    detached: Vec<Sending>,
    // Only an untouched, automatically restored copy can be cleared.
    mirror: Option<String>,
}

#[derive(Debug)]
struct Failed {
    send: Sending,
    reason: String,
}

#[derive(Debug)]
pub(super) struct Sending {
    token: String,
    location: Location,
    connection: u64,
    pub(super) session: Option<String>,
    created: Option<String>,
    request: Arc<Submission>,
    text: String,
    draft: Draft,
    pub(super) queued: Option<InboxItem>,
    here: bool,
}

#[derive(Debug)]
struct Submission {
    folder: String,
    outgoing: Outgoing,
    delivery: Delivery,
    new: Option<NewChoices>,
}

/// What a new session gets before its first prompt, as chosen on the start screen.
#[derive(Debug)]
struct NewChoices {
    /// Its agent.
    agent: Option<String>,
    /// Its model.
    model: Option<ModelRef>,
    /// Its own permission rules, from the shield.
    rules: Option<Vec<server::Rule>>,
}

impl Sending {
    fn matches(&self, app: &App) -> bool {
        self.session == app.active
            && self.location == app.location
            && (self.session.is_some() || self.request.folder == app.folder())
    }

    fn unchanged(&self, app: &App) -> bool {
        app.composer.as_str() == self.text && self.draft == app.draft
    }

    fn names(&self) -> String {
        self.draft.names()
    }
}

impl App {
    /// Sends the composer: to the open session, or as the start of a new one.
    ///
    /// A working session gets the prompt queued, or steered with `delivery`.
    pub(super) fn send(&mut self, delivery: Option<Delivery>) -> Task<Message> {
        let text = self.composer.text();
        if (text.trim().is_empty() && !self.draft.brings())
            || self.sending.is_some()
            || self.pasting.is_some()
        {
            return Task::none();
        }
        // Before the first connection even the remote home folder may be
        // unknown. Don't freeze a guessed destination into a retry.
        if self.client.is_none()
            && self.active.is_none()
            && self.new_folder.is_none()
            && self.server_home.is_none()
        {
            self.send_error = Some("Not connected to Harlo's server yet.".to_owned());
            return Task::none();
        }
        // Enter on an untouched restored message is a retry too, not a
        // second request with a fresh ID and a leftover failure card.
        if let Some(id) = self.outbox.mirror.clone()
            && self.outbox.failed.iter().any(|f| {
                f.send.token == id
                    && f.send.matches(self)
                    && f.send.unchanged(self)
                    && delivery.is_none_or(|mode| mode == f.send.request.delivery)
            })
        {
            return self.recover(&id, Recovery::Retry);
        }
        let folder = self.folder();
        let delivery = delivery.unwrap_or(Delivery::Queue);
        let outgoing = compose::outgoing(
            &text,
            &self.draft,
            self.catalogs.get(&folder).unwrap_or(&Catalog::default()),
            &folder,
            delivery,
        );
        if let Outgoing::Aside(question) = &outgoing {
            return self.ask_aside(question);
        }
        let target = self.active.clone();
        if target.is_none() && outgoing == Outgoing::Compact {
            self.send_error = Some("There's nothing to summarize yet.".to_owned());
            return Task::none();
        }
        self.send_error = None;
        self.menu = None;
        let new = target.is_none().then(|| NewChoices {
            agent: self.new_agent.clone(),
            model: self
                .new_model
                .clone()
                .or_else(|| self.project_model(&folder)),
            rules: self.new_shield.rules().filter(|rules| !rules.is_empty()),
        });
        let draft = if target.is_some() {
            self.composer.set("");
            std::mem::take(&mut self.draft)
        } else {
            self.draft.clone()
        };
        let token = server::message_id();
        self.outbox.mirror = target.is_none().then(|| token.clone());
        let sending = Sending {
            token,
            location: self.location.clone(),
            connection: self.requests.connection,
            session: target,
            created: None,
            request: Arc::new(Submission {
                folder,
                outgoing,
                delivery,
                new,
            }),
            text,
            draft,
            queued: None,
            here: true,
        };
        if let Some(client) = self.client.clone() {
            self.submit(client, sending)
        } else {
            self.sending = Some(sending);
            self.finish_send(None, Err("Not connected to Harlo’s server.".into()))
        }
    }

    fn submit(&mut self, client: Client, mut sending: Sending) -> Task<Message> {
        let scroll = self.show_sending(&mut sending);
        let target = sending.created.clone().or_else(|| sending.session.clone());
        let request = Arc::clone(&sending.request);
        let token = sending.token.clone();
        let connection = self.requests.connection;
        self.sending = Some(sending);
        Task::batch([dispatch(client, target, request, token, connection), scroll])
    }

    fn show_sending(&mut self, sending: &mut Sending) -> Task<Message> {
        let target = sending.session.as_deref();
        let delivery = sending.request.delivery;
        let outgoing = &sending.request.outgoing;
        let prompt = match outgoing {
            Outgoing::Prompt(prompt) => {
                Some((prompt.id.clone(), prompt.text.clone(), &prompt.skills))
            }
            _ => None,
        };
        let skills: Vec<String> = prompt
            .as_ref()
            .map(|(_, _, ids)| ids.iter().map(|id| self.skill_name(id)).collect())
            .unwrap_or_default();
        let brought = sending.draft.brought();
        let attachments: Vec<String> = brought.iter().map(|a| a.name.clone()).collect();
        let pictures: Vec<_> = brought.into_iter().filter_map(|a| a.picture).collect();
        let mut queued = None;
        let mut scroll = Task::none();
        if let (Some(session), Some((key, said, _))) = (target, &prompt) {
            if self.workspace.is_busy(session) {
                queued = Some(InboxItem {
                    id: key.clone(),
                    kind: "user".to_owned(),
                    text: Some(said.clone()),
                    attachments: attachments.clone(),
                    pictures: pictures.clone(),
                    skills: skills.clone(),
                    delivery,
                });
            } else if let Some(timeline) = self.timelines.get_mut(session) {
                let entry = Entry::Prompt {
                    key: key.clone(),
                    text: said.clone(),
                    attachments,
                    pictures,
                    skills,
                    agent: None,
                    model: None,
                };
                timeline.pend(entry);
                let fading = timeline.take_fading();
                scroll = Task::effect(Effect::ToEnd(crate::ids::TIMELINE));
                if fading {
                    scroll = Task::batch([scroll, settle()]);
                }
            }
        }
        sending.queued = queued;
        scroll
    }

    /// Saves the composer's text a moment after it changed, so that it's
    /// there on the next start, however Harlo went.
    pub(super) fn follow_draft(&mut self) -> Task<Message> {
        if self.draft_due || self.store.is_none() || self.composer.as_str() == self.saved_draft {
            return Task::none();
        }
        self.draft_due = true;
        Task::perform(notes::pause_before_saving(), |()| Message::DraftDue)
    }

    /// Saves the composer's text.
    pub(super) fn save_draft(&mut self) -> Task<Message> {
        self.draft_due = false;
        let Some(store) = self.store.clone() else {
            return Task::none();
        };
        self.saved_draft = self.composer.text();
        // A failed save leaves the previous one; the next change tries again.
        Task::future(store.save_draft_later(self.saved_draft.clone())).discard()
    }

    /// Saves the composer's text before Harlo quits, or, with nothing in it,
    /// a message that couldn't be sent.
    pub(super) fn keep_draft_now(&mut self) {
        let Some(store) = &self.store else {
            return;
        };
        let mut text = self.composer.text();
        if text.trim().is_empty()
            && let Some(failed) = self.outbox.failed.last()
        {
            text.clone_from(&failed.send.text);
        }
        if text == self.saved_draft {
            return;
        }
        if store.save_draft(&text).is_ok() {
            self.saved_draft = text;
        }
    }

    pub(super) fn track_composition(&mut self) {
        if self
            .sending
            .as_ref()
            .is_some_and(|send| !send.matches(self) || self.fs.shown.is_some())
            && let Some(send) = &mut self.sending
        {
            send.here = false;
        }
        if let Some(id) = &self.outbox.mirror {
            let mirrored = self
                .sending
                .iter()
                .chain(self.outbox.failed.iter().map(|f| &f.send))
                .find(|send| &send.token == id);
            if !mirrored.is_some_and(|send| send.unchanged(self)) {
                self.outbox.mirror = None;
            }
        }
    }

    pub(super) fn detach_send(&mut self) {
        if let Some(mut send) = self.sending.take() {
            send.here = false;
            send.queued = None;
            self.outbox.detached.push(send);
        }
        self.outbox.mirror = None;
    }

    pub(super) fn submitted(
        &mut self,
        token: &str,
        created: Option<String>,
        result: Result<Box<Session>, String>,
    ) -> Task<Message> {
        if self.sending.as_ref().is_some_and(|s| s.token == token) {
            return self.finish_send(created, result);
        }
        if let Some(index) = self.outbox.detached.iter().position(|s| s.token == token) {
            let mut send = self.outbox.detached.remove(index);
            if let Err(reason) = result {
                send.created = created.or(send.created);
                self.outbox.failed.push(Failed { send, reason });
            }
        }
        Task::none()
    }

    pub(super) fn finish_send(
        &mut self,
        created: Option<String>,
        result: Result<Box<Session>, String>,
    ) -> Task<Message> {
        let Some(mut send) = self.sending.take() else {
            return Task::none();
        };
        let session = match result {
            Ok(session) => session,
            Err(reason) => {
                if let (Some(id), Outgoing::Prompt(prompt)) =
                    (&send.session, &send.request.outgoing)
                    && let Some(timeline) = self.timelines.get_mut(id)
                {
                    timeline.unpend(&prompt.id);
                }
                send.queued = None;
                send.created = created.or(send.created);
                if send.here
                    && self.composer.as_str().is_empty()
                    && self.draft.is_empty()
                    && self.pasting.is_none()
                {
                    self.composer.set(&send.text);
                    self.draft.clone_from(&send.draft);
                    self.outbox.mirror = Some(send.token.clone());
                }
                self.outbox.failed.push(Failed { send, reason });
                return Task::none();
            }
        };
        if send.here {
            self.clear_mirror(&send);
        }
        let id = session.id.clone();
        if let Outgoing::Prompt(prompt) = &send.request.outgoing
            && let Some(timeline) = self.timelines.get_mut(&id)
        {
            timeline.sent(&prompt.id);
        }
        // A send reads its session *before* submitting. Never replace newer
        // live metadata or a resynced session with that old snapshot.
        let fetches = if send.connection != self.requests.connection {
            vec![Fetch::Session(id.clone())]
        } else if send.session.is_none() && self.workspace.session(&id).is_none() {
            let fetches = self.workspace.upsert(*session);
            self.refresh();
            fetches
        } else {
            Vec::new()
        };
        let show =
            if send.here && send.session.is_none() && send.connection == self.requests.connection {
                // The events of its first prompt are just coming in.
                self.open_when(When::Settled, id)
            } else if send.connection != self.requests.connection
                || self.timelines.get(&id).is_some_and(Timeline::lacks_history)
            {
                self.load(id)
            } else {
                Task::none()
            };
        Task::batch([show, self.fetch(fetches)])
    }

    fn clear_mirror(&mut self, send: &Sending) {
        if self.outbox.mirror.as_ref() == Some(&send.token) && send.unchanged(self) {
            self.composer.set("");
            self.draft = Draft::default();
            self.menu = None;
            self.dismissed = None;
            self.outbox.mirror = None;
        }
    }

    pub(crate) fn failure(&self) -> Option<Failure<'_>> {
        let mut here = self
            .outbox
            .failed
            .iter()
            .rev()
            .filter(|f| f.send.matches(self));
        let failed = here.next()?;
        let send = &failed.send;
        let mut preview: String = send.text.trim().chars().take(120).collect();
        if send.draft.brings() {
            if !preview.is_empty() {
                preview.push_str(" · ");
            }
            preview.push_str(&send.names());
        }
        Some(Failure {
            id: &send.token,
            preview: preview.replace(['\r', '\n'], " "),
            reason: failed.reason.lines().next().unwrap_or_default(),
            count: here.count() + 1,
        })
    }

    pub(super) fn recover(&mut self, token: &str, action: Recovery) -> Task<Message> {
        let Some(index) = self
            .outbox
            .failed
            .iter()
            .position(|f| f.send.token == token && f.send.matches(self))
        else {
            return Task::none();
        };
        self.send_error = None;
        match action {
            Recovery::Next => {
                let failed = self.outbox.failed.remove(index);
                self.outbox.failed.insert(0, failed);
            }
            Recovery::Copy => {
                let send = &self.outbox.failed[index].send;
                crate::clipboard::copy(if send.text.is_empty() {
                    send.names()
                } else {
                    send.text.clone()
                });
            }
            Recovery::Discard => {
                let failed = self.outbox.failed.remove(index);
                self.clear_mirror(&failed.send);
            }
            Recovery::Edit => {
                let send = &self.outbox.failed[index].send;
                if self.pasting.is_some()
                    || (!send.unchanged(self)
                        && (!self.composer.as_str().is_empty() || !self.draft.is_empty()))
                {
                    self.send_error = Some(
                        "Finish or clear your current draft before editing this message.".into(),
                    );
                    return Task::none();
                }
                let send = self.outbox.failed.remove(index).send;
                self.composer.set(&send.text);
                self.draft = send.draft;
                self.menu = None;
                return Task::effect(Effect::Focus(crate::ids::COMPOSER_TEXT));
            }
            Recovery::Retry => {
                if self.sending.is_some() || self.pasting.is_some() {
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    self.send_error = Some("Reconnect to Harlo's server before retrying.".into());
                    return Task::none();
                };
                let mut send = self.outbox.failed.remove(index).send;
                send.here = true;
                send.connection = self.requests.connection;
                return self.submit(client, send);
            }
        }
        Task::none()
    }
}

pub(crate) struct Failure<'a> {
    pub(crate) id: &'a str,
    pub(crate) preview: String,
    pub(crate) reason: &'a str,
    pub(crate) count: usize,
}

/// Keep the session ID even if a later setup or prompt request fails.
fn dispatch(
    client: Client,
    target: Option<String>,
    request: Arc<Submission>,
    token: String,
    connection: u64,
) -> Task<Message> {
    use futures_util::StreamExt as _;
    let sent = async move {
        let session = match target {
            Some(id) => client.session(&id).await,
            None => client.create_session(&request.folder).await,
        };
        let created = session
            .as_ref()
            .ok()
            .filter(|_| request.new.is_some())
            .map(|s| s.id.clone());
        let result = match session {
            Ok(session) => submit(&client, session, &request).await,
            Err(error) => Err(error),
        }
        .map_err(|error| {
            // A gateway may return an entire web page instead of an API error.
            if let (Some(status), Some(body)) = (error.http_status(), error.server_message())
                && (body.trim().is_empty() || body.trim_start().starts_with('<'))
            {
                return format!("The server returned HTTP {status}.");
            }
            error.to_string()
        });
        // Shell execution can last much longer than submission. Release the
        // composer as soon as the session exists, then report run errors.
        let run = match (&result, &request.outgoing) {
            (Ok(session), Outgoing::Shell(command)) => {
                let (id, command) = (session.id.clone(), command.clone());
                Some(async move {
                    let result = client
                        .run_shell(&id, &command)
                        .await
                        .map_err(|e| format!("Couldn't run the command: {e}"));
                    Message::OnConnection(connection, Box::new(Message::Acted(result)))
                })
            }
            _ => None,
        };
        futures_util::stream::iter([Message::Submitted(token, created, result)])
            .chain(futures_util::stream::iter(run).then(|run| run))
    };
    Task::stream(futures_util::stream::once(sent).flatten())
}

async fn submit(
    client: &Client,
    mut session: Session,
    request: &Submission,
) -> Result<Box<Session>, server::Error> {
    if let Some(new) = &request.new {
        if let Some(rules) = &new.rules {
            client.set_permissions(&session.id, rules).await?;
        }
        if let Some(agent) = &new.agent {
            client.set_agent(&session.id, agent).await?;
            session.agent = Some(agent.clone());
        }
        if let Some(model) = &new.model {
            client.set_model(&session.id, model).await?;
            session.model = Some(model.clone());
        }
    }
    match &request.outgoing {
        Outgoing::Prompt(prompt) => client.prompt(&session.id, prompt).await?,
        Outgoing::Command { name, arguments } => {
            client
                .run_command(&session.id, name, arguments, request.delivery)
                .await?;
        }
        Outgoing::Compact => client.compact(&session.id).await?,
        Outgoing::Aside(_) | Outgoing::Shell(_) => {}
    }
    Ok(Box::new(session))
}
