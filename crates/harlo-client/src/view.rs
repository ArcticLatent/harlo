//! Views plugins draw, in Harlo's plugin view format: in panels beside a
//! session and under the tool calls they answer or render.
//!
//! The server checks a view before any client gets it; reading one here
//! is forgiving still, so a part this client doesn't know (from a newer
//! server) is left out rather than failing the whole view.

// Rust guideline compliant 2026-10-09

use serde_json::{Value, json};

/// A view: its parts, drawn one under another.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    /// Its parts.
    pub parts: Vec<ViewPart>,
}

impl View {
    /// Reads a view from the server's JSON: a part, or a list of parts.
    #[must_use]
    pub fn from_json(value: &Value) -> Self {
        let parts = match value {
            Value::Array(list) => list.iter().filter_map(ViewPart::from_json).collect(),
            Value::Null => Vec::new(),
            one => ViewPart::from_json(one).into_iter().collect(),
        };
        Self { parts }
    }

    /// Whether it has nothing to draw.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Whether it shows a picture or a video, anywhere in its parts.
    #[must_use]
    pub fn shows_media(&self) -> bool {
        self.parts.iter().any(ViewPart::shows_media)
    }

    /// Whether it has something to press or fill in, anywhere in its parts.
    #[must_use]
    pub fn has_controls(&self) -> bool {
        self.parts.iter().any(ViewPart::has_controls)
    }

    /// Where the pictures and videos it shows are, in order.
    #[must_use]
    pub fn media(&self) -> Vec<&str> {
        let mut found = Vec::new();
        for part in &self.parts {
            part.media(&mut found);
        }
        found
    }

    /// It without the pictures and videos at the places `drop` picks.
    ///
    /// A gallery keeps the pictures left; a stack, row or section left with
    /// nothing goes too.
    #[must_use]
    pub fn without_media(&self, drop: impl Fn(&str) -> bool) -> Self {
        Self {
            parts: (self.parts.iter())
                .filter_map(|part| part.without_media(&drop))
                .collect(),
        }
    }
}

/// A view under a tool call, with the plugin that drew it, whose actions
/// and pictures it uses.
#[derive(Debug, Clone, PartialEq)]
pub struct CallView {
    /// The plugin, by name.
    pub plugin: String,
    /// The view.
    pub view: View,
}

impl CallView {
    /// Reads a call's view from the server's JSON; `None` without the
    /// plugin's name.
    #[must_use]
    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            plugin: value["plugin"].as_str()?.to_owned(),
            view: View::from_json(&value["view"]),
        })
    }
}

/// How a part's words are coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    /// As the text around it.
    #[default]
    Plain,
    /// Quieter, for what matters less.
    Muted,
    /// Something that went well.
    Good,
    /// Something that went wrong.
    Bad,
    /// Something to look at.
    Warning,
    /// The accent colour.
    Accent,
}

impl Tone {
    fn from_json(value: &Value) -> Self {
        match value.as_str() {
            Some("muted") => Self::Muted,
            Some("good") => Self::Good,
            Some("bad") => Self::Bad,
            Some("warning") => Self::Warning,
            Some("accent" | "primary") => Self::Accent,
            _ => Self::Plain,
        }
    }
}

/// What pressing something in a view does: the plugin's action `name`
/// with `args`, or one of Harlo's own, whose names start `harlo.`.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewAction {
    /// The action's name.
    pub name: String,
    /// What it's given.
    pub args: Value,
}

impl ViewAction {
    /// The action part `part` names in `action`, with its `args`.
    fn of(part: &Value) -> Option<Self> {
        let name = part["action"].as_str()?.to_owned();
        Some(Self {
            name,
            args: part.get("args").cloned().unwrap_or(Value::Null),
        })
    }

    /// Whether it's one of Harlo's own, done by the client.
    #[must_use]
    pub fn is_builtin(&self) -> bool {
        self.name.starts_with("harlo.")
    }
}

/// A picture in a view: an address, a path on the server's computer, or
/// `data:` text.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewPicture {
    /// Where it is.
    pub src: String,
    /// What it shows, in words.
    pub alt: Option<String>,
    /// What pressing it does.
    pub action: Option<ViewAction>,
}

impl ViewPicture {
    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            src: value["src"].as_str()?.to_owned(),
            alt: text(value, "alt"),
            action: ViewAction::of(value),
        })
    }
}

