//! What plugins draw: views in Harlo's plugin view format, in panels of
//! their own beside a session, under the tool calls their code answers,
//! and under the calls of their MCP servers' tools they render; and the
//! pictures and videos those views show.
//!
//! A view is a part, or a list of parts drawn one under another. Each
//! part is an object whose `type` says what it is (see [`PARTS`]); a
//! `stack`, `row` or `section` holds parts of its own in `children`.
//! Clients draw them natively, so a plugin's view looks like the rest of
//! the window and needs no browser.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::code::{self, Kind, Program, Within};
use crate::server::{Refusal, Server};

/// The kinds of part a view is made of.
pub(crate) const PARTS: [&str; 19] = [
    "stack", "row", "section", "heading", "text", "markdown", "badge", "progress", "image",
    "gallery", "video", "keyvalue", "table", "list", "button", "form", "divider", "empty", "log",
];

/// The parts that hold parts of their own, in `children`.
const HOLDERS: [&str; 3] = ["stack", "row", "section"];

/// The most parts a view has, counting the items of lists, galleries,
/// tables, key–value lists and forms.
const PART_COUNT: usize = 200;

/// How deep parts nest.
const DEPTH: usize = 8;

/// The most videos a view shows: each one is a player in the window.
const VIDEOS: usize = 4;

/// The largest view, as JSON.
pub(crate) const VIEW_SIZE: usize = 256 * 1024;

/// The largest view under a tool call: it's kept in the session's
/// history, and every client reads it.
pub(crate) const CALL_VIEW_SIZE: usize = 64 * 1024;

/// The most panels a plugin has.
const PANELS: usize = 4;

/// The most MCP tools a plugin renders the calls of.
const RENDERS: usize = 32;

/// The largest picture a view's address or path gives.
const PICTURE_SIZE: u64 = 32 * 1024 * 1024;

/// The sides a picture may be asked for at, shrunk: a thumbnail to a
/// screen's width.
const PICTURE_SIDES: std::ops::RangeInclusive<u32> = 32..=4096;

/// Where a video a view shows is, for the server to send it on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Media {
    /// A file on this computer, sent in the byte ranges asked for.
    File(PathBuf),
    /// An address on a host the plugin may reach, fetched as it's asked.
    Address(reqwest::Url),
}

/// A panel a plugin adds beside sessions, as `plugin.json` names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct PanelSpec {
    /// Its name, as its code registers it with `harlo.panel`.
    pub name: String,
    /// What the window calls it.
    pub title: String,
    /// The icon it's shown with, by name; the plugin's own when none.
    #[serde(default)]
    pub icon: Option<String>,
    /// How often it's drawn again while open, in seconds; only when it
    /// opens and after an action when none.
    #[serde(default)]
    pub refresh: Option<u64>,
}

/// Why a plugin's `panels` and `renders` can't be used; none when they
/// can. `servers` are the names of its own MCP servers, the only ones it
/// may render the calls of.
pub(super) fn fault(
    panels: &[PanelSpec],
    renders: &[String],
    servers: &Map<String, Value>,
) -> Option<String> {
    if panels.len() > PANELS {
        return Some(format!("It adds more than {PANELS} panels."));
    }
    for panel in panels {
        if !code::tool_name(&panel.name) {
            return Some(format!(
                "\"{}\" can't name a panel: letters, digits and _ only.",
                panel.name
            ));
        }
        if panel.title.trim().is_empty() {
            return Some(format!("The panel \"{}\" has no title.", panel.name));
        }
        if panel.refresh == Some(0) {
            return Some(format!(
                "The panel \"{}\" can't be drawn again more than once a second.",
                panel.name
            ));
        }
    }
    let twice = panels
        .iter()
        .enumerate()
        .find(|(at, p)| panels[..*at].iter().any(|o| o.name == p.name));
    if let Some((_, panel)) = twice {
        return Some(format!("It names the panel \"{}\" twice.", panel.name));
    }
    if renders.len() > RENDERS {
        return Some(format!("It renders more than {RENDERS} tools."));
    }
    renders.iter().find_map(|tool| {
        let own = tool
            .split_once('.')
            .is_some_and(|(server, name)| servers.contains_key(server) && !name.is_empty());
        (!own).then(|| {
            format!(
                "It can render only its own MCP servers' tools, as <server>.<tool>: not \"{tool}\"."
            )
        })
    })
}

