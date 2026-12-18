//! Shows the app's state in the window: fills the UI's `State` global and
//! its models from [`App`].
//!
//! It runs after every batch of updates. Lists keep one model each for the
//! window's lifetime and change only the rows that differ, so the window
//! rebuilds as little as it can; setting a property to the value it has
//! already costs nothing.

// Rust guideline compliant 2026-10-09

pub mod browser;
mod changes;
mod code;
mod files;
mod marks;
mod meter;
mod notes;
mod panels;
mod pictures;
mod reading;
mod session;
mod sheets;
mod terminal;
mod timeline;
mod videos;
mod views;
mod waiting;

pub use videos::Videos;

use std::rc::Rc;

use harlo_core::approvals::Shield;
use harlo_core::composer::Choice;
use harlo_core::server::Location;
use harlo_core::sessions::{
    SessionSummary, VISIBLE_SESSIONS, compact_age, ending, folder_name, visible,
};
use harlo_core::theme::{Rgba, Tokens};
use lucide_icons::Icon;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::app::{App, Asking, Document, FileBody, Listening, Panel, Status};
use crate::file_icons::{self, Flavor};
use crate::model::{self, Picker, READ_ONLY, Variant};
use crate::theme::color;
use crate::ui::{
    AppWindow, AttachedChip, Chip, Content, DialogView, InboxRow, LocationRow, MenuItem, Question,
    RowKind, SidebarRow, State, Tab, UpdateCard,
};

/// What the agent does says how long it has gone on from here.
const TOLD_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

/// The models the window's lists show, kept for the window's lifetime.
pub struct Presenter {
    sidebar: Rc<VecModel<SidebarRow>>,
    locations: Rc<VecModel<LocationRow>>,
    /// The center's tabs.
    documents: Rc<VecModel<Tab>>,
    /// The terminals' tabs.
    terminals: Rc<VecModel<Tab>>,
    chips: Rc<VecModel<Chip>>,
    /// The message's attachments, and the names shown last, so only new
    /// ones fade in; `None` before the first showing.
    attached: Rc<VecModel<AttachedChip>>,
    /// The attachments' names and the thumbnails' fresh start they were
    /// shown in.
    attached_names: Option<(Vec<String>, u64, Flavor)>,
    /// The thumbnails' list, shared with the timeline's rows.
    slots: Rc<std::cell::RefCell<pictures::Slots>>,
    /// The session's pictures and the viewer.
    pictures: pictures::Pictures,
    menu: Rc<VecModel<MenuItem>>,
    /// The `/` or `@` menu's rows.
    composer_menu: Rc<VecModel<MenuItem>>,
    panels: Rc<VecModel<bool>>,
    /// The open session's timeline.
    timeline: timeline::Rows,
    inbox: Rc<VecModel<InboxRow>>,
    questions: Rc<VecModel<Question>>,
    /// The tool panels' lists.
    bodies: panels::Lists,
    changes: changes::Lists,
    files: files::Files,
    notes: notes::Notes,
    meter: meter::Meter,
    terminal: terminal::Terminal,
    sheets: sheets::Sheets,
    views: views::Views,
    /// The videos views and the editor tab play.
    videos: Videos,
    browser: browser::BrowserPanel,
    /// Project icons, decoded once.
    marks: Rc<marks::Marks>,
    /// The theme's tokens the window was last coloured with.
    applied: Option<Tokens>,
    /// The preferences the window's motion, sizes and glass were last set
    /// from.
    looked: Option<harlo_core::layout::Preferences>,
}

impl std::fmt::Debug for Presenter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Presenter")
            .field("documents", &self.documents.row_count())
            .field("sidebar", &self.sidebar.row_count())
            .finish_non_exhaustive()
    }
}

impl Presenter {
    /// Gives `window` the models it shows.
    #[must_use]
    pub fn new(window: &AppWindow) -> Self {
        let state = window.global::<State>();
        let marks = Rc::new(marks::Marks::default());
        let timeline = timeline::Rows::new();
        let presenter = Self {
            sidebar: Rc::new(VecModel::default()),
            locations: Rc::new(VecModel::default()),
            documents: Rc::new(VecModel::default()),
            terminals: Rc::new(VecModel::default()),
            chips: Rc::new(VecModel::default()),
            attached: Rc::new(VecModel::default()),
            attached_names: None,
            slots: timeline.slots(),
            pictures: pictures::Pictures::default(),
            menu: Rc::new(VecModel::default()),
            composer_menu: Rc::new(VecModel::default()),
            panels: Rc::new(VecModel::from(vec![false; Panel::ALL.len()])),
            timeline,
            inbox: Rc::new(VecModel::default()),
            questions: Rc::new(VecModel::default()),
            bodies: panels::Lists::new(&state),
            changes: changes::Lists::new(&state),
            files: files::Files::new(&state),
            notes: notes::Notes::default(),
            meter: meter::Meter::new(&state),
            terminal: terminal::Terminal::new(&state),
            sheets: sheets::Sheets::new(&state, Rc::clone(&marks)),
            views: views::Views::new(&state),
            videos: Videos::new(&state),
            browser: browser::BrowserPanel::new(&state),
            marks,
            applied: None,
            looked: None,
        };
        state.set_sidebar_rows(ModelRc::from(Rc::clone(&presenter.sidebar)));
        state.set_locations(ModelRc::from(Rc::clone(&presenter.locations)));
        state.set_documents(ModelRc::from(Rc::clone(&presenter.documents)));
        state.set_terminals(ModelRc::from(Rc::clone(&presenter.terminals)));
        state.set_chips(ModelRc::from(Rc::clone(&presenter.chips)));
        state.set_attached(ModelRc::from(Rc::clone(&presenter.attached)));
        state.set_menu_items(ModelRc::from(Rc::clone(&presenter.menu)));
        state.set_composer_menu(ModelRc::from(Rc::clone(&presenter.composer_menu)));
        state.set_panels_shown(ModelRc::from(Rc::clone(&presenter.panels)));
        state.set_timeline(presenter.timeline.model());
        reading::connect(window);
        state.set_prompt_marks(presenter.timeline.marks());
        state.set_inbox(ModelRc::from(Rc::clone(&presenter.inbox)));
        state.set_questions(ModelRc::from(Rc::clone(&presenter.questions)));
        state.set_thumbs(presenter.slots.borrow().model());
        presenter.pictures.bind(&state);
        presenter
    }