/// A video in a view: an address, or a path on the server's computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewVideo {
    /// Where it is.
    pub src: String,
    /// A line under it.
    pub caption: Option<String>,
    /// Whether it plays at once, without sound; otherwise it shows its
    /// first frame until it's played.
    pub autoplay: bool,
    /// Whether it starts again at its end.
    pub looping: bool,
    /// Whether it starts without sound.
    pub muted: bool,
}

impl ViewVideo {
    fn from_json(value: &Value) -> Option<Self> {
        let on = |key: &str| value[key].as_bool() == Some(true);
        Some(Self {
            src: value["src"].as_str()?.to_owned(),
            caption: text(value, "caption"),
            autoplay: on("autoplay"),
            looping: on("loop"),
            muted: on("muted") || on("autoplay"),
        })
    }
}

/// An item of a list part.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewItem {
    /// What it is.
    pub text: String,
    /// A line under it.
    pub detail: Option<String>,
    /// A badge beside it.
    pub badge: Option<String>,
    /// The badge's tone.
    pub tone: Tone,
    /// What pressing it does.
    pub action: Option<ViewAction>,
}

/// The kinds of field a form part has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewFieldKind {
    /// Text typed in.
    Text,
    /// A number typed in.
    Number,
    /// One of its options.
    Select,
    /// On or off.
    Toggle,
    /// A number between its least and most, dragged.
    Slider,
}

/// A field of a form part.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewField {
    /// The key its value is given under.
    pub key: String,
    /// What it's called.
    pub label: String,
    /// What kind of field it is.
    pub kind: ViewFieldKind,
    /// The options of a select, as (value, label).
    pub options: Vec<(String, String)>,
    /// What it holds at first.
    pub value: Value,
    /// The least, most and step of a number or slider.
    pub range: (f64, f64, f64),
    /// What an empty field shows.
    pub placeholder: Option<String>,
}

impl ViewField {
    fn from_json(value: &Value) -> Option<Self> {
        let key = value["key"].as_str()?.to_owned();
        let kind = match value["type"].as_str() {
            Some("number") => ViewFieldKind::Number,
            Some("select") => ViewFieldKind::Select,
            Some("toggle") => ViewFieldKind::Toggle,
            Some("slider") => ViewFieldKind::Slider,
            _ => ViewFieldKind::Text,
        };
        let options = value["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| match o {
                Value::String(v) => Some((v.clone(), v.clone())),
                o => {
                    let v = scalar(&o["value"])?;
                    let label = o["label"].as_str().map_or_else(|| v.clone(), str::to_owned);
                    Some((v, label))
                }
            })
            .collect();
        let number = |name: &str, or: f64| value[name].as_f64().unwrap_or(or);
        Some(Self {
            label: text(value, "label").unwrap_or_else(|| key.clone()),
            key,
            kind,
            options,
            value: value.get("value").cloned().unwrap_or(Value::Null),
            range: (
                number("min", 0.0),
                number("max", 100.0),
                number("step", 1.0),
            ),
            placeholder: text(value, "placeholder"),
        })
    }
}

/// A part of a view.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewPart {
    /// Parts one under another.
    Stack(Vec<ViewPart>),
    /// Parts side by side, wrapping.
    Row(Vec<ViewPart>),
    /// Parts under a title, set apart.
    Section {
        /// Its title.
        title: Option<String>,
        /// Its parts.
        children: Vec<ViewPart>,
    },
    /// A heading.
    Heading(String),
    /// Words.
    Text {
        /// The words.
        text: String,
        /// Their colour.
        tone: Tone,
        /// Whether they're in the code font.
        mono: bool,
    },
    /// Markdown.
    Markdown(String),
    /// A short label in a pill.
    Badge {
        /// The label.
        text: String,
        /// Its colour.
        tone: Tone,
    },
    /// How far something has come.
    Progress {
        /// From 0 to 1; `None` when it isn't known.
        value: Option<f64>,
        /// What's coming along.
        label: Option<String>,
        /// A button at the end of its label, such as one that stops it:
        /// its words and what it does.
        button: Option<(String, ViewAction)>,
    },
    /// A picture.
    Image(ViewPicture),
    /// Pictures in a grid.
    Gallery(Vec<ViewPicture>),
    /// A video, with its controls.
    Video(ViewVideo),
    /// Names and values.
    KeyValue(Vec<(String, String, Tone)>),
    /// A table.
    Table {
        /// Its columns' names.
        columns: Vec<String>,
        /// Its rows' cells.
        rows: Vec<Vec<String>>,
    },
    /// A list of items.
    List(Vec<ViewItem>),
    /// A button.
    Button {
        /// Its label.
        label: String,
        /// What it does.
        action: ViewAction,
        /// Its colour.
        tone: Tone,
    },
    /// Fields and a button that sends them to an action.
    Form {
        /// The action they're sent to, as its `args`.
        action: String,
        /// The button's label.
        submit: String,
        /// Its fields.
        fields: Vec<ViewField>,
    },
    /// A line between parts.
    Divider,
    /// What shows where there's nothing yet.
    Empty(String),
    /// Lines of a program's output.
    Log(Vec<String>),
}

