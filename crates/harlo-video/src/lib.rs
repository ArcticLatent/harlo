//! Plays videos for Harlo's window.
//!
//! A [`Player`] plays one video with GStreamer. GStreamer picks the GPU's
//! decoder when there is one (NVDEC, VA-API, Vulkan), and GStreamer's
//! OpenGL elements turn the decoded frames into RGBA on the GPU; where
//! OpenGL can't start, the processor does it. Each frame is copied once,
//! into a pixel buffer the window draws.
//!
//! A player never makes its caller wait on the video. Frames and news
//! arrive on GStreamer's threads, and the player calls the `wake` function
//! it was given; the window then takes them on its own thread with
//! [`Player::poll`] and [`Player::take_frame`].

// Rust guideline compliant 2026-10-09

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gstreamer_video::prelude::VideoFrameExt as _;
use slint::{Rgba8Pixel, SharedPixelBuffer};

#[cfg(target_os = "macos")]
mod bundled;

#[cfg(target_os = "macos")]
pub use bundled::Bundled;

/// A frame of a video, as RGBA pixels.
pub type Frame = SharedPixelBuffer<Rgba8Pixel>;

/// The name of the video sink that converts frames with OpenGL.
const GL_SINK: &str = "harlo-gl-sink";

/// The name of the video sink that converts frames on the processor.
const CPU_SINK: &str = "harlo-cpu-sink";

/// Where a video is, and how to sign in to it.
#[derive(Clone)]
pub struct Source {
    uri: String,
    authorization: Option<String>,
}

impl Source {
    /// A video at `uri`: a `file://` path, or an `http://` or `https://`
    /// address.
    pub fn new(uri: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            authorization: None,
        }
    }

    /// The same video, asked for with `authorization` as its HTTP
    /// `Authorization` header.
    #[must_use]
    pub fn with_authorization(mut self, authorization: impl Into<String>) -> Self {
        self.authorization = Some(authorization.into());
        self
    }

    /// Where the video is.
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Source")
            .field("uri", &self.uri)
            .field("signed_in", &self.authorization.is_some())
            .finish()
    }
}

/// Where a video's frames are turned into the pixels the window draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Conversion {
    /// On the GPU, with OpenGL.
    #[default]
    Gpu,
    /// On the processor.
    Cpu,
}

/// Whether a video's sound is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sound {
    /// It's heard.
    #[default]
    On,
    /// It starts turned off, and can be turned on.
    Muted,
    /// It goes nowhere at all, whatever the player is told: for windows
    /// that must stay quiet, such as tests'.
    Off,
}

/// How a video plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// Whether it starts playing at once; otherwise it shows its first
    /// frame and waits.
    pub autoplay: bool,
    /// Whether it starts again when it ends.
    pub looping: bool,
    /// Whether its sound is heard.
    pub sound: Sound,
    /// Where its frames are converted first; the GPU's conversion falls
    /// back to the processor when OpenGL can't start.
    pub conversion: Conversion,
}

/// Whether a video is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Playback {
    /// It's opening.
    #[default]
    Loading,
    /// It's stopped where it is.
    Paused,
    /// It's playing.
    Playing,
    /// It played to its end.
    Ended,
}

/// How a video is doing, as of the last [`Player::poll`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    /// Whether it's playing.
    pub playback: Playback,
    /// How far into it the player is.
    pub position: Duration,
    /// How long it is, once that's known.
    pub duration: Option<Duration>,
    /// Its frames' width and height, once one has come.
    pub size: Option<(u32, u32)>,
    /// Whether it has sound.
    pub has_sound: bool,
    /// Whether its sound is off.
    pub muted: bool,
    /// Where its frames are converted.
    pub conversion: Conversion,
    /// Why it can't play, when it can't.
    pub error: Option<String>,
}

/// Why a video couldn't start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
}

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// A video playing, or ready to.
///
/// Dropping it stops the video and frees what GStreamer holds for it.
pub struct Player {
    pipeline: gst::Element,
    shared: Arc<Shared>,
    source: Source,
    options: Options,
    status: Status,
    /// Whether a frame has come since the pipeline was made.
    framed: bool,
    /// Whether the user wants it playing.
    wanted: bool,
}

