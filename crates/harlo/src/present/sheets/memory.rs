//! Memory panel and Settings: the switches, file browser, results and editor defaults.

// Rust guideline compliant 2026-10-09

use harlo_core::server::{MemoryWorkspace, NoteScope};
use lucide_icons::Icon;
use slint::{SharedString, VecModel};

use super::{heading, int, link, note, switch, sync};
use crate::app::{App, Load, MemoryEditor, Setting};
use crate::ui::{MemoryFile, MemoryRow, SheetRow, State};

/// Search results link to the manager without surfacing private note text.
pub(super) fn memory_rows(app: &App) -> Vec<SheetRow> {
    if !app.sheets.query.trim().is_empty() {
        let mut row = link(
            Icon::Brain,
            "Manage memory",
            "Search notes, profiles and daily journals",
            "Open",
            0,
        );
        row.setting = crate::window::OPEN_MEMORY;
        return vec![row];
    }
    let memory = &app.sheets.memory;
    let Load::Loaded(file) = &memory.file else {
        return Vec::new();
    };
    if !app.memory_current() || memory.editor != MemoryEditor::Closed {
        return Vec::new();
    }
    let mut rows = vec![
        heading("Server-wide"),
        switch(
            Setting::Notes,
            "Allow memory on this server",
            "Let agents read and save notes across sessions. Applies to all projects and clients.",
            file.enabled,
        ),
        heading("Current project"),
    ];
    let project = app.notes_project();
    if let Some(id) = project {
        rows.push(switch(
            Setting::ProjectNotes,
            "Use memory in this project",
            &format!(
                "{} · All worktrees · Also in Settings → Projects",
                app.memory_project_name(id)
            ),
            file.project_enabled,
        ));
    } else {
        rows.push(note(
            "Open a project to change its memory setting or add project notes.",
        ));
    }
    if !file.enabled || (project.is_some() && !file.project_enabled) {
        let where_off = if file.enabled {
            "in this project"
        } else {
            "on this server"
        };
        rows.push(note(&format!("Memory is off {where_off}. Agents won’t use or save notes. You can still manage the files below.")));
    }
    rows.push(heading("Saved memories across projects"));
    rows
}

/// Project settings never expose the memory browser's files or its active project.
pub(super) fn project_rows(app: &App) -> Vec<SheetRow> {
    if !app.sheets.query.trim().is_empty() {
        return Vec::new();
    }
    let row = match &app.sheets.projects.memory {
        Load::Idle => note("Connect to the server to change project memory."),
        Load::Loading => note("Loading memory settings…"),
        Load::Failed(why) => note(&format!("Couldn’t load memory settings: {why}")),
        Load::Loaded(settings) => switch(
            Setting::ShownProjectNotes,
            "Use memory in this project",
            if settings.enabled {
                "Server memory is on. This applies to all worktrees and clients. Saved notes are kept."
            } else {
                "Server memory is off. This applies to all worktrees and clients when it’s back on."
            },
            settings.project_enabled,
        ),
    };
    vec![heading("Memory"), row]
}

pub(super) fn show(app: &App, state: &State<'_>, rows: &VecModel<MemoryRow>) {
    let page = app.memory_settings();
    if !page && !app.sheets.memory.in_panel() {
        if state.get_memory_page() || state.get_memory().ready || state.get_memory().loading {
            state.set_memory_page(false);
            state.set_memory(MemoryFile::default());
            sync(rows, Vec::new());
        }
        return;
    }
    let memory = &app.sheets.memory;
    let mut view = MemoryFile::default();
    let mut entries = Vec::new();
    match &memory.file {
        _ if !app.memory_current() => {
            view.error = "Refresh to load memory for this project.".into();
        }
        Load::Idle | Load::Loading => view.loading = true,
        Load::Failed(why) => view.error = why.as_str().into(),
        Load::Loaded(file) => {
            view.ready = true;
            view.off_reason = if !file.enabled {
                "Off on this server"
            } else if !file.project_enabled {
                "Off in this project"
            } else {
                ""
            }
            .into();
            view.agent = file.agent.as_str().into();
            view.path = file.path.as_str().into();
            view.agents = file
                .agents
                .iter()
                .map(|s| SharedString::from(s.as_str()))
                .collect::<Vec<_>>()
                .as_slice()
                .into();
            let mut journal: Vec<SharedString> = file
                .files
                .iter()
                .filter(|s| s.starts_with("memory/"))
                .map(|s| s.as_str().into())
                .collect();
            journal.sort_unstable_by(|a, b| b.as_str().cmp(a.as_str()));
            view.journal = journal.as_slice().into();
            view.can_undo = memory.can_undo();
            view.busy = memory.changing;
            view.error = memory.error.as_deref().unwrap_or_default().into();
            view.editing = memory.editor != MemoryEditor::Closed;
            if view.editing {
                edit(app, file, &mut view);
            } else {
                entries = results(app, file, &mut view);
            }
        }
    }
    state.set_memory(view);
    sync(rows, entries);
    state.set_memory_page(page);
}

