//! Memory documents shared by the management API and the agent tools.
//!
//! Only the authenticated manager can open the complete Markdown document.
//! Agents receive projected entries, never raw scope metadata or foreign text.

// Rust guideline compliant 2026-10-09

use std::path::Path;
use std::sync::MutexGuard;

use harlo_engine::memory::{NOTE_CHARS, Note, Scope, Source};
use harlo_engine::{ascending_id, now};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::server::{Refusal, Server, lock};
use crate::store::{Session, Store};
use crate::workspaces::{Entry, Workspaces};

pub(crate) const MAIN: &str = "main";
pub(crate) const MEMORY: &str = "MEMORY.md";
pub(crate) const PROFILE: &str = "USER.md";

pub(crate) fn owner(session: &Session) -> &str {
    canonical_agent(session.agent.as_deref().unwrap_or(MAIN))
}

fn canonical_agent(agent: &str) -> &str {
    if agent == harlo_engine::agents::DEFAULT {
        MAIN
    } else {
        agent
    }
}

pub(crate) fn open(store: &Store, root: &Path) -> Result<Workspaces, String> {
    let (notes, backup) = if Workspaces::needs_import(root) {
        store.legacy_memory().map_err(|e| e.to_string())?
    } else {
        (Vec::new(), Value::Null)
    };
    Workspaces::open(root, &notes, &backup)
}

/// Journal dates follow the server's clock, including for remote clients.
pub(crate) fn journal(day: Option<&str>) -> Result<String, String> {
    let date = match day {
        None => crate::stats::day(now()),
        Some(day) => {
            let parsed = day
                .parse::<jiff::civil::Date>()
                .map_err(|_error| "Expected a date like YYYY-MM-DD.".to_owned())?;
            if parsed.to_string() != day {
                return Err("Expected a date like YYYY-MM-DD.".to_owned());
            }
            day.to_owned()
        }
    };
    Ok(format!("memory/{date}.md"))
}

fn resolve_path(path: &str) -> Result<String, Refusal> {
    if path == "today" {
        journal(None).map_err(Refusal::Bad)
    } else {
        Ok(path.to_owned())
    }
}

pub(crate) fn visible(note: &Note, project: Option<&str>) -> bool {
    match note.scope {
        Scope::User => note.project.is_none(),
        Scope::Project => project.is_some() && note.project.as_deref() == project,
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edit {
    agent: String,
    path: String,
    #[serde(rename = "projectID")]
    project: Option<String>,
    expected: String,
    change: Change,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Save {
        id: Option<String>,
        text: String,
        scope: Scope,
        section: String,
        standing: bool,
    },
    Merge {
        ids: Vec<String>,
        text: String,
    },
    Delete {
        ids: Vec<String>,
    },
    Write {
        content: String,
    },
}

pub(crate) fn checked_text(text: &str) -> Result<&str, Refusal> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Refusal::Bad("A note needs text.".to_owned()));
    }
    if text.chars().count() > NOTE_CHARS {
        return Err(Refusal::Bad(format!(
            "Keep a note to {NOTE_CHARS} characters or fewer."
        )));
    }
    Ok(text)
}

pub(crate) fn manual(project: Option<String>, text: &str) -> Result<Note, Refusal> {
    Ok(Note {
        id: ascending_id("not"),
        scope: if project.is_some() {
            Scope::Project
        } else {
            Scope::User
        },
        project,
        text: checked_text(text)?.to_owned(),
        source: Source {
            session: String::new(),
            message: String::new(),
            title: None,
        },
        created: now(),
        superseded_by: None,
        standing: false,
    })
}

fn file_entry(files: &Workspaces, agent: &str, path: &str, id: &str) -> Result<Entry, Refusal> {
    files
        .file_entries(agent, path)
        .map_err(Refusal::Bad)?
        .into_iter()
        .find(|e| e.note.id == id)
        .ok_or_else(|| Refusal::NotFound(format!("No note {id}.")))
}

