//! The spending limit: a session that cost as much as the person allowed
//! asks before it goes on.
//!
//! The person's configuration sets it (`spending_limit`, in US dollars); a
//! project has no say, and without one nothing is asked. What a session
//! cost counts together with its subagents', wherever in that family the
//! next request is made. Asked, the person lets it spend as much again or
//! stops it there. What they allowed is kept with the session that began
//! the work.
//!
//! A request is asked about before it's made, and what it will cost isn't
//! known then: a session can end up over its limit by its last one.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use harlo_engine::Spending;

use crate::forms::About;
use crate::server::{Server, lock};

/// The answer that lets a session go on.
const GO_ON: &str = "go-on";

/// Where a family of sessions stands at its limit.
#[derive(Debug, Default)]
pub(crate) struct AtLimit {
    /// Held while one of them asks, so the others wait for that answer
    /// instead of asking the same.
    asking: Arc<tokio::sync::Mutex<()>>,
    /// Whether the person chose to stop, until they say something again.
    stopped: bool,
}

/// The setting that keeps how much session `root` and its subagents may
/// cost, once the person allowed more than the limit.
fn allowed_key(root: &str) -> String {
    format!("spending/{root}")
}

/// The session that began the work `session` is part of, and what all of
/// it cost, from every session's `(ID, parent, cost)`.
///
/// Sessions that name each other as parents, which only a damaged store
/// has, began their own work each.
fn family<'c>(costs: &'c [(String, Option<String>, f64)], session: &'c str) -> (&'c str, f64) {
    let parents: HashMap<&str, &str> = costs
        .iter()
        .filter_map(|(id, parent, _)| Some((id.as_str(), parent.as_deref()?)))
        .collect();
    let root_of = |id: &'c str| {
        let mut seen = HashSet::new();
        let mut root = id;
        while let Some(parent) = parents.get(root).filter(|_| seen.insert(root)) {
            root = parent;
        }
        root
    };
    let root = root_of(session);
    let spent = costs
        .iter()
        .filter(|(id, _, _)| root_of(id) == root)
        .map(|(_, _, cost)| cost)
        .sum();
    (root, spent)
}

impl Server {
    /// Whether session `session`, in `directory`, may make another request
    /// of its model, asking the person when it's at its limit.
    pub(crate) async fn may_spend(&self, session: &str, directory: &str) -> Spending {
        let Some(limit) = self.global().0.spending_limit else {
            return Spending::Allowed;
        };
        let asking = match self.over(session, limit) {
            Ok(None) => return Spending::Allowed,
            Ok(Some((root, _))) => {
                let mut live = lock(&self.live);
                Arc::clone(&live.spending.entry(root).or_default().asking)
            }
            Err(why) => return Spending::Refused(why),
        };
        // (Another of the family may have asked meanwhile: look again.)
        let _asking = asking.lock().await;
        let (root, spent) = match self.over(session, limit) {
            Ok(None) => return Spending::Allowed,
            Ok(Some(over)) => over,
            Err(why) => return Spending::Refused(why),
        };
        let stopped =
            |live: &crate::server::Live| live.spending.get(&root).is_some_and(|l| l.stopped);
        if stopped(&lock(&self.live)) {
            return Spending::Stopped;
        }
        let more = format!("Go on for another ${limit:.2}");
        let about = About {
            kind: "spending.limit",
            title: "Spending limit",
            key: "spending",
        };
        let answer = self
            .ask_one(
                (session, directory),
                about,
                &format!("This session has cost ${spent:.2}, and its limit is ${limit:.2}. Go on?"),
                &[(GO_ON, more.as_str(), None), ("stop", "Stop here", None)],
            )
            .await;
        match answer.as_deref() {
            Some(GO_ON) => {
                let allowed = (spent + limit).to_string();
                match self.store.put_setting(&allowed_key(&root), &allowed) {
                    Ok(()) => Spending::Allowed,
                    Err(why) => Spending::Refused(format!("Couldn't keep the answer: {why}")),
                }
            }
            Some(_) => {
                lock(&self.live).spending.entry(root).or_default().stopped = true;
                Spending::Stopped
            }
            None => Spending::Refused(format!(
                "This session has cost ${spent:.2} and stopped at its spending limit of \
                 ${limit:.2}, as nobody answered whether it goes on."
            )),
        }
    }

    /// The session that began `session`'s work and what all of it cost,
    /// when that's as much as `limit` or the person allows.
    fn over(&self, session: &str, limit: f64) -> Result<Option<(String, f64)>, String> {
        let unread = |why| format!("Couldn't read what the session cost: {why}");
        let costs = self.store.costs().map_err(unread)?;
        let (root, spent) = family(&costs, session);
        let allowed = self
            .store
            .setting(&allowed_key(root))
            .map_err(unread)?
            .and_then(|said| said.parse().ok())
            .map_or(limit, |more: f64| more.max(limit));
        Ok((spent >= allowed).then(|| (root.to_owned(), spent)))
    }

    /// Has the next request of session `session` at its limit ask again:
    /// the person, who stopped it there, said something more.
    pub(crate) fn ask_again_at_limit(&self, session: &str) {
        if lock(&self.live).spending.is_empty() {
            return;
        }
        if let Ok(costs) = self.store.costs() {
            let (root, _) = family(&costs, session);
            lock(&self.live).spending.remove(root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_costs_what_all_of_it_cost() {
        let session =
            |id: &str, parent: Option<&str>, cost| (id.to_owned(), parent.map(str::to_owned), cost);
        let costs = [
            session("root", None, 1.0),
            session("child", Some("root"), 0.5),
            session("grandchild", Some("child"), 0.25),
            session("other", None, 8.0),
            session("orphan", Some("gone"), 4.0),
        ];
        for id in ["root", "child", "grandchild"] {
            assert_eq!(family(&costs, id), ("root", 1.75), "{id}");
        }
        assert_eq!(family(&costs, "other"), ("other", 8.0));
        assert_eq!(family(&costs, "orphan"), ("gone", 4.0));
    }

    #[test]
    fn sessions_that_name_each_other_as_parents_end_the_search() {
        let costs = [
            ("a".to_owned(), Some("b".to_owned()), 1.0),
            ("b".to_owned(), Some("a".to_owned()), 2.0),
        ];
        assert_eq!(family(&costs, "a"), ("a", 1.0));
        assert_eq!(family(&costs, "b"), ("b", 2.0));
    }
}