/// `view` as clients get it, once it's seen to be one they can draw:
/// a list of parts is a `stack` of them, and nothing is an empty one.
///
/// # Errors
///
/// Why it isn't a view: a part of no known type, too many parts, parts
/// nested too deep, or more than `size` bytes of JSON.
pub(crate) fn checked(view: Value, size: usize) -> Result<Value, String> {
    let view = match view {
        Value::Null => json!({ "type": "stack", "children": [] }),
        Value::Array(parts) => json!({ "type": "stack", "children": parts }),
        part => part,
    };
    let mut count = Count::default();
    part_fault(&view, 0, &mut count)?;
    if count.parts > PART_COUNT {
        return Err(format!("It has more than {PART_COUNT} parts."));
    }
    if count.videos > VIDEOS {
        return Err(format!("It has more than {VIDEOS} videos."));
    }
    let length = view.to_string().len();
    if length > size {
        return Err(format!(
            "It's larger than {} KiB; show less, or pictures by address instead of inline.",
            size / 1024
        ));
    }
    Ok(view)
}

/// The parts of a view, and its videos, counted.
#[derive(Default)]
struct Count {
    parts: usize,
    videos: usize,
}

/// Why `part`, at depth `depth`, isn't one clients draw; counts its parts
/// into `count`.
fn part_fault(part: &Value, depth: usize, count: &mut Count) -> Result<(), String> {
    if depth > DEPTH {
        return Err(format!("Its parts nest more than {DEPTH} deep."));
    }
    let Some(kind) = part["type"].as_str() else {
        return Err("A part has no \"type\".".to_owned());
    };
    if !PARTS.contains(&kind) {
        return Err(format!(
            "A part's type \"{kind}\" isn't one Harlo draws: {}.",
            PARTS.join(", ")
        ));
    }
    if kind == "video" {
        if !part["src"].is_string() {
            return Err("A video part has no \"src\".".to_owned());
        }
        count.videos += 1;
    }
    count.parts += 1;
    let items = |key: &str| part[key].as_array().map_or(0, Vec::len);
    count.parts += match kind {
        "gallery" => items("images"),
        "keyvalue" | "list" => items("items"),
        "table" => items("rows"),
        "form" => items("fields"),
        _ => 0,
    };
    if HOLDERS.contains(&kind) {
        for child in part["children"].as_array().into_iter().flatten() {
            part_fault(child, depth + 1, count)?;
        }
    }
    Ok(())
}

/// A view that says a plugin's view couldn't be drawn, and why.
pub(crate) fn failed(plugin: &str, why: &str) -> Value {
    json!({ "type": "text", "tone": "bad", "text": format!("{plugin}'s view couldn't be drawn: {why}") })
}

/// A call's view as clients get it: the view, and the plugin that drew
/// it, whose actions and pictures it uses.
fn drawn_by(plugin: &str, view: Value) -> Value {
    let mut drawn = serde_json::Map::new();
    drawn.insert("plugin".to_owned(), Value::String(plugin.to_owned()));
    drawn.insert("view".to_owned(), view);
    Value::Object(drawn)
}

/// The most details a call's description gives.
const DETAILS: usize = 8;

/// The longest a description's phrase, a detail's name or its value may
/// be, in characters; longer ones are cut.
const WANTS_LENGTH: usize = 100;
const KEY_LENGTH: usize = 40;
const VALUE_LENGTH: usize = 300;

/// The longest whole value a plugin gives beside a shortened one, to copy.
const FULL_LENGTH: usize = 2000;

/// How long a card waits for its plugin's words; it shows the call's
/// input instead after that, so a slow host never holds the question.
const DESCRIBE_WAIT: core::time::Duration = core::time::Duration::from_secs(5);

