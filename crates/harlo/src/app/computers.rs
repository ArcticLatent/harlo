//! Other computers, whose shared the server service Harlo follows over SSH:
//! adding one in Settings → Server follows it, and the location picker
//! offers it from then on.

// Rust guideline compliant 2026-10-09

use harlo_core::server::Location;
use harlo_core::ssh;

use super::{App, Message};
use crate::task::Task;

/// Harlo's server on its way to another computer.
#[derive(Debug)]
pub struct ServerInstall {
    /// The computer, as what follows `ssh`.
    pub target: String,
    /// How much of the program has been sent, in hundredths.
    pub sent: u8,
    /// Why it wasn't installed, once it has failed.
    pub failed: Option<String>,
    /// Whether it takes the place of a server there, which is restarted.
    pub update: bool,
    /// The copy; dropping it stops it.
    copy: Option<crate::task::Handle>,
}

impl ServerInstall {
    /// Whether the copy is still going.
    #[must_use]
    pub fn going(&self) -> bool {
        self.copy.is_some()
    }
}

/// Something that happened to the other computers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputerEvent {
    /// Install this computer's `harlo-server` on the computer followed,
    /// which has none.
    Install,
    /// Stop installing it.
    StopInstall,
    /// Put this computer's `harlo-server` in place of the one on the
    /// computer followed, and restart the server there.
    Update,
    /// The server on `target` was compared with this computer's.
    Compared {
        /// The computer.
        target: String,
        /// How they differ, when Harlo can update the one there.
        outdated: Option<ssh::Outdated>,
    },
    /// This many hundredths of it have been sent to `target`.
    Installing {
        /// The computer.
        target: String,
        /// How much has been sent, in hundredths.
        sent: u8,
    },
    /// It is installed on `target`, or why not.
    Installed {
        /// The computer.
        target: String,
        /// How it went.
        done: Result<(), String>,
    },
    /// Forget computer `n`, and stop following it.
    Remove(usize),
    /// The hosts the SSH config names, read.
    Found(Vec<String>),
    /// Add the SSH config's host `n`, and follow it.
    Follow(usize),
}

impl App {
    /// Adds `target`, what follows `ssh` to reach a computer, and follows
    /// it.
    pub(super) fn add_computer(&mut self, target: &str) -> Task<Message> {
        let target = target.trim();
        self.sheets.computer_error = None;
        if let Err(why) = ssh::words(target) {
            self.sheets.computer_error = Some(why);
            return Task::none();
        }
        if !self.preferences.computers.iter().any(|t| t == target) {
            self.preferences.computers.push(target.to_owned());
        }
        let location = Location::Ssh {
            target: target.to_owned(),
        };
        if !self.locations.contains(&location) {
            self.locations.push(location.clone());
        }
        Task::batch([self.save_preferences(), self.pick_location(location)])
    }

