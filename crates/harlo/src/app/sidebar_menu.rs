//! The sidebar's right-click menus, the dialog that renames or deletes
//! from them, and dragging projects into another order.
//!
//! A project's menu starts a session in it, opens its settings, renames
//! it, sets its colour or icon, moves it up or down, opens its folder or a
//! terminal there, copies its path or deletes it. A session's menu renames,
//! forks, archives or deletes it.
//!
//! Names, colours, icons and sessions are the server's, so changing one
//! shows in every app on it; the sidebar's order, and which projects it
//! leaves out, are Harlo's own. Deleting asks first, and goes as far as the
//! server only when the dialog's box is ticked.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;
use std::path::Path;

use harlo_core::server::{PROJECT_COLORS, ProjectChange};
use harlo_core::sessions::Project;
use harlo_core::theme::Rgba;
use lucide_icons::Icon;

use super::projects::{ProjectEvent, UNKNOWN_PROJECT, choose_icon};
use super::session_menu::fork;
use super::sheets::Event as SheetEvent;
use super::{App, Message};
use crate::model::{self, Item, Picker};
use crate::task::{Effect, Task};

/// Something done from a sidebar row's right-click menu.
#[derive(Debug, Clone, PartialEq)]
pub enum RowEvent {
    /// Open the menu of the project in this folder.
    ProjectMenu(String),
    /// Open the menu of the session with this ID.
    SessionMenu(String),
    /// Start a new session in the project in this folder.
    NewSession(String),
    /// Open the settings of the project in this folder.
    Settings(String),
    /// Show the colours and icon the project in this folder can take.
    Look(String),
    /// Give the project in `.0` colour `.1` of [`PROJECT_COLORS`], or none.
    Color(String, Option<usize>),
    /// Choose an image for the icon of the project in this folder.
    ChooseIcon(String),
    /// The image chosen for the project in `.0`, as a `data:` URL, or why
    /// it couldn't be read; `None` when none was chosen.
    IconRead(String, Option<Result<String, String>>),
    /// Show the folder mark again for the project in this folder.
    ClearIcon(String),
    /// Move the project in `.0` one place up the sidebar, or down.
    Move(String, Shift),
    /// Open the project's folder in the desktop's file manager.
    OpenFolder(String),
    /// Start a terminal in the project's folder.
    Terminal(String),
    /// Copy the project's folder path.
    CopyPath(String),
    /// Fork the session with this ID; the fork opens.
    Fork(String),
    /// Archive the session with this ID.
    Archive(String),
    /// Open the dialog that renames or deletes.
    Ask(Asking),
}

/// Which way a project moves in the sidebar, one place at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    /// One place up.
    Up,
    /// One place down.
    Down,
}

/// What the dialog asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asking {
    /// A new name for the project in this folder.
    RenameProject(String),
    /// A new name for the session with this ID.
    RenameSession(String),
    /// Whether to delete the project in this folder.
    DeleteProject(String),
    /// Whether to delete the session with this ID.
    DeleteSession(String),
}

/// The dialog that renames or deletes, as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    /// What it asks about.
    pub asking: Asking,
    /// The name typed, when renaming.
    pub name: String,
    /// Whether deleting goes as far as the server, for good.
    pub for_good: bool,
}

/// Something done in the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogEvent {
    /// The name field was edited.
    Name(String),
    /// The box for deleting from the server was ticked or cleared.
    ForGood,
    /// The main button was pressed, or Enter in the name field.
    Confirm,
    /// Cancel or Escape.
    Cancel,
}

/// A sidebar row a dragged project is over, by what it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowAt {
    /// A project's row, by its folder; `upper` while over its top half.
    Project {
        /// The project's folder.
        folder: String,
        /// Whether the pointer is over the row's top half.
        upper: bool,
    },
    /// A session's row, by its ID.
    Session(String),
    /// A project's "Show more" row, by the project's folder.
    More(String),
}

