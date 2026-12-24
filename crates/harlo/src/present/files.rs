//! The Files panel's tree and the editor tab: the open file's text with its
//! line numbers and colours, its picture, or why it doesn't show.
//!
//! The text is coloured again only where it changes (`code`), and not at all
//! past a size where opening it would take too long.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;
use std::sync::Arc;

use harlo_core::files::{Listing, MAX_OPEN};
use harlo_core::theme::Tokens;
use harlo_video::Options;
use slint::{Image, VecModel};

use super::code::Code;
use super::videos::Videos;
use super::{sync, timeline};
use crate::app::{App, FileBody, OpenFile, Outside, Panel, Pixels};
use crate::file_icons::{self, Flavor};
use crate::ui::{EditorCard, FileRow, State};

/// The Files panel's tree and what the editor last showed.
pub struct Files {
    rows: Rc<VecModel<FileRow>>,
    /// The file and text revision the field last loaded.
    loaded: Option<(String, u64)>,
    /// Counts the times the field was given new text.
    revision: i32,
    /// The text last coloured, and the theme's tokens it was coloured
    /// with, so unchanged text isn't looked through again.
    coloured: (String, Option<Tokens>),
    /// The text in its colours.
    code: Code,
    /// The picture that shows.
    picture: Option<Shown>,
}

impl std::fmt::Debug for Files {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Files")
            .field("loaded", &self.loaded)
            .finish_non_exhaustive()
    }
}

impl Files {
    /// Gives the window the tree's list.
    pub fn new(state: &State<'_>) -> Self {
        let rows = Rc::new(VecModel::default());
        state.set_file_rows(Rc::clone(&rows).into());
        Self {
            rows,
            loaded: None,
            revision: 0,
            coloured: (String::new(), None),
            code: Code::new(state),
            picture: None,
        }
    }

    /// Fills the Files panel, when it's on screen.
    pub fn tree(&self, app: &App, state: &State<'_>) {
        if !app.panel_shown(Panel::Files) {
            return;
        }
        let (folder, tree) = app.file_tree();
        let name = folder
            .rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or("/");
        state.set_files_folder(name.into());
        let words = match tree.and_then(|tree| tree.root()) {
            None | Some(Listing::Loading) => "Listing the folder…".to_owned(),
            Some(Listing::Failed(error)) => format!("Couldn't list it: {error}"),
            Some(Listing::Loaded(nodes)) if nodes.is_empty() => "This folder is empty.".to_owned(),
            Some(Listing::Loaded(_)) => String::new(),
        };
        state.set_files_note(words.into());
        let shown = app.fs.open.first().map(|f| f.key.as_str());
        let flavor = Flavor::of(&app.tokens);
        let rows = tree
            .map(harlo_core::files::Tree::rows)
            .unwrap_or_default()
            .into_iter()
            .map(|line| {
                let node = line.node;
                let key = std::path::Path::new(&folder).join(&node.path);
                let icon = if node.directory {
                    file_icons::folder(&node.name, line.open)
                } else {
                    file_icons::file(&node.path)
                };
                FileRow {
                    selected: shown == key.to_str(),
                    name: node.name.as_str().into(),
                    depth: i32::try_from(line.depth).unwrap_or(i32::MAX),
                    directory: node.directory,
                    open: line.open,
                    loading: line.loading,
                    ignored: node.ignored,
                    icon: icon.image(flavor),
                    path: node.path.into(),
                }
            })
            .collect();
        sync(&self.rows, rows);
    }