impl ViewPart {
    /// Whether it is, or holds, a button or a form.
    #[must_use]
    pub fn has_controls(&self) -> bool {
        match self {
            Self::Button { .. } | Self::Form { .. } => true,
            Self::Stack(parts)
            | Self::Row(parts)
            | Self::Section {
                children: parts, ..
            } => parts.iter().any(Self::has_controls),
            Self::Image(_)
            | Self::Gallery(_)
            | Self::Video(_)
            | Self::Heading(_)
            | Self::Text { .. }
            | Self::Markdown(_)
            | Self::Badge { .. }
            | Self::Progress { .. }
            | Self::KeyValue(_)
            | Self::Table { .. }
            | Self::List(_)
            | Self::Divider
            | Self::Empty(_)
            | Self::Log(_) => false,
        }
    }

    /// Whether it is, or holds, a picture or a video.
    #[must_use]
    pub fn shows_media(&self) -> bool {
        match self {
            Self::Image(_) | Self::Gallery(_) | Self::Video(_) => true,
            Self::Stack(parts)
            | Self::Row(parts)
            | Self::Section {
                children: parts, ..
            } => parts.iter().any(Self::shows_media),
            Self::Heading(_)
            | Self::Text { .. }
            | Self::Markdown(_)
            | Self::Badge { .. }
            | Self::Progress { .. }
            | Self::KeyValue(_)
            | Self::Table { .. }
            | Self::List(_)
            | Self::Button { .. }
            | Self::Form { .. }
            | Self::Divider
            | Self::Empty(_)
            | Self::Log(_) => false,
        }
    }