/// A project being dragged in the sidebar, or dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DragEvent {
    /// The project in `folder` is over row `row`, which shows `at`.
    Over {
        /// The dragged project's folder.
        folder: String,
        /// The row's place in the sidebar.
        row: usize,
        /// What the row shows.
        at: RowAt,
    },
    /// The drag left row `.0`.
    Left(usize),
    /// The project in `folder` was dropped on a row showing `at`.
    Dropped {
        /// The dragged project's folder.
        folder: String,
        /// What the row shows.
        at: RowAt,
    },
}

/// Where in the sidebar a dragged project lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landing {
    /// Before the project in this folder.
    Before(String),
    /// After the last project.
    End,
}

impl Landing {
    /// The folder of the project it lands before; `None` at the end.
    #[must_use]
    pub fn before(&self) -> Option<&str> {
        match self {
            Self::Before(folder) => Some(folder),
            Self::End => None,
        }
    }
}

/// Where a dragged project would go if dropped now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropPlace {
    /// Where it would land.
    pub landing: Landing,
    /// The row the pointer is over, which the place was worked out from.
    pub row: usize,
}

impl App {
    /// Applies something done from a sidebar row's right-click menu.
    pub(super) fn row_event(&mut self, event: RowEvent) -> Task<Message> {
        // Each choice closes the menu; some open another in its place.
        self.picker = None;
        match event {
            RowEvent::ProjectMenu(folder) => {
                return self.open_row_menu(folder, Picker::ProjectMenu);
            }
            RowEvent::SessionMenu(id) => return self.open_row_menu(id, Picker::SessionRowMenu),
            RowEvent::Look(folder) => return self.open_row_menu(folder, Picker::ProjectLook),
            RowEvent::NewSession(folder) => return self.update(Message::NewSession(Some(folder))),
            RowEvent::Settings(folder) => {
                return self.update(Message::Sheet(SheetEvent::Project(ProjectEvent::Open(
                    folder,
                ))));
            }
            RowEvent::Color(folder, color) => {
                let color = color
                    .and_then(|i| PROJECT_COLORS.get(i))
                    .map_or_else(String::new, |c| (*c).to_owned());
                return self.change_at(
                    &folder,
                    ProjectChange {
                        color: Some(color),
                        ..ProjectChange::default()
                    },
                );
            }
            RowEvent::ChooseIcon(folder) => {
                return Task::perform(choose_icon(), move |read| {
                    Message::Row(RowEvent::IconRead(folder.clone(), read))
                });
            }
            RowEvent::IconRead(_, None) => {}
            RowEvent::IconRead(_, Some(Err(why))) => self.send_error = Some(why),
            RowEvent::IconRead(folder, Some(Ok(url))) => {
                return self.change_at(
                    &folder,
                    ProjectChange {
                        icon: Some(url),
                        ..ProjectChange::default()
                    },
                );
            }
            RowEvent::ClearIcon(folder) => {
                return self.change_at(
                    &folder,
                    ProjectChange {
                        icon: Some(String::new()),
                        ..ProjectChange::default()
                    },
                );
            }
            RowEvent::Move(folder, step) => self.step_project(&folder, step),
            RowEvent::OpenFolder(folder) => {
                return Task::effect(Effect::OpenFolder(folder.into()));
            }
            RowEvent::Terminal(folder) => return self.new_terminal(Some(folder)),
            RowEvent::CopyPath(folder) => crate::clipboard::copy(folder),
            RowEvent::Fork(id) => {
                if let Some(client) = self.client.clone() {
                    return self.requests.scoped(fork(client, id, None, None));
                }
            }
            RowEvent::Archive(id) => {
                return self.act_on(id, |client, id| async move {
                    client.set_archived(&id, true).await
                });
            }
            RowEvent::Ask(asking) => return self.ask(asking),
        }
        Task::none()
    }

    /// Opens `picker`, a right-click menu, for `target`: a project's
    /// folder or a session's ID.
    fn open_row_menu(&mut self, target: String, picker: Picker) -> Task<Message> {
        self.menu_for = Some(target);
        self.picker_action(Message::TogglePicker(picker))
    }

    /// Saves `change` to the project in `folder`; a failure shows as the
    /// window's error.
    fn change_at(&mut self, folder: &str, change: ProjectChange) -> Task<Message> {
        if let Some(saving) = self.save_project(folder, change) {
            Task::perform(saving, Message::Acted)
        } else {
            self.send_error = Some(UNKNOWN_PROJECT.to_owned());
            Task::none()
        }
    }