    /// The videos on screen, for the window's controls.
    #[must_use]
    pub fn videos(&self) -> Videos {
        self.videos.clone()
    }

    /// Shows `app` in `window`.
    pub fn present(&mut self, app: &App, window: &AppWindow) {
        let state = window.global::<State>();
        let t = &app.tokens;
        if self.applied.as_ref() != Some(t) {
            crate::theme::apply(window, t, &app.theme().id);
            self.applied = Some(*t);
        }
        if self.looked.as_ref() != Some(&app.preferences) {
            crate::theme::apply_look(window, &app.preferences);
            self.looked = Some(app.preferences.clone());
        }
        sync(
            &self.panels,
            Panel::ALL.iter().map(|&p| app.panel_shown(p)).collect(),
        );
        // Changes counts the files the open session changed.
        state.set_changes_count(offset(app.changes.tally.files));
        // Todos counts what's left on the open session's list.
        state.set_todos_open(offset(
            (app.active.as_deref())
                .and_then(|id| app.todos(id))
                .map_or(0, |todos| {
                    todos.iter().filter(|t| !t.status.is_settled()).count()
                }),
        ));
        // So does Side questions, for those still being answered.
        state.set_asides_waiting(offset(app.asides_waiting()));
        self.browser.show(app, &state);
        Self::sides(app, &state);
        self.sidebar(app, &state);
        self.center(app, &state);
        Self::composer(app, &state, t);
        self.composer_menu(app, &state);
        self.meter.show(app, &state, t);
        self.pickers(app, &state, t);
        let reading = window.global::<crate::ui::Reading>();
        self.timeline.set_reading(reading.get_enabled());
        self.session(app, &state);
        if reading.get_enabled() {
            reading.invoke_validate();
        }
        // After the timeline, which may start the thumbnails' list afresh.
        self.attachments(app);
        let mut slots = self.slots.borrow_mut();
        self.pictures.show(app, &state, &mut slots);
        self.videos.begin();
        self.views.show(app, &state, &mut slots, &self.videos);
        slots.fill(&app.pictures.thumbs);
        drop(slots);
        self.bodies.show(app, &state);
        self.changes.show(app, &state);
        self.files.tree(app, &state);
        self.files
            .editor(app, &state, &mut self.timeline, &self.videos);
        // Videos no longer drawn stop.
        self.videos.finish();
        self.notes.show(app, &state);
        self.terminal.show(app, &state);
        self.sheets.show(app, &state);
    }

    /// The open session: its header, timeline, inbox and waiting cards.
    fn session(&mut self, app: &App, state: &State<'_>) {
        waiting::show(app, state, &self.questions);
        let id = app
            .active
            .as_deref()
            .filter(|id| app.timeline(id).is_some());
        let Some(id) = id else {
            self.timeline.show(&app.tokens, None);
            sync(&self.inbox, Vec::new());
            state.set_session_id(SharedString::new());
            return;
        };
        let crew = app.crew(id);
        if let Some(timeline) = app.timeline(id) {
            let activity = app.activity(id);
            self.timeline.show(
                &app.tokens,
                Some(timeline::Session {
                    id,
                    timeline,
                    crew: &crew,
                    activity: activity.as_ref(),
                }),
            );
            let spent = (timeline.doing_for())
                .filter(|spent| *spent >= TOLD_AFTER)
                .and_then(timeline::work::spent);
            state.set_live_time(spent.unwrap_or_default().into());
            state.set_timeline_more(timeline.has_earlier());
            let unread = self.timeline.unread_rows();
            state.set_timeline_unread(i32::try_from(unread).unwrap_or(i32::MAX));
            if let Some(rows) = self.timeline.take_came_above() {
                state.set_timeline_above(i32::try_from(rows).unwrap_or(i32::MAX));
                state.set_timeline_above_serial(state.get_timeline_above_serial().wrapping_add(1));
            }
        }
        session::header(app, id, state);
        sync(&self.inbox, session::inbox(app, id));
    }