impl Server {
    pub(crate) fn documents(&self) -> Result<MutexGuard<'_, Workspaces>, Refusal> {
        self.memory_files
            .as_ref()
            .map(lock)
            .map_err(|why| Refusal::Store(why.clone()))
    }

    pub(crate) fn memory_workspace(
        &self,
        agent: &str,
        path: &str,
        project: Option<&str>,
    ) -> Result<Value, Refusal> {
        let path = resolve_path(path)?;
        let files = self.documents()?;
        self.document_view(&files, canonical_agent(agent), &path, project)
    }

    fn document_view(
        &self,
        files: &Workspaces,
        agent: &str,
        path: &str,
        project: Option<&str>,
    ) -> Result<Value, Refusal> {
        let (raw, entries) = files.document(agent, path).map_err(Refusal::Bad)?;
        let mut agents = files.agents().map_err(Refusal::Store)?;
        agents.extend(
            self.agents
                .iter()
                .map(|a| canonical_agent(&a.id).to_owned()),
        );
        agents.push(agent.to_owned());
        agents.sort_unstable();
        agents.dedup();
        let mut paths = files.files(agent).map_err(Refusal::Store)?;
        if !paths.iter().any(|v| v == path) {
            paths.push(path.to_owned());
        }
        let entries: Vec<_> = entries
            .iter()
            .map(|e| {
                json!({
                    "note": e.note, "project": e.note.project, "section": e.section, "line": e.line,
                })
            })
            .collect();
        Ok(json!({
            "enabled": self.memory_on(),
            "projectEnabled": project.is_none_or(|p| self.project_memory(p)),
            "agent": agent, "agents": agents, "path": path, "files": paths,
            "raw": raw, "entries": entries,
        }))
    }

    /// Serialize the version check and mutation across all connected clients.
    pub(crate) fn change_memory(&self, request: Edit) -> Result<Value, Refusal> {
        let Edit {
            agent,
            path,
            project,
            expected,
            change,
        } = request;
        let agent = canonical_agent(&agent);
        let path = resolve_path(&path)?;
        let files = self.documents()?;
        if files.read(agent, &path).map_err(Refusal::Bad)? != expected {
            return Err(Refusal::Exists(
                "This memory file changed. Reload it before editing.".to_owned(),
            ));
        }
        match change {
            Change::Write { content } => files
                .edit(agent, &path, &expected, &content)
                .map_err(Refusal::Bad)?,
            Change::Merge { ids, text } => files
                .merge_if(agent, &path, &expected, &ids, checked_text(&text)?)
                .map_err(Refusal::Bad)?,
            Change::Delete { ids } => {
                let entries = files.file_entries(agent, &path).map_err(Refusal::Bad)?;
                if ids.is_empty()
                    || !ids
                        .iter()
                        .all(|id| entries.iter().any(|e| e.note.id == *id))
                {
                    return Err(Refusal::Bad(
                        "Select existing memories to delete.".to_owned(),
                    ));
                }
                files
                    .delete_if(agent, &path, &expected, &ids)
                    .map_err(Refusal::Bad)?;
            }
            Change::Save {
                id,
                text,
                scope,
                section,
                standing,
            } => {
                let mut note = if let Some(id) = id {
                    file_entry(&files, agent, &path, &id)?.note
                } else {
                    manual(None, &text)?
                };
                checked_text(&text)?.clone_into(&mut note.text);
                if scope == Scope::User {
                    note.project = None;
                } else if note.project.is_none() {
                    let id = project
                        .as_deref()
                        .ok_or_else(|| Refusal::Bad("Select a project first.".to_owned()))?;
                    self.check_memory_project(id)?;
                    note.project = Some(id.to_owned());
                }
                note.scope = scope;
                note.standing = standing;
                files
                    .save_if(agent, &path, &expected, &section, &note)
                    .map_err(Refusal::Bad)?;
            }
        }
        self.refresh_prompts();
        self.document_view(&files, agent, &path, project.as_deref())
    }

    /// Older clients address the main agent's long-term file by note ID.
    pub(crate) fn notes(&self, project: Option<&str>) -> Result<Vec<Note>, Refusal> {
        Ok(self
            .documents()?
            .file_entries(MAIN, MEMORY)
            .map_err(Refusal::Store)?
            .into_iter()
            .map(|e| e.note)
            .filter(|n| visible(n, project))
            .collect())
    }

    pub(crate) fn add_note(&self, project: Option<String>, text: &str) -> Result<Note, Refusal> {
        if let Some(id) = &project {
            self.check_memory_project(id)?;
        }
        let note = manual(project, text)?;
        let files = self.documents()?;
        if !self.memory_on()
            || note
                .project
                .as_deref()
                .is_some_and(|id| !self.project_memory(id))
        {
            return Err(Refusal::Bad(
                "Turn on memory before adding notes.".to_owned(),
            ));
        }
        let saved = files.save(MAIN, MEMORY, "", &note).map_err(Refusal::Bad)?;
        self.refresh_prompts();
        Ok(saved)
    }

    pub(crate) fn correct_note(
        &self,
        id: &str,
        text: Option<&str>,
        standing: Option<bool>,
    ) -> Result<Note, Refusal> {
        let files = self.documents()?;
        let Entry {
            mut note, section, ..
        } = file_entry(&files, MAIN, MEMORY, id)?;
        if text.is_none() && standing.is_none() {
            return Err(Refusal::Bad("Say what to change.".to_owned()));
        }
        if let Some(text) = text {
            checked_text(text)?.clone_into(&mut note.text);
        }
        if let Some(standing) = standing {
            note.standing = standing;
        }
        let saved = files
            .save(MAIN, MEMORY, &section, &note)
            .map_err(Refusal::Bad)?;
        self.refresh_prompts();
        Ok(saved)
    }

    pub(crate) fn forget_note(&self, id: &str) -> Result<(), Refusal> {
        let files = self.documents()?;
        if files
            .delete(MAIN, MEMORY, &[id.to_owned()])
            .map_err(Refusal::Bad)?
            == 0
        {
            return Err(Refusal::NotFound(format!("No note {id}.")));
        }
        self.refresh_prompts();
        Ok(())
    }
}
