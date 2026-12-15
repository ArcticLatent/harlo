//! Source ranges let note edits leave unrelated Markdown byte-for-byte intact.
//!
//! Bullets carry an inline JSON comment. The visible text is authoritative;
//! unmarked bullets and prose are user notes with content-derived IDs.

// Rust guideline compliant 2026-10-09

use core::ops::Range;
use std::collections::{HashMap, HashSet};
use std::io;

use harlo_engine::memory::{Note, Scope, Source};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::{Entry, disk};

const MARK: &str = "<!-- harlo:";

struct Item {
    entry: Entry,
    range: Range<usize>,
}

pub(super) struct Document<'a> {
    text: &'a str,
    items: Vec<Item>,
    headings: Vec<(&'a str, usize)>,
    end: usize,
}

impl<'a> Document<'a> {
    pub(super) fn parse(agent: &str, path: &str, text: &'a str) -> Self {
        let mut items: Vec<Item> = Vec::new();
        let mut headings = Vec::new();
        let mut section = "";
        let mut block = None;
        let mut offset = 0;
        let mut paragraph = false;
        for (number, raw) in text.split_inclusive('\n').enumerate() {
            let start = offset;
            offset += raw.len();
            let line = raw.trim();
            let continuing = core::mem::take(&mut paragraph);
            if let Some((close, _)) = block {
                if line.contains(close) {
                    block = None;
                }
                continue;
            }
            if let Some(fence) = ["```", "~~~"].into_iter().find(|f| line.starts_with(f)) {
                block = Some((fence, start));
                continue;
            }
            if let Some((_, comment)) = line.split_once("<!--")
                && !comment.contains("-->")
            {
                block = Some(("-->", start));
                continue;
            }
            let (visible, tail) = line.split_once("<!--").map_or((line, ""), |(body, _)| {
                (body.trim_end(), &line[body.len()..])
            });
            if visible.is_empty() || matches!(visible, "---" | "***" | "___") {
                continue;
            }
            let title = visible.trim_start_matches('#');
            if title.len() < visible.len() && title.starts_with(char::is_whitespace) {
                section = title.trim();
                headings.push((section, start));
                continue;
            }
            let bullet = visible
                .strip_prefix(['-', '*', '+'])
                .filter(|s| s.starts_with(char::is_whitespace));
            let body = bullet.unwrap_or(visible).trim();
            let (note, suffix) = if tail.contains("harlo:") {
                // Bad metadata must not expose a project note as global prose.
                let Some(marked) = marked(body, tail) else {
                    continue;
                };
                marked
            } else {
                paragraph = bullet.is_none() && tail.is_empty();
                if continuing
                    && paragraph
                    && let Some(previous) = items.last_mut()
                {
                    previous.entry.note.text.push('\n');
                    previous.entry.note.text.push_str(body);
                    previous.range.end = offset;
                    continue;
                }
                (manual(body), tail)
            };
            let end = if suffix.is_empty() {
                offset
            } else {
                start + raw.trim_end().len() - suffix.len()
            };
            items.push(Item {
                entry: Entry {
                    agent: agent.to_owned(),
                    path: path.to_owned(),
                    section: section.to_owned(),
                    line: number + 1,
                    note,
                },
                range: start..end,
            });
        }
        identify(agent, path, &mut items);
        Self {
            text,
            items,
            headings,
            end: block.map_or(text.len(), |(_, start)| start),
        }
    }

    pub(super) fn into_entries(self) -> impl Iterator<Item = Entry> {
        self.items.into_iter().map(|item| item.entry)
    }

    pub(super) fn duplicate(&self, note: &Note) -> Option<&Note> {
        if self.items.iter().any(|item| item.entry.note.id == note.id) {
            return None;
        }
        self.items
            .iter()
            .map(|item| &item.entry.note)
            .find(|other| {
                other.scope == note.scope
                    && other.project == note.project
                    && other.superseded_by.is_none()
                    && other.standing == note.standing
                    && same_wording(&other.text, &note.text)
            })
    }