    /// The sidebar, its location button and the location picker.
    fn sidebar(&self, app: &App, state: &State<'_>) {
        let t = &app.tokens;
        state.set_location_label(app.location.label().into());
        state.set_location_glyph(glyph(location_icon(&app.location)));
        state.set_status_color(color(status_color(t, &app.status)));
        state.set_status_text(model::status_text(&app.status).into());
        state.set_status_short(model::status_short(&app.status).into());
        state.set_place(session::place(app).into());
        state.set_picking_location(app.picking_location && app.shown().sidebar.is_some());
        sync(
            &self.locations,
            app.locations
                .iter()
                .map(|location| LocationRow {
                    label: location.label().into(),
                    detail: location_detail(location).into(),
                    glyph: glyph(location_icon(location)),
                    current: *location == app.location,
                })
                .collect(),
        );
        let notice = if app.projects.is_empty() {
            empty_text(&app.status, &app.location)
        } else {
            String::new()
        };
        state.set_sidebar_notice(notice.into());
        state.set_update_card(update_card(app));
        state.set_dialog(dialog_view(app));
        let rows = sidebar_rows(app, &self.marks);
        // Where the keyboard starts in the list: the open session's row.
        let selected = rows.iter().position(|row| row.selected).unwrap_or(0);
        state.set_sidebar_selected(i32::try_from(selected).unwrap_or(0));
        state.set_sidebar_drop(
            drop_row(app, &rows).map_or(-1, |row| i32::try_from(row).unwrap_or(-1)),
        );
        sync(&self.sidebar, rows);
    }

    /// The sidebar and the right panel: whether they're shown, and how big.
    fn sides(app: &App, state: &State<'_>) {
        let shown = app.shown();
        state.set_sidebar_shown(shown.sidebar.is_some());
        if let Some(width) = shown.sidebar {
            state.set_sidebar_width(width);
        }
        let panel = app.maximized.or_else(|| app.shown_panel());
        state.set_panel(panel.map_or(-1, panel_number));
        state.set_maximized(app.maximized.is_some());
        if let Some(width) = shown.panel {
            state.set_panel_width(width);
        }
        if let Some(panel) = panel {
            state.set_panel_title(app.panel_title(panel).into());
            state.set_panel_refresh(can_refresh(app, panel));
        }
    }

    /// The center's tabs and what it shows, and the terminals under it.
    fn center(&self, app: &App, state: &State<'_>) {
        let current = app.current_document();
        sync(
            &self.documents,
            app.documents()
                .iter()
                .enumerate()
                .map(|(index, document)| tab(app, document, index, *document == current))
                .collect(),
        );
        let (content, quiet) = content(app, &current);
        state.set_content(content);
        state.set_quiet(quiet.into());
        state.set_terminals_shown(app.terminals_shown());
        state.set_terminal_height(app.terminal_height());
        let active = app.terminals.active().map(|s| s.id);
        sync(
            &self.terminals,
            app.terminals
                .shells()
                .iter()
                .map(|shell| Tab {
                    key: i32::try_from(shell.id).unwrap_or(i32::MAX),
                    title: shell.title.as_str().into(),
                    glyph: glyph(Icon::SquareTerminal),
                    active: active == Some(shell.id),
                    closable: true,
                    tooltip: shell.folder.as_str().into(),
                    ..Tab::default()
                })
                .collect(),
        );
    }

    /// The message's attachments, rebuilt when they change; the ones not
    /// shown before fade in.
    fn attachments(&mut self, app: &App) {
        let points = || {
            let numbered = app.draft.points.iter().enumerate();
            numbered.map(|(at, point)| (format!("{} · {}", at + 1, point.label()), point))
        };
        // A point's picture comes a moment after it.
        let names: Vec<String> = (app.draft.attached.iter().map(|a| a.name.clone()))
            .chain(points().map(|(label, point)| {
                let picture = point.picture.as_ref().map_or(0, |picture| picture.key);
                format!("{label}\0{picture:x}")
            }))
            .collect();
        let mut slots = self.slots.borrow_mut();
        let flavor = Flavor::of(&app.tokens);
        let shown = (names, slots.generation(), flavor);
        if self.attached_names.as_ref() == Some(&shown) {
            return;
        }
        let before = self.attached_names.take().map(|(names, ..)| names);
        let none = crate::ui::Thumb {
            slot: -1,
            ..crate::ui::Thumb::default()
        };
        let mut chips: Vec<AttachedChip> = app
            .draft
            .attached
            .iter()
            .map(|a| AttachedChip {
                label: a.name.as_str().into(),
                glyph: glyph(if a.attachment.uri.starts_with("data:image/") {
                    Icon::Image
                } else {
                    Icon::Paperclip
                }),
                icon: file_icons::file(&a.name).image(flavor),
                fresh: before
                    .as_ref()
                    .is_some_and(|shown| !shown.contains(&a.name)),
                thumb: a.picture.as_ref().map_or_else(
                    || none.clone(),
                    |p| slots.thumb(p, true, crate::app::Preview::Draft),
                ),
            })
            .collect();
        chips.extend(points().map(|(label, point)| AttachedChip {
            label: label.into(),
            glyph: glyph(Icon::MousePointerClick),
            thumb: point.picture.as_ref().map_or_else(
                || none.clone(),
                |p| slots.thumb(p, true, crate::app::Preview::Draft),
            ),
            ..AttachedChip::default()
        }));
        self.attached.set_vec(chips);
        self.attached_names = Some(shown);
    }

