//! What Hyprland tells of the desktop, over its socket.
//!
//! A request is a word, `j/` before it for an answer in JSON, and the answer
//! is all there is to read.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use xa11y::Rect;

use crate::desk::{self, EVERYWHERE, View, Window, rect};

/// How far a window's border and its groups' bar reach past its contents,
/// with room for the wide ones some like.
const BORDER: i32 = 32;

/// The layer in front of tiled windows but behind one that fills the
/// screen. The ones below are wallpapers.
const TOP: u8 = 2;

/// The compositor, by the socket it answers on.
#[derive(Debug)]
pub(crate) struct Hyprland {
    socket: PathBuf,
}

/// A window, as the compositor lists it, the lowest first.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a key of the compositor's own list"
)]
struct Client {
    address: String,
    mapped: bool,
    hidden: bool,
    at: [i32; 2],
    size: [i32; 2],
    workspace: Workspace,
    floating: bool,
    #[serde(default)]
    pinned: bool,
    /// How much of the screen it fills: nothing special when zero.
    #[serde(default)]
    fullscreen: u8,
    title: String,
    pid: i64,
    #[serde(default)]
    xwayland: bool,
    /// Its name in the compositor's protocols. Older versions don't say.
    #[serde(default)]
    stable_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
struct Workspace {
    name: String,
}

/// A monitor.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Monitor {
    x: i32,
    y: i32,
    /// In its own pixels, before it is scaled and turned.
    width: i32,
    height: i32,
    scale: f64,
    /// Which way it is turned: sideways when odd.
    transform: u8,
    active_workspace: Workspace,
    /// The one drawn over it, without a name when there is none.
    #[serde(default)]
    special_workspace: Workspace,
    #[serde(default)]
    disabled: bool,
}

/// The panels of one monitor, by layer.
#[derive(Debug, Clone, Deserialize)]
struct Layers {
    levels: HashMap<u8, Vec<Panel>>,
}

/// A panel, dock, launcher or wallpaper.
#[derive(Debug, Clone, Deserialize)]
struct Panel {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// The window with the keyboard; without an address when none has it.
#[derive(Debug, Default, Deserialize)]
struct Active {
    #[serde(default)]
    address: String,
}

#[derive(Debug, Deserialize)]
struct Lock {
    locked: bool,
}

/// How many panels take every key, asked in the language of its config: only
/// there does it tell. (1 is the layer shell protocol's word for "every".)
const TAKERS: &str = "local n = 0; for _, panel in ipairs(hl.get_layers()) do \
                      if panel.mapped and panel.keyboard_interactivity == 1 then n = n + 1 end \
                      end; return n";

impl Hyprland {
    /// The compositor of the Wayland display this process is on, when it is
    /// a Hyprland.
    pub(crate) fn here() -> Option<Self> {
        let session = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        let socket = Path::new(&runtime)
            .join("hypr")
            .join(session)
            .join(".socket.sock");
        desk::same_session(&socket)?;
        let here = Self { socket };
        // One that can't say this is left alone: keys meant for an app could
        // land in a launcher.
        here.keyboard_taken().ok()?;
        Some(here)
    }

    /// What the compositor answers to `request`.
    fn say(&self, request: &str) -> Result<String, String> {
        let answer = || -> std::io::Result<String> {
            let mut stream = desk::connect(&self.socket)?;
            stream.write_all(request.as_bytes())?;
            let mut said = String::new();
            stream.read_to_string(&mut said)?;
            Ok(said)
        };
        answer().map_err(|error| format!("The desktop's compositor didn't answer: {error}"))
    }

    /// What the compositor knows of `what`.
    fn ask<T: DeserializeOwned>(&self, what: &str) -> Result<T, String> {
        serde_json::from_str(&self.say(&format!("j/{what}"))?).map_err(|error| {
            format!("Harlo couldn't read what the desktop's compositor said: {error}")
        })
    }

    /// The windows there are now.
    pub(crate) fn windows(&self) -> Result<Vec<Window>, String> {
        let monitors: Vec<Monitor> = self.ask("monitors")?;
        let clients: Vec<Client> = self.ask("clients")?;
        self.told(clients, &monitors)
    }

