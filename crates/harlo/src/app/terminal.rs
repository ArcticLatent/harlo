//! The terminals, in a strip under the center: shells opened in the current
//! session's folder.
//!
//! The rail's terminal button shows the terminals, starting one when there
//! are none, and hides them again. Hidden shells keep running; closing a
//! terminal's tab ends its shell, as does the shell exiting by itself.
//!
//! On a server on this computer the shell runs here. On a server elsewhere
//! the server runs it and the terminal connects to it; closing the tab
//! removes it from the server. Switching servers closes remote tabs, but
//! leaves local shells running.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt as _;
use futures_util::stream::{self, BoxStream};
use harlo_core::server::{Client, Pty};
use harlo_core::terminal::{self as remote, Input, Update};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::{oneshot, watch};

use super::{App, Message};
use crate::task::{Effect, Handle, Task};
use crate::term::{Screen, Signal};

/// The shell started when `$SHELL` isn't set.
const FALLBACK_SHELL: &str = "/bin/sh";

/// The terminal view's name, for focus requests.
pub const VIEW: &str = "terminal";

/// Something that happened to the terminals.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Show the terminals, starting one if there's none, or hide them.
    Toggle,
    /// Start another terminal and show it.
    New,
    /// Show terminal `id` in the strip.
    Select(u32),
    /// End terminal `id`.
    Close(u32),
    /// Terminal `id`'s screen or shell reported something.
    Signal(u32, Signal),
    /// The server started terminal `id`'s shell in the project `directory`,
    /// or couldn't.
    Started(u32, String, Result<Pty, String>),
    /// Something happened to terminal `id`'s shell on the server.
    Remote(u32, Update),
    /// The user typed these bytes into the shown terminal.
    Typed(Vec<u8>),
    /// The user pasted this text into the shown terminal.
    Paste(String),
    /// The strip has room for this many columns and lines.
    Resized(usize, usize),
    /// The user scrolled the shown terminal by this many lines, up when
    /// positive.
    Scroll(i32),
    /// The user pressed at a visible line and fractional column of the
    /// shown terminal; by word when it was a double click.
    SelectFrom {
        /// The visible line.
        line: usize,
        /// The column, with where in the cell.
        column: f32,
        /// Whether to select whole words.
        words: bool,
    },
    /// The user dragged to a visible line and fractional column.
    SelectTo(usize, f32),
}

/// One terminal and the shell in it.
#[derive(Debug)]
pub struct Shell {
    /// The terminal's number, which its tab refers to.
    pub id: u32,
    /// The title the shell gave itself, or its folder's name.
    pub title: String,
    /// The folder it started in.
    pub folder: String,
    /// The screen and the shell behind it.
    pub screen: Screen,
    /// The shell on the server, when it runs there.
    remote: Option<Remote>,
    /// What to do once it ends, for a terminal that runs a task.
    then: Option<Box<Message>>,
}

impl Shell {
    /// The server's ID for the shell, once a shell on the server started.
    #[must_use]
    pub fn pty(&self) -> Option<&str> {
        self.remote.as_ref()?.pty.as_deref()
    }
}

/// A shell the server runs.
#[derive(Debug)]
struct Remote {
    /// The server's ID for it, once started.
    pty: Option<String>,
    /// Dropping the tab tells the owning task to disconnect and delete the PTY.
    _open: oneshot::Sender<()>,
}

/// The connection and project that own one remote PTY.
struct Origin {
    client: Client,
    directory: String,
    /// A server's follower owns its SSH tunnel. Keep it through the last DELETE.
    _follower: Option<Arc<Handle>>,
    /// Keeps shutdown waiting even if the tab closed before the server replied.
    _pending: watch::Receiver<()>,
}

/// The open terminals, in the order they were started.
#[derive(Debug, Default)]
pub struct Terminals {
    shells: Vec<Shell>,
    /// Each remote task holds a receiver until its last request finishes,
    /// even when its tab is already gone.
    pending: watch::Sender<()>,
    /// The number the next terminal gets; numbers aren't reused.
    next: u32,
    /// The program to start instead of `$SHELL`, and the folder to start it
    /// in when no session is open, instead of the home folder.
    instead: Option<(String, String)>,
    /// Whether shells run on the server even when it's on this computer.
    on_server: bool,
    /// Whether the strip is shown.
    shown: bool,
    /// The terminal the strip shows.
    active: Option<u32>,
    /// The columns and lines the strip has room for, once known.
    grid: Option<(usize, usize)>,
}

