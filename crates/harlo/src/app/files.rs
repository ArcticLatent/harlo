//! Files: the Files panel's tree of the current folder, and files open in
//! editor tabs beside the session tabs.
//!
//! Everything goes through the server: it lists folders, reads and writes
//! files, and reports changes to the files it's asked to watch. A file that
//! changes on disk reloads in its tab, unless the tab has unsaved changes;
//! then the tab says so and lets the user choose.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use harlo_core::files::{self, Kind, Tree};
use harlo_core::git::Repo;
use harlo_core::server::{FileChange, FileMatch, FileRead, Streamed, message_id};
use harlo_core::workspace::EventKind;

use super::leaving::AfterClose;
use super::{App, Message, Panel};
use crate::task::{Effect, Task};
use crate::text::{Edit, TextBox};

/// Something that happened to the Files panel or an open file.
#[derive(Debug, Clone)]
pub enum FilesEvent {
    /// Open or close a folder in the tree, by its path in the current folder.
    Toggle(String),
    /// List the tree's open folders again.
    Refresh,
    /// A folder's entries arrived.
    Listed {
        /// The folder the tree is for.
        root: String,
        /// The listed folder, relative to `root`.
        folder: String,
        /// Its entries, or why it couldn't be listed.
        entries: Result<Vec<FileMatch>, String>,
        /// The entries Git ignores.
        ignored: HashSet<String>,
    },
    /// Open a file from the tree, by its path in the current folder.
    Open(String),
    /// The latest read, including rereads after a change or reconnect.
    Read {
        /// The file's key.
        key: String,
        /// Identifies the request even if the same file was opened again.
        request: u64,
        /// Its bytes, `None` if deleted, or why the server couldn't be reached.
        bytes: Result<Option<FileRead>, String>,
    },
    /// The picture a read found was decoded, or can't be.
    Decoded {
        /// The file's key.
        key: String,
        /// The read's request.
        request: u64,
        /// The picture.
        pixels: Option<std::sync::Arc<super::Pixels>>,
    },
    /// The server refused a save because the file changed.
    Conflict(String),
    /// Show an open file's tab.
    Show(String),
    /// A file's text was edited in its editor.
    Editor(String, Edit),
    /// Save a file.
    Save(String),
    /// A save finished.
    Saved {
        /// The file's key.
        key: String,
        /// The text written.
        text: String,
        /// Whether it worked.
        result: Result<(), String>,
    },
    /// Close a file's tab, asking first when it has unsaved changes.
    Close(String),
    /// Save the file, then close its tab.
    SaveAndClose(String),
    /// Close the tab, dropping unsaved changes.
    Discard(String),
    /// Keep the tab open after all.
    KeepOpen(String),
    /// Take what's on disk, dropping unsaved changes.
    Reload(String),
    /// Keep the unsaved changes over what's on disk.
    KeepMine(String),
}

/// A file open in a tab.
#[derive(Debug)]
pub struct OpenFile {
    /// Its absolute path, which identifies it.
    pub key: String,
    /// The folder it was opened from, which the server reads it in.
    pub folder: String,
    /// Its path in that folder.
    pub path: String,
    /// What the tab shows.
    pub body: Body,
    /// Stays the same when a reconnect renews the watch.
    pub(super) watch: String,
    /// The latest read of this file.
    pub request: u64,
    /// What to do after the user saves or discards the edits.
    pub(super) after: Option<AfterClose>,
}

impl OpenFile {
    /// Its name, for the tab.
    #[must_use]
    pub fn name(&self) -> &str {
        files::name_of(&self.path)
    }

    /// Whether it has changes that aren't saved.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        matches!(&self.body, Body::Text(text) if text.dirty || text.saving)
    }
}