/// A call's description as a plugin gave it, checked: `{wants, details}`
/// with the phrase completing "Allow the agent to …" and at most
/// [`DETAILS`] names and values, each cut to length; none when it gives
/// neither.
fn described(said: &Value) -> Option<Value> {
    let cut = |text: &str, most: usize| -> String {
        let text = text.trim();
        match text.char_indices().nth(most) {
            Some((at, _)) => format!("{}…", &text[..at]),
            None => text.to_owned(),
        }
    };
    let wants = (said["wants"].as_str())
        .map(|w| cut(w, WANTS_LENGTH))
        .filter(|w| !w.is_empty());
    let details: Vec<Value> = (said["details"].as_array().into_iter().flatten())
        .filter_map(|d| {
            let key = cut(d["key"].as_str()?, KEY_LENGTH);
            let value = match &d["value"] {
                Value::String(text) => cut(text, VALUE_LENGTH),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            // The whole value, when the shown one is shortened.
            let full = (d["full"].as_str())
                .map(|f| cut(f, FULL_LENGTH))
                .filter(|f| !f.is_empty() && *f != value);
            (!key.is_empty() && !value.is_empty())
                .then(|| json!({ "key": key, "value": value, "full": full }))
        })
        .take(DETAILS)
        .collect();
    (wants.is_some() || !details.is_empty()).then(|| json!({ "wants": wants, "details": details }))
}

/// What a plugin's tool returned, split into what the script (and the
/// model) gets and the view a person is shown, with the plugin's name: a
/// tool that returns `{ result, view }` and nothing else gives both.
pub(crate) fn split(plugin: &str, value: Value) -> (Value, Option<Value>) {
    match value {
        Value::Object(mut both)
            if both.len() == 2 && both.contains_key("result") && both.contains_key("view") =>
        {
            let view = both.remove("view").unwrap_or_default();
            let result = both.remove("result").unwrap_or_default();
            let view = checked(view, CALL_VIEW_SIZE).unwrap_or_else(|why| failed(plugin, &why));
            (result, Some(drawn_by(plugin, view)))
        }
        other => (other, None),
    }
}

/// The folder and session a view is drawn for.
#[derive(Debug)]
struct Place {
    directory: Option<String>,
    /// The session's ID and folder.
    session: Option<(String, String)>,
}

impl Place {
    /// What code drawing the view runs within.
    fn within(&self) -> Within<'_> {
        Within {
            session: self.session.as_ref().map(|(i, d)| (i.as_str(), d.as_str())),
            directory: self.directory.as_deref(),
            tools: None,
        }
    }
}

impl Program {
    /// Runs this plugin's `kind` named `name` with `args` within
    /// `within`, and checks the view it returns, of at most `size` bytes.
    async fn view_of(
        &self,
        server: &Server,
        kind: Kind,
        name: &str,
        args: Value,
        within: Within<'_>,
        size: usize,
    ) -> Result<Value, String> {
        let value = self.call(server, kind, name, args, within).await?;
        checked(value, size).map_err(|why| format!("The plugin {}'s view: {why}", self.plugin))
    }
}

impl Server {
    /// The code of plugin `name`, while it's in use.
    fn program_of(&self, name: &str) -> Result<Arc<Program>, Refusal> {
        self.plugin_programs()
            .into_iter()
            .find(|program| program.plugin == name)
            .ok_or_else(|| {
                Refusal::NotFound(format!(
                    "{name} isn't a plugin in use with code: allow what it asks for first."
                ))
            })
    }

    /// The folder and session a view is drawn for: `session`'s folder, or
    /// else `directory`.
    fn view_place(&self, directory: Option<&str>, session: Option<&str>) -> Result<Place, Refusal> {
        let session = session
            .map(|id| self.session(id))
            .transpose()?
            .map(|s| (s.id, s.location.directory));
        let directory = session
            .as_ref()
            .map(|(_, d)| d.clone())
            .or_else(|| directory.map(str::to_owned));
        Ok(Place { directory, session })
    }

    /// Panel `panel` of plugin `name` as its code draws it now, for the
    /// folder `directory` and session `session` beside it.
    ///
    /// # Errors
    ///
    /// When the plugin isn't in use, has no such panel, or its code fails
    /// or returns something that isn't a view.
    pub(crate) async fn plugin_panel(
        &self,
        name: &str,
        panel: &str,
        directory: Option<&str>,
        session: Option<&str>,
    ) -> Result<Value, Refusal> {
        let program = self.program_of(name)?;
        let place = self.view_place(directory, session)?;
        let within = place.within();
        program
            .view_of(self, Kind::Panel, panel, json!({}), within, VIEW_SIZE)
            .await
            .map_err(Refusal::Bad)
    }

    /// Runs action `action` of plugin `name` with `args`, pressed in one
    /// of its views for folder `directory` and session `session`; the
    /// view it returns to draw in that one's place, if any.
    ///
    /// # Errors
    ///
    /// When the plugin isn't in use, or its code fails or returns
    /// something that isn't a view.
    pub(crate) async fn plugin_action(
        &self,
        name: &str,
        action: &str,
        args: Value,
        directory: Option<&str>,
        session: Option<&str>,
    ) -> Result<Option<Value>, Refusal> {
        let program = self.program_of(name)?;
        let place = self.view_place(directory, session)?;
        let within = place.within();
        let value = program
            .call(self, Kind::Action, action, args, within)
            .await
            .map_err(Refusal::Bad)?;
        if value.is_null() {
            return Ok(None);
        }
        checked(value, VIEW_SIZE)
            .map(Some)
            .map_err(|why| Refusal::Bad(format!("The plugin {name}'s view: {why}")))
    }

