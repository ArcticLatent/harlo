//! Undo: stage an undo back to before a prompt
//! (restoring the files the agent changed since), then keep it (the
//! messages go) or cancel it (the files come back).
//!
//! Each step's files are restored three-way from the snapshots around it
//! (see `harlo_engine::snapshot`), newest step first. What each step
//! changed is attributed: its own tools' writes, a shell command it ran,
//! other sessions' writes in the same folder at the same time. Files left
//! alone are listed in the staged undo's `report`, with why.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use harlo_engine::snapshot::{Attribution, FileUndo, Restored};
use harlo_engine::{Assistant, Created, Message, Part, ascending_id, now};
use serde_json::{Value, json};

use crate::git;
use crate::server::{Refusal, Server, lock};
use crate::store::Session;

/// The window a step's tools ran in, and the files they wrote.
struct Window {
    from: i64,
    to: i64,
    files: Vec<String>,
}

/// Session `id`'s undo, under way until this is dropped.
///
/// No run of the session starts meanwhile: it would work with files and
/// messages that are about to change. A message sent meanwhile waits.
struct Undoing {
    server: Arc<Server>,
    id: String,
}

impl Undoing {
    /// Claims session `id` for an undo.
    ///
    /// # Errors
    ///
    /// Fails while the session runs, or another undo of it is under way.
    fn claim(server: &Arc<Server>, id: &str) -> Result<Self, Refusal> {
        let mut live = lock(&server.live);
        if live.runs.contains_key(id) {
            return Err(Refusal::Bad(
                "The session is running; stop it before undoing.".to_owned(),
            ));
        }
        if live.undoing.contains_key(id) {
            return Err(Refusal::Bad(
                "An undo is under way in this session; try again in a moment.".to_owned(),
            ));
        }
        live.undoing.insert(id.to_owned(), false);
        Ok(Self {
            server: Arc::clone(server),
            id: id.to_owned(),
        })
    }
}

impl Drop for Undoing {
    fn drop(&mut self) {
        self.server.undo_over(&self.id);
    }
}

impl Server {
    /// Stages an undo of session `id` back to before its prompt `message`.
    /// With `files`, the files the agent changed since are restored now.
    ///
    /// # Errors
    ///
    /// Fails when the session or prompt doesn't exist, the session is busy,
    /// or a snapshot can't be read.
    pub(crate) async fn stage_revert(
        self: &Arc<Self>,
        id: &str,
        message: &str,
        files: bool,
    ) -> Result<Value, Refusal> {
        self.session(id)?;
        let _undoing = Undoing::claim(self, id)?;
        let mut session = self.session(id)?;
        let messages = self.store.messages(id)?;
        if !messages
            .iter()
            .any(|m| matches!(m, Message::User { id, .. } if id == message))
        {
            return Err(Refusal::NotFound(format!("There's no prompt {message}.")));
        }
        // A staged undo moves: put the files back first.
        if session.revert.is_some() {
            self.put_back(&mut session).await?;
        }
        let directory = session.location.directory.clone();
        let shadow = self.shadow(&directory);
        let mut revert = json!({ "messageID": message, "files": [] });
        if files {
            let before = shadow.track().await.map_err(Refusal::Store)?;
            let others = self.other_windows(&session)?;
            let mut report: Vec<FileUndo> = Vec::new();
            for m in messages.iter().rev().filter(|m| m.id() >= message) {
                let Message::Assistant(step) = m else {
                    continue;
                };
                let Some(snap) = &step.snapshot else { continue };
                let (Some(start), Some(end)) = (&snap.start, &snap.end) else {
                    continue;
                };
                let from = step.time.created;
                let to = step.time.completed.unwrap_or(i64::MAX);
                let who = Attribution {
                    own: snap.files.clone(),
                    others: others
                        .iter()
                        .filter(|w| w.from <= to && w.to >= from)
                        .flat_map(|w| w.files.iter().cloned())
                        .collect(),
                    ran_command: step
                        .content
                        .iter()
                        // (`Bash` is what Claude Code calls its own.)
                        .any(|p| matches!(p, Part::Tool { name, .. } if name == "shell" || name == "Bash")),
                };
                let done = shadow
                    .undo(start, end, &who)
                    .await
                    .map_err(Refusal::Store)?;
                report.extend(done);
            }
            let after = shadow.track().await.map_err(Refusal::Store)?;
            let patch = shadow
                .patch(&before, &after)
                .await
                .map_err(Refusal::Store)?;
            revert["files"] = Value::Array(git::split(&patch));
            revert["snapshot"] = json!(before);
            revert["report"] = Value::Array(
                report
                    .iter()
                    .filter(|f| f.outcome != Restored::Restored && f.outcome != Restored::Merged)
                    .map(|f| json!({ "file": f.path, "kept": kept_why(&f.outcome) }))
                    .collect(),
            );
            revert["restored"] = json!(after);
        }
        self.change(id, |s| s.revert = Some(revert.clone()))?;
        // The files may be as they were: what the session saw no longer holds.
        self.forget_files(id);
        let public = public(&revert);
        self.emit(
            "session.revert.staged",
            json!({ "sessionID": id, "revert": public }),
            Some(&directory),
            Some(id),
        );
        Ok(revert)
    }

