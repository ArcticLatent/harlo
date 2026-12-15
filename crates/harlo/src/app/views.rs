//! What plugins draw in the window: their panels, opened from the right
//! rail beside a session, and the views under the tool calls they answer
//! or render; with what's pressed and typed in them and the pictures they
//! show.
//!
//! A panel is drawn by the plugin's code on the server: when it opens, for
//! another folder or session, after something in it is pressed, and every
//! so often when its plugin asks for that. The window keeps only the view
//! last drawn. A call's view comes with the call; an action pressed in it
//! may draw another in its place, kept until Harlo closes.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use harlo_core::server::{
    CallView, Picture, Plugin, PluginPanel, PluginState, Streamed, Tone, View, ViewAction,
    ViewField, ViewFieldKind, ViewItem, ViewPart, ViewPicture, ViewVideo,
};
use harlo_core::timeline::Entry;
use serde_json::Value;

use super::pictures::{PictureEvent, Preview, Thumb};
use super::sheets::Load;
use super::{App, Message, Panel};
use crate::task::Task;

/// The longest side a view's picture is fetched at, in pixels: twice the
/// widest it's drawn, for sharp edges on dense screens.
pub(super) const PICTURE_SIDE: u32 = 640;

/// The soonest a panel is drawn again by itself.
const SOONEST_REFRESH: Duration = Duration::from_secs(1);

/// Where in the window a view is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// The plugin panel shown.
    Panel,
    /// What the last action pressed in the panel drew.
    Reply,
    /// Under a call a script made, in the open session: the tool entry's
    /// key and the call's place among the script's calls.
    Call(String, usize),
}

impl Place {
    /// The place by its number in the UI, and the tool entry's key for a
    /// call's: 0 the panel, 1 its reply, 2 and up the calls from the first.
    #[must_use]
    pub fn of(key: &str, number: i32) -> Option<Self> {
        match number {
            0 => Some(Self::Panel),
            1 => Some(Self::Reply),
            n => Some(Self::Call(key.to_owned(), usize::try_from(n - 2).ok()?)),
        }
    }

    /// Its number in the UI.
    #[must_use]
    pub fn number(&self) -> i32 {
        match self {
            Self::Panel => 0,
            Self::Reply => 1,
            Self::Call(_, call) => i32::try_from(*call).map_or(i32::MAX, |c| c.saturating_add(2)),
        }
    }
}

/// A plugin panel the window shows, and what it showed last.
#[derive(Debug, Clone)]
pub struct PanelView {
    /// The plugin, by name.
    pub plugin: String,
    /// The panel, by its name in the plugin.
    pub panel: String,
    /// The folder it's drawn for.
    pub directory: String,
    /// The session it's drawn beside, if one is open.
    pub session: Option<String>,
    /// Its view.
    pub view: Load<View>,
    /// What the last action pressed in it drew, shown above it.
    pub reply: Option<View>,
    /// Why the last action pressed in it failed.
    pub error: Option<String>,
    /// Whether it's being drawn.
    pub drawing: bool,
    /// Whether an action pressed in it is on its way.
    pub pressing: bool,
    /// Counts draws asked for; a draw that comes after a newer one was
    /// asked for is dropped.
    serial: u64,
}

impl PanelView {
    /// What it's drawn for: the plugin, the panel, the folder, the session.
    fn target(&self) -> (&str, &str, &str, Option<&str>) {
        (
            &self.plugin,
            &self.panel,
            &self.directory,
            self.session.as_deref(),
        )
    }
}

/// What the window knows of what plugins draw.
#[derive(Debug, Default)]
pub struct Views {
    /// The plugin panel shown, if one is.
    pub panel: Option<PanelView>,
    /// What's typed or picked in views' forms, by place, form and field.
    pub fields: HashMap<(Place, usize, String), String>,
    /// Views actions drew in place of a call's, by tool entry and call.
    pub replaced: HashMap<(String, usize), View>,
    /// Why the last action pressed under a call failed, by tool entry and
    /// call.
    pub failures: HashMap<(String, usize), String>,
    /// The call under which an action is on its way.
    pub pressing: Option<(String, usize)>,
    /// The pictures fetched for views, by their key: the plugin and where
    /// the picture is.
    pictures: HashMap<u64, (String, String)>,
}