/// What an open file's tab shows.
#[derive(Debug)]
pub enum Body {
    /// Its bytes are on the way.
    Loading,
    /// Text, in an editor.
    Text(Box<TextFile>),
    /// A picture, decoded.
    Image(std::sync::Arc<super::Pixels>),
    /// A vector picture, as its file's bytes.
    Svg(std::sync::Arc<Vec<u8>>),
    /// A video, played as the server streams it rather than read whole.
    Video,
    /// Nothing: it isn't text.
    Binary,
    /// Nothing: it's too large to open, this many bytes when known.
    TooLarge(Option<u64>),
    /// Nothing: it couldn't be read.
    Failed(String),
}

/// A text file being edited.
pub struct TextFile {
    /// The text being edited.
    pub editor: TextBox,
    /// The syntax its colours follow, such as `rs`.
    pub syntax: String,
    /// The disk version the user is editing, or `None` to recreate a removed file.
    pub saved: Option<String>,
    /// Whether the editor's text differs from [`TextFile::saved`].
    pub dirty: bool,
    /// Whether a save is on the way.
    pub saving: bool,
    /// Whether to close the tab once the save lands.
    pub close_after_save: bool,
    /// What happened on disk while the tab had unsaved changes.
    pub outside: Option<Outside>,
    /// Why the last save failed.
    pub error: Option<String>,
}

impl fmt::Debug for TextFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextFile")
            .field("saved", &self.saved.as_ref().map(String::len))
            .field("dirty", &self.dirty)
            .field("saving", &self.saving)
            .field("outside", &self.outside)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

/// A change on disk to a file with unsaved changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outside {
    /// It now holds this text.
    Changed(String),
    /// It was deleted.
    Removed,
}

/// The Files panel's trees, one per folder, and the open files.
#[derive(Debug, Default)]
pub struct Files {
    /// Advances on each read; never reset when switching servers.
    pub(super) request: u64,
    /// Each folder's tree, by the folder's path.
    pub trees: HashMap<String, Tree>,
    /// Open files, in tab order.
    pub open: Vec<OpenFile>,
    /// The open file, while its tab is the current document.
    pub shown: Option<String>,
    /// Folders whose trees may be out of date: an agent changed files there,
    /// or the window was away.
    pub stale: HashSet<String>,
    /// Whether the Files panel was on screen at the last update.
    pub visible: bool,
}

impl App {
    /// Where the video in `file`'s tab streams from; `None` without a
    /// server.
    #[must_use]
    pub fn file_video(&self, file: &OpenFile) -> Option<Streamed> {
        self.client
            .as_ref()?
            .file_stream(&file.folder, &file.path)
            .ok()
    }
}

impl App {
    /// The tree of the folder the Files panel shows.
    #[must_use]
    pub fn file_tree(&self) -> (String, Option<&Tree>) {
        let folder = self.folder();
        let tree = self.fs.trees.get(&folder);
        (folder, tree)
    }

    /// The open file, while its tab is the current document.
    #[must_use]
    pub fn shown_file(&self) -> Option<&OpenFile> {
        let key = self.fs.shown.as_deref()?;
        self.fs.open.iter().find(|f| f.key == key)
    }

    /// An open file's text, as the editor holds it.
    #[must_use]
    pub fn file_text(&self, key: &str) -> Option<String> {
        match &self.file(key)?.body {
            Body::Text(text) => Some(text.editor.text()),
            _ => None,
        }
    }

    fn file(&self, key: &str) -> Option<&OpenFile> {
        self.fs.open.iter().find(|f| f.key == key)
    }

    fn file_mut(&mut self, key: &str) -> Option<&mut OpenFile> {
        self.fs.open.iter_mut().find(|f| f.key == key)
    }