    pub(super) fn save(&self, section: &str, note: &Note) -> io::Result<String> {
        if note.id.is_empty()
            || note.text.trim().is_empty()
            || section.contains(['\r', '\n'])
            || section.contains("<!--")
        {
            return Err(io::Error::other("Invalid memory note or section."));
        }
        let line = render(note)?;
        let section = section.trim();
        if let Some(item) = self.items.iter().find(|item| item.entry.note.id == note.id) {
            if !section.is_empty() && section != item.entry.section {
                let (without, _) = self.delete(core::slice::from_ref(&note.id));
                let document = Document::parse(&item.entry.agent, &item.entry.path, &without);
                return Ok(document.insert(section, &line));
            }
            let mut after = self.text.to_owned();
            let previous = &self.text[item.range.clone()];
            let content = previous.trim_end_matches(['\r', '\n']);
            after.replace_range(item.range.start..item.range.start + content.len(), &line);
            return Ok(after);
        }
        Ok(self.insert(section, &line))
    }

    pub(super) fn import(&self, legacy: &[Note]) -> io::Result<String> {
        let mut known: HashSet<_> = self.items.iter().map(|item| &item.entry.note.id).collect();
        let new = legacy
            .iter()
            .filter(|note| known.insert(&note.id))
            .map(render)
            .collect::<io::Result<Vec<_>>>()?;
        if new.is_empty() {
            return Ok(self.text.to_owned());
        }
        Ok(self.insert("Memory", &new.join(self.newline())))
    }

    fn newline(&self) -> &'static str {
        if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        }
    }

    fn insert(&self, section: &str, lines: &str) -> String {
        let newline = self.newline();
        let heading = self.headings.iter().position(|&(name, _)| name == section);
        let at = heading
            .and_then(|i| self.headings.get(i + 1))
            .map_or(self.end, |&(_, start)| start);
        let (before, after) = self.text.split_at(at);
        let mut output = before.to_owned();
        if !output.is_empty() && !output.ends_with('\n') {
            output.push_str(newline);
        }
        if heading.is_none() && !section.is_empty() {
            if !output.is_empty() {
                output.push_str(newline);
            }
            output.push_str("## ");
            output.push_str(section);
            output.push_str(newline);
        }
        output.push_str(lines);
        output.push_str(newline);
        output.push_str(after);
        output
    }

    pub(super) fn merge(&self, ids: &[String], text: &str) -> Result<String, String> {
        let wanted: HashSet<_> = ids.iter().collect();
        let selected: Vec<_> = self
            .items
            .iter()
            .filter(|item| wanted.contains(&item.entry.note.id))
            .collect();
        if ids.len() < 2
            || selected.len() != ids.len()
            || !selected.iter().map(|item| &item.entry.note.id).eq(ids)
            || wanted.len() != ids.len()
        {
            return Err("Select at least two existing memories in file order.".into());
        }
        let mut kept = selected[0].entry.note.clone();
        for item in &selected {
            let note = &item.entry.note;
            if !super::index::valid_scope(note)
                || note.superseded_by.is_some()
                || note.project != kept.project
                || note.standing != kept.standing
            {
                return Err("Merge only active memories of the same scope and standing.".into());
            }
        }
        if self.items.iter().any(|item| {
            item.entry
                .note
                .superseded_by
                .as_ref()
                .is_some_and(|id| id != &kept.id && wanted.contains(id))
        }) {
            return Err("Another memory refers to one of the entries being removed.".into());
        }
        text.clone_into(&mut kept.text);
        // Remove from the end so even repeated unmarked bullets retain their
        // original source ranges until all changes are ready to publish.
        let mut after = self.text.to_owned();
        for item in selected[1..].iter().rev() {
            after.replace_range(item.range.clone(), "");
        }
        let range = selected[0].range.clone();
        let len = self.text[range.clone()]
            .trim_end_matches(['\r', '\n'])
            .len();
        after.replace_range(
            range.start..range.start + len,
            &render(&kept).map_err(|e| e.to_string())?,
        );
        Ok(after)
    }

    pub(super) fn delete(&self, ids: &[String]) -> (String, usize) {
        let ids: HashSet<_> = ids.iter().collect();
        let mut after = String::with_capacity(self.text.len());
        let mut count = 0;
        let mut cursor = 0;
        for item in &self.items {
            if ids.contains(&item.entry.note.id) {
                after.push_str(&self.text[cursor..item.range.start]);
                cursor = item.range.end;
                count += 1;
            }
        }
        after.push_str(&self.text[cursor..]);
        (after, count)
    }
}