    /// Keeps session `id`'s staged undo: the undone messages go for good.
    ///
    /// A note takes their place, so the session says a turn was undone:
    /// to the person by the prompt's first words and how many files were
    /// put back, to the model without quoting what's gone.
    ///
    /// # Errors
    ///
    /// Fails when there's no such session, nothing is staged, or the undo
    /// is still under way.
    pub(crate) fn commit_revert(self: &Arc<Self>, id: &str) -> Result<(), Refusal> {
        self.session(id)?;
        let _undoing = Undoing::claim(self, id)?;
        self.keep_undo(id)
    }

    /// Does what [`Self::commit_revert`] says, for an undo that's claimed.
    pub(crate) fn keep_undo(&self, id: &str) -> Result<(), Refusal> {
        let mut session = self.session(id)?;
        let Some(revert) = session.revert.take() else {
            return Err(Refusal::Bad("No undo is staged.".to_owned()));
        };
        let from = revert["messageID"].as_str().unwrap_or_default();
        let prompt = match self.store.message(from)? {
            Some((_, Message::User { text, .. })) => text,
            _ => String::new(),
        };
        self.store.remove_messages_from(id, from)?;
        let files = revert["files"].as_array().map_or(0, Vec::len);
        self.store.put_message(id, &undone(&prompt, files))?;
        self.change(id, |s| s.revert = None)?;
        self.emit(
            "session.revert.committed",
            json!({ "sessionID": id }),
            Some(&session.location.directory),
            Some(id),
        );
        Ok(())
    }

    /// Cancels session `id`'s staged undo: the files it restored come back
    /// as they were, unless they were changed again since.
    ///
    /// # Errors
    ///
    /// Fails when there's no such session, it runs, or a snapshot can't be
    /// read.
    pub(crate) async fn cancel_revert(self: &Arc<Self>, id: &str) -> Result<(), Refusal> {
        if self.session(id)?.revert.is_none() {
            return Ok(());
        }
        let _undoing = Undoing::claim(self, id)?;
        let mut session = self.session(id)?;
        if session.revert.is_none() {
            return Ok(());
        }
        self.put_back(&mut session).await?;
        self.change(id, |s| s.revert = None)?;
        self.emit(
            "session.revert.cleared",
            json!({ "sessionID": id }),
            Some(&session.location.directory),
            Some(id),
        );
        Ok(())
    }

    /// Puts back the files a staged undo restored, and clears it.
    async fn put_back(&self, session: &mut Session) -> Result<(), Refusal> {
        let Some(revert) = session.revert.take() else {
            return Ok(());
        };
        if let (Some(before), Some(after)) =
            (revert["snapshot"].as_str(), revert["restored"].as_str())
        {
            let shadow = self.shadow(&session.location.directory);
            let changed = shadow
                .changed(before, after)
                .await
                .map_err(Refusal::Store)?;
            let all = Attribution {
                own: changed,
                ..Attribution::default()
            };
            shadow
                .undo(before, after, &all)
                .await
                .map_err(Refusal::Store)?;
        }
        Ok(())
    }

