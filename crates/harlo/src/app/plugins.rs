//! Settings → Plugins: the packages added to Harlo's server,
//! each bringing skills, commands, agents and MCP servers.
//!
//! Every step is the server's: adding one fetches it there, and what it
//! asks for waits there for a yes. A change reaches every client of the
//! server.
//!
//! Harlo's official plugins are listed from the start, each with a switch:
//! off until it's turned on, which adds it like any other.
//!
//! The plugins people have published are listed only once Browse is
//! pressed: the server asks GitHub then, and not before.
//!
//! A plugin's page also says whether the programs it needs are on the
//! server's computer, and runs its tasks, such as an install, with their
//! output shown as it comes.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};

use harlo_core::server::{
    Client, Error, OfficialPlugin, Plugin, PluginSetting, PluginSettingKind, PluginState,
    PublishedPlugin,
};

use super::sheets::Load;
use super::{App, Message};
use crate::task::Task;

/// The lines of a task's output the page keeps as they come: as many as
/// the server keeps.
const OUTPUT_KEPT: usize = 400;

/// Settings → Plugins' state.
#[derive(Debug, Default)]
pub struct Plugins {
    /// The plugins the server listed.
    pub list: Load<Vec<Plugin>>,
    /// The plugins people have published; idle until they're asked for.
    pub published: Load<Vec<PublishedPlugin>>,
    /// Harlo's official plugins, whether added or not.
    pub official: Load<Vec<OfficialPlugin>>,
    /// Whether the last step was taken by an official plugin's switch, so
    /// a failure shows under the switches.
    pub by_switch: bool,
    /// The official plugin's switch that was turned and waits for the
    /// server; it shows as turned at once.
    pub flip: Option<Flip>,
    /// The plugin whose page shows, by name; none shows the list.
    pub shown: Option<String>,
    /// Whether a step is on its way.
    pub busy: bool,
    /// Whether Remove was pressed once and waits to be pressed again.
    pub removing: bool,
    /// What the last step did.
    pub done: Option<String>,
    /// Why the last step failed.
    pub error: Option<String>,
    /// What was picked for the shown plugin's tasks' inputs, by task and
    /// input key; an input not picked takes its default.
    pub inputs: HashMap<(String, String), String>,
    /// The tab of the shown plugin's page picked; none shows the one that
    /// fits how it stands (see [`Plugins::tab`]).
    pub picked_tab: Option<PluginTab>,
    /// The row of the shown plugin's page that took the last step: what
    /// it did or why it failed shows there, so nothing under it moves.
    /// None says it in the State row under the plugin's name.
    pub said_at: Option<SaidAt>,
    /// The shown plugin's tasks, by name, whose finished run's output
    /// shows; it's folded away otherwise.
    pub unfolded: HashSet<String>,
    /// What shows that's folded away until asked for.
    pub opened: Opened,
    /// The task, by place, the page last took the person to, and how many
    /// times it has: each time, the window scrolls to it.
    pub reveal: Option<usize>,
    pub reveals: i32,
}

/// An official plugin's switch, turned, waiting for the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flip {
    /// The plugin's address.
    pub src: String,
    /// Whether it was turned on.
    pub on: bool,
    /// Whether it's being added, and its page shows once it's listed:
    /// what it asks for waits there.
    pub adding: bool,
    /// Whether it was pressed again while its step was on its way: what
    /// it shows then is taken once the step ends.
    pub again: bool,
}

/// The row of a plugin's page a step was taken from, where its outcome
/// shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaidAt {
    /// The State row under its name.
    State,
    /// About's In use row.
    InUse,
    /// About's Version row, which fetches or updates it.
    Version,
    /// Its setting at this place.
    Setting(usize),
    /// Its task of this name; the outcome shows under it.
    Task(String),
}