    fn text_mut(&mut self, key: &str) -> Option<&mut TextFile> {
        match &mut self.file_mut(key)?.body {
            Body::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Lists the current folder's tree while the Files panel is on screen:
    /// its root the first time, and its open folders again when it's opened
    /// or out of date.
    pub(super) fn follow_files(&mut self) -> Task<Message> {
        // Nothing can be listed before the server connects; listing then
        // counts as opening the panel.
        if self.client.is_none() {
            self.fs.visible = false;
            return Task::none();
        }
        let visible = self.panel_shown(Panel::Files);
        let opened = visible && !self.fs.visible;
        self.fs.visible = visible;
        if !visible {
            return Task::none();
        }
        let root = self.folder();
        let stale = self.fs.stale.remove(&root);
        let listed = self
            .fs
            .trees
            .get(&root)
            .is_some_and(|tree| tree.root().is_some());
        if listed && !opened && !stale {
            return Task::none();
        }
        self.relist(&root)
    }

    /// Lists every folder of `root`'s tree listed so far again, or its root.
    fn relist(&mut self, root: &str) -> Task<Message> {
        let tree = self.fs.trees.entry(root.to_owned()).or_default();
        let mut folders = tree.listed_folders();
        if folders.is_empty() {
            folders.push(String::new());
        }
        let folders: Vec<String> = folders.iter().map(|folder| tree.load(folder)).collect();
        Task::batch(
            folders
                .into_iter()
                .map(|folder| self.list(root.to_owned(), folder)),
        )
    }

    /// Marks every tree out of date, as when the window regains focus.
    pub(super) fn files_stale(&mut self) {
        self.fs.stale.extend(self.fs.trees.keys().cloned());
    }

    /// Lists a folder of `root`'s tree, with which entries Git ignores.
    fn list(&mut self, root: String, folder: String) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        self.requests.latest(
            super::Read::Directory(root.clone(), folder.clone()),
            Task::perform(
                async move {
                    let entries = client
                        .list_dir(&root, &folder)
                        .await
                        .map_err(|e| e.to_string());
                    // Only folders on this computer can be asked about.
                    let ignored = match &entries {
                        Ok(entries) if Path::new(&root).is_dir() => {
                            let paths: Vec<String> =
                                entries.iter().map(|e| e.path.clone()).collect();
                            Repo::new(&root).ignored(&paths).await.unwrap_or_default()
                        }
                        _ => HashSet::new(),
                    };
                    FilesEvent::Listed {
                        root,
                        folder,
                        entries,
                        ignored,
                    }
                },
                Message::Files,
            ),
        )
    }

    /// Handles a [`FilesEvent`].
    #[expect(clippy::too_many_lines, reason = "one short arm per event")]
    pub(super) fn files_action(&mut self, event: FilesEvent) -> Task<Message> {
        match event {
            FilesEvent::Toggle(path) => {
                let root = self.folder();
                let tree = self.fs.trees.entry(root.clone()).or_default();
                if let Some(folder) = tree.toggle(&path) {
                    return self.list(root, folder);
                }
            }
            FilesEvent::Refresh => return self.relist(&self.folder()),
            FilesEvent::Listed {
                root,
                folder,
                entries,
                ignored,
            } => {
                if let Some(tree) = self.fs.trees.get_mut(&root) {
                    tree.listed(&folder, entries, &ignored);
                }
            }
            FilesEvent::Open(path) => return self.open_file(self.folder(), path),
            FilesEvent::Read {
                key,
                request,
                bytes,
            } => {
                if self.file(&key).is_some_and(|file| file.request == request) {
                    return self.read(&key, bytes);
                }
            }
            FilesEvent::Decoded {
                key,
                request,
                pixels,
            } => {
                if let Some(file) = self.file_mut(&key).filter(|file| file.request == request) {
                    file.body = pixels.map_or_else(
                        || Body::Failed("The picture can't be read.".to_owned()),
                        Body::Image,
                    );
                }
            }
            FilesEvent::Conflict(key) => {
                if let Some(file) = self.text_mut(&key) {
                    file.saving = false;
                    file.close_after_save = false;
                    file.error =
                        Some("The file changed on disk. Check it before saving again.".into());
                    return self.fetch_file(&key, false);
                }
            }
            FilesEvent::Show(key) => {
                let text = matches!(self.file(&key).map(|f| &f.body), Some(Body::Text(_)));
                self.fs.shown = Some(key);
                if text {
                    return Task::effect(Effect::Focus(crate::ids::EDITOR));
                }
            }
            FilesEvent::Editor(key, edit) => {
                let Some(text) = self.text_mut(&key) else {
                    return Task::none();
                };
                text.editor.edited(edit);
                text.dirty = Some(text.editor.as_str()) != text.saved.as_deref();
            }
            FilesEvent::Save(key) => return self.save(&key, false),
            FilesEvent::SaveAndClose(key) => return self.save(&key, true),
            FilesEvent::Saved { key, text, result } => return self.saved_file(&key, text, result),
            FilesEvent::Close(key) => {
                if self.file(&key).is_some() {
                    return self.leave(AfterClose::Close);
                }
            }
            FilesEvent::Discard(key) => {
                if !self.text_mut(&key).is_some_and(|t| t.saving) {
                    return self.finish_closing(&key);
                }
            }
            FilesEvent::KeepOpen(key) => {
                if let Some(file) = self.file_mut(&key) {
                    file.after = None;
                    if let Body::Text(text) = &mut file.body {
                        text.close_after_save = false;
                    }
                }
            }
            FilesEvent::Reload(key) => {
                if let Some(file) = self.text_mut(&key)
                    && let Some(Outside::Changed(text)) = file.outside.take()
                {
                    file.editor.refresh(&text);
                    file.saved = Some(text);
                    file.dirty = false;
                    file.error = None;
                    // Loading the disk version resolves the conflict without quitting.
                    if let Some(open) = self.file_mut(&key) {
                        open.after = None;
                    }
                }
            }
            FilesEvent::KeepMine(key) => self.keep_edits(&key),
        }
        Task::none()
    }

    /// Accept only the disk version the user was shown, not later changes.
    fn keep_edits(&mut self, key: &str) {
        if let Some(file) = self.text_mut(key)
            && let Some(outside) = file.outside.take()
        {
            file.saved = match outside {
                Outside::Changed(text) => Some(text),
                Outside::Removed => None,
            };
            file.dirty = Some(file.editor.as_str()) != file.saved.as_deref();
            file.error = None;
        }
    }

    /// Opens `path` in `folder` in the editor tab, in place of the file
    /// there; one with unsaved changes asks first.
    pub(super) fn open_file(&mut self, folder: String, path: String) -> Task<Message> {
        let key = Path::new(&folder)
            .join(&path)
            .to_string_lossy()
            .into_owned();
        if self.file(&key).is_some() {
            return self.files_action(FilesEvent::Show(key));
        }
        if !self.fs.open.is_empty() {
            return self.leave(AfterClose::Open(folder, path));
        }
        self.fs.shown = Some(key.clone());
        let video = files::is_video(&path);
        self.fs.open.push(OpenFile {
            key: key.clone(),
            folder,
            path,
            body: if video { Body::Video } else { Body::Loading },
            after: None,
            request: 0,
            watch: message_id(),
        });
        self.fetch_file(&key, true)
    }

    /// A new server has no watches and events may have been missed.
    pub(super) fn reconnect_files(&mut self) -> Task<Message> {
        let Some(key) = self.fs.open.first().map(|file| file.key.clone()) else {
            return Task::none();
        };
        self.fetch_file(&key, true)
    }

    /// Watch before reading so a change between the two can't be missed.
    fn fetch_file(&mut self, key: &str, watch: bool) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        self.fs.request += 1;
        let request = self.fs.request;
        let Some(file) = self.file_mut(key) else {
            return Task::none();
        };
        if matches!(file.body, Body::Video) {
            return Task::none();
        }
        file.request = request;
        let (folder, path, key) = (file.folder.clone(), file.path.clone(), file.key.clone());
        let editor = watch.then(|| file.watch.clone());
        Task::perform(
            async move {
                if let Some(id) = editor {
                    let _ = client.set_editor_watch(&folder, &path, &id, true).await;
                }
                let bytes = match client.read_file(&folder, &path, files::MAX_OPEN).await {
                    Ok(bytes) => Ok(Some(bytes)),
                    Err(e) if e.is_not_found() => Ok(None),
                    Err(e) => Err(e.to_string()),
                };
                FilesEvent::Read {
                    key,
                    request,
                    bytes,
                }
            },
            Message::Files,
        )
    }