    /// Moves the project in `folder` one place up or down the sidebar.
    fn step_project(&mut self, folder: &str, step: Shift) {
        let listed = self.listed_projects();
        let Some(at) = listed.iter().position(|d| d == folder) else {
            return;
        };
        let before = match step {
            Shift::Up if at > 0 => listed.get(at - 1).cloned(),
            Shift::Down if at + 1 < listed.len() => listed.get(at + 2).cloned(),
            Shift::Up | Shift::Down => return,
        };
        self.workspace.move_project(folder, before.as_deref());
        self.refresh();
    }

    /// The folders of the projects the sidebar lists, in its order, less
    /// the group of sessions started without a project.
    fn listed_projects(&self) -> Vec<String> {
        self.projects
            .iter()
            .filter(|p| !p.other)
            .map(|p| p.directory.clone())
            .collect()
    }

    /// Opens the dialog asking about `asking`.
    pub(super) fn ask(&mut self, asking: Asking) -> Task<Message> {
        let name = match &asking {
            Asking::RenameProject(folder) => self
                .workspace
                .project(folder)
                .and_then(|p| p.name.clone())
                .unwrap_or_default(),
            Asking::RenameSession(id) => self
                .workspace
                .session(id)
                .and_then(|s| s.title.clone())
                .unwrap_or_default(),
            Asking::DeleteProject(_) | Asking::DeleteSession(_) => String::new(),
        };
        self.picker = None;
        self.dialog = Some(Dialog {
            asking,
            name,
            for_good: false,
        });
        Task::none()
    }

    /// Applies something done in the dialog.
    pub(super) fn dialog_event(&mut self, event: DialogEvent) -> Task<Message> {
        match event {
            DialogEvent::Name(name) => {
                if let Some(dialog) = &mut self.dialog {
                    dialog.name = name;
                }
            }
            DialogEvent::ForGood => {
                if let Some(dialog) = &mut self.dialog {
                    dialog.for_good = !dialog.for_good;
                }
            }
            DialogEvent::Cancel => self.dialog = None,
            DialogEvent::Confirm => {
                let Some(dialog) = self.dialog.take_if(|d| d.ready()) else {
                    return Task::none();
                };
                return self.confirm(dialog);
            }
        }
        Task::none()
    }

    /// Does what `dialog` asked, now it's confirmed.
    fn confirm(&mut self, dialog: Dialog) -> Task<Message> {
        let name = dialog.name.trim().to_owned();
        match dialog.asking {
            Asking::RenameProject(folder) => self.change_at(
                &folder,
                ProjectChange {
                    name: Some(name),
                    ..ProjectChange::default()
                },
            ),
            Asking::RenameSession(id) => self.act_on(id, |client, id| async move {
                client.set_title(&id, &name).await
            }),
            Asking::DeleteSession(id) if dialog.for_good => self.act_on(
                id,
                |client, id| async move { client.delete_session(&id).await },
            ),
            Asking::DeleteSession(id) => self.act_on(id, |client, id| async move {
                client.set_archived(&id, true).await
            }),
            Asking::DeleteProject(folder) => {
                let deleting = dialog
                    .for_good
                    .then(|| self.delete_project_sessions(&folder));
                let hidden = self.hide_folder(&folder);
                Task::batch([hidden, deleting.unwrap_or_else(Task::none)])
            }
        }
    }