    /// Fills the editor tab, when it shows a file.
    ///
    /// `timeline` lends its code colourer; a video plays in `videos`.
    pub fn editor(
        &mut self,
        app: &App,
        state: &State<'_>,
        timeline: &mut timeline::Rows,
        videos: &Videos,
    ) {
        let Some(file) = app.fs.open.first() else {
            self.loaded = None;
            self.picture = None;
            return;
        };
        let mut card = card(file);
        if matches!(file.body, FileBody::Video) {
            let key = format!("file\0{}", file.key);
            card.video = videos.place(&key, app.file_video(file), Options::default());
        }
        state.set_editor_card(card);
        match &file.body {
            FileBody::Text(text) => {
                let now = (file.key.clone(), text.editor.revision());
                if self.loaded.as_ref() != Some(&now) {
                    self.loaded = Some(now);
                    self.revision = self.revision.wrapping_add(1);
                    state.set_editor_text(text.editor.as_str().into());
                    state.set_editor_cursor(offset(text.editor.offset()));
                    state.set_editor_anchor(offset(text.editor.anchor()));
                    state.set_editor_revision(self.revision);
                } else if state.get_editor_text().as_str() != text.editor.as_str() {
                    // Typed text stays in the field without a reload, but a
                    // field made afresh starts from these.
                    state.set_editor_text(text.editor.as_str().into());
                    state.set_editor_cursor(offset(text.editor.offset()));
                    state.set_editor_anchor(offset(text.editor.anchor()));
                }
                let source = text.editor.as_str();
                if source != self.coloured.0 || self.coloured.1.as_ref() != Some(&app.tokens) {
                    source.clone_into(&mut self.coloured.0);
                    self.coloured.1 = Some(app.tokens);
                    let highlighter = timeline.highlighter(&app.tokens);
                    self.code.show(source, &file.path, highlighter);
                }
                self.picture = None;
            }
            FileBody::Image(pixels) => {
                let now = Shown::Pixels(Arc::clone(pixels));
                if !self.picture.as_ref().is_some_and(|shown| shown.is(&now)) {
                    state.set_editor_picture(super::pictures::image(pixels));
                    self.picture = Some(now);
                }
            }
            FileBody::Svg(bytes) => {
                let now = Shown::Svg(Arc::clone(bytes));
                if !self.picture.as_ref().is_some_and(|shown| shown.is(&now)) {
                    let image = Image::load_from_svg_data(bytes).unwrap_or_default();
                    state.set_editor_picture(image);
                    self.picture = Some(now);
                }
            }
            _ => self.picture = None,
        }
    }
}

/// The picture the editor shows, held so that another one, from the same
/// file too, is told from it.
enum Shown {
    Pixels(Arc<Pixels>),
    Svg(Arc<Vec<u8>>),
}

impl Shown {
    /// Whether both are the very same picture.
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pixels(one), Self::Pixels(two)) => Arc::ptr_eq(one, two),
            (Self::Svg(one), Self::Svg(two)) => Arc::ptr_eq(one, two),
            (Self::Pixels(_), Self::Svg(_)) | (Self::Svg(_), Self::Pixels(_)) => false,
        }
    }
}

/// What the editor says about `file`, and what it shows.
fn card(file: &OpenFile) -> EditorCard {
    let mut card = EditorCard {
        path: file.path.as_str().into(),
        ..EditorCard::default()
    };
    match &file.body {
        FileBody::Loading => card.note = "Opening…".into(),
        FileBody::Text(text) => {
            card.body = 1;
            card.text = true;
            card.can_save =
                text.dirty && !text.saving && !matches!(text.outside, Some(Outside::Changed(_)));
            if let Some(error) = &text.error {
                card.status = format!("Couldn't save: {error}").into();
                card.failed = true;
            } else if text.saving {
                card.status = "Saving…".into();
            } else if text.dirty {
                card.status = "Unsaved changes".into();
            }
            card.outside = match text.outside {
                Some(Outside::Changed(_)) => 1,
                Some(Outside::Removed) => 2,
                None => 0,
            };
            if let Some(question) = file.question() {
                card.closing = question.into();
            }
        }
        FileBody::Image(_) | FileBody::Svg(_) => card.body = 2,
        FileBody::Video => card.body = 3,
        FileBody::Binary => card.note = "This file isn't text, so it can't be edited here.".into(),
        FileBody::TooLarge(bytes) => {
            let size = bytes.map_or_else(
                || format!("more than {}", megabytes(MAX_OPEN as u64)),
                megabytes,
            );
            card.note = format!("This file is {size}, too large to open here.").into();
        }
        FileBody::Failed(error) => card.note = format!("Couldn't open it: {error}").into(),
    }
    card
}

/// A size in megabytes, such as "12.5 MB".
fn megabytes(bytes: u64) -> String {
    /// Bytes in a megabyte.
    const MB: u64 = 1024 * 1024;
    let tenths = bytes / (MB / 10);
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// A byte offset as the UI's `int`.
fn offset(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}