    /// The view a plugin in use draws for a call of MCP tool `tool` of
    /// server `server` with `args` that answered `result`, for session
    /// `session` in `directory`; none when no plugin renders it. Only a
    /// plugin whose own server it is renders it: one the person's config
    /// names the same isn't the plugin's.
    pub(crate) async fn mcp_view(
        &self,
        server: &str,
        tool: &str,
        args: &Value,
        result: &Value,
        session: Option<(&str, &str)>,
    ) -> Option<Value> {
        let path = format!("{server}.{tool}");
        let directory = session.map(|(_, d)| d);
        let configured = directory.map(|d| self.folder(d).config.mcp[server].clone());
        let plugins = self.plugins_in_use();
        let plugin = plugins.iter().find(|plugin| {
            plugin.code.as_ref().is_some_and(|p| p.renders(&path))
                && plugin
                    .mcp
                    .get(server)
                    .is_some_and(|own| configured.as_ref().is_none_or(|c| c == own))
        })?;
        let program = plugin.code.as_ref()?;
        let within = Within {
            session,
            directory,
            tools: None,
        };
        let input = json!({ "tool": path, "args": args, "result": result });
        let view = program
            .view_of(self, Kind::Render, &path, input, within, CALL_VIEW_SIZE)
            .await
            .unwrap_or_else(|why| failed(&program.plugin, &why));
        Some(drawn_by(&program.plugin, view))
    }

    /// What the plugin that draws calls of MCP tool `tool` of server
    /// `server` says a call with `args` would do, for the person asked to
    /// allow it: `{wants, details: [{key, value}]}`, checked; none when no
    /// plugin draws the tool, or it doesn't describe it.
    pub(crate) async fn mcp_ask(
        &self,
        server: &str,
        tool: &str,
        args: &Value,
        session: Option<(&str, &str)>,
    ) -> Option<Value> {
        let path = format!("{server}.{tool}");
        let directory = session.map(|(_, d)| d);
        let configured = directory.map(|d| self.folder(d).config.mcp[server].clone());
        let plugins = self.plugins_in_use();
        let plugin = plugins.iter().find(|plugin| {
            plugin.code.as_ref().is_some_and(|p| p.renders(&path))
                && plugin
                    .mcp
                    .get(server)
                    .is_some_and(|own| configured.as_ref().is_none_or(|c| c == own))
        })?;
        let program = plugin.code.as_ref()?;
        let within = Within {
            session,
            directory,
            tools: None,
        };
        let input = json!({ "tool": path, "args": args });
        // (A plugin that registers no description for the tool throws.)
        let call = program.call(self, Kind::Describe, &path, input, within);
        let said = tokio::time::timeout(DESCRIBE_WAIT, call).await.ok()?.ok()?;
        described(&said)
    }

    /// The picture at `src` that a view of plugin `name` shows, shrunk to
    /// at most `side` pixels a side when asked: its bytes and type.
    ///
    /// `src` is an address on a host the plugin may reach, or the path of
    /// a file in the plugin's own folders or in `directory`, the folder the
    /// view is drawn for.
    ///
    /// # Errors
    ///
    /// When the plugin isn't in use, `src` is somewhere it may not show,
    /// or the picture can't be read.
    pub(crate) async fn plugin_picture(
        &self,
        name: &str,
        src: &str,
        directory: Option<&str>,
        side: Option<u32>,
    ) -> Result<(Vec<u8>, String), Refusal> {
        let bytes = match self.plugin_media(name, src, directory).await? {
            Media::Address(url) => fetched(url).await?,
            Media::File(path) => read(&path).await?,
        };
        tokio::task::spawn_blocking(move || picture(bytes, side))
            .await
            .map_err(|e| Refusal::Bad(e.to_string()))?
    }