    /// Reads the hosts the SSH config names, for Settings → Server to
    /// offer.
    pub(super) fn load_ssh_hosts(&self) -> Task<Message> {
        let Some(path) = self.ssh_config.clone() else {
            return Task::none();
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || ssh::config_hosts(&path))
                    .await
                    .unwrap_or_default()
            },
            |hosts| Message::Sheet(super::SheetEvent::Computer(ComputerEvent::Found(hosts))),
        )
    }

    /// Compares the server on the computer followed with this computer's,
    /// for Settings → Server to offer the update.
    pub(super) fn compare_server(&mut self) -> Task<Message> {
        self.sheets.server_there = None;
        let (Location::Ssh { target }, Some(program)) = (&self.location, &self.server_program)
        else {
            return Task::none();
        };
        let (target, program) = (target.clone(), program.clone());
        Task::perform(
            async move {
                // Unknown is not outdated: nothing is offered.
                let outdated = ssh::outdated(&target, &program).await.ok().flatten();
                (target, outdated)
            },
            |(target, outdated)| {
                let event = ComputerEvent::Compared { target, outdated };
                Message::Sheet(super::SheetEvent::Computer(event))
            },
        )
    }

    /// Installs this computer's `harlo-server` on the computer followed,
    /// in place of the one there when `update`.
    fn install_server(&mut self, update: bool) -> Task<Message> {
        let Location::Ssh { target } = &self.location else {
            return Task::none();
        };
        if self
            .server_install
            .as_ref()
            .is_some_and(ServerInstall::going)
        {
            return Task::none();
        }
        let target = target.clone();
        let Some(program) = self.server_program.clone() else {
            self.server_install = Some(ServerInstall {
                target,
                sent: 0,
                failed: Some("There's no harlo-server on this computer to copy.".to_owned()),
                update,
                copy: None,
            });
            return Task::none();
        };
        let to = target.clone();
        let steps: std::pin::Pin<Box<dyn futures_util::Stream<Item = _> + Send>> = if update {
            Box::pin(ssh::update_server(&target, &program))
        } else {
            Box::pin(ssh::install_server(&target, &program))
        };
        let (task, handle) = Task::run(steps, move |step| {
            let target = to.clone();
            let event = match step {
                ssh::InstallStep::Sent(fraction) => {
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a fraction from 0 to 1, as hundredths"
                    )]
                    let sent = (fraction.clamp(0.0, 1.0) * 100.0) as u8;
                    ComputerEvent::Installing { target, sent }
                }
                ssh::InstallStep::Done(done) => ComputerEvent::Installed { target, done },
            };
            Message::Sheet(super::SheetEvent::Computer(event))
        })
        .abortable();
        self.server_install = Some(ServerInstall {
            target,
            sent: 0,
            failed: None,
            update,
            copy: Some(handle.abort_on_drop()),
        });
        task
    }

    /// Handles `event` on the other computers.
    pub(super) fn computer_event(&mut self, event: ComputerEvent) -> Task<Message> {
        match event {
            ComputerEvent::Install => self.install_server(false),
            ComputerEvent::Update => self.install_server(true),
            ComputerEvent::Compared { target, outdated } => {
                if matches!(&self.location, Location::Ssh { target: t } if *t == target) {
                    self.sheets.server_there = outdated;
                }
                Task::none()
            }
            ComputerEvent::StopInstall => {
                // Dropping the copy stops it; the other computer keeps
                // nothing of it.
                self.server_install = None;
                Task::none()
            }
            ComputerEvent::Installing { target, sent } => {
                if let Some(install) = &mut self.server_install
                    && install.target == target
                    && install.going()
                {
                    install.sent = sent;
                }
                Task::none()
            }
            ComputerEvent::Installed { target, done } => {
                let ours = self
                    .server_install
                    .as_ref()
                    .filter(|install| install.target == target && install.going());
                let Some(update) = ours.map(|install| install.update) else {
                    return Task::none();
                };
                match done {
                    Ok(()) => {
                        self.server_install = None;
                        self.sheets.server_there = None;
                        // Connect at once, not at the next try: the server
                        // is started there as it is on this computer.
                        if matches!(&self.location, Location::Ssh { target: t } if *t == target) {
                            self.status = super::Status::Connecting { attempt: 1 };
                            return self.follow_location();
                        }
                    }
                    Err(why) => {
                        self.server_install = Some(ServerInstall {
                            target,
                            sent: 0,
                            failed: Some(why),
                            update,
                            copy: None,
                        });
                    }
                }
                Task::none()
            }
            ComputerEvent::Found(hosts) => {
                self.sheets.ssh_hosts = hosts;
                Task::none()
            }
            ComputerEvent::Follow(index) => match self.sheets.ssh_hosts.get(index).cloned() {
                Some(host) => self.add_computer(&host),
                None => Task::none(),
            },
            ComputerEvent::Remove(index) => {
                let Some(target) = self.preferences.computers.get(index).cloned() else {
                    return Task::none();
                };
                if matches!(&self.location, Location::Ssh { target: here } if here == &target) {
                    return self.leave(super::leaving::AfterClose::Forget(target));
                }
                self.forget_computer(&target)
            }
        }
    }

    /// Forget a computer only after the user has resolved any unsaved file.
    pub(super) fn forget_computer(&mut self, target: &str) -> Task<Message> {
        self.preferences.computers.retain(|t| t != target);
        let gone = Location::Ssh {
            target: target.to_owned(),
        };
        self.locations.retain(|l| *l != gone);
        let save = self.save_preferences();
        if self.location != gone {
            return save;
        }
        let first = self.locations.first().cloned().unwrap_or(Location::Local);
        Task::batch([save, self.switch_location(first)])
    }
}
