//! Removes what undo no longer needs.
//!
//! Each project's files are recorded around every step of its sessions, in
//! a repository of the server's own (see `harlo_engine::snapshot`). Once a
//! day, what no session's messages name any more goes: a deleted session's
//! files, and a repository no session is left for.

// Rust guideline compliant 2026-10-09

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use harlo_engine::snapshot::Shadow;

use crate::server::{Server, lock};

/// How long after the server starts the first look is: the start has
/// enough to do.
const FIRST: Duration = Duration::from_mins(10);

/// How often to look.
const EVERY: Duration = Duration::from_hours(24);

/// How long until the next look when an agent was at work in a project.
const AGAIN: Duration = Duration::from_hours(1);

/// Whether nothing in `folder` was recorded within the last day.
fn untouched(folder: &Path) -> bool {
    std::fs::metadata(folder.join("index"))
        .or_else(|_| std::fs::metadata(folder))
        .and_then(|meta| meta.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|since| since > EVERY))
}

impl Server {
    /// Starts removing, once a day, the recorded files no session needs.
    pub fn start_tidying(self: &Arc<Self>) {
        let server = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(FIRST).await;
            loop {
                let next = if server.tidy_snapshots().await {
                    EVERY
                } else {
                    AGAIN
                };
                tokio::time::sleep(next).await;
            }
        });
    }

    /// Removes the recorded files no session names; whether every project
    /// had its turn. One an agent works in keeps everything for now.
    pub(crate) async fn tidy_snapshots(self: &Arc<Self>) -> bool {
        let server = Arc::clone(self);
        let read = tokio::task::spawn_blocking(move || server.named_snapshots()).await;
        let (projects, named) = match read {
            Ok(Ok(read)) => read,
            Ok(Err(e)) => {
                tracing::warn!(name: "snapshot.tidy.unread", error = %e, "couldn't read which snapshots are used");
                return false;
            }
            Err(_) => return false,
        };
        let Ok(folders) = std::fs::read_dir(&self.snapshots) else {
            return true;
        };
        let mut all = true;
        for folder in folders.flatten().filter(|f| f.path().join("HEAD").exists()) {
            let key = folder.file_name().to_string_lossy().into_owned();
            let done = match projects.get(&key) {
                Some(directory) => self.tidy_project(directory, named.clone()).await,
                None => tidy_left(&folder.path(), &named).await.map(|()| true),
            };
            match done {
                Ok(done) => all &= done,
                Err(why) => {
                    tracing::warn!(name: "snapshot.tidy.failed", folder = %folder.path().display(), why, "couldn't remove old snapshots");
                }
            }
        }
        all
    }

    /// The projects files are recorded for, by the name of the folder they
    /// are in, and the snapshots any session names.
    fn named_snapshots(
        &self,
    ) -> Result<(BTreeMap<String, String>, HashSet<String>), rusqlite::Error> {
        let sessions = self.store.sessions()?;
        let mut projects: BTreeMap<String, String> = self
            .recorded()
            .into_iter()
            .map(|directory| (Self::shadow_key(&directory), directory))
            .collect();
        let mut named = HashSet::new();
        for session in &sessions {
            let directory = &session.location.directory;
            projects
                .entry(Self::shadow_key(directory))
                .or_insert_with(|| directory.clone());
            named.extend(self.store.snapshots(&session.id)?);
        }
        Ok((projects, named))
    }

    /// Removes the recorded files of the project in `directory` that none
    /// of the snapshots `named` hold; false when an agent works there.
    async fn tidy_project(
        &self,
        directory: &str,
        mut named: HashSet<String>,
    ) -> Result<bool, String> {
        let shadow = self.shadow(directory);
        // From here on no step can begin there: it would record the files.
        let still = shadow.hold().await;
        let here: Vec<String> = self
            .store
            .sessions()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|s| s.location.directory == directory)
            .map(|s| s.id)
            .collect();
        {
            let live = lock(&self.live);
            let works = |id: &String| live.runs.contains_key(id) || live.undoing.contains_key(id);
            if here.iter().any(works) {
                return Ok(false);
            }
        }
        // (What a step stored since the first look.)
        for id in &here {
            named.extend(self.store.snapshots(id).map_err(|e| e.to_string())?);
        }
        still.prune(&named).await?;
        Ok(true)
    }
}