    /// Where the picture or video at `src` that a view of plugin `name`
    /// shows is, once it's checked that the view may show it.
    ///
    /// `src` is an address on a host the plugin may reach, or the path of
    /// a file in the plugin's own folders or in `directory`, the folder the
    /// view is drawn for.
    ///
    /// # Errors
    ///
    /// When the plugin isn't in use, or `src` is somewhere it may not show.
    pub(crate) async fn plugin_media(
        &self,
        name: &str,
        src: &str,
        directory: Option<&str>,
    ) -> Result<Media, Refusal> {
        let program = self.program_of(name)?;
        if src.starts_with("http://") || src.starts_with("https://") {
            let url = reqwest::Url::parse(src)
                .map_err(|e| Refusal::Bad(format!("{src} isn't an address: {e}")))?;
            if let Some(why) = program.refuses(&url) {
                return Err(Refusal::Bad(why));
            }
            return Ok(Media::Address(url));
        }
        let allowed = [
            Some(self.plugin_data(name)),
            program.main.parent().map(Path::to_path_buf),
            directory.map(PathBuf::from),
        ];
        within(Path::new(src), &allowed).await.map(Media::File)
    }
}

/// The bytes at `url`, up to [`PICTURE_SIZE`].
async fn fetched(url: reqwest::Url) -> Result<Vec<u8>, Refusal> {
    let failed = |e: reqwest::Error| Refusal::Bad(format!("The picture couldn't be fetched: {e}"));
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(failed)?;
    let mut answer = client.get(url).send().await.map_err(failed)?;
    if !answer.status().is_success() {
        return Err(Refusal::Bad(format!(
            "The picture's address answered {}.",
            answer.status()
        )));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(failed)? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > PICTURE_SIZE {
            return Err(Refusal::Bad("The picture is too large to show.".to_owned()));
        }
    }
    Ok(bytes)
}

/// The real path of the file at `path`, when it's inside one of the
/// folders `allowed`.
async fn within(path: &Path, allowed: &[Option<PathBuf>]) -> Result<PathBuf, Refusal> {
    let refused = || Refusal::Bad(format!("A view can't show {}.", path.display()));
    if !path.is_absolute() {
        return Err(refused());
    }
    let real = tokio::fs::canonicalize(path)
        .await
        .map_err(|_gone| Refusal::NotFound(format!("There's nothing at {}.", path.display())))?;
    let mut inside = false;
    for folder in allowed.iter().flatten() {
        if let Ok(folder) = tokio::fs::canonicalize(folder).await
            && real.starts_with(&folder)
        {
            inside = true;
            break;
        }
    }
    if !inside {
        return Err(refused());
    }
    Ok(real)
}

/// The picture at `real`, a path [`within`] gave, up to [`PICTURE_SIZE`].
async fn read(real: &Path) -> Result<Vec<u8>, Refusal> {
    let size = tokio::fs::metadata(real).await.map_or(0, |m| m.len());
    if size > PICTURE_SIZE {
        return Err(Refusal::Bad("The picture is too large to show.".to_owned()));
    }
    tokio::fs::read(real)
        .await
        .map_err(|e| Refusal::Bad(format!("{} can't be read: {e}", real.display())))
}