    /// What the agent changed in session `id`, from message `from`'s turn
    /// through `to`'s, or in `from`'s alone.
    ///
    /// Each file is compared as the agent first found it with how it last
    /// left it, so what anyone changed since doesn't show.
    ///
    /// # Errors
    ///
    /// When there's no such session, either isn't one of its prompts, or
    /// `to` comes before `from`.
    pub(crate) async fn changes_between(
        &self,
        id: &str,
        from: &str,
        to: Option<&str>,
    ) -> Result<Vec<Value>, Refusal> {
        let directory = self.session(id)?.location.directory;
        let messages = self.store.messages(id)?;
        let place = |prompt: &str| {
            messages
                .iter()
                .position(|m| m.id() == prompt && matches!(m, Message::User { .. }))
                .ok_or_else(|| Refusal::Bad(format!("{prompt} isn't a prompt of {id}.")))
        };
        let first = place(from)?;
        let last = to.map_or(Ok(first), place)?;
        if last < first {
            return Err(Refusal::Bad(format!(
                "{} comes before {from}.",
                to.unwrap_or_default()
            )));
        }
        // Each file, with the snapshots before its first change and after
        // its last.
        let mut files: Vec<(String, Option<(String, String)>)> = Vec::new();
        for step in turns(&messages, first, last) {
            let Some(snap) = &step.snapshot else { continue };
            for file in &snap.files {
                let trees = snap.start.clone().zip(snap.end.clone());
                match files.iter_mut().find(|(name, _)| name == file) {
                    Some((_, Some(known))) => {
                        if let Some((_, end)) = trees {
                            known.1 = end;
                        }
                    }
                    Some((_, known)) => *known = trees,
                    None => files.push((file.clone(), trees)),
                }
            }
        }
        let shadow = self.shadow(&directory);
        let mut alike: std::collections::BTreeMap<(String, String), Vec<String>> =
            std::collections::BTreeMap::new();
        let mut unknown = Vec::new();
        let order: Vec<String> = files.iter().map(|(file, _)| file.clone()).collect();
        for (file, trees) in files {
            match trees {
                Some(trees) => alike.entry(trees).or_default().push(file),
                None => unknown.push(file),
            }
        }
        let mut changes = Vec::new();
        for ((start, end), files) in alike {
            match shadow.patch_of(&start, &end, &files).await {
                Ok(patch) => changes.extend(git::split(&patch)),
                Err(why) => {
                    tracing::warn!(name: "snapshot.unread", why, "comparing with the last commit");
                    unknown.extend(files);
                }
            }
        }
        // Without snapshots, how the files differ from the last commit is
        // the best there is.
        changes.extend(git::changes(&directory, Some(&unknown)).await);
        changes.sort_by_key(|change| {
            let file = change["file"].as_str().unwrap_or_default();
            order.iter().position(|known| known == file)
        });
        Ok(changes)
    }

    /// The windows other sessions in the same folder ran tools in.
    fn other_windows(&self, session: &Session) -> Result<Vec<Window>, Refusal> {
        let mut out = Vec::new();
        for other in self.store.sessions()? {
            if other.id == session.id || other.location.directory != session.location.directory {
                continue;
            }
            for m in self.store.messages(&other.id)? {
                if let Message::Assistant(step) = m
                    && let Some(snap) = step.snapshot
                    && !snap.files.is_empty()
                {
                    out.push(Window {
                        from: step.time.created,
                        to: step.time.completed.unwrap_or(i64::MAX),
                        files: snap.files,
                    });
                }
            }
        }
        Ok(out)
    }
}

/// The steps of the turns the prompts at `first` through `last` started or
/// steered.
///
/// A turn runs to its end, past the prompts that steered it. One the server's
/// stop cut short has no end, only a last step that failed.
fn turns(messages: &[Message], first: usize, last: usize) -> impl Iterator<Item = &Assistant> {
    let mut failed = false;
    let end = messages[last..]
        .iter()
        .skip(1)
        .position(|m| match m {
            Message::Idle { .. } => true,
            Message::User { .. } => failed,
            Message::Assistant(step) => {
                failed = step.error.is_some();
                false
            }
            _ => false,
        })
        .map_or(messages.len(), |at| last + 1 + at);
    messages[first..end].iter().filter_map(|m| match m {
        Message::Assistant(step) => Some(step.as_ref()),
        _ => None,
    })
}

/// How much of an undone prompt its note quotes.
const QUOTED: usize = 60;

