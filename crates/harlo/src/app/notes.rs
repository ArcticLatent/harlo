//! Notes: a note per folder in the Notes panel, saved in Harlo's database
//! shortly after typing stops.
//!
//! Lines like `- [ ] task` are todos: Ctrl+Enter ticks the one under the
//! cursor, and the panel counts the open ones. Part or all of a note can be
//! put into the message being written.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::fmt;

use harlo_core::layout::Store;
use harlo_core::notes;

use super::leaving::{AfterClose, Exit};
use super::{App, Message, Panel, SheetEvent};
use crate::ids;
use crate::task::{Effect, Task};
use crate::text::{Cursor, Edit, Position, TextBox};

/// Something that happened to a note.
#[derive(Debug, Clone)]
pub enum NotesEvent {
    /// A note was read from the database.
    Loaded {
        /// The note's server and folder.
        key: NoteKey,
        /// Its text, or why it couldn't be read.
        text: Result<String, String>,
    },
    /// The user edited the note of a folder.
    Edit(NoteKey, Edit),
    /// Typing paused: save the note if nothing was typed since `edit`.
    SaveDue {
        /// The note's server and folder.
        key: NoteKey,
        /// The edit the pause followed.
        edit: u64,
    },
    /// A save finished.
    Saved {
        /// The note's server and folder.
        key: NoteKey,
        /// The text saved.
        text: String,
        /// Whether it worked.
        result: Result<(), String>,
    },
    /// Tick or untick the todo on the cursor's line, or make the line one.
    ToggleTodo,
    /// Add an open todo at the end and put the cursor there.
    AddTodo,
    /// Put the selection, or the whole note, into the message being written.
    Insert,
    /// Read the note shown again, after it couldn't be.
    Again,
}

/// A note's server (by its location label) and folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NoteKey {
    /// The server's location label.
    pub location: String,
    /// The folder.
    pub folder: String,
}

/// One folder's note.
pub struct Note {
    /// The text being edited.
    pub content: TextBox,
    /// Whether it's been read from the database.
    pub loaded: bool,
    /// The text as last saved or read.
    saved: String,
    /// Counts edits, so only the last pause in typing saves.
    edits: u64,
    /// The next write must wait for this one to finish.
    saving: bool,
    /// Why the last load or save failed.
    pub error: Option<String>,
}

impl fmt::Debug for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Note")
            .field("loaded", &self.loaded)
            .field("saved", &self.saved.len())
            .field("edits", &self.edits)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl Note {
    fn new() -> Self {
        Self {
            content: TextBox::new(),
            loaded: false,
            saved: String::new(),
            edits: 0,
            saving: false,
            error: None,
        }
    }

    /// Whether the text differs from what's saved.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.content.as_str() != self.saved
    }
}

/// Every note opened so far.
#[derive(Debug, Default)]
pub struct Notes {
    /// Notes by server and folder.
    pub by_key: HashMap<NoteKey, Note>,
    /// Only exit after every outstanding write has succeeded.
    exit: Option<Exit>,
}

impl App {
    /// The key of the note the Notes panel shows: the current folder's.
    #[must_use]
    pub fn note_key(&self) -> NoteKey {
        NoteKey {
            location: self.location.label(),
            folder: self.folder(),
        }
    }

    /// The note the Notes panel shows, once it's been asked for.
    #[must_use]
    pub fn note(&self) -> Option<&Note> {
        self.notes.by_key.get(&self.note_key())
    }

    /// Where notes are kept, also when the settings beside them couldn't be
    /// read: a note is read again before it's written.
    fn note_store(&self) -> Option<Store> {
        self.store.clone().or_else(|| self.notes_only.clone())
    }

    /// Reads the current folder's note once the Notes panel is shown.
    pub(super) fn follow_notes(&mut self) -> Task<Message> {
        if !self.panel_shown(Panel::Notes) {
            return Task::none();
        }
        let key = self.note_key();
        if self.notes.by_key.contains_key(&key) {
            return Task::none();
        }
        let mut note = Note::new();
        let Some(store) = self.note_store() else {
            // Nowhere to keep notes: start empty, for this run only.
            note.loaded = true;
            self.notes.by_key.insert(key, note);
            return Task::none();
        };
        self.notes.by_key.insert(key.clone(), note);
        let (location, folder) = (key.location.clone(), key.folder.clone());
        Task::perform(store.load_note_later(location, folder), move |text| {
            Message::Notes(NotesEvent::Loaded {
                key: key.clone(),
                text: text.map_err(|e| e.to_string()),
            })
        })
    }