/// What Settings → Plugins shows that's folded away until asked for.
#[derive(Debug, Default)]
pub struct Opened {
    /// The commands the shown plugin's tasks run, on its permissions, and
    /// not only what they do.
    pub commands: bool,
    /// What went wrong asking GitHub for the published plugins, as it was
    /// said.
    pub browse_detail: bool,
}

/// The places of `plugin`'s task inputs that are typed in, by task and input.
///
/// Those picked from options are left out. The page shows them in this
/// order, and [`crate::app::Field::TaskInput`] numbers them by it.
pub fn typed_inputs(plugin: &Plugin) -> impl Iterator<Item = (usize, usize)> + '_ {
    plugin.tasks.iter().enumerate().flat_map(|(task, t)| {
        t.inputs
            .iter()
            .enumerate()
            .filter(|(_, input)| input.kind != PluginSettingKind::Select)
            .map(move |(input, _)| (task, input))
    })
}

/// A tab of a plugin's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginTab {
    /// What it needs, its tasks and its settings.
    Setup,
    /// What it asks to do, and the button that allows it.
    Permissions,
    /// What it adds, where it's from, and turning it off or removing it.
    About,
}

impl PluginTab {
    /// Every tab, in the order the page shows them.
    pub const ALL: [Self; 3] = [Self::Setup, Self::Permissions, Self::About];
}

/// Whether `a` and `b` are the same plugin's address, written either way.
#[must_use]
pub fn same_source(a: &str, b: &str) -> bool {
    let plain = |s: &str| {
        s.trim_end_matches('/')
            .trim_end_matches(".git")
            .to_lowercase()
    };
    plain(a) == plain(b)
}

impl Plugins {
    /// The official plugin `official` as the server lists it, with its
    /// place in the list, once it's been added: from its address, or under
    /// its name from another, such as a copy of its repository (the
    /// server keeps one plugin of a name).
    #[must_use]
    pub fn added(&self, official: &OfficialPlugin) -> Option<(usize, &Plugin)> {
        let Load::Loaded(list) = &self.list else {
            return None;
        };
        list.iter()
            .enumerate()
            .find(|(_, plugin)| same_source(&plugin.src, &official.src))
            .or_else(|| {
                list.iter()
                    .enumerate()
                    .find(|(_, plugin)| plugin.name == official.name)
            })
    }

    /// Whether `plugin` is one of Harlo's official plugins, listed under
    /// its switch.
    #[must_use]
    pub fn is_official(&self, plugin: &Plugin) -> bool {
        match &self.official {
            Load::Loaded(list) => list.iter().any(|official| {
                self.added(official)
                    .is_some_and(|(_, added)| added.name == plugin.name)
            }),
            _ => false,
        }
    }

    /// Takes an event that changes only what the page shows.
    fn view_event(&mut self, event: &PluginEvent) {
        match event {
            PluginEvent::Fold(at) => {
                if let Some(name) = self
                    .plugin()
                    .and_then(|p| p.tasks.get(*at))
                    .map(|t| t.name.clone())
                    && !self.unfolded.remove(&name)
                {
                    self.unfolded.insert(name);
                }
            }
            PluginEvent::Keep => self.removing = false,
            PluginEvent::Commands => self.opened.commands = !self.opened.commands,
            PluginEvent::Reveal(at) => {
                self.reveal = Some(*at);
                self.reveals = self.reveals.wrapping_add(1);
            }
            PluginEvent::BrowseDetail => {
                self.opened.browse_detail = !self.opened.browse_detail;
            }
            _ => {}
        }
    }

    /// The plugin whose page shows.
    #[must_use]
    pub fn plugin(&self) -> Option<&Plugin> {
        let Load::Loaded(list) = &self.list else {
            return None;
        };
        let shown = self.shown.as_deref()?;
        list.iter().find(|plugin| plugin.name == shown)
    }

