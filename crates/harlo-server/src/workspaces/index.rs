//! An in-memory trigram index per agent, rebuilt when the Markdown changes.

// Rust guideline compliant 2026-10-09

use core::cmp::Reverse;
use core::fmt;
use std::collections::HashMap;

use harlo_core::recall::Embedding;
use harlo_engine::memory::{Note, Scope};
use rusqlite::{Connection, Result, params};
use sha2::{Digest as _, Sha256};

use super::{Document, Entry};

pub(super) struct Index {
    fingerprint: [u8; 32],
    db: Connection,
    entries: Vec<Entry>,
    vectors: Vec<Embedding>,
}

impl fmt::Debug for Index {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Index")
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl Index {
    pub(super) fn refresh<'a>(
        indexes: &'a mut HashMap<String, Self>,
        agent: &str,
        files: &[(String, String)],
    ) -> Result<&'a Self> {
        let mut hash = Sha256::new();
        for (path, text) in files {
            hash.update(path.as_bytes());
            hash.update(text.len().to_le_bytes());
            hash.update(text.as_bytes());
        }
        let fingerprint = hash.finalize().into();
        let slot = match indexes.entry(agent.to_owned()) {
            std::collections::hash_map::Entry::Occupied(current)
                if current.get().fingerprint == fingerprint =>
            {
                return Ok(current.into_mut());
            }
            slot => slot,
        };
        let entries = files
            .iter()
            .flat_map(|(path, text)| Document::parse(agent, path, text).into_entries())
            .collect::<Vec<_>>();
        let db = build(&entries)?;
        Ok(slot
            .insert_entry(Self {
                fingerprint,
                db,
                vectors: entries
                    .iter()
                    .map(|e| Embedding::new(&e.note.text))
                    .collect(),
                entries,
            })
            .into_mut())
    }

    pub(super) fn search(
        &self,
        project: Option<&str>,
        pattern: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Entry>> {
        let sql =
            "SELECT rowid FROM notes WHERE notes MATCH ?1 AND (project IS NULL OR project = ?2)
                   AND (?2 IS NOT NULL OR permanent = 1)
                   ORDER BY rank, created DESC, rowid DESC LIMIT ?3";
        let count = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut hits = self
            .db
            .prepare(sql)?
            .query_map(params![pattern, project, count], |row| {
                let id = row.get::<_, i64>(0)?;
                usize::try_from(id)
                    .ok()
                    .filter(|&slot| slot < self.entries.len())
                    .ok_or(rusqlite::Error::IntegralValueOutOfRange(0, id))
            })?
            .collect::<Result<Vec<_>>>()?;
        // Literal matches keep FTS rank. Only fill spare places with related
        // active notes, applying the same project and inheritance rules first.
        if hits.len() < limit
            && let Some(meaning) = Embedding::query(query)
        {
            let mut related = self
                .entries
                .iter()
                .enumerate()
                .filter(|(slot, e)| {
                    searchable(e, project) && e.note.superseded_by.is_none() && !hits.contains(slot)
                })
                .filter_map(|(slot, _)| {
                    meaning
                        .relevance(&self.vectors[slot])
                        .map(|score| (slot, score))
                })
                .collect::<Vec<_>>();
            related.sort_by(|a, b| b.1.total_cmp(&a.1));
            hits.extend(
                related
                    .into_iter()
                    .take(limit - hits.len())
                    .map(|(slot, _)| slot),
            );
        }
        Ok(hits
            .into_iter()
            .map(|slot| self.entries[slot].clone())
            .collect())
    }
}

// Quote each term as data, not FTS syntax. Bound expression depth when the
// query is a whole prompt rather than a few keywords.
const MAX_TERMS: usize = 64;

pub(super) fn pattern(query: &str) -> Option<String> {
    let terms = query
        .split_whitespace()
        .filter(|word| word.chars().nth(2).is_some())
        .take(MAX_TERMS)
        .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
        .collect::<Vec<_>>();
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

// Trigrams cannot find one or two characters. Use Unicode case folding and
// literal substring matching without treating '%' or '_' as wildcards.
pub(super) fn short(
    mut entries: Vec<Entry>,
    project: Option<&str>,
    query: &str,
    limit: usize,
) -> Vec<Entry> {
    entries.retain(|entry| {
        let note = &entry.note;
        searchable(entry, project)
            && (note.text.to_lowercase().contains(query)
                || entry.section.to_lowercase().contains(query))
    });
    entries.reverse();
    entries.sort_by_key(|e| Reverse(e.note.created));
    entries.truncate(limit);
    entries
}

fn searchable(entry: &Entry, project: Option<&str>) -> bool {
    valid_scope(&entry.note)
        && (project.is_some() || permanent(entry))
        && (entry.note.project.is_none() || entry.note.project.as_deref() == project)
}

fn permanent(entry: &Entry) -> bool {
    matches!(entry.path.as_str(), super::MEMORY | super::USER)
}

// A malformed scope must never turn a project note into a global one.
pub(super) fn valid_scope(note: &Note) -> bool {
    match note.scope {
        Scope::User => note.project.is_none(),
        Scope::Project => note.project.as_ref().is_some_and(|id| !id.is_empty()),
    }
}

fn build(entries: &[Entry]) -> Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(
        "PRAGMA temp_store = MEMORY;
         CREATE VIRTUAL TABLE notes USING fts5(body, section, project UNINDEXED,
             created UNINDEXED, permanent UNINDEXED, tokenize='trigram');",
    )?;
    let tx = db.transaction()?;
    {
        let mut insert = tx.prepare(
            "INSERT INTO notes(rowid, body, section, project, created, permanent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (slot, entry) in (0_i64..).zip(entries) {
            let note = &entry.note;
            if !valid_scope(note) {
                continue;
            }
            insert.execute(params![
                slot,
                note.text.to_lowercase(),
                entry.section.to_lowercase(),
                note.project,
                note.created,
                permanent(entry)
            ])?;
        }
    }
    tx.commit()?;
    Ok(db)
}