    /// `clients` as windows, with the one that has the keyboard marked.
    fn told(&self, clients: Vec<Client>, monitors: &[Monitor]) -> Result<Vec<Window>, String> {
        let active = if self.awake()? && !self.keyboard_taken()? {
            self.ask::<Active>("activewindow")?.address
        } else {
            String::new()
        };
        Ok(clients
            .into_iter()
            .filter(|client| client.mapped)
            .map(|client| Window {
                active: client.address == active,
                visible: client.shows(monitors),
                pid: u32::try_from(client.pid).ok(),
                place: client.place(),
                stretched: client.xwayland,
                title: client.title,
                capture: client.stable_id,
                id: client.address,
            })
            .collect())
    }

    /// The desktop now, as seen from the window `id`.
    pub(crate) fn view(&self, id: &str) -> Result<View, String> {
        let monitors: Vec<Monitor> = self.ask("monitors")?;
        let clients: Vec<Client> = self.ask("clients")?;
        let layers: HashMap<String, Layers> = self.ask("layers")?;
        Ok(View {
            over: over(&clients, layers.values(), &monitors, id),
            screens: monitors.iter().filter_map(Monitor::place).collect(),
            windows: self.told(clients, &monitors)?,
        })
    }

    /// Whether the screen isn't locked.
    pub(crate) fn awake(&self) -> Result<bool, String> {
        Ok(!self.ask::<Lock>("locked")?.locked)
    }

    /// Whether a launcher or the like has every key to itself, which leaves
    /// the window under it active in all the compositor tells otherwise.
    fn keyboard_taken(&self) -> Result<bool, String> {
        let said = self.say(&format!("repl {TAKERS}"))?;
        let takers: u32 = said
            .trim()
            .parse()
            .map_err(|_error| format!("The desktop's compositor didn't answer: {said}"))?;
        Ok(takers > 0)
    }

    /// Brings the window `id` to the front with the keyboard.
    pub(crate) fn focus(&self, id: &str) -> Result<(), String> {
        let window = format!("window = 'address:{id}'");
        let said = self.say(&format!("dispatch hl.dsp.focus({{ {window} }})"))?;
        if said.trim() != "ok" {
            return Err(format!("The desktop's compositor refused: {}", said.trim()));
        }
        // A tiled window has nothing over it to rise above, and the answer
        // doesn't matter: what covers it is looked at.
        self.say(&format!(
            "dispatch hl.dsp.window.alter_zorder({{ {window}, mode = 'top' }})"
        ))?;
        Ok(())
    }
}

/// Where something shows, or may, over the window `id`: everywhere when
/// that window is gone.
fn over<'a>(
    clients: &[Client],
    layers: impl Iterator<Item = &'a Layers>,
    monitors: &[Monitor],
    id: &str,
) -> Vec<Rect> {
    let Some(at) = clients.iter().position(|client| client.address == id) else {
        return vec![EVERYWHERE];
    };
    let window = &clients[at];
    let panels = layers
        .flat_map(|layers| &layers.levels)
        .filter(|&(&level, _)| level > TOP || (level == TOP && window.fullscreen == 0))
        .flat_map(|(_, panels)| panels)
        .filter_map(|panel| rect(panel.x, panel.y, panel.w, panel.h));
    let others = clients.iter().enumerate().filter_map(|(index, other)| {
        let above = other.pinned
            || other.fullscreen != 0
            || (other.floating && (!window.floating || index > at));
        (index != at && above && other.shows(monitors))
            .then(|| other.reach())
            .flatten()
    });
    panels.chain(others).collect()
}

impl Client {
    /// Whether it shows: on a workspace that does, not behind another of its
    /// group.
    fn shows(&self, monitors: &[Monitor]) -> bool {
        self.mapped
            && !self.hidden
            && (self.pinned
                || monitors.iter().any(|monitor| {
                    self.workspace == monitor.active_workspace
                        || self.workspace == monitor.special_workspace
                }))
    }

    /// Where its contents are on the desktop, or are going.
    fn place(&self) -> Option<Rect> {
        let ([x, y], [width, height]) = (self.at, self.size);
        rect(x, y, width, height)
    }

    /// Where it may be drawn, with what the compositor puts around it.
    fn reach(&self) -> Option<Rect> {
        let ([x, y], [width, height]) = (self.at, self.size);
        rect(
            x - BORDER,
            y - BORDER,
            width + 2 * BORDER,
            height + 2 * BORDER,
        )
    }
}