    /// Adds where the pictures and videos it shows are to `found`.
    fn media<'a>(&'a self, found: &mut Vec<&'a str>) {
        match self {
            Self::Image(picture) => found.push(&picture.src),
            Self::Gallery(pictures) => found.extend(pictures.iter().map(|p| p.src.as_str())),
            Self::Video(video) => found.push(&video.src),
            Self::Stack(parts)
            | Self::Row(parts)
            | Self::Section {
                children: parts, ..
            } => {
                for part in parts {
                    part.media(found);
                }
            }
            Self::Heading(_)
            | Self::Text { .. }
            | Self::Markdown(_)
            | Self::Badge { .. }
            | Self::Progress { .. }
            | Self::KeyValue(_)
            | Self::Table { .. }
            | Self::List(_)
            | Self::Button { .. }
            | Self::Form { .. }
            | Self::Divider
            | Self::Empty(_)
            | Self::Log(_) => {}
        }
    }

    /// It without the pictures and videos at the places `drop` picks;
    /// `None` when nothing of it is left.
    fn without_media(&self, drop: &impl Fn(&str) -> bool) -> Option<Self> {
        let kept = |parts: &[Self]| -> Vec<Self> {
            parts.iter().filter_map(|p| p.without_media(drop)).collect()
        };
        match self {
            Self::Image(picture) => (!drop(&picture.src)).then(|| self.clone()),
            Self::Video(video) => (!drop(&video.src)).then(|| self.clone()),
            Self::Gallery(pictures) => {
                let left: Vec<ViewPicture> = (pictures.iter())
                    .filter(|p| !drop(&p.src))
                    .cloned()
                    .collect();
                (!left.is_empty()).then_some(Self::Gallery(left))
            }
            Self::Stack(parts) => Some(kept(parts)).filter(|p| !p.is_empty()).map(Self::Stack),
            Self::Row(parts) => Some(kept(parts)).filter(|p| !p.is_empty()).map(Self::Row),
            Self::Section { title, children } => Some(kept(children))
                .filter(|p| !p.is_empty())
                .map(|children| Self::Section {
                    title: title.clone(),
                    children,
                }),
            Self::Heading(_)
            | Self::Text { .. }
            | Self::Markdown(_)
            | Self::Badge { .. }
            | Self::Progress { .. }
            | Self::KeyValue(_)
            | Self::Table { .. }
            | Self::List(_)
            | Self::Button { .. }
            | Self::Form { .. }
            | Self::Divider
            | Self::Empty(_)
            | Self::Log(_) => Some(self.clone()),
        }
    }

    /// Reads a part; `None` for one this client doesn't know.
    #[must_use]
    pub fn from_json(value: &Value) -> Option<Self> {
        let children = || -> Vec<Self> {
            value["children"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Self::from_json)
                .collect()
        };
        let words = || text(value, "text").unwrap_or_default();
        let tone = || Tone::from_json(&value["tone"]);
        Some(match value["type"].as_str()? {
            "stack" => Self::Stack(children()),
            "row" => Self::Row(children()),
            "section" => Self::Section {
                title: text(value, "title"),
                children: children(),
            },
            "heading" => Self::Heading(words()),
            "text" => Self::Text {
                text: words(),
                tone: tone(),
                mono: value["mono"].as_bool() == Some(true),
            },
            "markdown" => Self::Markdown(words()),
            "badge" => Self::Badge {
                text: words(),
                tone: tone(),
            },
            "progress" => Self::Progress {
                value: value["value"].as_f64().map(|v| v.clamp(0.0, 1.0)),
                label: text(value, "label"),
                button: ViewAction::of(value).map(|action| {
                    (
                        text(value, "button").unwrap_or_else(|| "Stop".to_owned()),
                        action,
                    )
                }),
            },
            "image" => Self::Image(ViewPicture::from_json(value)?),
            "gallery" => Self::Gallery(list(value, "images", ViewPicture::from_json)),
            "video" => Self::Video(ViewVideo::from_json(value)?),
            "keyvalue" => Self::KeyValue(list(value, "items", |item| {
                Some((
                    scalar(&item["key"])?,
                    scalar(&item["value"]).unwrap_or_default(),
                    Tone::from_json(&item["tone"]),
                ))
            })),
            "table" => Self::Table {
                columns: list(value, "columns", scalar),
                rows: list(value, "rows", |row| {
                    Some(
                        row.as_array()?
                            .iter()
                            .map(|c| scalar(c).unwrap_or_default())
                            .collect(),
                    )
                }),
            },
            "list" => Self::List(list(value, "items", |item| {
                Some(ViewItem {
                    text: scalar(&item["text"])?,
                    detail: text(item, "detail"),
                    badge: text(item, "badge"),
                    tone: Tone::from_json(&item["tone"]),
                    action: ViewAction::of(item),
                })
            })),
            "button" => Self::Button {
                label: text(value, "label").unwrap_or_default(),
                action: ViewAction::of(value)?,
                tone: tone(),
            },
            "form" => Self::Form {
                action: value["action"].as_str()?.to_owned(),
                submit: text(value, "submit").unwrap_or_else(|| "Send".to_owned()),
                fields: list(value, "fields", ViewField::from_json),
            },
            "divider" => Self::Divider,
            "empty" => Self::Empty(words()),
            "log" => Self::Log(list(value, "lines", scalar)),
            _ => return None,
        })
    }
}