    /// The composer's text, when the app changed it, and its feedback.
    fn composer(app: &App, state: &State<'_>, t: &Tokens) {
        let revision = i32::try_from(app.composer.revision()).unwrap_or(i32::MAX);
        if state.get_composer_revision() != revision {
            state.set_composer_text(app.composer.as_str().into());
            state.set_composer_cursor(offset(app.composer.offset()));
            state.set_composer_anchor(offset(app.composer.anchor()));
            state.set_composer_revision(revision);
        } else if state.get_composer_text().as_str() != app.composer.as_str() {
            // Typed text stays in the field without a reload, but a field
            // made afresh starts from these.
            state.set_composer_text(app.composer.as_str().into());
            state.set_composer_cursor(offset(app.composer.offset()));
            state.set_composer_anchor(offset(app.composer.anchor()));
        }
        let feedback = app.feedback();
        state.set_sending(feedback.sending);
        state.set_pasting(feedback.pasting);
        state.set_can_send(!app.composer.as_str().trim().is_empty() || app.draft.brings());
        state.set_send_error(app.send_error.clone().unwrap_or_default().into());
        if let Some(failure) = app.failure() {
            state.set_failed_id(failure.id.into());
            state.set_failed_preview(failure.preview.into());
            state.set_failed_reason(failure.reason.into());
            state.set_failed_count(i32::try_from(failure.count).unwrap_or(i32::MAX));
        } else if state.get_failed_count() != 0 {
            state.set_failed_count(0);
            state.set_failed_id(SharedString::default());
            state.set_failed_preview(SharedString::default());
            state.set_failed_reason(SharedString::default());
        }
        let (voice, note) = voice_state(app);
        state.set_voice(voice);
        state.set_voice_note(note.into());
        state.set_starting(app.starting());
        state.set_home_hint(
            if app.starting() {
                "Starting the session…"
            } else {
                "Enter to start · Shift+Enter for a new line"
            }
            .into(),
        );
        // The agent's own rules are the default and go unnamed; any other
        // mode says itself beside the shield.
        let (shield, shield_color, shield_label) = match app.current_shield() {
            Shield::Agent => (Icon::ShieldUser, t.icon_base, ""),
            Shield::Careful => (
                Icon::ShieldCheck,
                t.text_interactive_base,
                "Ask before edits",
            ),
            Shield::Trusted | Shield::Unattended => (
                Icon::ShieldOff,
                t.icon_warning_base,
                app.current_shield().label(),
            ),
            Shield::Custom => (Icon::ShieldEllipsis, t.icon_base, "Custom rules"),
        };
        state.set_shield_glyph(glyph(shield));
        state.set_shield_color(color(shield_color));
        state.set_shield_label(shield_label.into());
        state.set_context_strip(panels::context_strip(app));
        // Pausing means something only once a phone can be told.
        state.set_phone_paired(app.preferences.phone && !app.phone.devices.is_empty());
        state.set_phone_paused(app.preferences.phone_paused);
        let broad = matches!(app.current_shield(), Shield::Trusted | Shield::Unattended);
        state.set_session_shield(if app.active.is_some() && broad {
            shield_label.into()
        } else {
            "".into()
        });
    }

    /// The `/` or `@` menu over the composer, while one is open.
    fn composer_menu(&self, app: &App, state: &State<'_>) {
        let Some(menu) = &app.menu else {
            sync(&self.composer_menu, Vec::new());
            return;
        };
        let flavor = Flavor::of(&app.tokens);
        sync(
            &self.composer_menu,
            menu.items
                .iter()
                .map(|item| {
                    let runner = item.runner.as_ref();
                    let dot = runner
                        .and_then(|r| r.color.as_deref())
                        .and_then(Rgba::parse);
                    let detail = match runner {
                        Some(r) if r.subagent && item.detail.is_empty() => "subagent".to_owned(),
                        Some(r) if r.subagent => format!("{} · subagent", item.detail),
                        _ => item.detail.clone(),
                    };
                    // Files say so on the right; the rest say what they do
                    // in a column after their names.
                    let (icon, file) = match &item.choice {
                        Choice::File { .. } => (None, true),
                        Choice::Agent(_) => (Some(Icon::Bot), false),
                        Choice::Resource { .. } => (Some(Icon::Globe), false),
                        _ => (None, false),
                    };
                    // A file or a folder shows the icon the Files panel gives it.
                    let own = match &item.choice {
                        Choice::File {
                            path,
                            directory: true,
                        } => {
                            let name = path.trim_end_matches('/').rsplit('/').next();
                            file_icons::folder(name.unwrap_or_default(), false).image(flavor)
                        }
                        Choice::File { path, .. } => file_icons::file(path).image(flavor),
                        _ => slint::Image::default(),
                    };
                    let (description, detail) = if file {
                        (String::new(), detail)
                    } else {
                        (detail, String::new())
                    };
                    MenuItem {
                        label: item.label.as_str().into(),
                        glyph: icon.map(glyph).unwrap_or_default(),
                        icon: own,
                        description: description.into(),
                        detail: detail.into(),
                        dot: dot.map(color).unwrap_or_default(),
                        has_dot: dot.is_some(),
                        selected: false,
                        ..MenuItem::default()
                    }
                })
                .collect(),
        );
        state.set_composer_menu_highlight(offset(menu.selected));
    }

