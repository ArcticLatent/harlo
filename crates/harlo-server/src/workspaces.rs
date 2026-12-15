//! Per-agent Markdown notes and their disposable search index.
//!
//! The Markdown files are authoritative, including edits made outside Harlo.
//! Each lookup checks the contents, not just modification times. The server
//! serializes mutations; file replacements also check the version being edited.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use harlo_engine::memory::Note;
use serde::Serialize;
use serde_json::Value;

use self::index::Index;
use self::markdown::Document;

mod disk;
mod index;
mod markdown;
#[cfg(test)]
mod tests;

const MEMORY: &str = "MEMORY.md";
const USER: &str = "USER.md";

/// A note and its location, counting lines from one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
    pub note: Note,
    pub section: String,
    pub path: String,
    pub line: usize,
    pub agent: String,
}

/// Markdown storage shared by sessions on this server.
#[derive(Debug)]
pub(crate) struct Workspaces {
    root: PathBuf,
    indexes: Mutex<HashMap<String, Index>>,
}

impl Workspaces {
    /// Avoids reading retired tables again once the import journal exists.
    pub(crate) fn needs_import(root: &Path) -> bool {
        !root.join(disk::IMPORT).is_dir()
    }

    /// Opens the workspace root and imports earlier notes once into `main`.
    ///
    /// # Errors
    /// Returns an error if the import cannot be safely published or backed up.
    pub(crate) fn open(root: &Path, legacy: &[Note], backup: &Value) -> Result<Self, String> {
        disk::initialize(root, legacy, backup).map_err(|e| format!("Opening memory: {e}"))?;
        Ok(Self {
            root: root.to_owned(),
            indexes: Mutex::new(HashMap::new()),
        })
    }

    /// Lists existing workspaces by agent ID, not directory name.
    ///
    /// # Errors
    /// Returns an error if the workspace directory cannot be read.
    pub(crate) fn agents(&self) -> Result<Vec<String>, String> {
        disk::agents(&self.root).map_err(|e| format!("Listing agents: {e}"))
    }

    /// Lists the two permanent paths and all available daily files.
    ///
    /// # Errors
    /// Returns an error for unsafe directories or I/O failures.
    pub(crate) fn files(&self, agent: &str) -> Result<Vec<String>, String> {
        disk::files(&self.root, agent).map_err(|e| format!("Listing memory files: {e}"))
    }

    /// Reads a Markdown file verbatim, treating a missing file as empty.
    ///
    /// # Errors
    /// Returns an error for unsafe paths or unreadable files.
    pub(crate) fn read(&self, agent: &str, path: &str) -> Result<String, String> {
        disk::read(&self.root, agent, path).map_err(|e| format!("Reading {path}: {e}"))
    }

    /// Validates a manual edit and publishes it against the displayed snapshot.
    ///
    /// # Errors
    /// Returns an error for malformed metadata, conflicts or I/O failures.
    pub(crate) fn edit(
        &self,
        agent: &str,
        path: &str,
        expected: &str,
        content: &str,
    ) -> Result<(), String> {
        markdown::validate_edit(content)?;
        self.write(agent, path, expected, content)
    }

    /// Publishes Markdown only if its previous contents still match.
    ///
    /// # Errors
    /// Returns an error on conflicts, unsafe paths or I/O failures.
    fn write(&self, agent: &str, path: &str, expected: &str, content: &str) -> Result<(), String> {
        disk::write(&self.root, agent, path, expected, content)
            .map_err(|e| format!("Saving {path}: {e}"))
    }

    /// Parses a single file without reading the rest of the workspace.
    ///
    /// # Errors
    /// Returns an error for unsafe paths or unreadable files.
    pub(crate) fn file_entries(&self, agent: &str, path: &str) -> Result<Vec<Entry>, String> {
        self.document(agent, path).map(|(_, entries)| entries)
    }

    /// Reads the Markdown and its entries from one snapshot.
    ///
    /// # Errors
    /// Returns an error for unsafe paths or unreadable files.
    pub(crate) fn document(&self, agent: &str, path: &str) -> Result<(String, Vec<Entry>), String> {
        let text = self.read(agent, path)?;
        let entries = Document::parse(agent, path, &text).into_entries().collect();
        Ok((text, entries))
    }

    /// Lists all notes, including superseded notes and every project.
    ///
    /// # Errors
    /// Returns an error if a file cannot be read.
    pub(crate) fn entries(&self, agent: &str) -> Result<Vec<Entry>, String> {
        let mut entries = Vec::new();
        for path in self.files(agent)? {
            entries.extend(self.file_entries(agent, &path)?);
        }
        Ok(entries)
    }

