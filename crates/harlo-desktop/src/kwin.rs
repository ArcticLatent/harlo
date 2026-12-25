//! What `KWin`, KDE Plasma's compositor, tells of the desktop.
//!
//! `KWin` tells of its windows to scripts it runs. Each question is a script
//! of a few lines: it is loaded, answers over D-Bus and is unloaded again,
//! so nothing of Harlo's stays in the person's desktop.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use futures_util::{FutureExt as _, StreamExt as _};
use rustix::process::Pid;
use serde::Deserialize;
use xa11y::{Rect, Screenshot};
use zbus::{Connection, Fd, MessageStream, OwnedVariant, Proxy, Variant};

use crate::desk::{self, EVERYWHERE, View, Window, rect};
use crate::wayland::{Pixel, Unseen};

/// How long `KWin` has to answer.
const ANSWER: Duration = Duration::from_secs(3);

/// How often its answer is looked for.
const LOOK: Duration = Duration::from_millis(2);

/// The largest picture read, in bytes: a window over several of the largest
/// monitors has less.
const LARGEST: usize = 1 << 30;

/// `KWin`'s name on the session's bus.
const KWIN: &str = "org.kde.KWin";

/// The path and interface scripts are loaded through.
const SCRIPTING: (&str, &str) = ("/Scripting", "org.kde.kwin.Scripting");

/// The path and interface pictures are taken through.
const PICTURES: (&str, &str) = ("/org/kde/KWin/ScreenShot2", "org.kde.KWin.ScreenShot2");

/// What tells whether the screen is locked: `KWin` itself, by this name.
const LOCK: (&str, &str) = ("org.freedesktop.ScreenSaver", "/ScreenSaver");

/// The path, interface and method a script answers to.
const TOLD: (&str, &str, &str) = ("/run/harlo/Desktop", "run.harlo.Desktop", "Told");

/// Tells of every window, the lowest first, and every monitor. `ANSWER`
/// stands for where to.
///
/// Older versions name some of this otherwise, so nothing is taken to be
/// there.
const TELL: &str = r"
const place = (r) => r ? [r.x, r.y, r.width, r.height].map(Math.round) : [0, 0, 0, 0];
const here = (w) => !w.desktops || w.desktops.length === 0 || w.desktops.includes(
    workspace.currentDesktopForScreen && w.output
        ? workspace.currentDesktopForScreen(w.output) : workspace.currentDesktop);
callDBus(ANSWER, JSON.stringify({
    windows: workspace.stackingOrder.map((w) => ({
        id: String(w.internalId), pid: w.pid, title: w.caption, active: w.active,
        shown: !w.minimized && !w.hidden && !w.deleted && here(w),
        contents: place(w.clientGeometry), frame: place(w.frameGeometry),
        x11: Boolean(w.windowId || w.window), popup: Boolean(w.popupWindow),
    })),
    screens: workspace.screens.map((s) => place(s.geometry)),
}));
";

/// Brings the window `ID` to the front, then says it's done.
const FOCUS: &str = r"
const found = workspace.stackingOrder.find((w) => String(w.internalId) === ID);
if (found) { found.minimized = false; workspace.activeWindow = found; }
callDBus(ANSWER, JSON.stringify(Boolean(found)));
";

/// KDE Plasma's compositor.
#[derive(Debug)]
pub(crate) struct Kwin(());

/// What [`TELL`] answers.
#[derive(Debug, Deserialize)]
struct Told {
    windows: Vec<Listed>,
    screens: Vec<[i32; 4]>,
}

/// A window, panel, notification or menu, as `KWin` tells of it.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a question of its own, answered by the script"
)]
#[derive(Debug, Clone, Deserialize)]
struct Listed {
    id: String,
    pid: i64,
    #[serde(default)]
    title: String,
    active: bool,
    shown: bool,
    /// Where its contents are.
    contents: [i32; 4],
    /// Where it is with the title bar `KWin` draws.
    frame: [i32; 4],
    x11: bool,
    /// Whether it is a menu, a tooltip or the like.
    popup: bool,
}

impl Kwin {
    /// The compositor of the Wayland display this process is on, when it is
    /// `KWin`.
    pub(crate) fn here() -> Option<Self> {
        let pid = zbus::block_on(async {
            let bus = bus().await?;
            let names = zbus::fdo::DBusProxy::new(&bus).await?;
            let pid = names
                .get_connection_unix_process_id(KWIN.try_into()?)
                .await?;
            Ok::<u32, zbus::Error>(pid)
        })
        .ok()?;
        let pid = Pid::from_raw(i32::try_from(pid).ok()?)?;
        desk::is_display(pid).then_some(Self(()))
    }

    /// The windows, panels and monitors there are now.
    fn told(&self) -> Result<Told, String> {
        let said = run(TELL)?;
        let mut told: Told = serde_json::from_str(&said).map_err(|error| {
            format!("Harlo couldn't read what the desktop's compositor said: {error}")
        })?;
        if !self.awake()? {
            // What was in front stays so for KWin; for the keyboard and the
            // pointer the lock screen is.
            for window in &mut told.windows {
                window.active = false;
            }
        }
        Ok(told)
    }