    /// The picker chips, and the open picker's menu.
    fn pickers(&self, app: &App, state: &State<'_>, t: &Tokens) {
        let folder = app
            .folder_choices()
            .into_iter()
            .find(|f| f.directory == app.new_folder)
            .map(|f| f.label)
            .unwrap_or_default();
        state.set_folder_chip(Chip {
            picker: Picker::Folder.index(),
            glyph: glyph(if app.new_folder.is_some() {
                Icon::Folder
            } else {
                Icon::House
            }),
            glyph_color: color(t.text_interactive_base),
            label: folder.into(),
            note: SharedString::new(),
            rank: 0,
            ..Chip::default()
        });
        sync(&self.chips, chips(app, t));
        let Some(picker) = app.picker else {
            state.set_picker(-1);
            return;
        };
        state.set_picker(picker.index());
        // The finder's rows show which letters of a name were typed.
        let rows: Vec<(model::Item, Vec<usize>)> = if picker == Picker::Finder {
            crate::app::finder_rows(app)
                .into_iter()
                .map(|row| (row.item, row.marked))
                .collect()
        } else {
            model::items(app, picker)
                .into_iter()
                .map(|item| (item, Vec::new()))
                .collect()
        };
        sync(
            &self.menu,
            rows.into_iter()
                .map(|(item, marked)| MenuItem {
                    marks: marked_label(&item.label, &marked, t),
                    marked: !marked.is_empty(),
                    label: item.label.into(),
                    glyph: item.glyph.map(glyph).unwrap_or_default(),
                    icon: slint::Image::default(),
                    description: SharedString::new(),
                    detail: item.detail.unwrap_or_default().into(),
                    below: item.below.unwrap_or_default().into(),
                    dot: item.dot.map(color).unwrap_or_default(),
                    has_dot: item.dot.is_some(),
                    selected: item.selected,
                })
                .collect(),
        );
        state.set_menu_highlight(offset(app.picker_index));
        state.set_menu_filter(app.picker_filter.as_str().into());
        state.set_menu_note(menu_note(app, picker).into());
    }
}

/// The context bar's menu's note: what the choice changes, or why it
/// can't be made.
fn window_note(app: &App) -> String {
    use crate::app::Load;
    let model = app
        .current_model_choice()
        .map_or_else(|| "this model".to_owned(), |m| m.name);
    match &app.windows.kept {
        Load::Failed(_) => "This server can't keep windows. Update it to choose one.".to_owned(),
        Load::Idle | Load::Loading => "Loading…".to_owned(),
        Load::Loaded(_) => match &app.windows.error {
            Some(why) => format!("Not kept: {why}"),
            None => format!(
                "Summarize {model}'s sessions as their context nears this size. \
                 Kept on the server, for every session and app on it."
            ),
        },
    }
}

/// The note under `picker`'s open menu, saying what its choices change;
/// empty for a menu whose rows say it themselves.
fn menu_note(app: &App, picker: Picker) -> String {
    match picker {
        Picker::Agent => app
            .agent_choices()
            .into_iter()
            .nth(app.picker_index)
            .and_then(|agent| agent.description)
            .unwrap_or_default(),
        Picker::DefaultModel => {
            "Sets the server's default, for new sessions in every project.".to_owned()
        }
        Picker::ProjectModel => {
            "For new sessions in this project, from Harlo on this computer.".to_owned()
        }
        Picker::CommitModel => {
            "Writes commit messages in the Changes panel, from Harlo on this computer.".to_owned()
        }
        Picker::Provider => "Signing in stores the credential on Harlo's server.".to_owned(),
        Picker::ScheduleSession => {
            "Each run sends the prompt to this session, as if typed there.".to_owned()
        }
        Picker::Variant => "How much reasoning the model uses before it answers.".to_owned(),
        Picker::ProjectLook => "Kept on the server, so every app shows it.".to_owned(),
        Picker::Context => window_note(app),
        Picker::SessionMenu => "These change the session on the server.".to_owned(),
        Picker::Finder if app.picker_filter.trim().is_empty() => {
            "Type a few letters of a name. Start with > to leave sessions out.".to_owned()
        }
        Picker::InterfaceFont | Picker::CodeFont if app.system_fonts.is_none() => {
            "Looking for this computer's fonts…".to_owned()
        }
        Picker::Microphone => "The system's default is the one its sound settings pick.".to_owned(),
        // Each mode says what it means on its own row.
        Picker::InterfaceFont
        | Picker::CodeFont
        | Picker::Finder
        | Picker::ProjectMenu
        | Picker::SessionRowMenu
        | Picker::Page
        | Picker::Shield
        | Picker::Folder
        | Picker::Model
        | Picker::ScheduleFolder
        | Picker::ScheduleAgent
        | Picker::ScheduleModel
        | Picker::VoiceLanguage
        | Picker::Tabs
        | Picker::Sound(_) => String::new(),
    }
}

/// The card about a new Harlo, for the window's corner.
fn update_card(app: &App) -> UpdateCard {
    use crate::app::UpdateStep as Step;
    let Some(card) = app.update_card() else {
        return UpdateCard {
            progress: NO_BAR,
            button: -1,
            ..UpdateCard::default()
        };
    };
    let (button, progress) = match card.step {
        Step::Found => (0, NO_BAR),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a fraction from 0 to 1 fits a float"
        )]
        Step::Downloading(fraction) => (-1, fraction as f32),
        Step::Installing => (-1, -1.0),
        Step::Installed => (1, NO_BAR),
        Step::Failed => (2, NO_BAR),
    };
    UpdateCard {
        shown: true,
        title: card.title.into(),
        detail: card.detail.into(),
        button,
        progress,
    }
}