    /// The tab of the shown plugin's page that shows: the one picked, else
    /// Permissions while it waits to be allowed, else Setup.
    #[must_use]
    pub fn tab(&self) -> PluginTab {
        self.picked_tab.unwrap_or_else(|| {
            if self
                .plugin()
                .is_some_and(|p| p.state == PluginState::Waiting)
            {
                PluginTab::Permissions
            } else {
                PluginTab::Setup
            }
        })
    }
}

/// Something that happened in Settings → Plugins.
#[derive(Debug, Clone)]
pub enum PluginEvent {
    /// The server's plugins came, or couldn't.
    Loaded(Result<Vec<Plugin>, String>),
    /// Add the plugin at this address or folder.
    Add(String),
    /// Show the page of the plugin at this place in the list.
    Show(usize),
    /// Back to the list.
    Back,
    /// Allow what the shown plugin asks for.
    Approve,
    /// Move the shown plugin to its newest commit.
    Update,
    /// Fetch the shown plugin, listed but missing on the server's computer.
    Install,
    /// Turn the shown plugin on (`true`) or off, from the row that says
    /// so.
    Switch(bool, SaidAt),
    /// Remove the shown plugin, asking once.
    Remove,
    /// Fill in the shown plugin's setting at this place with this text.
    Fill(usize, String),
    /// Clear the shown plugin's setting at this place.
    Clear(usize),
    /// List the plugins people have published.
    Browse,
    /// The published plugins came, or couldn't.
    Published(Result<Vec<PublishedPlugin>, String>),
    /// Add the published plugin at this place in their list.
    AddPublished(usize),
    /// Harlo's official plugins came, or couldn't.
    Official(Result<Vec<OfficialPlugin>, String>),
    /// Turn the official plugin at this place in their list over: add it
    /// the first time.
    SwitchOfficial(usize),
    /// Pick the option at this place for the shown plugin's setting at
    /// this place.
    Choose(usize, usize),
    /// Turn the shown plugin's on-or-off setting at this place over.
    Flip(usize),
    /// Pick, for the shown plugin's task at the first place, the option
    /// at the third place of its input at the second.
    Input(usize, usize, usize),
    /// Take the text typed for the typed input at this place among
    /// [`typed_inputs`].
    Type(usize, String),
    /// Show or fold away what the shown plugin's task at this place printed.
    Fold(usize),
    /// Keep the shown plugin after all: Remove was pressed once.
    Keep,
    /// Show or fold away the commands the shown plugin's tasks run.
    Commands,
    /// Take the person to the shown plugin's task at this place.
    Reveal(usize),
    /// Show or fold away what went wrong asking GitHub for the published
    /// plugins.
    BrowseDetail,
    /// Run the shown plugin's task at this place.
    RunTask(usize),
    /// Stop the shown plugin's task at this place.
    StopTask(usize),
    /// List the plugins again, to see what's there now.
    Check,
    /// The server says the plugins changed.
    Changed,
    /// A plugin's task printed a line: the plugin, the task, the line.
    Output(String, String, String),
    /// A step ended: what to say, or why it failed.
    Done(Result<String, String>),
}