/// Removes what none of the snapshots `named` hold from `folder`, the
/// recorded files of a project no session is in any more; all of it when
/// that's everything.
async fn tidy_left(folder: &Path, named: &HashSet<String>) -> Result<(), String> {
    // (Its project's folder isn't known, and none is needed to remove.)
    let shadow = Shadow::new(folder, folder);
    let held = shadow.hold().await.prune(named).await?;
    if held == 0 && untouched(folder) {
        std::fs::remove_dir_all(folder).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use harlo_engine::Message;

    use super::*;

    /// Makes everything in `folder` two days old.
    fn age(folder: &Path) {
        let then = std::time::SystemTime::now() - Duration::from_hours(48);
        for entry in std::fs::read_dir(folder).expect("listed").flatten() {
            let path = entry.path();
            if path.is_dir() {
                age(&path);
            } else {
                let file = std::fs::File::open(&path).expect("opened");
                file.set_modified(then).expect("aged");
            }
        }
    }

    #[tokio::test]
    async fn a_deleted_sessions_files_go_and_the_others_stay() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let folder = scratch.path();
        let store = folder.join("data/snapshot");
        let config = harlo_engine::Config::load(folder).expect("no configuration is a valid one");
        let server = Arc::new(Server::new(
            crate::Store::in_memory().expect("a store"),
            config,
            folder,
            None,
            crate::PhoneHost::new(None, folder.join("phone.json")),
            store.clone(),
            Vec::new(),
        ));
        let project = |name: &str| {
            let project = folder.join(name);
            std::fs::create_dir_all(&project).expect("a project");
            project.to_str().expect("utf-8").to_owned()
        };
        // A step in a session of its own that wrote `text`.
        let step = async |directory: &str, text: &str| {
            let session = server.create_session(directory).await.expect("a session");
            std::fs::write(Path::new(directory).join("a.txt"), text).expect("written");
            let tree = server.shadow(directory).track().await.expect("tracked");
            let message = serde_json::json!({
                "type": "assistant", "id": format!("msg_{}", session.id), "agent": "build",
                "model": { "id": "m", "providerID": "p" }, "time": { "created": 1 },
                "content": [], "cost": 0.0, "tokens": harlo_engine::Tokens::default(),
                "snapshot": { "start": tree, "files": [] },
            });
            let message: Message = serde_json::from_value(message).expect("a message");
            server
                .store
                .put_message(&session.id, &message)
                .expect("stored");
            (session.id, tree)
        };
        let (kept, left) = (project("kept"), project("left"));
        let (first, gone) = step(&kept, "one\n").await;
        let (second, stays) = step(&kept, "two\n").await;
        step(&kept, "three\n").await;
        let (alone, _) = step(&left, "one\n").await;
        let has = async |tree: &str| server.shadow(&kept).changed(tree, tree).await.is_ok();
        for id in [&first, &alone] {
            server.store.delete_session(id).expect("deleted");
        }
        age(&store);

        // Nothing goes while an agent works in the project.
        lock(&server.live).undoing.insert(second.clone(), false);
        assert!(!server.tidy_snapshots().await);
        assert!(has(&gone).await && has(&stays).await);

        lock(&server.live).undoing.clear();
        assert!(server.tidy_snapshots().await);
        assert!(!has(&gone).await, "the deleted session's files are gone");
        assert!(has(&stays).await, "the other's can still be undone");
        assert!(store.join(Server::shadow_key(&kept)).exists());
    }

    #[tokio::test]
    async fn a_project_without_sessions_leaves_nothing() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let (work, store) = (scratch.path().join("work"), scratch.path().join("store"));
        std::fs::create_dir_all(&work).expect("made");
        std::fs::write(work.join("a.txt"), "one\n").expect("written");
        let tree = Shadow::new(&store, &work).track().await.expect("tracked");

        let none = HashSet::new();
        tidy_left(&store, &none).await.expect("looked");
        assert!(store.exists(), "it's from today");
        age(&store);
        // (A session that moved elsewhere can still name it.)
        tidy_left(&store, &HashSet::from([tree]))
            .await
            .expect("looked");
        assert!(store.exists(), "a session names it");
        age(&store);
        tidy_left(&store, &none).await.expect("removed");
        assert!(!store.exists());
    }
}