// A prose-only comparison: never fold identifiers, code, flags, versions,
// paths, quoted strings or line breaks. Similarity alone is not equality.
fn same_wording(left: &str, right: &str) -> bool {
    fn prose(text: &str) -> Option<impl Iterator<Item = &str>> {
        let sentence = text.strip_suffix('.').unwrap_or(text);
        let (first, rest) = sentence.split_once(' ')?;
        if !sentence.chars().all(|c| c.is_alphabetic() || c == ' ')
            || !first.chars().skip(1).all(char::is_lowercase)
        {
            return None;
        }
        Some(core::iter::once(first).chain(rest.split_whitespace()))
    }
    let (left, right) = (left.trim(), right.trim());
    if left == right {
        return true;
    }
    let (Some(mut a), Some(mut b)) = (prose(left), prose(right)) else {
        return false;
    };
    a.next()
        .zip(b.next())
        .is_some_and(|(x, y)| x.eq_ignore_ascii_case(y))
        && a.eq(b)
}

fn manual(text: &str) -> Note {
    Note {
        id: String::new(),
        scope: Scope::User,
        project: None,
        text: text.to_owned(),
        source: Source {
            session: String::new(),
            message: String::new(),
            title: None,
        },
        created: 0,
        superseded_by: None,
        standing: false,
    }
}

// Moving a plain bullet down the file must not change its ID. Distinguish
// repeated text by occurrence, and the same text in other files by path.
fn identify(agent: &str, path: &str, items: &mut [Item]) {
    if items.iter().all(|item| !item.entry.note.id.is_empty()) {
        return;
    }
    let created = disk::daily(path)
        .and_then(|date| date.in_tz("UTC").ok())
        .map_or(0, |date| date.timestamp().as_millisecond());
    let mut occurrences = HashMap::new();
    let assigned: HashSet<_> = items
        .iter()
        .filter(|item| !item.entry.note.id.is_empty())
        .map(|item| item.entry.note.id.clone())
        .collect();
    for item in items {
        let note = &mut item.entry.note;
        if note.id.is_empty() {
            let occurrence = occurrences.entry(&note.text).or_insert(0_u64);
            let mut hash = Sha256::new();
            hash.update(agent.as_bytes());
            hash.update([0]);
            hash.update(path.as_bytes());
            hash.update([0]);
            hash.update(note.text.as_bytes());
            loop {
                let digest = hash
                    .clone()
                    .chain_update(occurrence.to_le_bytes())
                    .finalize();
                *occurrence += 1;
                note.id = format!("not_{}", hex::encode(digest));
                if !assigned.contains(&note.id) {
                    break;
                }
            }
            note.created = created;
        }
    }
}

fn render(note: &Note) -> io::Result<String> {
    let mut metadata = serde_json::to_value(note)?;
    if let Value::Object(fields) = &mut metadata {
        fields.remove("text");
    }
    // Neither a title nor a project ID may terminate the HTML comment.
    let json = serde_json::to_string(&metadata)?
        .replace('>', "\\u003e")
        .replace('<', "\\u003c");
    // Keep multiline notes on one physical line so their contents cannot
    // create extra headings, comments or unscoped bullets when read back.
    let body = note
        .text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;");
    Ok(format!("- {body} {MARK}{json} -->"))
}

// Managed comments belong to a single bullet. Reject damaged or copied
// metadata in the raw editor instead of silently losing the note or its scope.
pub(super) fn validate_edit(content: &str) -> Result<(), String> {
    let mut seen = HashSet::new();
    for (line, text) in content.lines().enumerate() {
        let Some((body, comment)) = text.split_once("<!--") else {
            continue;
        };
        if !comment.trim_start().starts_with("harlo:") {
            continue;
        }
        let invalid = || {
            format!(
                "Invalid memory metadata on line {}. Keep each comment with its note.",
                line + 1
            )
        };
        let (note, _) = marked(body, &text[body.len()..]).ok_or_else(invalid)?;
        if body.trim().is_empty()
            || note.id.is_empty()
            || !super::index::valid_scope(&note)
            || !seen.insert(note.id)
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn marked<'a>(body: &str, tail: &'a str) -> Option<(Note, &'a str)> {
    let (json, suffix) = tail.strip_prefix(MARK)?.split_once("-->")?;
    let mut metadata: Value = serde_json::from_str(json).ok()?;
    let text = body
        .replace("&#10;", "\n")
        .replace("&#13;", "\r")
        .replace("&lt;", "<")
        .replace("&amp;", "&");
    metadata
        .as_object_mut()?
        .insert("text".to_owned(), text.into());
    Some((serde_json::from_value(metadata).ok()?, suffix))
}