/// The text at `key` of `value`, when there's some.
fn text(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// A string, number or boolean as text.
fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The items at `key` of `value`, each read by `read`.
fn list<T>(value: &Value, key: &str, read: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    value[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(read)
        .collect()
}

/// A view written back in the format plugins give it, holding only what
/// this client read: for a client that draws views from JSON, such as the
/// phone.
impl From<&View> for Value {
    fn from(view: &View) -> Self {
        Self::Array(view.parts.iter().map(Self::from).collect())
    }
}

impl From<&ViewPart> for Value {
    fn from(part: &ViewPart) -> Self {
        let parts =
            |children: &[ViewPart]| -> Vec<Self> { children.iter().map(Self::from).collect() };
        match part {
            ViewPart::Stack(children) => json!({ "type": "stack", "children": parts(children) }),
            ViewPart::Row(children) => json!({ "type": "row", "children": parts(children) }),
            ViewPart::Section { title, children } => {
                json!({ "type": "section", "title": title, "children": parts(children) })
            }
            ViewPart::Heading(text) => json!({ "type": "heading", "text": text }),
            ViewPart::Text { text, tone, mono } => {
                json!({ "type": "text", "text": text, "tone": tone.name(), "mono": mono })
            }
            ViewPart::Markdown(text) => json!({ "type": "markdown", "text": text }),
            ViewPart::Badge { text, tone } => {
                json!({ "type": "badge", "text": text, "tone": tone.name() })
            }
            ViewPart::Progress {
                value,
                label,
                button,
            } => {
                let mut out = json!({ "type": "progress", "value": value, "label": label });
                if let Some((words, action)) = button {
                    out["button"] = json!(words);
                    add_action(&mut out, Some(action));
                }
                out
            }
            ViewPart::Image(picture) => {
                let mut part = Self::from(picture);
                part["type"] = json!("image");
                part
            }
            ViewPart::Gallery(pictures) => json!({
                "type": "gallery",
                "images": pictures.iter().map(Self::from).collect::<Vec<_>>(),
            }),
            ViewPart::Video(video) => json!({
                "type": "video", "src": video.src, "caption": video.caption,
                "autoplay": video.autoplay, "loop": video.looping, "muted": video.muted,
            }),
            ViewPart::KeyValue(items) => json!({
                "type": "keyvalue",
                "items": items
                    .iter()
                    .map(|(key, value, tone)| json!({ "key": key, "value": value, "tone": tone.name() }))
                    .collect::<Vec<_>>(),
            }),
            ViewPart::Table { columns, rows } => {
                json!({ "type": "table", "columns": columns, "rows": rows })
            }
            ViewPart::List(items) => json!({
                "type": "list",
                "items": items
                    .iter()
                    .map(|item| {
                        let mut out = json!({
                            "text": item.text, "detail": item.detail,
                            "badge": item.badge, "tone": item.tone.name(),
                        });
                        add_action(&mut out, item.action.as_ref());
                        out
                    })
                    .collect::<Vec<_>>(),
            }),
            ViewPart::Button {
                label,
                action,
                tone,
            } => {
                let mut out = json!({ "type": "button", "label": label, "tone": tone.name() });
                add_action(&mut out, Some(action));
                out
            }
            ViewPart::Form {
                action,
                submit,
                fields,
            } => json!({
                "type": "form", "action": action, "submit": submit,
                "fields": fields.iter().map(Self::from).collect::<Vec<_>>(),
            }),
            ViewPart::Divider => json!({ "type": "divider" }),
            ViewPart::Empty(text) => json!({ "type": "empty", "text": text }),
            ViewPart::Log(lines) => json!({ "type": "log", "lines": lines }),
        }
    }
}

impl From<&ViewPicture> for Value {
    fn from(picture: &ViewPicture) -> Self {
        let mut out = json!({ "src": picture.src, "alt": picture.alt });
        add_action(&mut out, picture.action.as_ref());
        out
    }
}

impl From<&ViewField> for Value {
    fn from(field: &ViewField) -> Self {
        let kind = match field.kind {
            ViewFieldKind::Text => "text",
            ViewFieldKind::Number => "number",
            ViewFieldKind::Select => "select",
            ViewFieldKind::Toggle => "toggle",
            ViewFieldKind::Slider => "slider",
        };
        let (min, max, step) = field.range;
        json!({
            "key": field.key, "label": field.label, "type": kind,
            "options": field
                .options
                .iter()
                .map(|(value, label)| json!({ "value": value, "label": label }))
                .collect::<Vec<_>>(),
            "value": field.value, "min": min, "max": max, "step": step,
            "placeholder": field.placeholder,
        })
    }
}

impl Tone {
    /// The tone's name in a view.
    const fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Muted => "muted",
            Self::Good => "good",
            Self::Bad => "bad",
            Self::Warning => "warning",
            Self::Accent => "accent",
        }
    }
}