/// `bytes` as a picture to send, shrunk to `side` pixels a side when that's
/// asked and smaller: its bytes and type.
fn picture(bytes: Vec<u8>, side: Option<u32>) -> Result<(Vec<u8>, String), Refusal> {
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| Refusal::Bad(e.to_string()))?;
    let Some(format) = reader.format() else {
        return Err(Refusal::Bad("That isn't a picture.".to_owned()));
    };
    let mime = format.to_mime_type().to_owned();
    let Some(side) = side.map(|s| s.clamp(*PICTURE_SIDES.start(), *PICTURE_SIDES.end())) else {
        return Ok((bytes, mime));
    };
    let fits = reader
        .into_dimensions()
        .is_ok_and(|(w, h)| w.max(h) <= side);
    if fits {
        return Ok((bytes, mime));
    }
    let shrunk = image::load_from_memory(&bytes)
        .map_err(|e| Refusal::Bad(format!("The picture can't be read: {e}")))?
        .thumbnail(side, side);
    let mut out = std::io::Cursor::new(Vec::new());
    if shrunk.color().has_alpha() {
        shrunk
            .write_to(&mut out, image::ImageFormat::Png)
            .map_err(|e| Refusal::Bad(e.to_string()))?;
        Ok((out.into_inner(), "image/png".to_owned()))
    } else {
        image::DynamicImage::ImageRgb8(shrunk.to_rgb8())
            .write_to(&mut out, image::ImageFormat::Jpeg)
            .map_err(|e| Refusal::Bad(e.to_string()))?;
        Ok((out.into_inner(), "image/jpeg".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortened_value_keeps_its_whole_one_to_copy() {
        let said = json!({ "wants": "download a model", "details": [
            { "key": "From", "value": "Hugging Face · a/b · main",
              "full": "https://huggingface.co/a/b/resolve/main/c.safetensors" },
            { "key": "File", "value": "c.safetensors", "full": "c.safetensors" },
            { "key": "Into", "value": "models", "full": 7 },
        ] });
        let details = described(&said).expect("described")["details"].clone();
        assert_eq!(
            details[0]["full"],
            "https://huggingface.co/a/b/resolve/main/c.safetensors"
        );
        assert!(details[1]["full"].is_null(), "the same as shown");
        assert!(details[2]["full"].is_null(), "not text");
    }

    #[test]
    fn a_view_is_checked_before_its_drawn() {
        let list = checked(json!([{ "type": "heading", "text": "Queue" }]), VIEW_SIZE);
        assert_eq!(list.expect("a view")["type"], "stack");
        assert_eq!(
            checked(Value::Null, VIEW_SIZE).expect("empty")["children"],
            json!([])
        );
        let odd = checked(json!({ "type": "audio" }), VIEW_SIZE).expect_err("unknown");
        assert!(odd.contains("\"audio\" isn't one Harlo draws"), "{odd}");
        let nowhere = checked(json!({ "type": "video" }), VIEW_SIZE).expect_err("no src");
        assert!(nowhere.contains("no \"src\""), "{nowhere}");
        let video = json!({ "type": "video", "src": "/tmp/clip.mp4" });
        checked(json!([video, video, video, video]), VIEW_SIZE).expect("four videos");
        let five = checked(json!([video, video, video, video, video]), VIEW_SIZE);
        assert!(five.expect_err("five videos").contains("4 videos"));
        let many = json!({ "type": "list", "items": vec![json!({ "text": "x" }); 250] });
        checked(many, VIEW_SIZE).expect_err("too many parts");
        let mut deep = json!({ "type": "text", "text": "x" });
        for _ in 0..10 {
            deep = json!({ "type": "stack", "children": [deep] });
        }
        assert!(checked(deep, VIEW_SIZE).expect_err("deep").contains("nest"));
        let large = json!({ "type": "text", "text": "x".repeat(70_000) });
        checked(large.clone(), CALL_VIEW_SIZE).expect_err("too large under a call");
        checked(large, VIEW_SIZE).expect("fits a panel");
    }

    #[test]
    fn a_tool_returns_its_result_and_a_view() {
        let (result, view) = split(
            "studio",
            json!({ "result": { "id": 4 }, "view": { "type": "badge", "text": "Queued" } }),
        );
        assert_eq!(result, json!({ "id": 4 }));
        let view = view.expect("a view");
        assert_eq!(
            (view["plugin"].as_str(), &view["view"]["text"]),
            (Some("studio"), &json!("Queued"))
        );
        let (result, view) = split("studio", json!({ "result": 1, "other": 2 }));
        assert_eq!(result, json!({ "result": 1, "other": 2 }));
        assert!(view.is_none());
        let (_, view) = split("studio", json!({ "result": 1, "view": { "type": "nope" } }));
        assert_eq!(view.expect("a failure")["view"]["tone"], "bad");
    }

    #[test]
    fn panels_and_renders_are_checked() {
        let servers = json!({ "comfyui": {} });
        let servers = servers.as_object().expect("object");
        let panel = |name: &str| PanelSpec {
            name: name.to_owned(),
            title: "ComfyUI".to_owned(),
            icon: None,
            refresh: Some(2),
        };
        assert_eq!(
            fault(&[panel("queue")], &["comfyui.job".to_owned()], servers),
            None
        );
        assert!(fault(&[panel("a-b")], &[], servers).is_some());
        assert!(fault(&[panel("q"), panel("q")], &[], servers).is_some());
        let other = fault(&[], &["github.search".to_owned()], servers).expect("not its own");
        assert!(other.contains("only its own MCP servers"), "{other}");
    }

    #[test]
    fn a_picture_is_shrunk_when_asked() {
        let big = image::RgbImage::from_pixel(800, 400, image::Rgb([200, 10, 10]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(big)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png");
        let png = png.into_inner();
        let (same, mime) = picture(png.clone(), None).expect("as it is");
        assert_eq!((same.len(), mime.as_str()), (png.len(), "image/png"));
        let (small, mime) = picture(png, Some(200)).expect("shrunk");
        assert_eq!(mime, "image/jpeg");
        let side = image::load_from_memory(&small).expect("a picture");
        assert_eq!((side.width(), side.height()), (200, 100));
        picture(b"not a picture".to_vec(), None).expect_err("not a picture");
    }
}