impl App {
    /// Takes an event of Settings → Plugins.
    pub(super) fn plugin_event(&mut self, event: PluginEvent) -> Task<Message> {
        let page = &mut self.sheets.plugins;
        match event {
            PluginEvent::Loaded(result) => self.plugins_loaded(result),
            PluginEvent::Official(result) => {
                page.official = match result {
                    Ok(list) => Load::Loaded(list),
                    Err(why) => Load::Failed(why),
                };
                Task::none()
            }
            PluginEvent::SwitchOfficial(at) => self.switch_official(at),
            PluginEvent::Add(src) => self.add_plugin(&src),
            PluginEvent::Browse => self.browse_plugins(),
            PluginEvent::Published(result) => {
                page.published = match result {
                    Ok(list) => Load::Loaded(list),
                    Err(why) => Load::Failed(why),
                };
                Task::none()
            }
            PluginEvent::AddPublished(at) => {
                let src = match &page.published {
                    Load::Loaded(list) => list.get(at).map(|plugin| plugin.src.clone()),
                    _ => None,
                };
                src.map_or_else(Task::none, |src| self.add_plugin(&src))
            }
            PluginEvent::Show(index) => {
                if let Load::Loaded(list) = &page.list {
                    page.shown = list.get(index).map(|plugin| plugin.name.clone());
                }
                page.picked_tab = None;
                page.removing = false;
                page.said_at = None;
                page.unfolded.clear();
                page.opened.commands = false;
                page.done = None;
                page.error = None;
                Task::none()
            }
            PluginEvent::Back => {
                page.shown = None;
                page.picked_tab = None;
                page.removing = false;
                page.said_at = None;
                page.unfolded.clear();
                page.opened.commands = false;
                page.done = None;
                page.error = None;
                Task::none()
            }
            PluginEvent::Approve => {
                // Once it's allowed, its setup is what's next.
                page.picked_tab = None;
                // (Its outcome is in the State row: the tab changes.)
                self.shown_plugin_step(|client, name, called| async move {
                    client.approve_plugin(&name).await?;
                    Ok(format!("{called} is in use."))
                })
            }
            PluginEvent::Update => self.update_shown_plugin(),
            PluginEvent::Install => self.install_shown_plugin(),
            PluginEvent::Switch(on, from) => self.switch_shown_plugin(on, from),
            PluginEvent::Remove => self.remove_shown_plugin(),
            PluginEvent::Fill(at, text) => self.fill_shown_plugin(at, Some(text)),
            event @ (PluginEvent::Choose(..)
            | PluginEvent::Flip(_)
            | PluginEvent::Input(..)
            | PluginEvent::Type(..)
            | PluginEvent::Fold(_)
            | PluginEvent::Keep
            | PluginEvent::Commands
            | PluginEvent::Reveal(_)
            | PluginEvent::BrowseDetail
            | PluginEvent::RunTask(_)
            | PluginEvent::StopTask(_)
            | PluginEvent::Check
            | PluginEvent::Changed
            | PluginEvent::Output(..)) => self.plugin_setup_event(event),
            PluginEvent::Clear(at) => self.fill_shown_plugin(at, None),
            PluginEvent::Done(result) => {
                page.busy = false;
                match result {
                    Ok(words) => {
                        // A task's own tag says it started or stopped.
                        let task = matches!(page.said_at, Some(SaidAt::Task(_)));
                        page.done = (!task).then_some(words);
                        page.error = None;
                    }
                    Err(why) => {
                        page.error = Some(why);
                        page.done = None;
                        page.flip = None;
                    }
                }
                // What a plugin brings shows in the menus and the server's
                // MCP list at once.
                Task::batch([self.load_plugins(), self.load_setup()])
            }
        }
    }

    /// Takes the server's plugins as listed, or why they couldn't be.
    fn plugins_loaded(&mut self, result: Result<Vec<Plugin>, String>) -> Task<Message> {
        let page = &mut self.sheets.plugins;
        page.list = match result {
            Ok(list) => Load::Loaded(list),
            Err(why) => Load::Failed(why),
        };
        // A plugin removed from another client has no page.
        if page.shown.is_some() && page.plugin().is_none() {
            page.shown = None;
        }
        // A switch shows as it was turned until the list after its step
        // comes, and then as the server has it.
        let Some(flip) = page.flip.take_if(|_| !page.busy) else {
            return Task::none();
        };
        let Load::Loaded(list) = &page.list else {
            return Task::none();
        };
        if flip.adding {
            // Just added, its page shows, where what it asks for waits.
            return list
                .iter()
                .position(|p| same_source(&p.src, &flip.src))
                .map_or_else(Task::none, |at| self.plugin_event(PluginEvent::Show(at)));
        }
        // Pressed again meanwhile: that's taken now.
        let differs = match &page.official {
            Load::Loaded(official) => official
                .iter()
                .find(|o| same_source(&o.src, &flip.src))
                .and_then(|o| page.added(o))
                .is_some_and(|(_, plugin)| plugin.enabled != flip.on),
            _ => false,
        };
        if flip.again && differs {
            return self.flip_official(&flip.src, flip.on);
        }
        Task::none()
    }