impl Terminals {
    /// The open terminals.
    #[must_use]
    pub fn shells(&self) -> &[Shell] {
        &self.shells
    }

    /// The terminal with number `id`.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Shell> {
        self.shells.iter().find(|s| s.id == id)
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut Shell> {
        self.shells.iter_mut().find(|s| s.id == id)
    }

    /// The terminal the strip shows.
    #[must_use]
    pub fn active(&self) -> Option<&Shell> {
        self.active.and_then(|id| self.get(id))
    }

    fn active_mut(&mut self) -> Option<&mut Shell> {
        let id = self.active?;
        self.get_mut(id)
    }

    /// Closes remote shells without changing the numbering or the local shells.
    pub(super) fn close_remote(&mut self) {
        self.shells.retain(|shell| shell.remote.is_none());
        if self.active().is_none() {
            self.active = self.shells.last().map(|shell| shell.id);
        }
        if self.shells.is_empty() {
            self.shown = false;
        }
    }

    /// Gives pending creations and removals time to finish before the pool stops.
    pub(crate) async fn shutdown(&mut self) {
        // A server that disappeared must not hold the app open indefinitely.
        const GRACE: Duration = Duration::from_secs(3);
        self.close_remote();
        let _ = tokio::time::timeout(GRACE, self.pending.closed()).await;
    }

    /// Adds a terminal, sized to the strip, and shows it.
    fn add(&mut self, mut shell: Shell) {
        if let Some((columns, lines)) = self.grid {
            shell.screen.resize(columns, lines);
        }
        self.active = Some(shell.id);
        self.shells.push(shell);
        self.shown = true;
    }
}

/// A folder's last part, for a terminal's first title.
fn folder_name(folder: &str) -> String {
    std::path::Path::new(folder)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(folder)
        .to_owned()
}

/// Turns terminal `id`'s signals into messages.
fn signals(id: u32, receiver: UnboundedReceiver<Signal>) -> Task<Message> {
    let stream = futures_util::stream::unfold(receiver, |mut receiver| async move {
        let signal = receiver.recv().await?;
        Some((signal, receiver))
    });
    Task::stream(stream.map(move |signal| Message::Terminal(Event::Signal(id, signal))))
}

impl App {
    /// Starts `program` in terminals instead of the user's shell, in
    /// `folder` when no session is open; for tests, which must not run the
    /// user's shell or its startup files.
    #[must_use]
    pub fn terminal_shell(mut self, program: impl Into<String>, folder: impl Into<String>) -> Self {
        self.terminals.instead = Some((program.into(), folder.into()));
        self
    }

    /// Runs terminals' shells on the server even when it's on this
    /// computer, as for a server elsewhere; for tests.
    #[must_use]
    pub fn terminals_on_server(mut self) -> Self {
        self.terminals.on_server = true;
        self
    }

    /// Whether the terminals are on screen.
    #[must_use]
    pub fn terminals_shown(&self) -> bool {
        self.terminals.shown && !self.terminals.shells.is_empty() && self.maximized.is_none()
    }