    /// Deletes every session of the project in `folder` from the server,
    /// archived ones and its worktrees' too; its folder and files stay.
    fn delete_project_sessions(&self, folder: &str) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let project = self.projects.iter().find(|p| p.directory == folder);
        let folders: Vec<String> = std::iter::once(folder.to_owned())
            .chain(
                project
                    .into_iter()
                    .flat_map(|p| p.worktrees.iter().map(|w| w.directory.clone())),
            )
            .collect();
        // Its server projects: the one its folder has now, and those its
        // listed sessions belong to. A folder inside it with a project of
        // its own keeps its sessions.
        let mut ids: HashSet<String> = project
            .into_iter()
            .flat_map(shown_sessions)
            .filter_map(|id| self.workspace.session(id))
            .map(|s| s.project_id.clone())
            .collect();
        ids.extend(self.workspace.project(folder).map(|p| p.id.clone()));
        Task::perform(
            async move {
                let sessions = client
                    .sessions(None)
                    .await
                    .map_err(|e| format!("Couldn't list its sessions: {e}"))?;
                let mut failed = 0_usize;
                for session in sessions.iter().filter(|s| {
                    ids.contains(&s.project_id)
                        && folders
                            .iter()
                            .any(|f| Path::new(&s.directory).starts_with(f))
                }) {
                    // A subagent's session goes with its parent's.
                    if let Err(e) = client.delete_session(&session.id).await
                        && !e.is_not_found()
                    {
                        failed += 1;
                    }
                }
                if failed == 0 {
                    Ok(())
                } else {
                    Err(format!("{failed} of its sessions couldn't be deleted."))
                }
            },
            Message::Acted,
        )
    }

    /// Follows a project dragged in the sidebar: where it would go, and
    /// moving it there once dropped.
    pub(super) fn drag_event(&mut self, event: DragEvent) -> Task<Message> {
        match event {
            DragEvent::Over { folder, row, at } => {
                self.drop = self
                    .landing(&folder, &at)
                    .map(|landing| DropPlace { landing, row });
            }
            DragEvent::Left(row) => {
                self.drop.take_if(|place| place.row == row);
            }
            DragEvent::Dropped { folder, at } => {
                self.drop = None;
                if let Some(landing) = self.landing(&folder, &at) {
                    self.workspace.move_project(&folder, landing.before());
                    self.refresh();
                }
            }
        }
        Task::none()
    }

    /// Where the project in `folder`, dropped on a row showing `at`, lands;
    /// `None` when dropping it there would change nothing, or the sidebar
    /// is filtered, which hides where it would land.
    fn landing(&self, folder: &str, at: &RowAt) -> Option<Landing> {
        if !self.filter.trim().is_empty() {
            return None;
        }
        let listed = self.listed_projects();
        let from = listed.iter().position(|d| d == folder)?;
        let group = match at {
            RowAt::Project { folder, .. } | RowAt::More(folder) => folder.as_str(),
            RowAt::Session(id) => self
                .projects
                .iter()
                .find(|p| shown_sessions(p).any(|s| s == id))?
                .directory
                .as_str(),
        };
        let before = match listed.iter().position(|d| d == group) {
            // Over a project's top half, it goes before that project;
            // anywhere else in its group, after it.
            Some(to) if matches!(at, RowAt::Project { upper: true, .. }) => {
                Some(listed[to].clone())
            }
            Some(to) => listed.get(to + 1).cloned(),
            // The group of sessions without a project stays last.
            None => None,
        };
        let stays = before.as_deref() == Some(folder)
            || before.as_deref() == listed.get(from + 1).map(String::as_str);
        (!stays).then(|| before.map_or(Landing::End, Landing::Before))
    }
}

impl Dialog {
    /// Whether its main button does something: a session's new name can't
    /// be empty. A project's can, which gives it its folder's name again.
    #[must_use]
    pub fn ready(&self) -> bool {
        !matches!(self.asking, Asking::RenameSession(_)) || !self.name.trim().is_empty()
    }
}

/// The IDs of the sessions the sidebar lists under `project`, its
/// worktrees' included.
fn shown_sessions(project: &Project) -> impl Iterator<Item = &str> {
    project
        .sessions
        .iter()
        .chain(project.worktrees.iter().flat_map(|w| &w.sessions))
        .map(|s| s.id.as_str())
}

/// A menu row: `label`, with `glyph`, doing `message`.
pub(super) fn row(label: &str, glyph: Icon, message: Message) -> Item {
    Item {
        label: label.to_owned(),
        detail: None,
        below: None,
        dot: None,
        glyph: Some(glyph),
        selected: false,
        message,
    }
}