    /// Adds the plugin at `src`, an address or a folder on the server's
    /// computer.
    fn add_plugin(&mut self, src: &str) -> Task<Message> {
        let src = src.trim().to_owned();
        if src.is_empty() {
            return Task::none();
        }
        self.plugin_step(move |client| async move {
            let plugin = client.add_plugin(&src, None).await?;
            // (Its row says whether it waits for you.)
            Ok(format!("Added {}.", plugin.called()))
        })
    }

    /// Turns the official plugin at place `at` over: on adds it the first
    /// time, and its page then shows; after that it's turned on or off.
    fn switch_official(&mut self, at: usize) -> Task<Message> {
        let page = &mut self.sheets.plugins;
        let Load::Loaded(official) = &page.official else {
            return Task::none();
        };
        let Some(official) = official.get(at).cloned() else {
            return Task::none();
        };
        // Pressed again while its step is on its way: the switch follows,
        // and the last press is taken once the step ends.
        if page.busy {
            if let Some(flip) = &mut page.flip
                && same_source(&flip.src, &official.src)
                && !flip.adding
            {
                flip.on = !flip.on;
                flip.again = true;
            }
            return Task::none();
        }
        if let Some((_, plugin)) = page.added(&official) {
            let on = !plugin.enabled;
            return self.flip_official(&official.src, on);
        }
        let src = official.src.clone();
        let step = self.plugin_step(move |client| async move {
            let plugin = client.add_plugin(&official.src, None).await?;
            Ok(format!("Added {}.", plugin.called()))
        });
        // (Only a step that started opens the page.)
        let page = &mut self.sheets.plugins;
        if page.busy {
            page.by_switch = true;
            page.flip = Some(Flip {
                src,
                on: true,
                adding: true,
                again: false,
            });
        }
        step
    }

    /// Turns the added official plugin from `src` on (`on`) or off; its
    /// switch shows it so until the server's list comes again.
    fn flip_official(&mut self, src: &str, on: bool) -> Task<Message> {
        let page = &self.sheets.plugins;
        let Load::Loaded(official) = &page.official else {
            return Task::none();
        };
        let Some((name, called)) = official
            .iter()
            .find(|o| same_source(&o.src, src))
            .and_then(|o| page.added(o))
            .map(|(_, plugin)| (plugin.name.clone(), plugin.called().to_owned()))
        else {
            return Task::none();
        };
        let step = self.plugin_step(move |client| async move {
            client.set_plugin_enabled(&name, on).await?;
            Ok(format!(
                "Turned {called} {}.",
                if on { "on" } else { "off" }
            ))
        });
        let page = &mut self.sheets.plugins;
        if page.busy {
            page.by_switch = true;
            page.flip = Some(Flip {
                src: src.to_owned(),
                on,
                adding: false,
                again: false,
            });
        }
        step
    }

    /// Asks the server for the plugins people have published.
    fn browse_plugins(&mut self) -> Task<Message> {
        let page = &mut self.sheets.plugins;
        let Some(client) = self.client.clone() else {
            page.published = Load::Failed("Not connected to the server yet.".to_owned());
            return Task::none();
        };
        if matches!(page.published, Load::Loading) {
            return Task::none();
        }
        page.published = Load::Loading;
        Task::perform(
            async move { client.published_plugins().await.map_err(|e| said(&e)) },
            |result| Message::Plugins(PluginEvent::Published(result)),
        )
    }