    /// Refresh a clean tab, but never replace unsaved edits with a disk read.
    fn read(&mut self, key: &str, bytes: Result<Option<FileRead>, String>) -> Task<Message> {
        let Some(file) = self.file_mut(key) else {
            return Task::none();
        };
        if let Body::Text(text) = &mut file.body {
            if text.saving {
                return Task::none();
            }
            match bytes {
                Err(error) => text.error = Some(error),
                Ok(None) => text.outside = Some(Outside::Removed),
                Ok(Some(bytes)) => match files::classify(&file.path, bytes) {
                    Kind::Text(now) if Some(&now) == text.saved.as_ref() => text.outside = None,
                    Kind::Text(now) if !text.dirty || now == text.editor.as_str() => {
                        if now != text.editor.as_str() {
                            text.editor.refresh(&now);
                        }
                        text.saved = Some(now);
                        text.dirty = false;
                        text.outside = None;
                        text.error = None;
                    }
                    Kind::Text(now) => text.outside = Some(Outside::Changed(now)),
                    _ => {
                        text.outside = None;
                        text.error = Some("The file on disk is no longer editable text.".into());
                    }
                },
            }
            return Task::none();
        }
        file.body = match bytes {
            Err(error) => Body::Failed(error),
            Ok(None) => Body::Failed("The file no longer exists.".into()),
            Ok(Some(bytes)) => match files::classify(&file.path, bytes) {
                Kind::Text(text) => Body::Text(Box::new(TextFile {
                    editor: TextBox::from_start(&text),
                    syntax: files::syntax_of(&file.path),
                    saved: Some(text),
                    dirty: false,
                    saving: false,
                    close_after_save: false,
                    outside: None,
                    error: None,
                })),
                // Decoded off the window's thread; until then the tab shows
                // what it did, such as the picture from before a change.
                Kind::Image(bytes) => {
                    let (key, request) = (key.to_owned(), file.request);
                    return Task::perform(
                        super::pictures::decode(bytes.into(), None),
                        move |pixels| {
                            Message::Files(FilesEvent::Decoded {
                                key: key.clone(),
                                request,
                                pixels,
                            })
                        },
                    );
                }
                Kind::Svg(bytes) => Body::Svg(std::sync::Arc::new(bytes)),
                Kind::Binary => Body::Binary,
                Kind::TooLarge(size) => Body::TooLarge(size),
            },
        };
        Task::none()
    }

