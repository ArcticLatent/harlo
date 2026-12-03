//! Harlo updating itself: a look for its newest release at start and every
//! few hours, a notification and a card in the window's corner when one is
//! out, and Update, on the card or in Settings → General, which downloads
//! it, checks it against the release's signed manifest and installs it,
//! then Restart.
//!
//! Only a Harlo installed from a package or an AppImage updates; one built
//! from source never looks. After an update, the server on this computer
//! still runs the old version until the user restarts it from the same
//! place.

// Rust guideline compliant 2026-10-09

use std::time::Duration;

use futures_util::StreamExt as _;
use harlo_core::download::{Download, Fetch};
use harlo_core::updates::{self, InstallError, InstallKind, Release};

use super::{App, Message};
use crate::task::{Effect, Task};

/// How long after Harlo opens it first looks for an update.
const FIRST_LOOK: Duration = Duration::from_secs(6);

/// How often it looks again.
const LOOK_EVERY: Duration = Duration::from_hours(6);

/// How much of what's new Settings shows; the rest is on the releases page.
const NOTES_SHOWN: usize = 320;

/// This Harlo's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where Harlo's own update stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Phase {
    /// Not looked yet.
    #[default]
    Idle,
    /// Looking.
    Checking,
    /// This is the newest version.
    Current,
    /// A newer release is out, with what's new in it, in short.
    Found {
        /// The release.
        release: Release,
        /// What's new, as plain lines; empty until read.
        notes: String,
    },
    /// Downloading it: how far, from 0 to 1.
    Downloading(f64),
    /// The package manager is installing it.
    Installing,
    /// It's installed; restarting Harlo starts it.
    Installed(String),
    /// Looking, downloading or installing failed.
    Failed(InstallError),
}

/// Harlo's own updates.
#[derive(Debug, Clone, Default)]
pub struct Updates {
    /// How this Harlo was installed: only the running app sets it, so tests
    /// and a Harlo built from source never look.
    pub kind: Option<InstallKind>,
    /// Where the update stands.
    pub phase: Phase,
    /// Whether the last look was asked for with Check now, so its result
    /// shows even when nothing is new.
    asked: bool,
    /// The version being downloaded or installed.
    downloading: Option<String>,
    /// Where its download goes.
    file: Option<std::path::PathBuf>,
    /// The version whose card was put away: it stays away until Harlo
    /// starts again or a newer one is out.
    put_away: Option<String>,
    /// Whether restarting the server is under way, or why it failed.
    pub server: ServerRestart,
}

/// Restarting the server on this computer after an update.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ServerRestart {
    /// Not asked for.
    #[default]
    Idle,
    /// Stopping it and starting it again.
    Restarting,
    /// It didn't restart, and why.
    Failed(String),
}

/// Something that happened to Harlo's update.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateEvent {
    /// Look for a newer release; `asked` when the user pressed Check now.
    Check {
        /// Pressed rather than timed.
        asked: bool,
    },
    /// The release found, or why none could be read.
    Checked(Result<Release, String>),
    /// What's new up to `version`, in short.
    Notes {
        /// The release the notes are for.
        version: String,
        /// The notes; empty when they couldn't be read.
        text: String,
    },
    /// Download and install the release found.
    Install,
    /// A step of the download.
    Downloaded(Download),
    /// The package manager finished, or why it failed.
    Installed(Result<(), InstallError>),
    /// Quit and start the installed Harlo.
    Restart,
    /// The installed Harlo is set to start once this one has quit, or why
    /// it couldn't be.
    Relaunching(Result<(), String>),
    /// Stop the server on this computer and start the new one.
    RestartServer,
    /// The server restarted, or why not.
    ServerRestarted(Result<(), String>),
    /// The notification about a new release was clicked, or the card's
    /// Settings button.
    NoticeClicked,
    /// Put the card about the update away.
    HideCard,
}

/// The card in the window's corner while an update is out: what it says,
/// and where the update stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// What happened, such as "Harlo 2.3.0 is out".
    pub title: String,
    /// A line under it.
    pub detail: String,
    /// Where the update stands, which picks the card's button or bar.
    pub step: CardStep,
}

/// Where the update on the card stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CardStep {
    /// Found: its button downloads and installs it.
    Found,
    /// Downloading, this far from 0 to 1.
    Downloading(f64),
    /// The package manager is installing it, for as long as it takes.
    Installing,
    /// Installed: its button quits and starts the new Harlo.
    Installed,
    /// It failed: its button opens Settings → General, which says more.
    Failed,
}

impl App {
    /// Whether Harlo looks for updates: installed from a package or an
    /// AppImage, and the switch is on.
    #[must_use]
    pub fn checks_updates(&self) -> bool {
        self.updates.kind.is_some() && self.preferences.check_updates
    }