    /// Turns the shown plugin on (`on`) or off, saying so in the row `from`.
    fn switch_shown_plugin(&mut self, on: bool, from: SaidAt) -> Task<Message> {
        let step = self.shown_plugin_step(move |client, name, called| async move {
            client.set_plugin_enabled(&name, on).await?;
            Ok(format!(
                "Turned {called} {}.",
                if on { "on" } else { "off" }
            ))
        });
        self.sheets.plugins.said_at = Some(from);
        step
    }

    /// Fetches the shown plugin, listed but missing on the server's
    /// computer.
    fn install_shown_plugin(&mut self) -> Task<Message> {
        let step = self.shown_plugin_step(|client, name, called| async move {
            client.install_plugin(&name).await?;
            Ok(format!("Fetched {called}."))
        });
        self.sheets.plugins.said_at = Some(SaidAt::Version);
        step
    }

    /// Moves the shown plugin to the newest commit of what it follows.
    fn update_shown_plugin(&mut self) -> Task<Message> {
        let step = self.shown_plugin_step(|client, name, called| async move {
            let before = client.plugins().await?;
            let was = before
                .iter()
                .find(|plugin| plugin.name == name)
                .map(|plugin| plugin.commit.clone());
            let now = client.update_plugin(&name).await?;
            Ok(if was.as_deref() == Some(now.commit.as_str()) {
                format!("{called} is up to date.")
            } else if now.state == PluginState::Waiting {
                format!("Updated {called}. It asks for something new, so it waits for you.")
            } else {
                format!("Updated {called}.")
            })
        });
        self.sheets.plugins.said_at = Some(SaidAt::Version);
        step
    }

    /// Fills in the shown plugin's setting at place `at` with `text`, or
    /// clears it.
    ///
    /// A secret's field is always empty, so nothing typed into it changes
    /// nothing; what isn't a secret is cleared by emptying its field.
    fn fill_shown_plugin(&mut self, at: usize, text: Option<String>) -> Task<Message> {
        let Some(setting) = self
            .sheets
            .plugins
            .plugin()
            .and_then(|plugin| plugin.settings.get(at))
            .cloned()
        else {
            return Task::none();
        };
        let text = text.map(|text| text.trim().to_owned());
        if setting.secret && text.as_deref() == Some("") {
            return Task::none();
        }
        let text = text.filter(|text| !text.is_empty());
        if !setting.secret && text == setting.value {
            return Task::none();
        }
        let step = self.shown_plugin_step(move |client, name, _| async move {
            client
                .fill_plugin(&name, &setting.key, text.as_deref())
                .await?;
            // A choice says what's chosen now.
            let picked = setting
                .options
                .iter()
                .find(|o| Some(o.value.as_str()) == text.as_deref());
            Ok(match (picked, &text) {
                (Some(option), _) => format!("{}: {}.", setting.label, option.label),
                (None, Some(_)) => format!("{} saved.", setting.label),
                (None, None) => format!("{} cleared.", setting.label),
            })
        });
        self.sheets.plugins.said_at = Some(SaidAt::Setting(at));
        step
    }