    /// Only finish a pending close when the saved text is still current.
    fn saved_file(&mut self, key: &str, text: String, result: Result<(), String>) -> Task<Message> {
        let Some(file) = self.file_mut(key) else {
            return Task::none();
        };
        let Body::Text(editor) = &mut file.body else {
            return Task::none();
        };
        editor.saving = false;
        let close = std::mem::take(&mut editor.close_after_save);
        if let Err(error) = result {
            editor.error = Some(error);
            return Task::none();
        }
        // A change reported during the write might not have been our own.
        let recheck = file.request != 0;
        editor.dirty = editor.editor.as_str() != text;
        editor.saved = Some(text);
        editor.outside = None;
        editor.error = None;
        if close && !editor.dirty {
            return self.finish_closing(key);
        }
        if recheck {
            return self.fetch_file(key, false);
        }
        Task::none()
    }

    /// Writes an open file's text.
    fn save(&mut self, key: &str, then_close: bool) -> Task<Message> {
        let client = self.client.clone();
        let Some(file) = self.file_mut(key) else {
            return Task::none();
        };
        let (folder, path) = (file.folder.clone(), file.path.clone());
        let Body::Text(text) = &mut file.body else {
            return Task::none();
        };
        let Some(client) = client else {
            text.error = Some("Not connected to the server.".to_owned());
            return Task::none();
        };
        if text.saving {
            text.close_after_save |= then_close;
            return Task::none();
        }
        if matches!(text.outside, Some(Outside::Changed(_))) {
            text.error = Some("Choose which version to keep first.".into());
            return Task::none();
        }
        if !text.dirty && text.outside.is_none() {
            return if then_close {
                self.finish_closing(key)
            } else {
                Task::none()
            };
        }
        // Invalidate earlier reads. A new request during this save triggers a recheck.
        file.request = 0;
        text.saving = true;
        text.error = None;
        text.close_after_save = then_close;
        let tab = file.watch.clone();
        let content = text.editor.text();
        let expected = if matches!(text.outside, Some(Outside::Removed)) {
            None
        } else {
            text.saved.clone()
        };
        let key = key.to_owned();
        let connection = self.requests.connection;
        Task::perform(
            async move {
                let result = client
                    .write_file_checked(
                        &folder,
                        &path,
                        content.clone().into_bytes(),
                        expected.as_deref(),
                    )
                    .await;
                let result = match result {
                    Ok(false) => return FilesEvent::Conflict(key),
                    Ok(true) => Ok(()),
                    Err(error) => Err(error.to_string()),
                };
                FilesEvent::Saved {
                    key,
                    text: content,
                    result,
                }
            },
            move |event| Message::FileWrite(connection, tab.clone(), event),
        )
    }