    /// The windows there are now.
    pub(crate) fn windows(&self) -> Result<Vec<Window>, String> {
        Ok(self.told()?.windows.into_iter().map(Window::from).collect())
    }

    /// The desktop now, as seen from the window `id`.
    pub(crate) fn view(&self, id: &str) -> Result<View, String> {
        let told = self.told()?;
        Ok(View {
            over: over(&told.windows, id),
            windows: told.windows.into_iter().map(Window::from).collect(),
            screens: told.screens.into_iter().filter_map(whole).collect(),
        })
    }

    /// Whether the screen isn't locked.
    #[expect(
        clippy::unused_self,
        reason = "asked of the desktop that was found, like the rest"
    )]
    pub(crate) fn awake(&self) -> Result<bool, String> {
        let (name, path) = LOCK;
        zbus::block_on(async {
            let bus = bus().await?;
            let names = zbus::fdo::DBusProxy::new(&bus).await?;
            if !names.name_has_owner(name.try_into()?).await? {
                // A desktop without a lock screen is never locked.
                return Ok(true);
            }
            let lock = Proxy::new(&bus, name, path, name).await?;
            let locked: bool = lock.call("GetActive", &()).await?;
            Ok(!locked)
        })
        .map_err(silent)
    }

    /// Brings the window `id` to the front with the keyboard.
    #[expect(
        clippy::unused_self,
        reason = "asked of the desktop that was found, like the rest"
    )]
    pub(crate) fn focus(&self, id: &str) -> Result<(), String> {
        let id = serde_json::to_string(id).map_err(|error| error.to_string())?;
        match run(&FOCUS.replace("ID", &id))?.as_str() {
            "true" => Ok(()),
            _ => Err("The window is gone.".to_owned()),
        }
    }

    /// A picture of the contents of the window `id`, whatever covers it.
    #[expect(
        clippy::unused_self,
        reason = "asked of the desktop that was found, like the rest"
    )]
    pub(crate) fn picture(&self, id: &str) -> Result<Screenshot, Unseen> {
        let (mut reader, writer) = std::io::pipe().map_err(|error| error.to_string())?;
        let (path, interface) = PICTURES;
        let said: HashMap<String, OwnedVariant> = zbus::block_on(async {
            let bus = bus().await?;
            let pictures = Proxy::new(&bus, KWIN, path, interface).await?;
            let options = HashMap::from([
                ("include-shadow", Variant::from(false)),
                ("include-decoration", Variant::from(false)),
            ]);
            pictures
                .call("CaptureWindow", &(id, options, Fd::from(&writer)))
                .await
        })
        .map_err(silent)?;
        // KWin has its own end by now, and reading ends when it closes that.
        drop(writer);
        let number = |name: &str| {
            said.get(name)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| "The desktop's picture has no size.".to_owned())
        };
        let (width, height) = (number("width")?, number("height")?);
        let (row, format) = (number("stride")?, number("format")?);
        let size = usize::try_from(u64::from(row) * u64::from(height))
            .ok()
            .filter(|&size| size <= LARGEST)
            .ok_or_else(|| "The desktop's picture is too large.".to_owned())?;
        let mut raw = vec![0; size];
        reader
            .read_exact(&mut raw)
            .map_err(|error| format!("The desktop's picture ended early: {error}"))?;
        let pixels = pixel(format)
            .and_then(|pixel| pixel.rgba(&raw, width, row))
            .ok_or_else(|| "The desktop's picture is of an unknown kind.".to_owned())?;
        Ok(Screenshot::new(width, height, pixels, 1.0))
    }
}

/// Which of the keyboard's layouts is in use; the first when KDE doesn't
/// say.
pub(crate) fn layout() -> u32 {
    let name = "org.kde.keyboard";
    zbus::block_on(async {
        let bus = bus().await?;
        let layouts = Proxy::new(&bus, name, "/Layouts", "org.kde.KeyboardLayouts").await?;
        layouts.call("getLayout", &()).await
    })
    .unwrap_or_default()
}

/// A connection to the session's bus that doesn't wait long.
async fn bus() -> zbus::Result<Connection> {
    zbus::connection::Builder::session()
        .method_timeout(ANSWER)
        .build()
        .await
}

/// What is said when `KWin` doesn't answer.
#[expect(
    clippy::needless_pass_by_value,
    reason = "it is what an error is turned into its words with"
)]
fn silent(error: zbus::Error) -> String {
    format!("The desktop's compositor didn't answer: {error}")
}

/// A script on disk while `KWin` reads it, gone when dropped.
struct Script(PathBuf);

impl Script {
    fn new(name: &str, text: &str) -> std::io::Result<Self> {
        let folder =
            std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let path = folder.join(format!("{name}.js"));
        let mut file = std::fs::File::create_new(&path)?;
        let script = Self(path);
        file.write_all(text.as_bytes())?;
        Ok(script)
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        // A few lines in a folder the session's end empties anyway.
        drop(std::fs::remove_file(&self.0));
    }
}