    /// Applies something that happened to the terminals.
    pub(super) fn terminal_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Toggle if self.maximized.is_some() => {
                // The terminals were under the maximized panel: bring them up.
                self.maximized = None;
                self.terminals.shown = true;
                if self.terminals.shells.is_empty() {
                    return self.new_terminal(None);
                }
                return Task::effect(Effect::Focus(VIEW));
            }
            Event::Toggle if self.terminals.shells.is_empty() => return self.new_terminal(None),
            Event::Toggle => {
                self.terminals.shown = !self.terminals.shown;
                if self.terminals.shown {
                    return Task::effect(Effect::Focus(VIEW));
                }
            }
            Event::New => return self.new_terminal(None),
            Event::Select(id) if self.terminals.get(id).is_some() => {
                self.terminals.active = Some(id);
                return Task::effect(Effect::Focus(VIEW));
            }
            Event::Select(_) => {}
            Event::Close(id) => return self.end_terminal(id),
            Event::Signal(id, signal) => return self.terminal_signal(id, signal),
            Event::Started(id, _, started) => {
                let Some(remote) = self.terminals.get_mut(id).and_then(|s| s.remote.as_mut())
                else {
                    return Task::none();
                };
                match started {
                    Ok(pty) => remote.pty = Some(pty.id),
                    Err(error) => {
                        self.send_error = Some(format!("Couldn't start a terminal: {error}"));
                        return self.end_terminal(id);
                    }
                }
            }
            Event::Remote(id, Update::Output(bytes)) => {
                if let Some(shell) = self.terminals.get_mut(id) {
                    shell.screen.feed(&bytes);
                }
            }
            Event::Remote(id, Update::Ended(reason)) => {
                if self.terminals.get(id).is_none() {
                    return Task::none();
                }
                if let Some(reason) = reason {
                    self.send_error = Some(format!("The terminal's connection ended: {reason}"));
                }
                return self.end_terminal(id);
            }
            Event::Typed(bytes) => {
                if let Some(shell) = self.terminals.active_mut() {
                    shell.screen.typed(bytes);
                }
            }
            Event::Paste(text) => {
                if let Some(shell) = self.terminals.active_mut() {
                    shell.screen.paste(&text);
                }
            }
            Event::Resized(columns, lines) => {
                self.terminals.grid = Some((columns, lines));
                for shell in &mut self.terminals.shells {
                    shell.screen.resize(columns, lines);
                }
            }
            Event::Scroll(lines) => {
                if let Some(shell) = self.terminals.active_mut() {
                    shell.screen.scroll(lines);
                }
            }
            Event::SelectFrom {
                line,
                column,
                words,
            } => {
                if let Some(shell) = self.terminals.active_mut() {
                    shell.screen.select_from(line, column, words);
                }
            }
            Event::SelectTo(line, column) => {
                if let Some(shell) = self.terminals.active_mut() {
                    shell.screen.select_to(line, column);
                }
            }
        }
        Task::none()
    }

    /// Acts on what terminal `id` reported.
    fn terminal_signal(&mut self, id: u32, signal: Signal) -> Task<Message> {
        let Some(shell) = self.terminals.get_mut(id) else {
            return Task::none();
        };
        match signal {
            // The window shows the change when it shows the app next.
            Signal::Changed => {}
            Signal::Title(title) if title.trim().is_empty() => {
                shell.title = folder_name(&shell.folder);
            }
            Signal::Title(title) => shell.title = title,
            Signal::Reply(text) => shell.screen.write(text.into_bytes()),
            Signal::Exited => return self.end_terminal(id),
        }
        Task::none()
    }

    /// The folder a new terminal starts in: the open session's, else the
    /// test folder or the home folder.
    fn terminal_folder(&self) -> String {
        self.active
            .as_deref()
            .and_then(|s| self.session_folder(s))
            .or_else(|| self.terminals.instead.as_ref().map(|(_, f)| f.clone()))
            .unwrap_or_else(super::home_folder)
    }

    /// Starts a shell in a new terminal and shows it, in `folder` or the
    /// open session's: here, or on the server when it runs elsewhere.
    pub(super) fn new_terminal(&mut self, folder: Option<String>) -> Task<Message> {
        if self.terminals.on_server || !self.location.is_local() {
            return self.new_remote_terminal(folder);
        }
        let program = match &self.terminals.instead {
            Some((program, _)) => program.clone(),
            None => std::env::var("SHELL")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| FALLBACK_SHELL.to_owned()),
        };
        let folder = folder.unwrap_or_else(|| self.terminal_folder());
        let id = self.terminals.next;
        let (screen, receiver) = match Screen::local(&program, Vec::new(), &folder, id) {
            Ok(started) => started,
            Err(error) => {
                self.send_error = Some(format!("Couldn't start a terminal: {error}"));
                return Task::none();
            }
        };
        self.terminals.next += 1;
        self.terminals.add(Shell {
            id,
            title: folder_name(&folder),
            folder,
            screen,
            remote: None,
            then: None,
        });
        Task::batch([signals(id, receiver), Task::effect(Effect::Focus(VIEW))])
    }

    /// Runs `program` with `args` in a new terminal on this computer, titled
    /// `title`, shows it, and sends `then` once it ends.
    ///
    /// For tasks the user starts from Settings, such as signing in.
    pub(crate) fn run_in_terminal(
        &mut self,
        title: &str,
        program: &str,
        args: Vec<String>,
        then: Message,
    ) -> Task<Message> {
        let folder = self.home.clone();
        let id = self.terminals.next;
        let (screen, receiver) = match Screen::local(program, args, &folder, id) {
            Ok(started) => started,
            Err(error) => {
                self.send_error = Some(format!("Couldn't start a terminal: {error}"));
                return Task::none();
            }
        };
        self.terminals.next += 1;
        self.terminals.add(Shell {
            id,
            title: title.to_owned(),
            folder,
            screen,
            remote: None,
            then: Some(Box::new(then)),
        });
        Task::batch([signals(id, receiver), Task::effect(Effect::Focus(VIEW))])
    }

    /// Asks the server for a shell in `folder` or the current one, and
    /// opens its terminal, which connects once the shell has started.
    fn new_remote_terminal(&mut self, folder: Option<String>) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            self.send_error = Some("Couldn't start a terminal: not connected.".to_owned());
            return Task::none();
        };
        let directory = folder.unwrap_or_else(|| self.folder());
        let program = self.terminals.instead.as_ref().map(|(p, _)| p.clone());
        let id = self.terminals.next;
        self.terminals.next += 1;
        let (screen, receiver, input) = Screen::remote();
        let (open, closed) = oneshot::channel();
        self.terminals.add(Shell {
            id,
            title: folder_name(&directory),
            folder: directory.clone(),
            screen,
            then: None,
            remote: Some(Remote {
                pty: None,
                _open: open,
            }),
        });
        let origin = Origin {
            client,
            directory,
            _follower: self.following.clone(),
            _pending: self.terminals.pending.subscribe(),
        };
        let run = stream::once(run_remote(origin, program, id, input, closed)).flatten();
        Task::batch([
            Task::stream(run),
            signals(id, receiver),
            Task::effect(Effect::Focus(VIEW)),
        ])
    }

    /// Ends a terminal: its tab closes and its shell stops, here or on the
    /// server.
    fn end_terminal(&mut self, id: u32) -> Task<Message> {
        let Some(index) = self.terminals.shells.iter().position(|s| s.id == id) else {
            return Task::none();
        };
        let mut shell = self.terminals.shells.remove(index);
        let then = shell
            .then
            .take()
            .map_or_else(Task::none, |m| Task::done(*m));
        let mut focus = Task::none();
        if self.terminals.active == Some(id) {
            // The neighbour takes its place.
            let next = index.min(self.terminals.shells.len().saturating_sub(1));
            self.terminals.active = self.terminals.shells.get(next).map(|s| s.id);
            // The keyboard doesn't go with the terminal: it moves to the
            // neighbour, or back to the message, so window keys still work.
            if self.terminals.shown {
                let target = if self.terminals.active.is_some() {
                    VIEW
                } else {
                    crate::ids::COMPOSER_TEXT
                };
                focus = Task::effect(Effect::Focus(target));
            }
        }
        if self.terminals.shells.is_empty() {
            self.terminals.shown = false;
        }
        Task::batch([then, focus])
    }
}

