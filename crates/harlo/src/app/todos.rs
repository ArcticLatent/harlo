//! The agent's todo list: the one its last todo call wrote, and whether
//! the folder's agents have the todo tool at all.

// Rust guideline compliant 2026-10-09

use harlo_core::timeline::{Entry, Todo, current_todos};
use harlo_core::workspace::ToolStatus;

use super::App;

impl App {
    /// A session's todo list as its agent last wrote it, once its history is loaded.
    #[must_use]
    pub fn todos(&self, session: &str) -> Option<&[Todo]> {
        current_todos(self.timelines.get(session)?.entries())
    }

    /// Whether a run was stopped or failed since the agent last wrote its
    /// todo list: the list is then where the agent left off, not what it's
    /// doing, until it writes it again.
    #[must_use]
    pub fn left_off(&self, session: &str) -> bool {
        self.timelines.get(session).is_some_and(|timeline| {
            timeline
                .entries()
                .rev()
                .take_while(|entry| {
                    !matches!(entry, Entry::Tool { todos: Some(_), status, .. }
                        if *status != ToolStatus::Failed)
                })
                .any(|entry| matches!(entry, Entry::Stopped { .. }))
        })
    }

    /// Whether agents in the current folder have the todo tool.
    ///
    /// The server leaves it off unless the configuration turns on
    /// `experimental.todo`; Harlo only reads that setting.
    #[must_use]
    pub fn todo_tool(&self) -> bool {
        self.catalog().is_some_and(|c| c.todo_tool)
    }
}