/// Something that happened to what plugins draw.
#[derive(Debug, Clone)]
pub enum ViewEvent {
    /// A panel was drawn, or couldn't be: the draw's serial and the view.
    Drawn(u64, Result<View, String>),
    /// The time came to draw the panel again: the serial it was due for.
    Due(u64),
    /// Draw the shown panel again now.
    Refresh,
    /// Something was pressed: where, the line, and the item on the line.
    Press(Place, usize, usize),
    /// An action ended: where it was pressed, and the view it drew or why
    /// it failed.
    Pressed(Place, Result<Option<View>, String>),
    /// A form's field changed: where, the line, and its new value.
    Field(Place, usize, String),
    /// A picture was fetched and decoded, or couldn't be: its key.
    Picture(u64, Option<Arc<super::pictures::Pixels>>),
}

/// A plugin panel the rail lists: its plugin and itself.
#[derive(Debug, Clone, Copy)]
pub struct RailPanel<'a> {
    /// The plugin.
    pub plugin: &'a Plugin,
    /// The panel.
    pub panel: &'a PluginPanel,
}

impl Views {
    /// Whether a view shown has the picture with `key`.
    #[must_use]
    pub fn shows(&self, key: u64) -> bool {
        self.pictures.contains_key(&key)
    }
}

impl App {
    /// The panels of the plugins in use, in the rail's order: by plugin,
    /// then as each plugin lists them.
    #[must_use]
    pub fn plugin_panels(&self) -> Vec<RailPanel<'_>> {
        let Load::Loaded(list) = &self.sheets.plugins.list else {
            return Vec::new();
        };
        list.iter()
            .filter(|plugin| plugin.state == PluginState::Active)
            .flat_map(|plugin| {
                plugin
                    .panels
                    .iter()
                    .map(move |panel| RailPanel { plugin, panel })
            })
            .take(usize::from(u8::MAX))
            .collect()
    }

    /// The plugin panel `panel` stands for, if it's one and still there.
    #[must_use]
    pub fn plugin_panel(&self, panel: Panel) -> Option<RailPanel<'_>> {
        let Panel::Plugin(at) = panel else {
            return None;
        };
        self.plugin_panels().get(usize::from(at)).copied()
    }

    /// A panel's title: its own, or the plugin panel's.
    #[must_use]
    pub fn panel_title(&self, panel: Panel) -> String {
        match self.plugin_panel(panel) {
            Some(shown) => shown.panel.title.clone(),
            None => panel.title().to_owned(),
        }
    }

    /// Draws the plugin panel shown when what it's drawn for changed, and
    /// fetches the pictures its views show that the window hasn't got.
    pub(super) fn follow_views(&mut self) -> Task<Message> {
        let shown = self
            .maximized
            .or_else(|| self.shown_panel())
            .and_then(|panel| self.plugin_panel(panel))
            .map(|p| (p.plugin.name.clone(), p.panel.name.clone()));
        let Some((plugin, panel)) = shown else {
            self.views.panel = None;
            // Views under calls show their pictures still.
            return self.fetch_pictures();
        };
        let directory = self.folder();
        let session = self.active.clone();
        let same = self
            .views
            .panel
            .as_ref()
            .is_some_and(|p| p.target() == (&plugin, &panel, &directory, session.as_deref()));
        if !same {
            // Another panel, folder or session: its own view, from nothing.
            let kept = self
                .views
                .panel
                .as_ref()
                .is_some_and(|p| p.plugin == plugin && p.panel == panel);
            let serial = self.views.panel.as_ref().map_or(0, |p| p.serial);
            self.views.panel = Some(PanelView {
                plugin,
                panel,
                directory,
                session,
                view: Load::Loading,
                reply: None,
                error: None,
                drawing: false,
                pressing: false,
                serial,
            });
            if !kept {
                self.views
                    .fields
                    .retain(|(place, ..), _| !matches!(place, Place::Panel | Place::Reply));
            }
            return Task::batch([self.draw_panel(), self.fetch_pictures()]);
        }
        self.fetch_pictures()
    }

    /// Takes something that happened to what plugins draw.
    pub(super) fn view_event(&mut self, event: ViewEvent) -> Task<Message> {
        match event {
            ViewEvent::Drawn(serial, result) => {
                let Some(shown) = self.views.panel.as_mut().filter(|p| p.serial == serial) else {
                    return Task::none();
                };
                shown.drawing = false;
                match result {
                    Ok(view) => shown.view = Load::Loaded(view),
                    // A view drawn before stays when a later draw fails.
                    Err(why) if !matches!(shown.view, Load::Loaded(_)) => {
                        shown.view = Load::Failed(why);
                    }
                    Err(why) => shown.error = Some(why),
                }
                Task::batch([self.refresh_later(serial), self.fetch_pictures()])
            }
            ViewEvent::Due(serial) => {
                if self
                    .views
                    .panel
                    .as_ref()
                    .is_some_and(|p| p.serial == serial)
                {
                    self.draw_panel()
                } else {
                    Task::none()
                }
            }
            ViewEvent::Refresh => self.draw_panel(),
            ViewEvent::Press(place, line, item) => self.press(&place, line, item),
            ViewEvent::Pressed(Place::Call(key, call), result) => {
                self.views.pressing = None;
                let at = (key, call);
                match result {
                    Ok(reply) => {
                        self.views.failures.remove(&at);
                        if let Some(view) = reply {
                            let (key, call) = at.clone();
                            self.views
                                .fields
                                .retain(|(place, ..), _| *place != Place::Call(key.clone(), call));
                            self.views.replaced.insert(at, view);
                        }
                    }
                    Err(why) => {
                        self.views.failures.insert(at, why);
                    }
                }
                self.fetch_pictures()
            }
            ViewEvent::Pressed(_, result) => {
                let Some(shown) = self.views.panel.as_mut() else {
                    return Task::none();
                };
                shown.pressing = false;
                match result {
                    Ok(reply) => {
                        shown.error = None;
                        shown.reply = reply.filter(|v| !v.is_empty());
                        self.views
                            .fields
                            .retain(|(place, ..), _| *place != Place::Reply);
                    }
                    Err(why) => shown.error = Some(why),
                }
                // What it did shows in the panel drawn again.
                Task::batch([self.draw_panel(), self.fetch_pictures()])
            }
            ViewEvent::Field(place, line, value) => {
                let Some(view) = self.view_at(&place) else {
                    return Task::none();
                };
                if let Some(Line {
                    kind: LineKind::Field { form, field },
                    ..
                }) = lines(view).get(line)
                {
                    let key = (place.clone(), *form, field.key.clone());
                    self.views.fields.insert(key, value);
                }
                Task::none()
            }
            ViewEvent::Picture(key, pixels) => self.update(Message::Pictures(
                PictureEvent::Thumbed((key, Preview::Plugin), pixels),
            )),
        }
    }

    /// The view drawn at `place`, if there's one.
    #[must_use]
    pub fn view_at(&self, place: &Place) -> Option<&View> {
        if let Place::Call(key, call) = place {
            let replaced = self.views.replaced.get(&(key.clone(), *call));
            return replaced.or_else(|| self.call_view(key, *call).map(|c| &c.view));
        }
        let shown = self.views.panel.as_ref()?;
        match place {
            Place::Panel => match &shown.view {
                Load::Loaded(view) => Some(view),
                _ => None,
            },
            _ => shown.reply.as_ref(),
        }
    }

    /// The view a plugin drew under call `call` of the tool entry `key`
    /// in the open session.
    #[must_use]
    pub fn call_view(&self, key: &str, call: usize) -> Option<&CallView> {
        let timeline = self.timeline(self.active.as_deref()?)?;
        timeline.entries().find_map(|entry| match entry {
            Entry::Tool {
                key: k,
                script: Some(script),
                ..
            } if k == key => script.calls.get(call)?.view.as_ref(),
            _ => None,
        })
    }

    /// The views under calls in the open session, with the plugins that
    /// drew them, top to bottom.
    #[must_use]
    pub fn call_views(&self) -> Vec<(Place, &str)> {
        let Some(timeline) = self.active.as_deref().and_then(|id| self.timeline(id)) else {
            return Vec::new();
        };
        timeline
            .entries()
            .filter_map(|entry| match entry {
                Entry::Tool {
                    key,
                    script: Some(script),
                    ..
                } => Some((key, script)),
                _ => None,
            })
            .flat_map(|(key, script)| {
                script
                    .calls
                    .iter()
                    .enumerate()
                    .filter_map(move |(at, call)| {
                        let view = call.view.as_ref()?;
                        Some((Place::Call(key.clone(), at), view.plugin.as_str()))
                    })
            })
            .collect()
    }

    /// What's in field `field` of form `form` at `place` now: what was
    /// typed or picked, or what the plugin put there.
    #[must_use]
    pub fn field_value(&self, place: &Place, form: usize, field: &ViewField) -> String {
        let key = (place.clone(), form, field.key.clone());
        self.views
            .fields
            .get(&key)
            .cloned()
            .unwrap_or_else(|| scalar(&field.value))
    }

    /// Asks the plugin's code to draw the shown panel.
    fn draw_panel(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let Some(shown) = self.views.panel.as_mut() else {
            return Task::none();
        };
        shown.serial += 1;
        shown.drawing = true;
        let serial = shown.serial;
        let (plugin, panel, directory) = (
            shown.plugin.clone(),
            shown.panel.clone(),
            shown.directory.clone(),
        );
        let session = shown.session.clone();
        Task::perform(
            async move {
                client
                    .plugin_panel(&plugin, &panel, &directory, session.as_deref())
                    .await
                    .map_err(|e| e.to_string())
            },
            move |result| Message::Views(ViewEvent::Drawn(serial, result)),
        )
    }

    /// Draws the shown panel again once its plugin's time for that comes,
    /// unless another draw is asked for first.
    fn refresh_later(&self, serial: u64) -> Task<Message> {
        let every = self
            .views
            .panel
            .as_ref()
            .and_then(|shown| {
                self.plugin_panels()
                    .into_iter()
                    .find(|p| p.plugin.name == shown.plugin && p.panel.name == shown.panel)
            })
            .and_then(|p| p.panel.refresh);
        let Some(every) = every else {
            return Task::none();
        };
        let wait = Duration::from_secs(every).max(SOONEST_REFRESH);
        // (The sleep is made where the task runs: making it needs the
        // runtime, which the window's thread doesn't have.)
        Task::perform(async move { tokio::time::sleep(wait).await }, move |()| {
            Message::Views(ViewEvent::Due(serial))
        })
    }

    /// Does what was pressed: a picked option, a switch, a form's button,
    /// or an action of the plugin's or of Harlo's own.
    fn press(&mut self, place: &Place, line: usize, item: usize) -> Task<Message> {
        let Some(view) = self.view_at(place) else {
            return Task::none();
        };
        let lines = lines(view);
        let Some(pressed) = lines.get(line) else {
            return Task::none();
        };
        let action = match &pressed.kind {
            LineKind::Chips(chips) => match chips.get(item) {
                Some(Chip::Button { action, .. }) => Some((*action).clone()),
                _ => None,
            },
            LineKind::Item(it) => it.action.clone(),
            LineKind::Progress { button, .. } => button.map(|(_, action)| action.clone()),
            LineKind::Pictures(pictures) => match pictures.get(item) {
                // A picture that does nothing of its own opens in the viewer.
                Some(picture) if picture.action.is_none() => {
                    let name = picture_name(&picture.src, picture.alt.as_deref());
                    let src = picture.src.clone();
                    return self.open_picture(place.clone(), src, name);
                }
                picture => picture.and_then(|p| p.action.clone()),
            },
            // A toggle turns, a select picks its option `item`.
            LineKind::Field { form, field } => {
                let value = match field.kind {
                    ViewFieldKind::Toggle => {
                        let on = self.field_value(place, *form, field) == "true";
                        (!on).to_string()
                    }
                    ViewFieldKind::Select => match field.options.get(item) {
                        Some((value, _)) => value.clone(),
                        None => return Task::none(),
                    },
                    _ => return Task::none(),
                };
                let key = (place.clone(), *form, field.key.clone());
                self.views.fields.insert(key, value);
                return Task::none();
            }
            LineKind::Submit { form, action, .. } => {
                let args = self.form_args(place, *form, &lines);
                Some(ViewAction {
                    name: (*action).to_owned(),
                    args,
                })
            }
            _ => None,
        };
        let Some(action) = action else {
            return Task::none();
        };
        self.run_action(place.clone(), action)
    }

    /// What form `form` at `place` sends: each field's value, by its key,
    /// as the field's kind reads it.
    fn form_args(&self, place: &Place, form: usize, lines: &[Line<'_>]) -> Value {
        let fields = lines.iter().filter_map(|line| match &line.kind {
            LineKind::Field { form: f, field } if *f == form => Some(*field),
            _ => None,
        });
        let args = fields
            .map(|field| {
                let text = self.field_value(place, form, field);
                let value = match field.kind {
                    ViewFieldKind::Number | ViewFieldKind::Slider => text
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .and_then(serde_json::Number::from_f64)
                        .map_or(Value::Null, Value::Number),
                    ViewFieldKind::Toggle => Value::Bool(text == "true"),
                    ViewFieldKind::Text | ViewFieldKind::Select => Value::String(text),
                };
                (field.key.clone(), value)
            })
            .collect();
        Value::Object(args)
    }

    /// Opens the picture at `src` that a view at `place` shows in the
    /// picture viewer, whole, fetched through the server.
    ///
    /// When it can't be fetched or isn't a picture, says so where a
    /// failed action under that view would.
    fn open_picture(&self, place: Place, src: String, name: String) -> Task<Message> {
        // A picture written into the view needs no server.
        let inline = inline_picture(&src);
        let client = self.client.clone();
        if inline.is_none() && client.is_none() {
            return Task::none();
        }
        let (plugin, directory) = match &place {
            Place::Call(key, call) => match self.call_view(key, *call) {
                Some(view) => (view.plugin.clone(), self.folder()),
                None => return Task::none(),
            },
            Place::Panel | Place::Reply => match self.views.panel.as_ref() {
                Some(shown) => (shown.plugin.clone(), shown.directory.clone()),
                None => return Task::none(),
            },
        };
        Task::perform(
            async move {
                let bytes = match (inline, client) {
                    (Some(bytes), _) => bytes,
                    (None, Some(client)) => client
                        .plugin_picture(&plugin, &src, &directory, None)
                        .await
                        .map_err(|e| e.to_string())?,
                    (None, None) => return Err("Harlo isn't connected to its server".to_owned()),
                };
                let mime = image::guess_format(&bytes).map_err(|e| e.to_string())?;
                Picture::new(&name, mime.to_mime_type(), bytes)
                    .ok_or_else(|| "it isn't a picture Harlo can show".to_owned())
            },
            move |opened| match opened {
                Ok(picture) => Message::Pictures(PictureEvent::Show(picture)),
                Err(why) => Message::Views(ViewEvent::Pressed(
                    place,
                    Err(format!("The picture couldn't be opened: {why}.")),
                )),
            },
        )
    }

    /// Runs `action`, pressed at `place`: Harlo's own here, the plugin's
    /// on the server.
    fn run_action(&mut self, place: Place, action: ViewAction) -> Task<Message> {
        if action.is_builtin() {
            return self.builtin_action(&place, &action);
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let (plugin, directory, session) = if let Place::Call(key, call) = &place {
            // One at a time, as in a panel.
            if self.views.pressing.is_some() {
                return Task::none();
            }
            let Some(plugin) = self.call_view(key, *call).map(|c| c.plugin.clone()) else {
                return Task::none();
            };
            self.views.pressing = Some((key.clone(), *call));
            (plugin, self.folder(), self.active.clone())
        } else {
            let Some(shown) = self.views.panel.as_mut().filter(|p| !p.pressing) else {
                return Task::none();
            };
            shown.pressing = true;
            (
                shown.plugin.clone(),
                shown.directory.clone(),
                shown.session.clone(),
            )
        };
        Task::perform(
            async move {
                client
                    .plugin_action(
                        &plugin,
                        &action.name,
                        &action.args,
                        &directory,
                        session.as_deref(),
                    )
                    .await
                    .map_err(|e| e.to_string())
            },
            move |result| Message::Views(ViewEvent::Pressed(place, result)),
        )
    }

    /// Does one of Harlo's own actions: copies text, opens a link or a
    /// file, or puts text in the message being written.
    fn builtin_action(&mut self, place: &Place, action: &ViewAction) -> Task<Message> {
        let text = match &action.args {
            Value::String(text) => text.clone(),
            args => ["text", "path", "url"]
                .iter()
                .find_map(|key| args[*key].as_str())
                .unwrap_or_default()
                .to_owned(),
        };
        let refused = match action.name.as_str() {
            "harlo.copy" => {
                crate::clipboard::copy(text);
                return Task::none();
            }
            "harlo.open" => match self.openable(&text) {
                Ok(message) => return self.update(message),
                Err(why) => why,
            },
            "harlo.insert" => {
                let mut draft = self.composer.text();
                if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
                    draft.push(' ');
                }
                draft.push_str(&text);
                self.composer.set(&draft);
                return Task::effect(crate::task::Effect::Focus(crate::ids::COMPOSER_TEXT));
            }
            other => format!("Harlo has no action “{other}”."),
        };
        self.refused(place, refused);
        Task::none()
    }

    /// Says at `place` why what was pressed there didn't happen.
    fn refused(&mut self, place: &Place, why: String) {
        match place {
            Place::Call(key, call) => {
                self.views.failures.insert((key.clone(), *call), why);
            }
            _ => {
                if let Some(shown) = self.views.panel.as_mut() {
                    shown.error = Some(why);
                }
            }
        }
    }

    /// What opens what a view's `harlo.open` names: a web address in the
    /// browser, a file in the folder in Harlo's editor. Nothing else is
    /// opened, so a view can't start programs.
    fn openable(&self, target: &str) -> Result<Message, String> {
        if target.starts_with("https://") || target.starts_with("http://") {
            return Ok(Message::OpenLink(target.to_owned()));
        }
        let folder = self.folder();
        let inside = std::path::Path::new(target)
            .strip_prefix(&folder)
            .ok()
            .or_else(|| {
                let relative = std::path::Path::new(target);
                relative.is_relative().then_some(relative)
            })
            .filter(|p| {
                p.components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            })
            .map(|p| p.to_string_lossy().into_owned());
        match inside {
            Some(path) if !path.is_empty() => Ok(Message::Files(super::FilesEvent::Open(path))),
            _ => Err(format!(
                "Only web addresses and files in {folder} open from a plugin."
            )),
        }
    }

    /// Fetches the pictures the shown views show that the window hasn't
    /// got, through the server, which checks the plugin may show them.
    fn fetch_pictures(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let places = self.shown_views();
        let mut wanted = Vec::new();
        for (place, plugin, directory) in places {
            let Some(view) = self.view_at(&place) else {
                continue;
            };
            for line in lines(view) {
                if let LineKind::Pictures(pictures) = line.kind {
                    wanted.extend(
                        (pictures.iter())
                            .map(|p| (plugin.clone(), directory.clone(), p.src.clone())),
                    );
                }
            }
        }
        // Pictures no view shows any more may be let go.
        let keys: std::collections::HashSet<u64> = (wanted.iter())
            .map(|(plugin, _, src)| picture_key(plugin, src))
            .collect();
        self.views.pictures.retain(|key, _| keys.contains(key));
        let mut tasks = Vec::new();
        for (plugin, directory, src) in wanted {
            let key = picture_key(&plugin, &src);
            if self.pictures.thumbs.contains_key(&(key, Preview::Plugin)) {
                continue;
            }
            self.pictures
                .thumbs
                .insert((key, Preview::Plugin), Thumb::Decoding);
            self.views
                .pictures
                .insert(key, (plugin.clone(), src.clone()));
            let client = client.clone();
            tasks.push(Task::perform(
                async move {
                    // A picture written into the view needs no server.
                    let bytes = match inline_picture(&src) {
                        Some(bytes) => bytes,
                        None => client
                            .plugin_picture(&plugin, &src, &directory, Some(PICTURE_SIDE))
                            .await
                            .ok()?,
                    };
                    super::pictures::decode(Arc::from(bytes), Some(Preview::Plugin)).await
                },
                move |pixels| Message::Views(ViewEvent::Picture(key, pixels)),
            ));
        }
        Task::batch(tasks)
    }
}

