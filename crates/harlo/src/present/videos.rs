//! The videos on screen: a player for each one a view or the editor tab
//! shows, with its frames and how it's doing in `State.videos`.
//!
//! Each showing of the app places the videos it draws, and the players
//! of those no longer drawn stop. A player's frames come on GStreamer's
//! threads; it wakes this list over a channel, and the window's thread
//! takes the frame and puts it in the video's row, without going through
//! the app: a frame changes nothing else. Each showing takes the players'
//! news too, which is how a window without an event loop, as in tests,
//! sees them.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use harlo_core::server::Streamed;
use harlo_video::{Options, Playback, Player, Sound, Source, Status};
use slint::{Image, Model as _, ModelRc, VecModel};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::ui::{State, VideoScreen};

/// The videos on screen, kept for the window's lifetime; cheap to clone,
/// as the window's controls hold it too.
#[derive(Clone)]
pub struct Videos {
    inner: Rc<RefCell<Inner>>,
}

impl std::fmt::Debug for Videos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = self
            .inner
            .try_borrow()
            .map_or(0, |i| i.slots.iter().flatten().count());
        f.debug_struct("Videos").field("shown", &shown).finish()
    }
}

impl Videos {
    /// Makes the list, hands it to the window, and takes the players'
    /// news on the window's thread from now on.
    #[must_use]
    pub fn new(state: &State<'_>) -> Self {
        let (wakes, woken) = unbounded_channel();
        let videos = Self {
            inner: Rc::new(RefCell::new(Inner {
                model: Rc::new(VecModel::default()),
                slots: Vec::new(),
                placed: HashSet::new(),
                wakes,
            })),
        };
        state.set_videos(ModelRc::from(Rc::clone(&videos.inner.borrow().model)));
        // Without the window's event loop, as in some tests, videos show
        // their first state only.
        let _ = slint::spawn_local(take_news(Rc::downgrade(&videos.inner), woken));
        videos
    }

    /// Starts a showing: the videos placed until [`Videos::finish`] are
    /// the ones on screen.
    pub fn begin(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.placed.clear();
        inner.refresh_all();
    }

    /// The place in `State.videos` of the video kept under `key`, opening
    /// it from `source` as `options` say when it isn't playing yet; -1
    /// when there's nothing to open it from.
    #[must_use]
    pub fn place(&self, key: &str, source: Option<Streamed>, options: Options) -> i32 {
        let mut inner = self.inner.borrow_mut();
        let found = inner
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.key == key));
        let slot = if let Some(slot) = found {
            slot
        } else {
            let Some(source) = source else {
                return -1;
            };
            inner.open(key, source, options)
        };
        inner.placed.insert(slot);
        i32::try_from(slot).unwrap_or(-1)
    }

    /// Ends a showing: the videos not placed in it stop.
    pub fn finish(&self) {
        let mut inner = self.inner.borrow_mut();
        let gone: Vec<usize> = (0..inner.slots.len())
            .filter(|slot| !inner.placed.contains(slot) && inner.slots[*slot].is_some())
            .collect();
        for slot in gone {
            inner.slots[slot] = None;
            inner.model.set_row_data(slot, VideoScreen::default());
        }
    }

    /// Plays the video at `slot`, or stops it when it's playing.
    pub fn toggle(&self, slot: i32) {
        self.with(slot, Player::toggle);
    }

    /// Moves the video at `slot` to `seconds` from its start.
    pub fn seek(&self, slot: i32, seconds: f32) {
        let at = Duration::try_from_secs_f32(seconds.max(0.0)).unwrap_or_default();
        self.with(slot, |player| player.seek(at));
    }

    /// Turns the sound of the video at `slot` off, or back on.
    pub fn mute(&self, slot: i32) {
        self.with(slot, |player| {
            let muted = player.status().muted;
            player.set_muted(!muted);
        });
    }
}

impl Videos {
    /// Does `act` to the player at `slot`, then shows how it's doing.
    fn with(&self, slot: i32, act: impl FnOnce(&mut Player)) {
        let Ok(slot) = usize::try_from(slot) else {
            return;
        };
        let mut inner = self.inner.borrow_mut();
        let Some(Some(screen)) = inner.slots.get_mut(slot) else {
            return;
        };
        if let Some(player) = &mut screen.player {
            act(player);
        }
        inner.refresh_slot(slot);
    }
}