/// What `script` answers, run in `KWin` once.
fn run(script: &str) -> Result<String, String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("harlo-{}-{count}", std::process::id());
    let said = zbus::block_on(async {
        let bus = bus().await?;
        let own = bus
            .unique_name()
            .map(ToString::to_string)
            .unwrap_or_default();
        let (path, interface, method) = TOLD;
        let answer = [&own, path, interface, method].map(|part| format!("'{part}'"));
        let text = script.replace("ANSWER", &answer.join(", "));
        let file =
            Script::new(&name, &text).map_err(|error| zbus::Error::Failure(error.to_string()))?;
        let mut heard = MessageStream::from(&bus);
        let (at, scripting) = SCRIPTING;
        let scripts = Proxy::new(&bus, KWIN, at, scripting).await?;
        let place = file.0.to_string_lossy();
        let number: i32 = scripts.call("loadScript", &(&*place, &name)).await?;
        let loaded = format!("{at}/Script{number}");
        let started = async {
            let script = Proxy::new(&bus, KWIN, loaded.as_str(), "org.kde.kwin.Script").await?;
            script.call::<_, _, ()>("run", &()).await
        }
        .await;
        let said = started.and_then(|()| listen(&mut heard));
        // In any case nothing of Harlo's stays.
        let gone: zbus::Result<bool> = scripts.call("unloadScript", &(&name,)).await;
        gone.and(said)
    });
    said.map_err(silent)
}

/// What a script says, when it does.
fn listen(heard: &mut MessageStream) -> zbus::Result<String> {
    let started = Instant::now();
    while started.elapsed() < ANSWER {
        match heard.next().now_or_never() {
            Some(Some(message)) => {
                let message = message?;
                let header = message.header();
                if header.member().is_some_and(|member| member == TOLD.2) {
                    return message.body().deserialize();
                }
            }
            Some(None) => break,
            None => thread::sleep(LOOK),
        }
    }
    Err(zbus::Error::Failure("it didn't say".to_owned()))
}

/// Where something shows over the window `id`: everywhere when that window
/// is gone. Its app's own open menus don't count, as they are what may be
/// meant.
fn over(windows: &[Listed], id: &str) -> Vec<Rect> {
    let Some(at) = windows.iter().position(|window| window.id == id) else {
        return vec![EVERYWHERE];
    };
    let own = windows[at].pid;
    windows
        .iter()
        .skip(at + 1)
        .filter(|window| window.shown && !(window.popup && window.pid == own))
        .filter_map(|window| whole(window.frame))
        .collect()
}

fn whole([x, y, width, height]: [i32; 4]) -> Option<Rect> {
    rect(x, y, width, height)
}

/// How Qt's picture `format` stores a pixel; `None` for one `KWin` doesn't use
/// for this.
fn pixel(format: u32) -> Option<Pixel> {
    let order = match format {
        // 32-bit colors, which are stored from the blue end.
        4..=6 => [2, 1, 0],
        // Bytes in the order red, green, blue.
        16..=18 => [0, 1, 2],
        _ => return None,
    };
    Some(Pixel { order, bytes: 4 })
}

impl From<Listed> for Window {
    fn from(listed: Listed) -> Self {
        Self {
            capture: listed.id.clone(),
            pid: u32::try_from(listed.pid).ok(),
            active: listed.active,
            visible: listed.shown,
            place: whole(listed.contents),
            stretched: listed.x11,
            title: listed.title,
            id: listed.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use xa11y::Point;

    use super::*;
    use crate::screen::contains;

    fn listed(id: &str, shown: bool, frame: [i32; 4]) -> Listed {
        Listed {
            id: id.to_owned(),
            pid: 7,
            title: id.to_owned(),
            active: false,
            shown,
            contents: frame,
            frame,
            x11: false,
            popup: false,
        }
    }

    #[test]
    fn what_is_higher_up_covers_a_window() {
        let windows = [
            listed("wallpaper", true, [0, 0, 1000, 800]),
            listed("app", true, [0, 0, 600, 600]),
            listed("minimized", false, [0, 0, 600, 600]),
            listed("panel", true, [0, 760, 1000, 40]),
            listed("notice", true, [300, 0, 300, 100]),
        ];
        let covered = |id: &str, x, y| {
            over(&windows, id)
                .into_iter()
                .any(|place| contains(place, Point::new(x, y)))
        };
        assert!(!covered("app", 100, 300));
        assert!(covered("app", 400, 50));
        assert!(!covered("notice", 400, 50));
        assert!(covered("gone", 100, 300));
    }

    #[test]
    fn a_menu_of_its_own_doesnt_cover_a_window() {
        let menu = |pid| Listed {
            pid,
            popup: true,
            ..listed("menu", true, [100, 100, 200, 200])
        };
        let app = || listed("app", true, [0, 0, 600, 600]);
        assert_eq!(over(&[app(), menu(7)], "app"), []);
        assert_eq!(over(&[app(), menu(8)], "app").len(), 1);
    }
}