impl App {
    /// Each view on screen: where it is, its plugin, and the folder it's
    /// drawn for.
    #[must_use]
    pub fn shown_views(&self) -> Vec<(Place, String, String)> {
        let folder = self.folder();
        let mut places: Vec<(Place, String, String)> = (self.views.panel.as_ref())
            .map(|shown| {
                [Place::Panel, Place::Reply]
                    .map(|place| (place, shown.plugin.clone(), shown.directory.clone()))
                    .to_vec()
            })
            .unwrap_or_default();
        places.extend(
            (self.call_views().into_iter())
                .map(|(place, plugin)| (place, plugin.to_owned(), folder.clone())),
        );
        places
    }

    /// Where the video at `src` in a view of `plugin` drawn for
    /// `directory` streams from; `None` without a server.
    #[must_use]
    pub fn view_video(&self, plugin: &str, src: &str, directory: &str) -> Option<Streamed> {
        self.client
            .as_ref()?
            .plugin_media(plugin, src, directory)
            .ok()
    }
}

/// The bytes of a picture written into a view as `data:…;base64,…`.
fn inline_picture(src: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let (head, data) = src.strip_prefix("data:")?.split_once(',')?;
    if !head.ends_with(";base64") {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

/// The name a view's picture shows in the viewer: its description, or the
/// file it is.
fn picture_name(src: &str, alt: Option<&str>) -> String {
    if let Some(alt) = alt.filter(|a| !a.trim().is_empty()) {
        return alt.to_owned();
    }
    let path = src.split(['?', '#']).next().unwrap_or(src);
    match path.rsplit('/').next() {
        Some(file) if !file.is_empty() && !src.starts_with("data:") => file.to_owned(),
        _ => "picture".to_owned(),
    }
}

/// The key a view's picture is kept under: from its plugin and where it is.
#[must_use]
pub fn picture_key(plugin: &str, src: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("view", plugin, src).hash(&mut hasher);
    hasher.finish()
}

/// A line of a view as the window draws it: a part, or a piece of one.
#[derive(Debug, Clone, PartialEq)]
pub struct Line<'a> {
    /// What it is.
    pub kind: LineKind<'a>,
    /// How many sections it's inside.
    pub depth: u8,
}

/// The kinds of line a view is drawn in.
#[derive(Debug, Clone, PartialEq)]
pub enum LineKind<'a> {
    /// A heading.
    Heading(&'a str),
    /// A section's title.
    Title(&'a str),
    /// Words.
    Text {
        /// The words.
        text: &'a str,
        /// Their colour.
        tone: Tone,
        /// Whether they're in the code font.
        mono: bool,
    },
    /// Markdown.
    Markdown(&'a str),
    /// Badges and buttons side by side.
    Chips(Vec<Chip<'a>>),
    /// How far something has come.
    Progress {
        /// From 0 to 1; `None` when it isn't known.
        value: Option<f64>,
        /// What's coming along.
        label: Option<&'a str>,
        /// A button at the end of its label: its words and what it does.
        button: Option<(&'a str, &'a ViewAction)>,
    },
    /// Pictures: one drawn wide, or several in a grid.
    Pictures(Vec<&'a ViewPicture>),
    /// A video, with its controls.
    Video(&'a ViewVideo),
    /// A name and its value.
    Pair(&'a str, &'a str, Tone),
    /// A table's line: its columns' names, or a row's cells.
    Table {
        /// The cells.
        cells: Vec<&'a str>,
        /// Whether it's the heading.
        head: bool,
    },
    /// An item of a list.
    Item(&'a ViewItem),
    /// A field of form `form`.
    Field {
        /// The form, counted through the view from 0.
        form: usize,
        /// The field.
        field: &'a ViewField,
    },
    /// Form `form`'s button, which sends its fields to `action`.
    Submit {
        /// The form, counted through the view from 0.
        form: usize,
        /// The action its fields are sent to.
        action: &'a str,
        /// Its words.
        label: &'a str,
    },
    /// A line between parts.
    Divider,
    /// What shows where there's nothing yet.
    Empty(&'a str),
    /// Lines of a program's output.
    Log(&'a [String]),
}

/// A badge or a button on a line of them.
#[derive(Debug, Clone, PartialEq)]
pub enum Chip<'a> {
    /// A badge.
    Badge(&'a str, Tone),
    /// A button.
    Button {
        /// Its label.
        label: &'a str,
        /// Its colour.
        tone: Tone,
        /// What it does.
        action: &'a ViewAction,
    },
}

/// `view` as the lines it's drawn in, top to bottom.
#[must_use]
pub fn lines(view: &View) -> Vec<Line<'_>> {
    let mut out = Lines {
        lines: Vec::new(),
        forms: 0,
    };
    for part in &view.parts {
        out.part(part, 0);
    }
    out.lines
}

/// Lines being made from a view's parts.
struct Lines<'a> {
    lines: Vec<Line<'a>>,
    /// How many forms came so far.
    forms: usize,
}

impl<'a> Lines<'a> {
    fn push(&mut self, kind: LineKind<'a>, depth: u8) {
        self.lines.push(Line { kind, depth });
    }

    fn part(&mut self, part: &'a ViewPart, depth: u8) {
        match part {
            ViewPart::Stack(children) => {
                for child in children {
                    self.part(child, depth);
                }
            }
            ViewPart::Row(children) => self.row(children, depth),
            ViewPart::Section { title, children } => {
                if let Some(title) = title {
                    self.push(LineKind::Title(title), depth);
                }
                for child in children {
                    self.part(child, depth.saturating_add(1));
                }
            }
            ViewPart::Heading(text) => self.push(LineKind::Heading(text), depth),
            ViewPart::Text { text, tone, mono } => self.push(
                LineKind::Text {
                    text,
                    tone: *tone,
                    mono: *mono,
                },
                depth,
            ),
            ViewPart::Markdown(text) => self.push(LineKind::Markdown(text), depth),
            ViewPart::Badge { .. } | ViewPart::Button { .. } => {
                self.row(std::slice::from_ref(part), depth);
            }
            ViewPart::Progress {
                value,
                label,
                button,
            } => self.push(
                LineKind::Progress {
                    value: *value,
                    label: label.as_deref(),
                    button: button
                        .as_ref()
                        .map(|(words, action)| (words.as_str(), action)),
                },
                depth,
            ),
            ViewPart::Image(picture) => self.push(LineKind::Pictures(vec![picture]), depth),
            ViewPart::Gallery(pictures) => {
                if !pictures.is_empty() {
                    self.push(LineKind::Pictures(pictures.iter().collect()), depth);
                }
            }
            ViewPart::Video(video) => self.push(LineKind::Video(video), depth),
            ViewPart::KeyValue(items) => {
                for (key, value, tone) in items {
                    self.push(LineKind::Pair(key, value, *tone), depth);
                }
            }
            ViewPart::Table { columns, rows } => {
                if !columns.is_empty() {
                    let cells = columns.iter().map(String::as_str).collect();
                    self.push(LineKind::Table { cells, head: true }, depth);
                }
                for row in rows {
                    let cells = row.iter().map(String::as_str).collect();
                    self.push(LineKind::Table { cells, head: false }, depth);
                }
            }
            ViewPart::List(items) => {
                for item in items {
                    self.push(LineKind::Item(item), depth);
                }
            }
            ViewPart::Form {
                action,
                submit,
                fields,
            } => {
                let form = self.forms;
                self.forms += 1;
                for field in fields {
                    self.push(LineKind::Field { form, field }, depth);
                }
                let label = submit;
                self.push(
                    LineKind::Submit {
                        form,
                        action,
                        label,
                    },
                    depth,
                );
            }
            ViewPart::Divider => self.push(LineKind::Divider, depth),
            ViewPart::Empty(text) => self.push(LineKind::Empty(text), depth),
            ViewPart::Log(lines) => self.push(LineKind::Log(lines), depth),
        }
    }

    /// A row's parts: its badges and buttons on one line as they come,
    /// and the rest each on its own.
    fn row(&mut self, children: &'a [ViewPart], depth: u8) {
        let mut chips = Vec::new();
        for child in children {
            match child {
                ViewPart::Badge { text, tone } => chips.push(Chip::Badge(text, *tone)),
                ViewPart::Button {
                    label,
                    action,
                    tone,
                } => chips.push(Chip::Button {
                    label,
                    tone: *tone,
                    action,
                }),
                other => {
                    if !chips.is_empty() {
                        self.push(LineKind::Chips(std::mem::take(&mut chips)), depth);
                    }
                    self.part(other, depth);
                }
            }
        }
        if !chips.is_empty() {
            self.push(LineKind::Chips(chips), depth);
        }
    }
}

/// A field's value as text: a string as it is, a number or a boolean as
/// written, nothing for anything else.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_picture_written_into_a_view_is_read_there() {
        assert_eq!(
            inline_picture("data:image/png;base64,iVBORw=="),
            Some(vec![0x89, 0x50, 0x4e, 0x47])
        );
        assert_eq!(inline_picture("data:text/plain,hi"), None);
        assert_eq!(inline_picture("/out/a.png"), None);
    }

    #[test]
    fn a_view_is_drawn_in_lines() {
        let view = View::from_json(&json!([
            { "type": "row", "children": [
                { "type": "badge", "text": "Idle", "tone": "good" },
                { "type": "button", "label": "Free", "action": "free" },
                { "type": "text", "text": "12 GB" },
            ] },
            { "type": "section", "title": "Run", "children": [
                { "type": "form", "action": "run", "submit": "Go", "fields": [
                    { "key": "steps", "type": "number", "value": 20 },
                ] },
            ] },
        ]));
        let lines = lines(&view);
        let kinds: Vec<_> = lines.iter().map(|l| (&l.kind, l.depth)).collect();
        assert!(matches!(kinds[0], (LineKind::Chips(chips), 0) if chips.len() == 2));
        assert!(matches!(
            kinds[1],
            (LineKind::Text { text: "12 GB", .. }, 0)
        ));
        assert!(matches!(kinds[2], (LineKind::Title("Run"), 0)));
        assert!(matches!(kinds[3], (LineKind::Field { form: 0, .. }, 1)));
        assert!(matches!(
            kinds[4],
            (
                LineKind::Submit {
                    form: 0,
                    action: "run",
                    label: "Go"
                },
                1
            )
        ));
        assert_eq!(lines.len(), 5);
    }

    #[test]
    fn a_progress_with_an_action_has_its_button() {
        let view = View::from_json(&json!([
            { "type": "progress", "value": 0.5, "label": "a.bin", "action": "stop", "args": { "id": 2 } },
            { "type": "progress", "label": "b.bin" },
        ]));
        let lines = lines(&view);
        let LineKind::Progress {
            button: Some((words, action)),
            ..
        } = &lines[0].kind
        else {
            panic!("a progress with a button: {lines:?}");
        };
        assert_eq!((*words, action.name.as_str()), ("Stop", "stop"));
        assert_eq!(action.args, json!({ "id": 2 }));
        assert!(matches!(
            lines[1].kind,
            LineKind::Progress { button: None, .. }
        ));
    }
}