    /// Searches global notes and those of the named project, best matches first.
    ///
    /// An empty project selects only inheritable global notes (no journals).
    ///
    /// # Errors
    /// Returns an error if a file cannot be read or the index fails.
    pub(crate) fn search(
        &self,
        agent: &str,
        project: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Entry>, String> {
        let query = query.trim().to_lowercase();
        if limit == 0 || query.is_empty() || query.contains('\0') {
            return Ok(Vec::new());
        }
        let project = (!project.is_empty()).then_some(project);
        let Some(pattern) = index::pattern(&query) else {
            return Ok(index::short(self.entries(agent)?, project, &query, limit));
        };
        let files = self
            .files(agent)?
            .into_iter()
            .map(|path| {
                let text = self.read(agent, &path)?;
                Ok((path, text))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut indexes = crate::server::lock(&self.indexes);
        let index = Index::refresh(&mut indexes, agent, &files)
            .map_err(|e| format!("Indexing memory: {e}"))?;
        index
            .search(project, &pattern, &query, limit)
            .map_err(|e| format!("Searching memory: {e}"))
    }

    /// Updates a bullet by ID or adds a distinct note to a section.
    ///
    /// # Errors
    /// Returns an error if the note is invalid or its file cannot be updated.
    pub(crate) fn save(
        &self,
        agent: &str,
        path: &str,
        section: &str,
        note: &Note,
    ) -> Result<Note, String> {
        let before = self.read(agent, path)?;
        self.save_if(agent, path, &before, section, note)
    }

    /// Saves a note against a specific version of the document.
    ///
    /// # Errors
    /// Returns an error on version conflicts, invalid notes or I/O failures.
    pub(crate) fn save_if(
        &self,
        agent: &str,
        path: &str,
        expected: &str,
        section: &str,
        note: &Note,
    ) -> Result<Note, String> {
        let document = Document::parse(agent, path, expected);
        if let Some(existing) = document.duplicate(note) {
            self.check_version(agent, path, expected)?;
            return Ok(existing.clone());
        }
        let after = document.save(section, note).map_err(|e| e.to_string())?;
        self.write(agent, path, expected, &after)?;
        Ok(note.clone())
    }

    /// Publishes a correction and its predecessor's supersession in one write.
    ///
    /// # Errors
    /// Returns an error if the snapshot is stale or either edit fails.
    pub(crate) fn replace_if(
        &self,
        agent: &str,
        path: &str,
        expected: &str,
        previous: &Entry,
        note: &Note,
    ) -> Result<Note, String> {
        let document = Document::parse(agent, path, expected);
        let saved = document.duplicate(note).unwrap_or(note);
        if saved.id == previous.note.id {
            self.check_version(agent, path, expected)?;
            return Ok(saved.clone());
        }
        let mut old = previous.note.clone();
        old.superseded_by = Some(saved.id.clone());
        let mut after = document
            .save(&previous.section, &old)
            .map_err(|e| e.to_string())?;
        if saved.id == note.id {
            after = Document::parse(agent, path, &after)
                .save(&previous.section, note)
                .map_err(|e| e.to_string())?;
        }
        self.write(agent, path, expected, &after)?;
        Ok(saved.clone())
    }

    /// Consolidate one reviewed selection in a single version-checked write.
    ///
    /// # Errors
    /// Rejects stale files, inconsistent selections and broken references.
    pub(crate) fn merge_if(
        &self,
        agent: &str,
        path: &str,
        expected: &str,
        ids: &[String],
        text: &str,
    ) -> Result<(), String> {
        let after = Document::parse(agent, path, expected).merge(ids, text)?;
        self.edit(agent, path, expected, &after)
    }

    /// Removes matching bullets from one file in a single replacement.
    ///
    /// # Errors
    /// Returns an error if the file cannot be read or updated.
    pub(crate) fn delete(&self, agent: &str, path: &str, ids: &[String]) -> Result<usize, String> {
        let before = self.read(agent, path)?;
        self.delete_if(agent, path, &before, ids)
    }

    /// Deletes entries against a specific version of the document.
    ///
    /// # Errors
    /// Returns an error on version conflicts or I/O failures.
    pub(crate) fn delete_if(
        &self,
        agent: &str,
        path: &str,
        expected: &str,
        ids: &[String],
    ) -> Result<usize, String> {
        let (after, count) = Document::parse(agent, path, expected).delete(ids);
        if count > 0 {
            self.write(agent, path, expected, &after)?;
        } else {
            self.check_version(agent, path, expected)?;
        }
        Ok(count)
    }

    fn check_version(&self, agent: &str, path: &str, expected: &str) -> Result<(), String> {
        if self.read(agent, path)? != expected {
            return Err(disk::conflict().to_string());
        }
        Ok(())
    }
}