fn edit(app: &App, file: &MemoryWorkspace, view: &mut MemoryFile) {
    let memory = &app.sheets.memory;
    match memory.editor {
        MemoryEditor::Closed => {}
        MemoryEditor::Markdown => {
            view.raw = true;
            view.text = file.raw.as_str().into();
        }
        MemoryEditor::Merge(ref indices) => {
            let first = &file.entries[indices[0]];
            let scope = first
                .project
                .as_deref()
                .map_or("Global", |id| app.memory_project_name(id));
            let section = if first.section.is_empty() {
                "Unsectioned"
            } else {
                &first.section
            };
            let standing = if first.note.standing {
                " · Standing convention"
            } else {
                ""
            };
            view.merge_target = format!("{scope} · {section}{standing}").into();
            let originals = indices
                .iter()
                .map(|&i| file.entries[i].note.text.as_str())
                .collect::<Vec<_>>();
            view.text = originals.join("\n").into();
            view.originals = originals
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>()
                .as_slice()
                .into();
        }
        MemoryEditor::Note(index) => {
            let entry = index.and_then(|i| file.entries.get(i));
            let project = entry
                .and_then(|entry| entry.project.as_deref())
                .or_else(|| app.notes_project());
            if let Some(id) = project {
                view.project_name = app.memory_project_name(id).into();
            }
            if let Some(entry) = entry {
                view.project = entry.note.scope == NoteScope::Project;
                view.text = entry.note.text.as_str().into();
                view.section = entry.section.as_str().into();
                view.standing = entry.note.standing;
            } else {
                view.adding = true;
                view.project = project.is_some()
                    && memory
                        .scope
                        .map_or(memory.in_panel() && file.path != "USER.md", |s| {
                            s == NoteScope::Project
                        });
            }
        }
    }
}

fn results(app: &App, file: &MemoryWorkspace, view: &mut MemoryFile) -> Vec<MemoryRow> {
    let memory = &app.sheets.memory;
    view.query = memory.query.as_str().into();
    view.semantic = memory.semantic;
    view.filter = match memory.scope {
        Some(NoteScope::User) => "global",
        Some(NoteScope::Project) => "project",
        None => "all",
    }
    .into();
    let entries = file.entries.iter().filter(|e| memory.includes(e));
    let globals = entries
        .clone()
        .filter(|e| e.note.scope == NoteScope::User)
        .count();
    view.globals = int(globals);
    view.projects = int(entries.count() - globals);
    view.selected = int(memory.selected.len());
    let mut last = None;
    memory
        .visible(file)
        .map(|(index, entry)| {
            let heading = if last == Some(&entry.section) {
                SharedString::default()
            } else {
                last = Some(&entry.section);
                if entry.section.is_empty() {
                    "Unsectioned".into()
                } else {
                    entry.section.as_str().into()
                }
            };
            let scope = match entry.project.as_deref() {
                None => "Global".to_owned(),
                Some(_) if memory.in_panel() => "This project".to_owned(),
                Some(id) => format!("Project · {}", app.memory_project_name(id)),
            };
            let source = entry
                .note
                .source
                .title
                .as_deref()
                .map_or_else(String::new, |title| format!(" · {title}"));
            let status = if entry.note.superseded_by.is_some() {
                " · Replaced"
            } else if entry.note.standing {
                " · Standing convention"
            } else {
                ""
            };
            MemoryRow {
                index: int(index),
                text: entry.note.text.as_str().into(),
                heading,
                detail: if memory.in_panel() {
                    format!("{scope}{status}{source}")
                } else {
                    format!("{scope}{status} · Line {}{source}", entry.line)
                }
                .into(),
                selected: memory.selected.contains(&entry.note.id),
            }
        })
        .collect()
}