/// The update card's progress when it has no bar.
const NO_BAR: f32 = -2.0;

/// `label` as styled text with the characters at the places `marked` in
/// the accent colour; empty when none are marked.
fn marked_label(label: &str, marked: &[usize], t: &Tokens) -> slint::StyledText {
    if marked.is_empty() {
        return slint::StyledText::default();
    }
    let markup = crate::markdown::marked(t, label, marked, t.text_interactive_selected);
    slint::StyledText::from_markdown(&markup)
        .unwrap_or_else(|_| slint::StyledText::from_plain_text(label))
}

/// Makes `model` hold `rows`, changing only the rows that differ.
pub fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    let old = model.row_count();
    for (index, row) in rows.iter().enumerate().take(old) {
        if model.row_data(index).as_ref() != Some(row) {
            model.set_row_data(index, row.clone());
        }
    }
    if rows.len() > old {
        model.extend(rows.into_iter().skip(old));
    } else {
        for index in (rows.len()..old).rev() {
            model.remove(index);
        }
    }
}

/// A Lucide icon's glyph, for the UI's icon font.
fn glyph(icon: Icon) -> SharedString {
    let mut text = SharedString::new();
    text.push_str(icon.unicode().encode_utf8(&mut [0; 4]));
    text
}

/// A byte offset or index as the UI's `int`.
fn offset(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}

/// The colour of the connection dot.
fn status_color(t: &Tokens, status: &Status) -> Rgba {
    match status {
        Status::Connected { .. } => t.icon_success_base,
        Status::Connecting { .. } => t.icon_warning_base,
        Status::Lost { .. } => t.icon_critical_base,
    }
}

/// The icon for a location: this computer, or another server.
fn location_icon(location: &Location) -> Icon {
    match location {
        Location::Local => Icon::Monitor,
        Location::Server { .. } => Icon::Server,
        Location::Ssh { .. } => Icon::MonitorCloud,
    }
}

/// What a location is, under its name.
fn location_detail(location: &Location) -> &'static str {
    match location {
        Location::Local => "Harlo's server on this computer",
        Location::Server { .. } => "Server given with --server",
        Location::Ssh { .. } => "Harlo's server there, over SSH",
    }
}

/// What the list says when it has no projects to show.
fn empty_text(status: &Status, location: &Location) -> String {
    match status {
        Status::Connecting { .. } => match location {
            Location::Server { .. } => "Connecting…".to_owned(),
            Location::Local | Location::Ssh { .. } => "Connecting to Harlo's server…".to_owned(),
        },
        // What to do about it is a button away.
        Status::Lost { absent: true, .. } => format!(
            "Harlo's server isn't installed on {}.\nSettings → Server can install it there.",
            location.label()
        ),
        Status::Lost { reason, .. } => format!("Can't connect: {reason}."),
        Status::Connected { .. } => "No projects yet.\nAdd a folder with + Project.".to_owned(),
    }
}

/// The sidebar's rows: each project's heading, then its sessions and its
/// worktrees', newest first.
/// The row above which the line showing where a dragged project would go
/// is drawn, `rows.len()` for after the last; `None` while none is dragged
/// somewhere it would move.
fn drop_row(app: &App, rows: &[SidebarRow]) -> Option<usize> {
    let place = app.drop.as_ref()?;
    let heading = |row: &SidebarRow, folder: &str| row.kind == RowKind::Project && row.id == folder;
    Some(match place.landing.before() {
        Some(folder) => rows.iter().position(|row| heading(row, folder))?,
        // At the end: above the group of sessions without a project, which
        // stays last.
        None => rows
            .iter()
            .position(|row| row.kind == RowKind::Project && row.other)
            .unwrap_or(rows.len()),
    })
}

/// What the dialog that renames or deletes shows, as it stands.
fn dialog_view(app: &App) -> DialogView {
    let Some(dialog) = &app.dialog else {
        return DialogView::default();
    };
    let session_title = |id: &str| {
        app.projects
            .iter()
            .flat_map(|p| {
                p.sessions
                    .iter()
                    .chain(p.worktrees.iter().flat_map(|w| &w.sessions))
            })
            .find(|s| s.id == id)
            .map(|s| s.title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "Untitled session".to_owned())
    };
    let project_name = |folder: &str| {
        app.projects
            .iter()
            .find(|p| p.directory == folder)
            .map_or_else(|| folder_name(folder).to_owned(), |p| p.name.clone())
    };
    let deleting = |title: String, check: &str, text: &str| DialogView {
        shown: true,
        title: format!("Delete \u{201c}{title}\u{201d}?").into(),
        text: text.into(),
        check: check.into(),
        checked: dialog.for_good,
        confirm: if dialog.for_good {
            "Delete for good"
        } else {
            "Remove"
        }
        .into(),
        risky: dialog.for_good,
        ready: true,
        ..DialogView::default()
    };
    let renaming = |title: &str, text: &str, placeholder: &str| DialogView {
        shown: true,
        title: title.into(),
        text: text.into(),
        field: true,
        name: dialog.name.as_str().into(),
        placeholder: placeholder.into(),
        confirm: "Rename".into(),
        ready: dialog.ready(),
        ..DialogView::default()
    };
    match &dialog.asking {
        Asking::RenameProject(folder) => renaming(
            "Rename project",
            "Only the name Harlo shows changes; the folder keeps its own. Every app on \
             this server shows it.",
            folder_name(folder),
        ),
        Asking::RenameSession(_) => renaming(
            "Rename session",
            "Every app on this server shows the new name.",
            "Untitled session",
        ),
        Asking::DeleteProject(folder) => deleting(
            project_name(folder),
            "Also delete its sessions from the server",
            if dialog.for_good {
                "Its sessions, archived ones too, are deleted from the server for good. \
                 The folder and its files stay."
            } else {
                "It leaves the sidebar; the folder, its files and its sessions stay. \
                 +\u{a0}Project brings it back."
            },
        ),
        Asking::DeleteSession(id) => deleting(
            session_title(id),
            "Also delete it from the server",
            if dialog.for_good {
                "It's deleted from the server for good, with its subagents' sessions."
            } else {
                "It leaves the lists and stays on the server, archived."
            },
        ),
    }
}