impl Monitor {
    /// Where it is on the desktop.
    fn place(&self) -> Option<Rect> {
        if self.disabled || self.scale <= 0.0 {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a monitor's size in pixels, made no larger than it fits"
        )]
        let scaled = |pixels: i32| (f64::from(pixels) / self.scale).round() as i32;
        let (width, height) = (scaled(self.width), scaled(self.height));
        if self.transform.is_multiple_of(2) {
            rect(self.x, self.y, width, height)
        } else {
            rect(self.x, self.y, height, width)
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use xa11y::Point;

    use super::*;
    use crate::screen::contains;

    fn monitors() -> Vec<Monitor> {
        serde_json::from_value(json!([
            { "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.5, "transform": 0,
              "activeWorkspace": { "id": 1, "name": "1" },
              "specialWorkspace": { "id": 0, "name": "" } },
            { "x": 1280, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "transform": 1,
              "activeWorkspace": { "id": 3, "name": "3" } },
        ]))
        .expect("monitors")
    }

    fn client(address: &str, workspace: &str, place: [i32; 4], more: &Value) -> Client {
        let [x, y, width, height] = place;
        let mut said = json!({
            "address": address, "mapped": true, "hidden": false, "at": [x, y],
            "size": [width, height], "workspace": { "id": 1, "name": workspace },
            "floating": false, "title": address, "pid": 7, "stableId": "1f",
        });
        for (key, value) in more.as_object().expect("an object") {
            said[key] = value.clone();
        }
        serde_json::from_value(said).expect("a client")
    }

    fn covered(clients: &[Client], layers: &Value, id: &str) -> bool {
        let layers: HashMap<String, Layers> =
            serde_json::from_value(layers.clone()).expect("layers");
        over(clients, layers.values(), &monitors(), id)
            .into_iter()
            .any(|place| contains(place, Point::new(200, 200)))
    }

    #[test]
    fn a_monitor_is_as_large_as_it_shows() {
        let places: Vec<_> = monitors().iter().filter_map(Monitor::place).collect();
        assert_eq!(Some(places[0]), rect(0, 0, 1280, 720));
        assert_eq!(Some(places[1]), rect(1280, 0, 1080, 1920));
    }

    #[test]
    fn a_window_is_covered_by_what_is_drawn_over_it() {
        let tile = client("0xa", "1", [0, 0, 600, 600], &json!({}));
        let float = |address, workspace, more: &Value| {
            let mut said = json!({ "floating": true });
            for (key, value) in more.as_object().expect("an object") {
                said[key] = value.clone();
            }
            client(address, workspace, [100, 100, 300, 300], &said)
        };
        let none = json!({});
        let plain = json!({});
        assert!(!covered(std::slice::from_ref(&tile), &none, "0xa"));
        assert!(covered(
            &[float("0xb", "1", &plain), tile.clone()],
            &none,
            "0xa"
        ));
        assert!(!covered(
            &[tile.clone(), float("0xb", "2", &plain)],
            &none,
            "0xa"
        ));
        assert!(covered(
            &[tile.clone(), float("0xb", "2", &json!({ "pinned": true }))],
            &none,
            "0xa"
        ));
        // Of two that float, the later one is on top.
        let two = [float("0xb", "1", &plain), float("0xc", "1", &plain)];
        assert!(covered(&two, &none, "0xb"));
        assert!(!covered(&two, &none, "0xc"));
        assert!(covered(&two, &none, "0xgone"));
    }

    #[test]
    fn panels_cover_a_window_and_wallpapers_do_not() {
        let tile = client("0xa", "1", [0, 0, 600, 600], &json!({}));
        let full = client("0xa", "1", [0, 0, 1280, 720], &json!({ "fullscreen": 2 }));
        let at = |level: &str| {
            json!({ "DP-1": { "levels": { level: [
                { "address": "0x1", "x": 0, "y": 0, "w": 1280, "h": 720, "namespace": "n" }
            ] } } })
        };
        for (level, over_tile, over_full) in
            [("0", false, false), ("2", true, false), ("3", true, true)]
        {
            assert_eq!(
                covered(std::slice::from_ref(&tile), &at(level), "0xa"),
                over_tile
            );
            assert_eq!(
                covered(std::slice::from_ref(&full), &at(level), "0xa"),
                over_full
            );
        }
    }
}