/// What can be done to the project the right-click menu is for.
#[must_use]
pub fn project_menu_items(app: &App) -> Vec<Item> {
    let Some(folder) = app.menu_for.clone() else {
        return Vec::new();
    };
    let ask = |asking| Message::Row(RowEvent::Ask(asking));
    let event = |make: fn(String) -> RowEvent| Message::Row(make(folder.clone()));
    let mut items = vec![
        row(
            "New session here",
            Icon::MessageSquarePlus,
            event(RowEvent::NewSession),
        ),
        row(
            "Project settings",
            Icon::Settings,
            event(RowEvent::Settings),
        ),
    ];
    // Its name, colour and icon are the server's, which knows the project
    // once it has a session.
    if app.workspace.project(&folder).is_some() {
        items.push(row(
            "Rename…",
            Icon::Pencil,
            ask(Asking::RenameProject(folder.clone())),
        ));
        items.push(row("Colour and icon", Icon::Palette, event(RowEvent::Look)));
    }
    let listed = app.listed_projects();
    let at = listed.iter().position(|d| *d == folder);
    if at.is_some_and(|at| at > 0) {
        items.push(row(
            "Move up",
            Icon::ArrowUp,
            Message::Row(RowEvent::Move(folder.clone(), Shift::Up)),
        ));
    }
    if at.is_some_and(|at| at + 1 < listed.len()) {
        items.push(row(
            "Move down",
            Icon::ArrowDown,
            Message::Row(RowEvent::Move(folder.clone(), Shift::Down)),
        ));
    }
    // Its folder is on this computer only when the server is.
    if app.location.is_local() {
        items.push(row(
            "Open folder",
            Icon::FolderOpen,
            event(RowEvent::OpenFolder),
        ));
    }
    items.extend([
        row(
            "Open a terminal here",
            Icon::SquareTerminal,
            event(RowEvent::Terminal),
        ),
        row("Copy path", Icon::Copy, event(RowEvent::CopyPath)),
        row(
            "Delete…",
            Icon::Trash2,
            ask(Asking::DeleteProject(folder.clone())),
        ),
    ]);
    items
}

/// What can be done to the session the right-click menu is for.
#[must_use]
pub fn session_row_items(app: &App) -> Vec<Item> {
    let Some(id) = app.menu_for.clone() else {
        return Vec::new();
    };
    vec![
        row(
            "Rename…",
            Icon::Pencil,
            Message::Row(RowEvent::Ask(Asking::RenameSession(id.clone()))),
        ),
        row(
            "Fork",
            Icon::GitFork,
            Message::Row(RowEvent::Fork(id.clone())),
        ),
        row(
            "Archive",
            Icon::Archive,
            Message::Row(RowEvent::Archive(id.clone())),
        ),
        row(
            "Delete…",
            Icon::Trash2,
            Message::Row(RowEvent::Ask(Asking::DeleteSession(id))),
        ),
    ]
}

/// The colours and icon the project the right-click menu is for can take,
/// its own marked.
#[must_use]
pub fn project_look_items(app: &App) -> Vec<Item> {
    let Some(folder) = app.menu_for.clone() else {
        return Vec::new();
    };
    let shown = app.projects.iter().find(|p| p.directory == folder);
    let color = shown.and_then(|p| p.color.as_deref());
    let mut items = vec![Item {
        selected: color.is_none(),
        ..row(
            "No colour",
            Icon::CircleOff,
            Message::Row(RowEvent::Color(folder.clone(), None)),
        )
    }];
    items.extend(PROJECT_COLORS.iter().enumerate().map(|(i, name)| Item {
        label: model::capitalised(name),
        detail: None,
        below: None,
        dot: model::project_rgb(name).map(|[r, g, b]| Rgba {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: 1.0,
        }),
        glyph: None,
        selected: color == Some(*name),
        message: Message::Row(RowEvent::Color(folder.clone(), Some(i))),
    }));
    items.push(row(
        "Choose an image…",
        Icon::Image,
        Message::Row(RowEvent::ChooseIcon(folder.clone())),
    ));
    if shown.is_some_and(|p| p.icon.is_some()) {
        items.push(row(
            "Show the folder mark",
            Icon::Folder,
            Message::Row(RowEvent::ClearIcon(folder.clone())),
        ));
    }
    items
}