fn sidebar_rows(app: &App, marks: &marks::Marks) -> Vec<SidebarRow> {
    let filtering = !app.filter.trim().is_empty();
    let mut rows = Vec::new();
    for project in &app.projects {
        let start = rows.len();
        rows.push(SidebarRow {
            kind: RowKind::Project,
            id: project.directory.as_str().into(),
            title: project.name.as_str().into(),
            detail: project.total().to_string().into(),
            busy: project.working() > 0,
            tone: project
                .color
                .as_deref()
                .and_then(marks::project_color)
                .unwrap_or_default(),
            colored: project.color.is_some(),
            picture: marks.image(project.icon.as_deref()),
            other: project.other,
            ..SidebarRow::default()
        });
        let mut listed: Vec<&SessionSummary> = project
            .sessions
            .iter()
            .chain(project.worktrees.iter().flat_map(|w| &w.sessions))
            .collect();
        listed.sort_by_key(|session| session.age);
        let any = session_rows(app, &project.directory, &listed, &mut rows);
        if filtering && !any {
            rows.truncate(start);
        } else if let Some(last) = rows.last_mut() {
            last.gap = true;
        }
    }
    rows
}

/// Adds one project's session rows, with "Show N more"; returns whether
/// any showed.
fn session_rows(
    app: &App,
    folder: &str,
    sessions: &[&SessionSummary],
    rows: &mut Vec<SidebarRow>,
) -> bool {
    let t = &app.tokens;
    let filtering = !app.filter.trim().is_empty();
    let expanded = app.expanded.contains(folder);
    let (shown, hidden) = visible(sessions, &app.filter, expanded);
    if shown.is_empty() {
        return false;
    }
    for &session in shown {
        // A subagent's session open marks its parent's row.
        let selected = app.active.as_deref().is_some_and(|active| {
            session.id == active || session.children.iter().any(|c| c.id == active)
        });
        let (maker, tone) = maker(t, session.maker.as_deref());
        let (head, tail) = ending(&session.title).unwrap_or_default();
        rows.push(SidebarRow {
            kind: RowKind::Session,
            id: session.id.as_str().into(),
            head: head.into(),
            tail: tail.into(),
            title: if session.title.is_empty() {
                "Untitled session".into()
            } else {
                session.title.as_str().into()
            },
            untitled: session.title.is_empty(),
            detail: compact_age(session.age).into(),
            selected,
            busy: session.busy,
            waiting: session.waiting,
            asking: session.asking,
            unread: app.unread.contains(&session.id),
            shield: match app.shield_of(&session.id) {
                mode @ (Shield::Trusted | Shield::Unattended) => mode.label().into(),
                _ => "".into(),
            },
            maker,
            tone: color(tone),
            ..SidebarRow::default()
        });
    }
    if hidden > 0 || (expanded && !filtering && sessions.len() > VISIBLE_SESSIONS) {
        let title = if hidden > 0 {
            format!("Show {hidden} more")
        } else {
            "Show fewer".to_owned()
        };
        rows.push(SidebarRow {
            kind: RowKind::More,
            id: folder.into(),
            title: title.into(),
            ..SidebarRow::default()
        });
    }
    true
}

/// The logo of a session's model maker, by the server provider ID, as its
/// number in the sidebar (0 when Harlo has none), and its tone: the
/// maker's own colour where it has one, else the text's.
fn maker(t: &Tokens, provider: Option<&str>) -> (i32, Rgba) {
    let logo = provider.and_then(harlo_core::makers::logo);
    let tone = match logo {
        Some("anthropic" | "claude-code") => Rgba::parse("#e99b73"),
        Some("zai-coding-plan") => Rgba::parse("#849cff"),
        _ => None,
    };
    let number = provider.map_or(0, harlo_core::makers::logo_number);
    (
        i32::try_from(number).unwrap_or(0),
        tone.unwrap_or(t.text_base),
    )
}