/// The players, each at its place in `State.videos`.
struct Inner {
    model: Rc<VecModel<VideoScreen>>,
    slots: Vec<Option<Screen>>,
    /// The places of the videos drawn in this showing.
    placed: HashSet<usize>,
    wakes: UnboundedSender<()>,
}

impl Inner {
    /// Opens the video under `key` at a free place, and returns it.
    fn open(&mut self, key: &str, source: Streamed, options: Options) -> usize {
        let mut from = Source::new(source.url);
        if let Some(authorization) = source.authorization {
            from = from.with_authorization(authorization);
        }
        let wakes = self.wakes.clone();
        // A player that can't start says why in its row.
        let (player, error) = match Player::open(from, options, move || {
            // Fails only once the window has gone.
            let _ = wakes.send(());
        }) {
            Ok(player) => (Some(player), None),
            Err(why) => (None, Some(why.to_string())),
        };
        let screen = Screen {
            key: key.to_owned(),
            player,
            row: VideoScreen {
                muted: options.sound != Sound::On,
                error: error.unwrap_or_default().into(),
                ..VideoScreen::default()
            },
        };
        let slot = if let Some(free) = self.slots.iter().position(Option::is_none) {
            self.slots[free] = Some(screen);
            free
        } else {
            self.slots.push(Some(screen));
            self.slots.len() - 1
        };
        while self.model.row_count() <= slot {
            self.model.push(VideoScreen::default());
        }
        self.refresh_slot(slot);
        slot
    }

    /// Takes every player's news.
    fn refresh_all(&mut self) {
        for slot in 0..self.slots.len() {
            self.refresh_slot(slot);
        }
    }

    /// Shows how the video at `slot` is doing, with its newest frame.
    fn refresh_slot(&mut self, slot: usize) {
        let Some(Some(screen)) = self.slots.get_mut(slot) else {
            return;
        };
        if let Some(player) = &mut screen.player {
            let status = player.poll().clone();
            if let Some(frame) = player.take_frame() {
                screen.row.frame = Image::from_rgba8(frame);
            }
            screen.row = row(&status, screen.row.frame.clone());
        }
        // A row that reads the same isn't drawn again.
        if self.model.row_data(slot).as_ref() != Some(&screen.row) {
            self.model.set_row_data(slot, screen.row.clone());
        }
    }
}

/// A video at its place, under the key its view or tab gave it.
struct Screen {
    key: String,
    /// `None` when it couldn't start; its row says why.
    player: Option<Player>,
    row: VideoScreen,
}

/// How a video doing as `status` says shows, with `frame`.
fn row(status: &Status, frame: Image) -> VideoScreen {
    let playback = match status.playback {
        Playback::Loading => 0,
        Playback::Paused => 1,
        Playback::Playing => 2,
        Playback::Ended => 3,
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a frame's sides are far below a float's exact range"
    )]
    let aspect = status
        .size
        .filter(|(w, _)| *w > 0)
        .map_or(0.0, |(w, h)| h as f32 / w as f32);
    VideoScreen {
        frame,
        playback,
        position: status.position.as_secs_f32(),
        duration: status.duration.map_or(0.0, |d| d.as_secs_f32()),
        aspect,
        has_sound: status.has_sound,
        muted: status.muted,
        error: status.error.clone().unwrap_or_default().into(),
    }
}

/// Takes the players' news as they wake the list, for as long as the list
/// is there.
async fn take_news(inner: std::rc::Weak<RefCell<Inner>>, mut woken: UnboundedReceiver<()>) {
    while woken.recv().await.is_some() {
        // Wakes that came together are taken at once.
        while woken.try_recv().is_ok() {}
        let Some(inner) = inner.upgrade() else {
            return;
        };
        // Nothing else holds the list between the window's events.
        if let Ok(mut inner) = inner.try_borrow_mut() {
            inner.refresh_all();
        }
    }
}