/// Puts `action`'s name and arguments on the part `out`, when it has one.
fn add_action(out: &mut Value, action: Option<&ViewAction>) {
    if let Some(action) = action {
        out["action"] = json!(action.name);
        out["args"] = action.args.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_written_back_reads_the_same() {
        let view = View::from_json(&json!([
            { "type": "section", "title": "Queue", "children": [
                { "type": "text", "text": "Running", "tone": "good", "mono": true },
                { "type": "progress", "value": 0.5, "label": "Step 10/20" },
                { "type": "progress", "label": "a.bin", "action": "stop", "args": { "id": 2 }, "button": "Halt" },
                { "type": "gallery", "images": [{ "src": "a.png", "alt": "A", "action": "pick", "args": { "n": 1 } }] },
                { "type": "video", "src": "out.mp4", "caption": "Clip", "loop": true },
            ] },
            { "type": "keyvalue", "items": [{ "key": "VRAM", "value": "12 GB", "tone": "warning" }] },
            { "type": "table", "columns": ["a", "b"], "rows": [["1", "2"]] },
            { "type": "list", "items": [{ "text": "One", "detail": "d", "badge": "b", "action": "open" }] },
            { "type": "button", "label": "Cancel", "action": "cancel", "tone": "bad" },
            { "type": "form", "action": "run", "submit": "Go", "fields": [
                { "key": "steps", "type": "slider", "min": 1, "max": 50, "value": 20 },
                { "key": "size", "type": "select", "options": [{ "value": 1024, "label": "Large" }] },
                { "key": "prompt", "placeholder": "A fox" },
            ] },
            { "type": "divider" }, { "type": "empty", "text": "Nothing" }, { "type": "log", "lines": ["x"] },
            { "type": "row", "children": [{ "type": "badge", "text": "new" }, { "type": "heading", "text": "H" }] },
            { "type": "markdown", "text": "**b**" },
        ]));
        assert_eq!(view.parts.len(), 11);
        assert_eq!(View::from_json(&Value::from(&view)), view);
    }

    #[test]
    fn a_view_is_read_forgivingly() {
        let view = View::from_json(&json!({ "type": "stack", "children": [
            { "type": "heading", "text": "Queue" },
            { "type": "audio", "src": "x" },
            { "type": "keyvalue", "items": [{ "key": "VRAM", "value": 12, "tone": "good" }] },
            { "type": "button", "label": "Cancel", "action": "cancel", "args": { "id": 3 }, "tone": "bad" },
            { "type": "form", "action": "run", "fields": [
                { "key": "steps", "type": "slider", "min": 1, "max": 50 },
                { "key": "size", "type": "select", "options": ["512", { "value": 1024, "label": "Large" }] },
            ] },
        ] }));
        let stopped =
            ViewPart::from_json(&json!({ "type": "progress", "value": 2, "action": "stop" }));
        let Some(ViewPart::Progress {
            value,
            button: Some((words, action)),
            ..
        }) = stopped
        else {
            panic!("a progress with a button: {stopped:?}");
        };
        assert_eq!(
            (value, words.as_str(), action.name.as_str()),
            (Some(1.0), "Stop", "stop")
        );
        let [ViewPart::Stack(parts)] = view.parts.as_slice() else {
            panic!("a stack: {view:?}");
        };
        assert_eq!(parts.len(), 4, "the unknown part is left out");
        let video = ViewPart::from_json(
            &json!({ "type": "video", "src": "/out/a.mp4", "autoplay": true, "loop": true }),
        );
        assert_eq!(
            video,
            Some(ViewPart::Video(ViewVideo {
                src: "/out/a.mp4".into(),
                caption: None,
                autoplay: true,
                looping: true,
                muted: true,
            }))
        );
        assert_eq!(
            parts[1],
            ViewPart::KeyValue(vec![("VRAM".into(), "12".into(), Tone::Good)])
        );
        let ViewPart::Button { action, tone, .. } = &parts[2] else {
            panic!("a button");
        };
        assert_eq!(
            (action.name.as_str(), action.args["id"].as_i64(), *tone),
            ("cancel", Some(3), Tone::Bad)
        );
        let ViewPart::Form { submit, fields, .. } = &parts[3] else {
            panic!("a form");
        };
        assert_eq!(submit, "Send");
        assert_eq!(fields[0].range, (1.0, 50.0, 1.0));
        assert_eq!(
            fields[1].options[1],
            ("1024".to_owned(), "Large".to_owned())
        );
        assert!(View::from_json(&Value::Null).is_empty());
    }
}