impl fmt::Debug for Player {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Player")
            .field("source", &self.source)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl Player {
    /// Opens the video at `source`, which then plays or shows its first
    /// frame as `options` say.
    ///
    /// `wake` is called, from another thread, when there's a new frame or
    /// news to take: the caller then calls [`Player::poll`] and
    /// [`Player::take_frame`] on its own thread. It's called once until
    /// they are.
    ///
    /// # Errors
    ///
    /// When GStreamer isn't installed, or lacks the elements that play
    /// videos. A video that can't be read or played says why later, in
    /// [`Status::error`].
    pub fn open(
        source: Source,
        options: Options,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        started()?;
        let shared = Arc::new(Shared {
            frame: Mutex::new(None),
            news: Mutex::new(News::default()),
            woken: AtomicBool::new(false),
            wake: Box::new(wake),
        });
        let pipeline = pipeline(&source, options, options.conversion, &shared)?;
        let mut player = Self {
            pipeline,
            shared,
            source,
            status: Status {
                muted: options.sound != Sound::On,
                conversion: options.conversion,
                ..Status::default()
            },
            options,
            framed: false,
            wanted: options.autoplay,
        };
        player.start();
        Ok(player)
    }

    /// Takes the news that came since the last call, and returns how the
    /// video is doing now.
    pub fn poll(&mut self) -> &Status {
        self.shared.woken.store(false, Ordering::Release);
        let news = std::mem::take(&mut *lock(&self.shared.news));
        self.framed |= news.framed;
        if let Some(size) = news.size {
            self.status.size = Some(size);
        }
        if let Some(sound) = news.has_sound {
            self.status.has_sound = sound;
        }
        if let Some(state) = news.state
            && self.status.playback != Playback::Ended
        {
            match state {
                gst::State::Playing => self.status.playback = Playback::Playing,
                gst::State::Paused => self.status.playback = Playback::Paused,
                gst::State::VoidPending | gst::State::Null | gst::State::Ready => {}
            }
        }
        if news.ended {
            if self.options.looping {
                self.seek(Duration::ZERO);
            } else {
                self.status.playback = Playback::Ended;
            }
        }
        if let Some(failure) = news.failure {
            if self.status.conversion == Conversion::Gpu && !self.framed {
                // OpenGL may not start here, and GStreamer then says so
                // from outside the OpenGL sink, in no way that names it:
                // the processor converts, and says why if it fails too.
                self.restart(Conversion::Cpu);
            } else {
                self.status.error = Some(failure);
            }
        }
        if let Some(at) = self.pipeline.query_position::<gst::ClockTime>() {
            self.status.position = Duration::from_nanos(at.nseconds());
        }
        if let Some(length) = self.pipeline.query_duration::<gst::ClockTime>() {
            self.status.duration = Some(Duration::from_nanos(length.nseconds()));
        }
        &self.status
    }

    /// How the video was doing at the last [`Player::poll`].
    #[must_use]
    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Takes the newest frame, when one has come since the last call.
    #[must_use]
    pub fn take_frame(&self) -> Option<Frame> {
        lock(&self.shared.frame).take()
    }

    /// Plays the video, from the start when it had ended.
    pub fn play(&mut self) {
        self.wanted = true;
        if self.status.playback == Playback::Ended {
            self.seek(Duration::ZERO);
        }
        // A video that can't play says why in its status.
        let _ = self.pipeline.set_state(gst::State::Playing);
    }

    /// Stops the video where it is.
    pub fn pause(&mut self) {
        self.wanted = false;
        if self.status.playback != Playback::Ended {
            let _ = self.pipeline.set_state(gst::State::Paused);
        }
    }

    /// Plays the video when it's stopped, and stops it when it's playing.
    pub fn toggle(&mut self) {
        if self.status.playback == Playback::Playing {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Moves the video to `at` from its start; one that can't be moved
    /// stays where it is.
    pub fn seek(&mut self, at: Duration) {
        let at = gst::ClockTime::from_nseconds(u64::try_from(at.as_nanos()).unwrap_or(u64::MAX));
        let moved = self
            .pipeline
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, at)
            .is_ok();
        if moved && self.status.playback == Playback::Ended {
            // The pipeline is still playing after the end: it goes on.
            self.status.playback = Playback::Playing;
        }
    }

    /// Turns the video's sound off, or back on.
    pub fn set_muted(&mut self, muted: bool) {
        self.pipeline.set_property("mute", muted);
        self.status.muted = muted;
    }
}

impl Player {
    /// Sets the pipeline going, to play or to show its first frame; one
    /// that can't start says why on its bus.
    fn start(&mut self) {
        let state = if self.wanted {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        let _ = self.pipeline.set_state(state);
    }

    /// Makes the pipeline again, converting frames as `conversion` says,
    /// and starts it from where the user left it.
    fn restart(&mut self, conversion: Conversion) {
        stop(&self.pipeline);
        // What the stopped pipeline said is no news about the new one.
        *lock(&self.shared.news) = News::default();
        let made = pipeline(&self.source, self.options, conversion, &self.shared);
        match made {
            Ok(pipeline) => {
                self.pipeline = pipeline;
                self.pipeline.set_property("mute", self.status.muted);
                self.status.conversion = conversion;
                self.framed = false;
                self.start();
            }
            Err(why) => self.status.error = Some(why.to_string()),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        stop(&self.pipeline);
    }
}

/// What GStreamer's threads hand to the player.
struct Shared {
    /// The newest frame not yet taken.
    frame: Mutex<Option<Frame>>,
    /// The news not yet taken.
    news: Mutex<News>,
    /// Whether `wake` was called since the last poll.
    woken: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    /// Calls `wake`, once until the player is polled.
    fn wake(&self) {
        if !self.woken.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }

    /// Keeps the frame in `sample` as the newest.
    fn keep(&self, sample: &gst::Sample) -> Result<gst::FlowSuccess, gst::FlowError> {
        let (Some(buffer), Some(caps)) = (sample.buffer(), sample.caps()) else {
            return Err(gst::FlowError::Error);
        };
        let info =
            gst_video::VideoInfo::from_caps(caps).map_err(|_bad| gst::FlowError::NotNegotiated)?;
        let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info)
            .map_err(|_unmapped| gst::FlowError::Error)?;
        let (width, height) = (frame.width(), frame.height());
        let stride = frame
            .plane_stride()
            .first()
            .and_then(|s| usize::try_from(*s).ok())
            .ok_or(gst::FlowError::Error)?;
        let data = frame
            .plane_data(0)
            .map_err(|_unmapped| gst::FlowError::Error)?;
        let row = usize::try_from(width)
            .ok()
            .and_then(|w| w.checked_mul(4))
            .ok_or(gst::FlowError::Error)?;
        let mut pixels = Frame::new(width, height);
        if row > 0 && stride >= row {
            for (to, from) in pixels
                .make_mut_bytes()
                .chunks_exact_mut(row)
                .zip(data.chunks(stride))
            {
                let from = from.get(..row).ok_or(gst::FlowError::Error)?;
                to.copy_from_slice(from);
            }
        }
        *lock(&self.frame) = Some(pixels);
        let mut news = lock(&self.news);
        news.size = Some((width, height));
        news.framed = true;
        drop(news);
        self.wake();
        Ok(gst::FlowSuccess::Ok)
    }

    /// Takes the bus's `message` in, as news for the player.
    fn hear(&self, message: &gst::Message, pipeline: &gst::Object) {
        let mut news = lock(&self.news);
        match message.view() {
            gst::MessageView::StateChanged(change) if message.src() == Some(pipeline) => {
                news.state = Some(change.current());
            }
            gst::MessageView::Eos(_) => news.ended = true,
            gst::MessageView::Error(error) => {
                news.failure
                    .get_or_insert_with(|| error.error().to_string());
            }
            gst::MessageView::StreamCollection(streams) => {
                news.has_sound = Some(
                    streams
                        .stream_collection()
                        .iter()
                        .any(|s| s.stream_type().contains(gst::StreamType::AUDIO)),
                );
            }
            _ => return,
        }
        drop(news);
        self.wake();
    }
}

/// What happened since the player last looked.
#[derive(Default)]
struct News {
    state: Option<gst::State>,
    ended: bool,
    /// Why the video stopped, as the first error said.
    failure: Option<String>,
    has_sound: Option<bool>,
    size: Option<(u32, u32)>,
    framed: bool,
}

/// Starts GStreamer, once.
fn started() -> Result<(), Error> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    STARTED
        .get_or_init(|| gst::init().map_err(|e| e.to_string()))
        .clone()
        .map_err(|why| Error::new(format!("GStreamer can't start: {why}")))
}

/// A pipeline playing `source`, its frames converted as `conversion` says
/// and handed to `shared`.
fn pipeline(
    source: &Source,
    options: Options,
    conversion: Conversion,
    shared: &Arc<Shared>,
) -> Result<gst::Element, Error> {
    let playbin = gst::ElementFactory::make("playbin3")
        .property("uri", source.uri.as_str())
        .build()
        .or_else(|_missing| {
            gst::ElementFactory::make("playbin")
                .property("uri", source.uri.as_str())
                .build()
        })
        .map_err(|e| Error::new(format!("GStreamer can't play videos here: {e}")))?;
    playbin.set_property("mute", options.sound != Sound::On);
    if options.sound == Sound::Off {
        playbin.set_property("audio-sink", element("fakesink")?);
    }
    playbin.set_property("video-sink", video_sink(conversion, shared)?);
    if let Some(authorization) = source.authorization.clone() {
        playbin.connect("source-setup", false, move |args| {
            if let Some(source) = args.get(1).and_then(|a| a.get::<gst::Element>().ok())
                && source.has_property("extra-headers")
            {
                let headers = gst::Structure::builder("headers")
                    .field("Authorization", authorization.as_str())
                    .build();
                source.set_property("extra-headers", headers);
            }
            None
        });
    }
    let bus = playbin
        .bus()
        .ok_or_else(|| Error::new("GStreamer's pipeline has no bus."))?;
    let hearing = Arc::clone(shared);
    let weak = playbin.downgrade();
    bus.set_sync_handler(move |_, message| {
        if let Some(pipeline) = weak.upgrade() {
            hearing.hear(message, pipeline.upcast_ref());
        }
        gst::BusSyncReply::Drop
    });
    Ok(playbin)
}

/// The bin the video's frames go to: converted to RGBA as `conversion`
/// says, and handed to `shared`.
fn video_sink(conversion: Conversion, shared: &Arc<Shared>) -> Result<gst::Element, Error> {
    let appsink = gst_app::AppSink::builder()
        .caps(
            &gst_video::VideoCapsBuilder::new()
                .format(gst_video::VideoFormat::Rgba)
                .build(),
        )
        .max_buffers(1)
        .drop(true)
        .enable_last_sample(false)
        .build();
    let (preroll, sample) = (Arc::clone(shared), Arc::clone(shared));
    appsink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_preroll(move |sink| {
                let frame = sink
                    .pull_preroll()
                    .map_err(|_gone| gst::FlowError::Flushing)?;
                preroll.keep(&frame)
            })
            .new_sample(move |sink| {
                let frame = sink
                    .pull_sample()
                    .map_err(|_gone| gst::FlowError::Flushing)?;
                sample.keep(&frame)
            })
            .build(),
    );
    let (name, mut elements) = match conversion {
        Conversion::Gpu => {
            let rgba: gst::Caps = "video/x-raw(memory:GLMemory),format=RGBA"
                .parse()
                .map_err(|e| Error::new(format!("GStreamer can't read caps: {e}")))?;
            let filter = gst::ElementFactory::make("capsfilter")
                .property("caps", rgba)
                .build()
                .map_err(|e| missing("capsfilter", &e))?;
            // The upload offers decoders memory of its own to write frames
            // into, which some graphics drivers then read as empty: every
            // frame came out one flat green. Without the offer a decoder
            // keeps its own memory, and the upload copies from it.
            let own = gst::ElementFactory::make("identity")
                .property("drop-allocation", true)
                .build()
                .map_err(|e| missing("identity", &e))?;
            (
                GL_SINK,
                vec![
                    own,
                    element("glupload")?,
                    element("glcolorconvert")?,
                    filter,
                    element("gldownload")?,
                ],
            )
        }
        Conversion::Cpu => (
            CPU_SINK,
            vec![element("videoconvert")?, element("videoscale")?],
        ),
    };
    elements.push(appsink.upcast());
    let bin = gst::Bin::builder().name(name).build();
    let failed =
        |e: gst::glib::BoolError| Error::new(format!("The video's sink can't be made: {e}"));
    bin.add_many(&elements).map_err(failed)?;
    gst::Element::link_many(&elements).map_err(failed)?;
    let first = elements
        .first()
        .and_then(|e| e.static_pad("sink"))
        .ok_or_else(|| Error::new("The video's sink has no input."))?;
    let input = gst::GhostPad::with_target(&first).map_err(failed)?;
    bin.add_pad(&input).map_err(failed)?;
    Ok(bin.upcast())
}

/// A new GStreamer element of the kind `factory`.
fn element(factory: &str) -> Result<gst::Element, Error> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|e| missing(factory, &e))
}

/// Says GStreamer lacks the element `factory`.
fn missing(factory: &str, why: &gst::glib::BoolError) -> Error {
    Error::new(format!(
        "GStreamer lacks {factory}, which plays videos: {why}. Its base plugins may not be installed."
    ))
}

/// Stops `pipeline` and lets go of what it holds.
fn stop(pipeline: &gst::Element) {
    // A pipeline that won't stop is let go of all the same.
    let _ = pipeline.set_state(gst::State::Null);
    if let Some(bus) = pipeline.bus() {
        bus.unset_sync_handler();
    }
}

/// Locks `mutex`, taking its value even when a thread panicked holding it:
/// a frame or some news is never left half written.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