    /// Continue only if the user hasn't cancelled while the save was in flight.
    fn finish_closing(&mut self, key: &str) -> Task<Message> {
        match self.file_mut(key).and_then(|f| f.after.take()) {
            Some(after) => self.proceed(after),
            None => Task::none(),
        }
    }

    /// Closes a file's tab; the file beside it, or the session, takes its place.
    pub(super) fn close_file(&mut self, key: &str) -> Task<Message> {
        let Some(index) = self.fs.open.iter().position(|f| f.key == key) else {
            return Task::none();
        };
        let file = self.fs.open.remove(index);
        if self.fs.shown.as_deref() == Some(key) {
            let next = index.min(self.fs.open.len().saturating_sub(1));
            self.fs.shown = self.fs.open.get(next).map(|f| f.key.clone());
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        Task::future(async move {
            let _ = client
                .set_editor_watch(&file.folder, &file.path, &file.watch, false)
                .await;
        })
        .discard()
    }

    /// Follows changes on disk: lists affected folders again, and rereads
    /// open files that changed.
    pub(super) fn files_event(&mut self, kind: &EventKind) -> Task<Message> {
        // The server reports changes only to open files; a file an agent
        // adds or deletes shows when its tool ends.
        let touches = match kind {
            EventKind::ToolEnded { files, .. } => !files.is_empty(),
            EventKind::Done { .. }
            | EventKind::RevertCommitted { .. }
            | EventKind::RevertCleared { .. } => true,
            _ => false,
        };
        if touches
            && let Some(session) = kind.session_id().and_then(|id| self.workspace.session(id))
            && self.fs.trees.contains_key(&session.directory)
        {
            self.fs.stale.insert(session.directory.clone());
        }
        let EventKind::FileChanged {
            directory,
            file,
            change,
        } = kind
        else {
            return Task::none();
        };
        let absolute = if Path::new(file).is_absolute() {
            file.clone()
        } else {
            Path::new(directory)
                .join(file)
                .to_string_lossy()
                .into_owned()
        };
        let mut tasks = Vec::new();
        // The tree lists additions and removals; changed content doesn't move it.
        if *change != FileChange::Changed {
            for (root, tree) in &mut self.fs.trees {
                let Ok(relative) = Path::new(&absolute).strip_prefix(root) else {
                    continue;
                };
                let relative = relative.to_string_lossy().into_owned();
                for folder in tree.affected(&relative) {
                    let folder = tree.load(&folder);
                    tasks.push((root.clone(), folder));
                }
            }
        }
        let mut tasks: Vec<Task<Message>> =
            tasks.into_iter().map(|(r, f)| self.list(r, f)).collect();
        if self.file(&absolute).is_some() {
            tasks.push(self.fetch_file(&absolute, false));
        }
        Task::batch(tasks)
    }
}