/// The note a kept undo leaves where its messages were: `prompt` is what
/// the undone turn was asked, `files` how many files the undo put back.
fn undone(prompt: &str, files: usize) -> Message {
    let line = prompt.lines().find(|line| !line.trim().is_empty());
    let what = match line.map(str::trim) {
        Some(line) if line.chars().count() > QUOTED => {
            let cut: String = line.chars().take(QUOTED).collect();
            format!("“{}…”", cut.trim_end())
        }
        Some(line) => format!("“{line}”"),
        None => "a turn".to_owned(),
    };
    let (people, model) = match files {
        0 => (
            format!("Undid {what}"),
            "The person undid a turn here. Its messages were removed.".to_owned(),
        ),
        n => {
            let files = if n == 1 { "file" } else { "files" };
            (
                format!("Undid {what} · {n} {files} put back"),
                format!(
                    "The person undid a turn here. Its messages were removed, and the {n} \
                     {files} it changed are as they were before it."
                ),
            )
        }
    };
    Message::Synthetic {
        id: ascending_id("msg"),
        time: Created { created: now() },
        text: model,
        description: Some(people),
        metadata: Some(json!({ "source": "undo" })),
    }
}

fn public(revert: &Value) -> Value {
    json!({
        "messageID": revert["messageID"],
        "files": revert["files"],
        "snapshot": revert["snapshot"],
        "report": revert["report"],
    })
}

/// Why undo left a file as it is.
fn kept_why(outcome: &Restored) -> &'static str {
    match outcome {
        Restored::Conflict => "conflict",
        Restored::OtherSession => "another session",
        Restored::Ambiguous => "ambiguous",
        Restored::DuringCommand => "changed while a command ran",
        Restored::Restored | Restored::Merged => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(message: &Message) -> (&str, &str) {
        match message {
            Message::Synthetic {
                text,
                description: Some(people),
                ..
            } => (people, text),
            other => panic!("a note: {other:?}"),
        }
    }

    #[test]
    fn the_note_names_the_prompt_to_people_and_not_to_the_model() {
        let note = undone("\n  Add a roadmap to the README  \nwith three items", 1);
        let (people, model) = said(&note);
        assert_eq!(
            people,
            "Undid “Add a roadmap to the README” · 1 file put back"
        );
        assert!(!model.contains("roadmap"), "{model}");

        let long = "word ".repeat(40);
        let note = undone(&long, 0);
        let (people, _) = said(&note);
        assert_eq!(
            people.chars().count(),
            "Undid “…”".chars().count() + 59,
            "{people}"
        );
        assert!(people.ends_with("word…”"), "cut at a word's end: {people}");

        // A prompt of pictures alone has no words to name it by.
        assert_eq!(said(&undone("", 2)).0, "Undid a turn · 2 files put back");
    }

    #[tokio::test]
    async fn a_prompt_sent_during_an_undo_waits_for_it_and_keeps_it() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let folder = scratch.path();
        let config = harlo_engine::Config::load(folder).expect("no configuration is a valid one");
        let server = Arc::new(Server::new(
            crate::Store::in_memory().expect("a store"),
            config,
            folder,
            None,
            crate::PhoneHost::new(None, folder.join("phone.json")),
            folder.join("snapshot"),
            Vec::new(),
        ));
        let id = server
            .create_session(folder.to_str().expect("utf-8"))
            .await
            .expect("a session")
            .id;
        let undone = Message::User {
            id: "msg_1".to_owned(),
            time: Created { created: 1 },
            text: "Undone".to_owned(),
            skills: Vec::new(),
            files: Vec::new(),
        };
        server.store.put_message(&id, &undone).expect("stored");
        let send = |text: &str| {
            let sent = server.prompt(&id, None, text, "queue", Vec::new(), Vec::new());
            sent.expect("taken");
        };

        let undoing = Undoing::claim(&server, &id).expect("idle");
        assert!(Undoing::claim(&server, &id).is_err(), "one at a time");
        send("Meanwhile");
        assert!(server.busy().is_empty(), "no run starts during an undo");
        assert!(server.commit_revert(&id).is_err());
        let staged = json!({ "messageID": "msg_1", "files": [] });
        let change = server.change(&id, |s| s.revert = Some(staged));
        change.expect("staged");
        drop(undoing);

        // It's as if the prompt came after: the undone message is gone.
        assert_eq!(server.busy(), std::slice::from_ref(&id));
        assert!(server.session(&id).expect("session").revert.is_none());
        let left = server.store.messages(&id).expect("messages");
        assert!(left.iter().all(|m| m.id() != "msg_1"), "{left:?}");
        assert!(Undoing::claim(&server, &id).is_err(), "it runs");
    }
}
