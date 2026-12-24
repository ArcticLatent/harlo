//! Resolve the editor's unsaved work before leaving its file or server.

// Rust guideline compliant 2026-10-09

use harlo_core::server::Location;
use harlo_core::updates;

use super::{App, Message, OpenFile, SheetEvent, UpdateEvent};
use crate::task::{Effect, Task};

/// What to do when all writes have finished.
#[derive(Debug, Clone, Copy)]
pub(super) enum Exit {
    Quit,
    Restart,
}

/// The action waiting for the editor's save question.
#[derive(Debug)]
pub(super) enum AfterClose {
    Close,
    Open(String, String),
    Switch(Location),
    Forget(String),
    Exit(Exit),
}

impl OpenFile {
    /// The save question, including what will happen next.
    pub(crate) fn question(&self) -> Option<String> {
        let action = match self.after.as_ref()? {
            AfterClose::Close => "closing".to_owned(),
            AfterClose::Open(_, next) => format!("opening {}", harlo_core::files::name_of(next)),
            AfterClose::Switch(_) => "switching servers".to_owned(),
            AfterClose::Forget(_) => "removing this computer".to_owned(),
            AfterClose::Exit(Exit::Quit) => "quitting Harlo".to_owned(),
            AfterClose::Exit(Exit::Restart) => "restarting Harlo".to_owned(),
        };
        Some(format!(
            "Save your changes to {} before {action}?",
            self.name()
        ))
    }
}

impl App {
    /// Ask in the editor, including when quitting from a hidden tray window.
    pub(super) fn leave(&mut self, after: AfterClose) -> Task<Message> {
        if let Some(file) = self.fs.open.first_mut()
            && file.is_dirty()
        {
            let reveal = matches!(
                after,
                AfterClose::Exit(_) | AfterClose::Switch(_) | AfterClose::Forget(_)
            );
            file.after = Some(after);
            self.fs.shown = Some(file.key.clone());
            if reveal {
                self.maximized = None;
                return Task::batch([
                    self.sheet_event(SheetEvent::Close),
                    Task::effect(Effect::Raise),
                ]);
            }
            return Task::none();
        }
        self.proceed(after)
    }

    pub(super) fn proceed(&mut self, after: AfterClose) -> Task<Message> {
        let close = self
            .fs
            .open
            .first()
            .map(|f| f.key.clone())
            .map_or_else(Task::none, |key| self.close_file(&key));
        let next = match after {
            AfterClose::Close => Task::none(),
            AfterClose::Open(folder, path) => self.open_file(folder, path),
            AfterClose::Switch(location) => self.switch_location(location),
            AfterClose::Forget(target) => self.forget_computer(&target),
            AfterClose::Exit(exit) => {
                self.keep_draft_now();
                Task::batch([self.take_typed(), self.flush_notes(exit)])
            }
        };
        Task::batch([close, next])
    }
}

impl Exit {
    /// Start the relaunch helper only after the user has agreed to quit.
    pub(super) fn finish(self) -> Task<Message> {
        if matches!(self, Self::Restart)
            && let Some(program) = updates::this_program()
        {
            return Task::perform(
                async move { updates::relaunch_after_exit(&program).map_err(|e| e.to_string()) },
                |result| Message::Update(UpdateEvent::Relaunching(result)),
            );
        }
        Task::effect(Effect::Quit)
    }
}