    /// A look soon after start, then every few hours, while Harlo updates.
    pub(super) fn update_timer(&self) -> Task<Message> {
        if self.updates.kind.is_none() {
            return Task::none();
        }
        let looks = futures_util::stream::unfold(FIRST_LOOK, |wait| async move {
            tokio::time::sleep(wait).await;
            Some((
                Message::Update(UpdateEvent::Check { asked: false }),
                LOOK_EVERY,
            ))
        });
        Task::stream(looks)
    }

    /// Applies something that happened to Harlo's update.
    pub(super) fn update_event(&mut self, event: UpdateEvent) -> Task<Message> {
        match event {
            UpdateEvent::Check { asked } => self.look_for_update(asked),
            UpdateEvent::Checked(found) => self.found(found),
            UpdateEvent::Notes { version, text } => {
                if let Phase::Found { release, notes } = &mut self.updates.phase
                    && release.version == version
                {
                    *notes = updates::excerpt(&text, NOTES_SHOWN);
                }
                Task::none()
            }
            UpdateEvent::Install => self.download_update(),
            UpdateEvent::Downloaded(step) => self.downloaded(step),
            UpdateEvent::Installed(result) => {
                self.updates.phase = match result {
                    Ok(()) => Phase::Installed(self.found_version().unwrap_or_default()),
                    Err(e) => Phase::Failed(e),
                };
                Task::none()
            }
            // Starting a program is a task's work, like every other thing
            // Harlo does outside itself: a window driven without its tasks
            // starts none.
            UpdateEvent::Restart => match updates::this_program() {
                Some(program) => Task::perform(
                    async move { updates::relaunch_after_exit(&program).map_err(|e| e.to_string()) },
                    |result| Message::Update(UpdateEvent::Relaunching(result)),
                ),
                None => Task::effect(Effect::Quit),
            },
            UpdateEvent::Relaunching(Ok(())) => Task::effect(Effect::Quit),
            UpdateEvent::Relaunching(Err(why)) => {
                self.updates.phase = Phase::Failed(InstallError {
                    message: format!("Couldn't start the new Harlo: {why}"),
                    manual: None,
                });
                Task::none()
            }
            UpdateEvent::RestartServer => {
                self.updates.server = ServerRestart::Restarting;
                Task::perform(harlo_core::server::restart_local(), |result| {
                    Message::Update(UpdateEvent::ServerRestarted(result))
                })
            }
            UpdateEvent::ServerRestarted(result) => {
                self.updates.server = match result {
                    Ok(()) => ServerRestart::Idle,
                    Err(why) => ServerRestart::Failed(why),
                };
                Task::none()
            }
            UpdateEvent::NoticeClicked => {
                // Opens Settings, or shows General in it: never closes it.
                let general = super::Section::General;
                let event = if self.sheets.open == Some(super::Sheet::Settings) {
                    super::SheetEvent::Section(general)
                } else {
                    super::SheetEvent::Open(general)
                };
                Task::batch([
                    Task::effect(Effect::Raise),
                    self.update(Message::Sheet(event)),
                ])
            }
            UpdateEvent::HideCard => {
                self.updates.put_away = self.found_version();
                Task::none()
            }
        }
    }

    /// The card in the window's corner about the update, while one is out
    /// and the card wasn't put away.
    ///
    /// It follows the update from being found to being installed, and
    /// says when installing it failed; a failed look shows only in
    /// Settings.
    #[must_use]
    pub fn update_card(&self) -> Option<Card> {
        let version = self.found_version()?;
        if self.updates.put_away.as_deref() == Some(version.as_str()) {
            return None;
        }
        let card = |title: String, detail: &str, step| Card {
            title,
            detail: detail.to_owned(),
            step,
        };
        let updating = format!("Updating to Harlo {version}");
        Some(match &self.updates.phase {
            Phase::Found { .. } => card(
                format!("Harlo {version} is out"),
                &format!("You have {VERSION}."),
                CardStep::Found,
            ),
            Phase::Downloading(fraction) => card(
                updating,
                &format!("Downloading… {}%", (fraction * 100.0).round()),
                CardStep::Downloading(*fraction),
            ),
            Phase::Installing => card(
                updating,
                "Installing… Your password may be asked for.",
                CardStep::Installing,
            ),
            Phase::Installed(_) => card(
                format!("Harlo {version} is installed"),
                "Restart Harlo to use it.",
                CardStep::Installed,
            ),
            Phase::Failed(failed) => card(
                "Harlo wasn't updated".to_owned(),
                &failed.message,
                CardStep::Failed,
            ),
            Phase::Idle | Phase::Checking | Phase::Current => return None,
        })
    }

    /// The version of the release found or being installed.
    fn found_version(&self) -> Option<String> {
        match &self.updates.phase {
            Phase::Found { release, .. } => Some(release.version.clone()),
            _ => self.updates.downloading.clone(),
        }
    }

