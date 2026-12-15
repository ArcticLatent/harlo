//! Subagents: the child sessions a session hands work to, how they stand,
//! and the way between a child and its parent.

// Rust guideline compliant 2026-10-09

use harlo_core::sessions::SessionSummary;
use harlo_core::theme::Rgba;
use harlo_core::workspace::{Session, millis};

use super::App;
use crate::model::{ChildState, Crew, CrewAgent};

/// A child session as the parent's view lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Child {
    /// The child session's ID.
    pub id: String,
    /// The agent's name for people, such as `Explore`.
    pub agent: String,
    /// The agent's colour, when it has one.
    pub color: Option<Rgba>,
    /// The task's short label.
    pub task: String,
    /// How it stands now.
    pub state: ChildState,
}

impl App {
    /// The children shown in the panel and counted on its button.
    pub(crate) fn panel_subagents(&self) -> impl Iterator<Item = &SessionSummary> {
        self.subagent_parent()
            .into_iter()
            .flat_map(|parent| &parent.children)
            .filter(|child| {
                // The initial snapshot has only parents. Compare timestamps once
                // each parent's children arrive, not at reconnect time.
                child.busy
                    || child.waiting
                    || self.cleared_subagents.get(&child.id).is_none_or(|cleared| {
                        self.workspace
                            .session(&child.id)
                            .is_some_and(|s| millis(s.updated) > *cleared)
                    })
            })
    }

    /// Clear only finished rows. Their sessions and timeline cards stay available.
    pub(super) fn clear_subagents(&mut self) {
        let finished: Vec<_> = self
            .panel_subagents()
            .filter(|child| !child.busy && !child.waiting)
            .filter_map(|child| self.workspace.session(&child.id))
            .map(|session| (session.id.clone(), millis(session.updated)))
            .collect();
        self.cleared_subagents.extend(finished);
    }

    /// How `session`'s subagents stand, and the agents' names and colours,
    /// for the cards in its timeline.
    #[must_use]
    pub fn crew(&self, session: &str) -> Crew {
        let asking = self
            .workspace
            .permissions(session)
            .iter()
            .filter_map(|asked| asked.call.as_ref())
            .map(|(message, call)| harlo_core::timeline::tool_key(message, call))
            .collect();
        let mut crew = Crew {
            asking,
            ..Crew::default()
        };
        for child in self.workspace.children(session) {
            crew.children
                .insert(child.id.clone(), self.child_state(&child.id));
        }
        if let Some(catalog) = self
            .workspace
            .session(session)
            .and_then(|s| self.catalogs.get(&s.directory))
        {
            for model in &catalog.models {
                crew.models.insert(
                    (model.provider_id.clone(), model.id.clone()),
                    model.name.clone(),
                );
            }
            for agent in &catalog.agents {
                crew.agents.insert(
                    agent.id.clone(),
                    CrewAgent {
                        name: agent.name.clone(),
                        color: agent.color.as_deref().and_then(Rgba::parse),
                    },
                );
            }
            // A subagent's first prompt comes from the parent's agent.
            if let Some(parent) = self.parent_of(session) {
                let agent = parent
                    .agent
                    .clone()
                    .or_else(|| catalog.primary_agents().next().map(|a| a.id.clone()));
                crew.asked_by = agent.map(|agent| crew.name(&agent));
            }
        }
        crew
    }

    /// The session that handed `session` its work, when it's a subagent's.
    #[must_use]
    pub fn parent_of(&self, session: &str) -> Option<&Session> {
        let parent = self.workspace.session(session)?.parent_id.as_deref()?;
        self.workspace.session(parent)
    }

    /// `session`'s subagents that are working or waiting for the user,
    /// in the order they started.
    #[must_use]
    pub fn active_children(&self, session: &str) -> Vec<Child> {
        let crew = self.crew(session);
        self.workspace
            .children(session)
            .into_iter()
            .filter_map(|child| {
                let state = self.child_state(&child.id);
                if state == ChildState::Idle {
                    return None;
                }
                let id = child.agent.clone().unwrap_or_default();
                let known = crew.agents.get(&id);
                Some(Child {
                    id: child.id.clone(),
                    agent: known.map_or(id, |a| a.name.clone()),
                    color: known.and_then(|a| a.color),
                    task: child.title.clone().unwrap_or_default(),
                    state,
                })
            })
            .collect()
    }

    /// How a child session stands: asking the user comes before working.
    fn child_state(&self, id: &str) -> ChildState {
        if self.workspace.needs_user(id) {
            ChildState::Waiting
        } else if self.workspace.is_busy(id) {
            ChildState::Working
        } else {
            ChildState::Idle
        }
    }
}