/// Owns a PTY from its creation through removal, independently of the window's selection.
async fn run_remote(
    origin: Origin,
    program: Option<String>,
    id: u32,
    typed: UnboundedReceiver<Input>,
    mut closed: oneshot::Receiver<()>,
) -> BoxStream<'static, Message> {
    if !matches!(closed.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
        return stream::empty().boxed();
    }
    // Once sent, the request must run to completion: even a closed tab
    // needs the server's ID to clean up the shell it started.
    let directory = &origin.directory;
    let started = origin
        .client
        .create_pty(directory, directory, program.as_deref())
        .await;
    let pty = match started {
        Ok(pty) => pty,
        Err(error) => {
            let failed = Event::Started(id, origin.directory, Err(error.to_string()));
            return stream::iter([Message::Terminal(failed)]).boxed();
        }
    };
    let input = stream::unfold(typed, |mut typed| async move {
        let item = typed.recv().await?;
        Some((item, typed))
    });
    let key = pty.id.clone();
    let updates = remote::follow(origin.client.clone(), directory.clone(), key.clone(), input);
    let ready = Event::Started(id, directory.clone(), Ok(pty));
    let connected =
        stream::iter([ready]).chain(updates.map(move |update| Event::Remote(id, update)));
    let remove = stream::once(async move {
        // A shell that exited may already be gone. A stalled DELETE must
        // not keep a former server's follower and SSH tunnel open forever.
        const REMOVE_WAIT: Duration = Duration::from_secs(10);
        let request = origin.client.remove_pty(&origin.directory, &key);
        let _ = tokio::time::timeout(REMOVE_WAIT, request).await;
        drop(origin);
        stream::empty()
    });
    connected
        .take_until(closed)
        .map(Message::Terminal)
        .chain(remove.flatten())
        .boxed()
}