    /// Looks for a newer release, unless something's under way.
    fn look_for_update(&mut self, asked: bool) -> Task<Message> {
        if self.updates.kind.is_none() || !asked && !self.preferences.check_updates {
            return Task::none();
        }
        if matches!(
            self.updates.phase,
            Phase::Checking | Phase::Downloading(_) | Phase::Installing | Phase::Installed(_)
        ) {
            return Task::none();
        }
        self.updates.asked = asked;
        // A look after a failed install starts afresh: its card is gone.
        self.updates.downloading = None;
        self.updates.phase = Phase::Checking;
        Task::perform(updates::latest(), |found| {
            Message::Update(UpdateEvent::Checked(found))
        })
    }

    /// Takes what a look found: a newer release, with its notes to read and
    /// a notification the first time it's seen; or nothing new.
    fn found(&mut self, found: Result<Release, String>) -> Task<Message> {
        let asked = std::mem::take(&mut self.updates.asked);
        let release = match found {
            Ok(release) => release,
            Err(message) => {
                // A failed timed look stays quiet: the next one tries again.
                self.updates.phase = if asked {
                    Phase::Failed(InstallError {
                        message,
                        manual: None,
                    })
                } else {
                    Phase::Idle
                };
                return Task::none();
            }
        };
        if !updates::newer(&release.version, VERSION) {
            self.updates.phase = Phase::Current;
            return Task::none();
        }
        let version = release.version.clone();
        self.updates.phase = Phase::Found {
            release,
            notes: String::new(),
        };
        let notes = {
            let version = version.clone();
            Task::perform(
                async move {
                    let text = updates::changes(VERSION, &version)
                        .await
                        .unwrap_or_default();
                    (version, text)
                },
                |(version, text)| Message::Update(UpdateEvent::Notes { version, text }),
            )
        };
        if self.preferences.update_announced == version {
            return notes;
        }
        self.preferences.update_announced.clone_from(&version);
        Task::batch([notes, self.save_preferences(), self.announce(&version)])
    }

    /// The notification that a new Harlo is out; a click opens Settings.
    fn announce(&self, version: &str) -> Task<Message> {
        if !self.notices.enabled {
            return Task::none();
        }
        let title = format!("Harlo {version} is out");
        let body = "Update it from Settings → General.".to_owned();
        let clicked = async move { super::notices::show(&title, &body).await };
        Task::stream(
            futures_util::stream::once(clicked).filter_map(|clicked| async move {
                clicked.then_some(Message::Update(UpdateEvent::NoticeClicked))
            }),
        )
    }

    /// Downloads the release found for how this Harlo was installed.
    fn download_update(&mut self) -> Task<Message> {
        let (Some(kind), Phase::Found { release, .. }) = (&self.updates.kind, &self.updates.phase)
        else {
            return Task::none();
        };
        let Some(asset) = release.asset(kind).cloned() else {
            self.updates.phase = Phase::Failed(InstallError {
                message: "This release has no file for this kind of install.".to_owned(),
                manual: None,
            });
            return Task::none();
        };
        // Only the file name: the manifest is signed, but a name is all it needs.
        let Some(name) = std::path::Path::new(&asset.name).file_name() else {
            self.updates.phase = Phase::Failed(InstallError {
                message: "The release's file has no name.".to_owned(),
                manual: None,
            });
            return Task::none();
        };
        let file = updates::folder().join(name);
        self.updates.downloading = Some(release.version.clone());
        self.updates.file = Some(file.clone());
        self.updates.phase = Phase::Downloading(0.0);
        let steps = Fetch {
            url: asset.download_url,
            path: file,
            size: 0,
            sha256: Some(asset.sha256),
        }
        .download();
        Task::stream(steps.map(|step| Message::Update(UpdateEvent::Downloaded(step))))
    }

    /// Takes a step of the download; once it's whole and checked, installs it.
    fn downloaded(&mut self, step: Download) -> Task<Message> {
        match step {
            Download::Progress(fraction) => {
                if matches!(self.updates.phase, Phase::Downloading(_)) {
                    self.updates.phase = Phase::Downloading(fraction);
                }
                Task::none()
            }
            Download::Done(Err(message)) => {
                self.updates.phase = Phase::Failed(InstallError {
                    message,
                    manual: None,
                });
                Task::none()
            }
            Download::Done(Ok(())) => {
                let (Some(kind), Some(file)) =
                    (self.updates.kind.clone(), self.updates.file.clone())
                else {
                    return Task::none();
                };
                self.updates.phase = Phase::Installing;
                Task::perform(
                    async move { updates::install(&kind, &file).await },
                    |result| Message::Update(UpdateEvent::Installed(result)),
                )
            }
        }
    }

    /// The version of the server on this computer, when it's older than
    /// this Harlo: an update installed while it ran.
    #[must_use]
    pub fn server_behind(&self) -> Option<String> {
        if !self.location.is_local() {
            return None;
        }
        let super::Status::Connected { version, .. } = &self.status else {
            return None;
        };
        updates::newer(VERSION, version).then(|| version.clone())
    }
}