    /// Takes an event of a plugin's typed settings, its tasks, or the
    /// server saying plugins changed.
    fn plugin_setup_event(&mut self, event: PluginEvent) -> Task<Message> {
        let page = &mut self.sheets.plugins;
        match event {
            PluginEvent::Choose(at, option) => {
                let value = page
                    .plugin()
                    .and_then(|p| p.settings.get(at))
                    .and_then(|s| s.options.get(option))
                    .map(|o| o.value.clone());
                value.map_or_else(Task::none, |v| self.fill_shown_plugin(at, Some(v)))
            }
            PluginEvent::Flip(at) => {
                let value = page
                    .plugin()
                    .and_then(|p| p.settings.get(at))
                    .filter(|s| s.kind == PluginSettingKind::Toggle)
                    .map(|s| (s.current() != Some("true")).to_string());
                value.map_or_else(Task::none, |v| self.fill_shown_plugin(at, Some(v)))
            }
            PluginEvent::Input(task, input, option) => {
                let picked = page.plugin().and_then(|p| {
                    let task = p.tasks.get(task)?;
                    let input = task.inputs.get(input)?;
                    let value = input.options.get(option)?.value.clone();
                    Some(((task.name.clone(), input.key.clone()), value))
                });
                if let Some((key, value)) = picked {
                    page.inputs.insert(key, value);
                }
                Task::none()
            }
            PluginEvent::Type(at, text) => {
                let typed = page.plugin().and_then(|p| {
                    let (task, input) = typed_inputs(p).nth(at)?;
                    let task = p.tasks.get(task)?;
                    Some((task.name.clone(), task.inputs.get(input)?.key.clone()))
                });
                if let Some(key) = typed {
                    page.inputs.insert(key, text);
                }
                Task::none()
            }
            event @ (PluginEvent::Fold(_)
            | PluginEvent::Keep
            | PluginEvent::Commands
            | PluginEvent::Reveal(_)
            | PluginEvent::BrowseDetail) => {
                page.view_event(&event);
                Task::none()
            }
            PluginEvent::RunTask(at) => self.run_shown_task(at),
            PluginEvent::StopTask(at) => {
                let Some(task) = page
                    .plugin()
                    .and_then(|p| p.tasks.get(at))
                    .map(|t| t.name.clone())
                else {
                    return Task::none();
                };
                let said_at = SaidAt::Task(task.clone());
                let step = self.shown_plugin_step(move |client, name, _| async move {
                    client.stop_plugin_task(&name, &task).await?;
                    Ok(format!("Stopping {task}…"))
                });
                self.sheets.plugins.said_at = Some(said_at);
                step
            }
            PluginEvent::Check | PluginEvent::Changed => {
                if matches!(page.list, Load::Idle) {
                    return Task::none();
                }
                self.load_plugins()
            }
            PluginEvent::Output(plugin, task, line) => {
                if let Load::Loaded(list) = &mut page.list
                    && let Some(run) = list
                        .iter_mut()
                        .find(|p| p.name == plugin)
                        .and_then(|p| p.runs.iter_mut().find(|r| r.task == task))
                {
                    if run.output.len() >= OUTPUT_KEPT {
                        run.output.remove(0);
                    }
                    run.output.push(line);
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// What a server event means for the plugins page: a reload when the
    /// plugins changed, a line more when a task printed one.
    pub(super) fn plugins_follow(
        &mut self,
        kind: &harlo_core::workspace::EventKind,
    ) -> Task<Message> {
        use harlo_core::workspace::EventKind;
        match kind {
            EventKind::PluginsChanged => self.plugin_setup_event(PluginEvent::Changed),
            EventKind::PluginTaskOutput { plugin, task, line } => self.plugin_setup_event(
                PluginEvent::Output(plugin.clone(), task.clone(), line.clone()),
            ),
            _ => Task::none(),
        }
    }

    /// Runs the shown plugin's task at place `at`, with the inputs picked
    /// for it.
    fn run_shown_task(&mut self, at: usize) -> Task<Message> {
        let page = &self.sheets.plugins;
        let Some(task) = page.plugin().and_then(|p| p.tasks.get(at)).cloned() else {
            return Task::none();
        };
        let filled = |input: &PluginSetting| {
            page.inputs
                .get(&(task.name.clone(), input.key.clone()))
                .filter(|value| !value.trim().is_empty())
        };
        // An input without a default is needed: the server would refuse.
        if let Some(missing) = task
            .inputs
            .iter()
            .find(|input| input.default.is_none() && filled(input).is_none())
        {
            let page = &mut self.sheets.plugins;
            page.done = None;
            page.error = Some(format!("Fill in {} first.", missing.label));
            page.said_at = Some(SaidAt::Task(task.name));
            return Task::none();
        }
        let inputs: Vec<(String, String)> = task
            .inputs
            .iter()
            .filter_map(|input| Some((input.key.clone(), filled(input)?.clone())))
            .collect();
        let said_at = SaidAt::Task(task.name.clone());
        let step = self.shown_plugin_step(move |client, name, _| async move {
            client.run_plugin_task(&name, &task.name, &inputs).await?;
            Ok(format!("Started {}.", task.label))
        });
        self.sheets.plugins.said_at = Some(said_at);
        step
    }

    /// Removes the shown plugin from the server, once asked twice.
    fn remove_shown_plugin(&mut self) -> Task<Message> {
        let page = &mut self.sheets.plugins;
        if page.busy || page.shown.is_none() {
            return Task::none();
        }
        if !page.removing {
            page.removing = true;
            return Task::none();
        }
        let task = self.shown_plugin_step(|client, name, called| async move {
            client.remove_plugin(&name).await?;
            Ok(format!("Removed {called}."))
        });
        self.sheets.plugins.shown = None;
        task
    }

    /// Loads the server's plugins.
    pub(super) fn load_plugins(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            self.sheets.plugins.list = Load::Failed("Not connected to the server yet.".to_owned());
            return Task::none();
        };
        if !matches!(self.sheets.plugins.list, Load::Loaded(_)) {
            self.sheets.plugins.list = Load::Loading;
        }
        let list = {
            let client = client.clone();
            self.requests.scoped(Task::perform(
                async move { client.plugins().await.map_err(|e| e.to_string()) },
                |result| Message::Plugins(PluginEvent::Loaded(result)),
            ))
        };
        // The official ones don't change while the server runs: asked until
        // they come.
        if matches!(self.sheets.plugins.official, Load::Loaded(_)) {
            return list;
        }
        let official = self.requests.scoped(Task::perform(
            async move { client.official_plugins().await.map_err(|e| said(&e)) },
            |result| Message::Plugins(PluginEvent::Official(result)),
        ));
        Task::batch([list, official])
    }

    /// Takes a step on the shown plugin, unless one is on its way.
    ///
    /// `make` gets the client, the plugin's name, and what people call it
    /// for its outcome's words.
    fn shown_plugin_step<F, Fut>(&mut self, make: F) -> Task<Message>
    where
        F: FnOnce(Client, String, String) -> Fut + Send + 'static,
        Fut: Future<Output = Result<String, Error>> + Send + 'static,
    {
        let page = &self.sheets.plugins;
        let Some(name) = page.shown.clone() else {
            return Task::none();
        };
        let called = page
            .plugin()
            .map_or_else(|| name.clone(), |p| p.called().to_owned());
        self.plugin_step(move |client| make(client, name, called))
    }

    /// Takes a step on the server's plugins, unless one is on its way;
    /// its outcome comes as [`PluginEvent::Done`].
    fn plugin_step<F, Fut>(&mut self, make: F) -> Task<Message>
    where
        F: FnOnce(Client) -> Fut + Send + 'static,
        Fut: Future<Output = Result<String, Error>> + Send + 'static,
    {
        let page = &mut self.sheets.plugins;
        let Some(client) = self.client.clone() else {
            page.error = Some("Not connected to the server yet.".to_owned());
            return Task::none();
        };
        if page.busy {
            return Task::none();
        }
        page.busy = true;
        page.removing = false;
        page.done = None;
        page.error = None;
        page.said_at = None;
        page.by_switch = false;
        Task::perform(
            async move { make(client).await.map_err(|e| said(&e)) },
            |result| Message::Plugins(PluginEvent::Done(result)),
        )
    }
}

/// Why `error` happened, in the words a person reads: what the server
/// said, without the status and tag around it, with a capital to start.
fn said(error: &Error) -> String {
    let words = error
        .server_message()
        .map_or_else(|| error.to_string(), ToOwned::to_owned);
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}
