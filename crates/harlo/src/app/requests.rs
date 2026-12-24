//! Ownership of asynchronous reads, including replies already queued for the window.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{Answer, App, EventKind, Fetch, Message};
use crate::task::{Handle, Task};

/// How long a read that follows a live event waits before it's asked for.
///
/// Events come in bursts: a prompt that's taken is renamed, delivered and
/// started within a few milliseconds. One read after the burst answers for all
/// of it. Less than a frame, so nothing shows later for it.
const BURST: Duration = Duration::from_millis(10);

/// When a read is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    /// Straight away: someone waits for it.
    Now,
    /// After the burst of live events that it follows.
    Settled,
}

/// Independent reads. A later request replaces only the same resource.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Read {
    /// Resolves the most recently requested exact scheduled result.
    ScheduledResult,
    ScheduleList,
    ScheduleRuns,
    ScheduleTelegram,
    SchedulePreview,
    Workspace(Fetch),
    Recent(String),
    Earlier(String),
    Goal(String),
    Jobs(String),
    Directory(String, String),
    Search,
    Catalog(String),
    Commands(String),
    Resources(String),
    Context,
    Changes,
    Count,
    Windows,
}

/// Identifies one response even across closing and reopening the same tab.
#[derive(Debug, Clone)]
pub struct Receipt {
    read: Read,
    revision: u64,
}

/// A read on its way.
#[derive(Debug)]
struct Pending {
    revision: u64,
    /// Whether the server was asked; until then the answer is sure to have
    /// what happened meanwhile.
    asked: Arc<AtomicBool>,
    _task: Handle,
}

#[derive(Debug, Default)]
pub(super) struct Requests {
    next: u64,
    pending: HashMap<Read, Pending>,
    pub(super) connection: u64,
    pub(super) follower: u64,
}

impl Requests {
    /// Only for single-result reads. Never abort writes or resource cleanup.
    pub(super) fn latest(&mut self, read: Read, task: Task<Message>) -> Task<Message> {
        self.read(When::Now, read, task)
    }

    /// Asks for `read` with `task`, in place of one on its way, unless that
    /// one answers just as well because the server wasn't asked yet.
    pub(super) fn read(&mut self, when: When, read: Read, task: Task<Message>) -> Task<Message> {
        if when == When::Settled && self.waits(&read) {
            return Task::none();
        }
        self.cancel(&read);
        if task.is_none() {
            return task;
        }
        let asked = Arc::new(AtomicBool::new(when == When::Now));
        let task = match when {
            When::Now => task,
            When::Settled => {
                let asked = Arc::clone(&asked);
                task.after(async move {
                    tokio::time::sleep(BURST).await;
                    asked.store(true, Ordering::Release);
                })
            }
        };
        self.next += 1;
        let receipt = Receipt {
            read: read.clone(),
            revision: self.next,
        };
        let (task, handle) = task.abortable();
        self.pending.insert(
            read,
            Pending {
                revision: self.next,
                asked,
                _task: handle.abort_on_drop(),
            },
        );
        task.map(move |message| Message::Response(receipt.clone(), Box::new(message)))
    }

    /// Whether `read` is about to be asked for, but wasn't yet.
    pub(super) fn waits(&self, read: &Read) -> bool {
        (self.pending.get(read)).is_some_and(|pending| !pending.asked.load(Ordering::Acquire))
    }

    pub(super) fn accept(&mut self, receipt: &Receipt) -> bool {
        if self
            .pending
            .get(&receipt.read)
            .is_some_and(|pending| pending.revision == receipt.revision)
        {
            self.cancel(&receipt.read);
            return true;
        }
        false
    }

    pub(super) fn cancel(&mut self, read: &Read) -> bool {
        self.pending.remove(read).is_some()
    }

    // A snapshot already on its way may predate a live change. Refresh only
    // that pending list: dropping it outright could lose the other entries.
    pub(super) fn refresh_pending(&self, kind: &EventKind, fetches: &mut Vec<Fetch>) {
        let Some(session) = kind.session_id() else {
            return;
        };
        let fetch = match kind {
            EventKind::InboxAdded { .. }
            | EventKind::InboxRemoved { .. }
            | EventKind::InboxDeliveryChanged { .. } => Fetch::Inbox(session.to_owned()),
            EventKind::FormCreated(_) | EventKind::FormSettled { .. } => {
                Fetch::Forms(session.to_owned())
            }
            EventKind::PermissionAsked(_) | EventKind::PermissionReplied { .. } => {
                Fetch::Permissions(session.to_owned())
            }
            EventKind::ModelSelected { .. }
            | EventKind::AgentSelected { .. }
            | EventKind::SessionRenamed { .. }
            | EventKind::SessionPermissions { .. } => Fetch::Session(session.to_owned()),
            _ => return,
        };
        if !fetches.contains(&fetch) && self.pending.contains_key(&Read::Workspace(fetch.clone())) {
            fetches.push(fetch);
        }
    }