    /// Handles a [`NotesEvent`].
    pub(super) fn notes_action(&mut self, event: NotesEvent) -> Task<Message> {
        match event {
            NotesEvent::Loaded { key, text } => {
                let Some(note) = self.notes.by_key.get_mut(&key) else {
                    return Task::none();
                };
                match text {
                    Ok(text) => {
                        note.loaded = true;
                        note.content = TextBox::with_text(&text);
                        note.saved = text;
                    }
                    // It isn't shown as an empty one: what's typed there
                    // would be saved over it.
                    Err(error) => note.error = Some(format!("Couldn't read the note: {error}")),
                }
            }
            NotesEvent::Again => {
                // Asked for again, now that it's not there.
                let key = self.note_key();
                if self.note().is_some_and(|note| !note.loaded) {
                    self.notes.by_key.remove(&key);
                }
            }
            NotesEvent::Edit(key, edit) => {
                let Some(note) = self.notes.by_key.get_mut(&key) else {
                    return Task::none();
                };
                // Typing before the saved text arrives would be overwritten by it.
                if !note.loaded {
                    return Task::none();
                }
                let changed = edit.text != note.content.as_str();
                note.content.edited(edit);
                if changed {
                    return Self::save_later(key, note);
                }
            }
            NotesEvent::SaveDue { key, edit } => return self.save_note(key, edit),
            NotesEvent::Saved { key, text, result } => {
                let Some(note) = self.notes.by_key.get_mut(&key) else {
                    return Task::none();
                };
                note.saving = false;
                if let Err(error) = result {
                    note.error = Some(format!("Couldn't save the note: {error}"));
                    if self.notes.exit.take().is_some() {
                        self.send_error = Some(format!(
                            "Harlo stayed open because the note for {} couldn't be saved: {error}",
                            key.folder
                        ));
                        self.fs.shown = None;
                        self.maximized = None;
                        return Task::batch([
                            self.sheet_event(SheetEvent::Close),
                            Task::effect(Effect::Raise),
                        ]);
                    }
                } else {
                    note.saved = text;
                    note.error = None;
                    if let Some(exit) = self.notes.exit.take() {
                        // A note or editor may have changed during the write.
                        return self.leave(AfterClose::Exit(exit));
                    }
                    if note.is_dirty() {
                        let edits = note.edits;
                        return self.save_note(key, edits);
                    }
                }
            }
            NotesEvent::ToggleTodo => {
                let key = self.note_key();
                let Some(note) = self.loaded_note(&key) else {
                    return Task::none();
                };
                toggle_line(&mut note.content);
                return Self::save_later(key, note);
            }
            NotesEvent::AddTodo => {
                let key = self.note_key();
                let Some(note) = self.loaded_note(&key) else {
                    return Task::none();
                };
                note.content.set(&notes::add_todo(note.content.as_str()));
                let save = Self::save_later(key, note);
                return Task::batch([save, Task::effect(Effect::Focus(ids::NOTES))]);
            }
            NotesEvent::Insert => return self.insert_note(),
        }
        Task::none()
    }

    fn loaded_note(&mut self, key: &NoteKey) -> Option<&mut Note> {
        self.notes.by_key.get_mut(key).filter(|note| note.loaded)
    }

    /// Saves `note` once typing pauses.
    fn save_later(key: NoteKey, note: &mut Note) -> Task<Message> {
        note.edits += 1;
        let edit = note.edits;
        Task::perform(notes::pause_before_saving(), move |()| {
            Message::Notes(NotesEvent::SaveDue {
                key: key.clone(),
                edit,
            })
        })
    }

    /// Bypass the typing delay, including for notes in other folders.
    pub(super) fn flush_notes(&mut self, exit: Exit) -> Task<Message> {
        let dirty: Vec<_> = self
            .notes
            .by_key
            .iter()
            .filter(|(_, note)| note.loaded && note.is_dirty() && !note.saving)
            .map(|(key, note)| (key.clone(), note.edits))
            .collect();
        let writes = Task::batch(
            dirty
                .into_iter()
                .map(|(key, edits)| self.save_note(key, edits)),
        );
        if self.notes.by_key.values().any(|note| note.saving) {
            self.notes.exit = Some(exit);
            writes
        } else {
            exit.finish()
        }
    }

    /// Writes a note, unless it was edited again since `edit` or is saved.
    fn save_note(&mut self, key: NoteKey, edit: u64) -> Task<Message> {
        let store = self.note_store();
        let Some(note) = self.notes.by_key.get_mut(&key) else {
            return Task::none();
        };
        if note.saving || note.edits != edit || !note.is_dirty() {
            return Task::none();
        }
        let text = note.content.text();
        let Some(store) = store else {
            note.saved = text;
            return Task::none();
        };
        note.saving = true;
        let (location, folder) = (key.location.clone(), key.folder.clone());
        Task::perform(
            store.save_note_later(location, folder, text.clone()),
            move |result| {
                Message::Notes(NotesEvent::Saved {
                    key: key.clone(),
                    text: text.clone(),
                    result: result.map_err(|e| e.to_string()),
                })
            },
        )
    }

    /// Puts the selection, or the whole note, into the message being written
    /// and shows the composer.
    fn insert_note(&mut self) -> Task<Message> {
        let Some(note) = self.note() else {
            return Task::none();
        };
        let text = note
            .content
            .selection()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| note.content.text());
        let text = text.trim_end().to_owned();
        if text.is_empty() {
            return Task::none();
        }
        // The composer sits under the session, not under an open file.
        self.fs.shown = None;
        let mut insert = text;
        if !self.composer.text().trim().is_empty() {
            self.composer.move_to_end();
            insert.insert(0, '\n');
        }
        self.composer.paste(&insert);
        Task::effect(Effect::Focus(ids::COMPOSER_TEXT))
    }
}

/// Ticks, unticks or makes a todo of the line the cursor is on, keeping the
/// cursor where it was in the text.
fn toggle_line(content: &mut TextBox) {
    let cursor = content.cursor();
    let line = cursor.position.line;
    let Some(old) = content.line(line).map(str::to_owned) else {
        return;
    };
    let new = notes::toggle_todo(&old);
    let column = (cursor.position.column + new.len()).saturating_sub(old.len());
    // Select the line and type over it.
    content.move_to(Cursor {
        position: Position {
            line,
            column: old.len(),
        },
        selection: Some(Position { line, column: 0 }),
    });
    content.paste(&new);
    content.move_to(Cursor {
        position: Position { line, column },
        selection: None,
    });
}