/// The agent, reasoning level and model chips.
fn chips(app: &App, t: &Tokens) -> Vec<Chip> {
    let mut chips = Vec::new();
    if !app.agent_choices().is_empty() {
        // A subagent's session runs an agent the picker doesn't offer.
        let agent = app.current_agent().and_then(|id| app.agent(&id));
        let read_only = agent.as_ref().is_some_and(|a| a.read_only);
        chips.push(Chip {
            picker: Picker::Agent.index(),
            // An agent that leaves files alone looks, rather than builds.
            glyph: glyph(if read_only { Icon::Eye } else { Icon::Bot }),
            glyph_color: color(
                agent
                    .as_ref()
                    .and_then(|a| a.color)
                    .map_or(t.text_accent, |c| t.ink(c)),
            ),
            label: agent
                .as_ref()
                .map_or_else(|| "Agent".to_owned(), |a| a.name.clone())
                .into(),
            note: if read_only { READ_ONLY } else { "" }.into(),
            rank: 1,
            ..Chip::default()
        });
    }
    if app.variant_choices().len() > 1 {
        // The server's variants are mostly how hard the model thinks; a bare
        // "default" said nothing.
        let label = format!(
            "Effort: {}",
            Variant(app.current_model().and_then(|m| m.variant))
        );
        chips.push(plain_chip(
            t,
            Picker::Variant,
            Icon::SlidersHorizontal,
            label,
        ));
    }
    let label = app
        .current_model_choice()
        .map_or_else(|| "Model".to_owned(), |m| m.name);
    chips.push(plain_chip(t, Picker::Model, Icon::Sparkles, label));
    chips
}

/// A chip with a glyph and a label alone.
fn plain_chip(t: &Tokens, picker: Picker, icon: Icon, label: String) -> Chip {
    Chip {
        picker: picker.index(),
        glyph: glyph(icon),
        glyph_color: color(t.text_interactive_base),
        label: label.into(),
        note: SharedString::new(),
        // The model's name stays longest as the composer narrows.
        rank: if picker == Picker::Model { 0 } else { 2 },
        ..Chip::default()
    }
}

/// A center tab: its title, icon, and whether it can close. `index` is its
/// place among the center's tabs.
fn tab(app: &App, document: &Document, index: usize, active: bool) -> Tab {
    let (glyph, icon) = match document {
        Document::Editor => {
            let path = app.fs.open.first().map_or("", |f| f.path.as_str());
            let icon = file_icons::file(path).image(Flavor::of(&app.tokens));
            (SharedString::new(), Some(icon))
        }
        Document::Home => (glyph(Icon::Plus), None),
        Document::Session(_) => (glyph(Icon::MessageSquare), None),
    };
    let title = app.document_title(document);
    let tooltip = match document {
        Document::Home => None,
        Document::Session(id) => app.session_folder(id),
        Document::Editor => app.fs.open.first().map(|f| f.path.clone()),
    };
    let (head, tail) = ending(&title).unwrap_or_default();
    Tab {
        key: offset(index),
        head: head.into(),
        tail: tail.into(),
        title: title.as_str().into(),
        glyph,
        file_icon: icon.is_some(),
        icon: icon.unwrap_or_default(),
        active,
        closable: *document != Document::Home,
        modified: *document == Document::Editor
            && app.fs.open.iter().any(crate::app::OpenFile::is_dirty),
        tooltip: tooltip.unwrap_or_default().into(),
    }
}

/// What the center shows for `document`, and its quiet text if it has
/// nothing yet.
fn content(app: &App, document: &Document) -> (Content, &'static str) {
    match document {
        Document::Home => (Content::Home, ""),
        Document::Session(id) if app.timeline(id).is_some() => (Content::Session, ""),
        Document::Session(_) => (Content::Quiet, "Opening the session…"),
        Document::Editor => match app.fs.open.first() {
            Some(file) if !matches!(file.body, FileBody::Loading) => (Content::Editor, ""),
            Some(_) => (Content::Quiet, "Opening the file…"),
            None => (Content::Quiet, "No file is open."),
        },
    }
}

/// Whether a panel's header offers Refresh.
fn can_refresh(app: &App, panel: Panel) -> bool {
    match panel {
        Panel::Context => app.active.is_some(),
        Panel::Changes | Panel::Files | Panel::Plugin(_) => true,
        Panel::Todos
        | Panel::Subagents
        | Panel::Notes
        | Panel::Memory
        | Panel::Asides
        | Panel::Browser => false,
    }
}

/// A panel's number in the UI: its place in [`Panel::ALL`], and a
/// plugin's panel's after them.
#[must_use]
pub fn panel_number(panel: Panel) -> i32 {
    match panel {
        Panel::Plugin(at) => offset(Panel::ALL.len() + usize::from(at)),
        panel => Panel::ALL
            .iter()
            .position(|&p| p == panel)
            .map_or(-1, offset),
    }
}

/// The panel the UI numbers `number`.
#[must_use]
pub fn panel_of(number: i32) -> Option<Panel> {
    let at = usize::try_from(number).ok()?;
    Panel::ALL.get(at).copied().or_else(|| {
        let plugin = at.checked_sub(Panel::ALL.len())?;
        u8::try_from(plugin).ok().map(Panel::Plugin)
    })
}

/// Dictation for the composer: off, ready, recording or transcribing, and
/// what it's doing or why it failed.
fn voice_state(app: &App) -> (i32, String) {
    let ready = app.voice_ready();
    match app.voice.listening {
        Listening::Recording => (
            2,
            crate::keys::written("Listening… Ctrl+Shift+D to stop, Esc to drop").into_owned(),
        ),
        Listening::Transcribing => (3, "Writing down what you said…".to_owned()),
        Listening::Idle => (
            i32::from(ready),
            app.voice.error.clone().unwrap_or_default(),
        ),
    }
}