    pub(super) fn forget_catalogs(&mut self) {
        self.pending.retain(|read, _| {
            !matches!(
                read,
                Read::Catalog(_) | Read::Commands(_) | Read::Resources(_)
            )
        });
    }

    pub(super) fn close(&mut self, id: &str) {
        self.pending.retain(|read, _| match read {
            Read::Recent(session)
            | Read::Earlier(session)
            | Read::Jobs(session)
            | Read::Goal(session)
            | Read::Workspace(
                Fetch::Inbox(session)
                | Fetch::Permissions(session)
                | Fetch::Forms(session)
                | Fetch::Children(session),
            ) => session != id,
            _ => true,
        });
    }

    /// Side effects can finish, but must not update a different connection.
    pub(super) fn scoped(&self, task: Task<Message>) -> Task<Message> {
        let connection = self.connection;
        task.map(move |message| Message::OnConnection(connection, Box::new(message)))
    }
}

impl App {
    pub(super) fn invalidate_connection(&mut self) {
        self.requests.connection += 1;
        self.requests.pending.clear();
        self.sheets.telegram = super::telegram::Telegram::default();
        // (Its answer no longer comes.)
        self.sheets.approvals.busy = false;
        self.sheets.schedules.reading_runs = false;
        self.sheets.schedules.refresh_runs = false;
        self.sheets.schedules.telegram = super::schedules::Notices::default();
        if matches!(self.sheets.schedules.timing, super::Load::Loading) {
            self.sheets.schedules.timing = super::Load::Idle;
        }
        self.browser.withdraw_agents();
        self.desktop.withdraw();
        for timeline in self.timelines.values_mut() {
            timeline.earlier_failed();
        }
        self.context = super::ContextView::default();
        self.windows = super::Windows::default();
        self.reset_changes_loads();
        self.files_stale();
        self.answering.clear();
        self.undos.interrupt();
        for aside in self.per_session.asides.values_mut().flatten() {
            if aside.answer == Answer::Waiting {
                aside.answer = Answer::Failed("The connection was interrupted.".into());
            }
        }
        for file in &mut self.fs.open {
            file.request = 0;
            if let super::FileBody::Text(text) = &mut file.body
                && text.saving
            {
                text.saving = false;
                text.close_after_save = false;
                text.error = Some("The connection changed before the save was confirmed.".into());
            }
        }
        self.invalidate_search();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use futures_util::StreamExt as _;

    use super::*;

    /// A read that counts how often the server would have been asked.
    fn read(asked: &Arc<AtomicUsize>) -> Task<Message> {
        let asked = Arc::clone(asked);
        Task::future(async move {
            asked.fetch_add(1, Ordering::Relaxed);
            Message::ClosePicker
        })
    }

    #[tokio::test]
    async fn a_burst_of_events_asks_once_and_a_later_one_again() {
        let mut requests = Requests::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let first = requests.read(When::Settled, Read::Context, read(&asked));
        assert!(requests.waits(&Read::Context));
        for _ in 0..3 {
            let again = requests.read(When::Settled, Read::Context, read(&asked));
            assert!(again.is_none(), "the first one sees this too");
        }
        // Another resource isn't held up.
        assert!(
            !requests
                .read(When::Settled, Read::Count, read(&asked))
                .is_none()
        );
        let answers: Vec<_> = first.into_stream().expect("a read").collect().await;
        assert_eq!((answers.len(), asked.load(Ordering::Relaxed)), (1, 1));

        // The server was asked, so its answer may be from before this one.
        assert!(!requests.waits(&Read::Context));
        let later = requests.read(When::Settled, Read::Context, read(&asked));
        let _: Vec<_> = later.into_stream().expect("a read").collect().await;
        assert_eq!(asked.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn someone_waiting_takes_the_place_of_a_read_that_waits() {
        let mut requests = Requests::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let waiting = requests.read(When::Settled, Read::Context, read(&asked));
        let now = requests.latest(Read::Context, read(&asked));
        assert!(!requests.waits(&Read::Context));
        let _: Vec<_> = now.into_stream().expect("a read").collect().await;
        let _: Vec<_> = waiting.into_stream().expect("a read").collect().await;
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }
}
