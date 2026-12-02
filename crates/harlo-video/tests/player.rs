//! Plays small clips made for each test: their first frame, playing to
//! the end, starting again, moving, without OpenGL, and a file that isn't
//! there.

// Rust guideline compliant 2026-10-09

use std::env;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use gstreamer as gst;
use gstreamer::prelude::*;
use harlo_video::{Conversion, Options, Playback, Player, Sound, Source, Status};

/// A one-second clip, 64 by 48 pixels, written to `path`.
fn clip(path: &Path) {
    gst::init().expect("GStreamer starts");
    let description = format!(
        "videotestsrc num-buffers=30 ! video/x-raw,width=64,height=48,framerate=30/1 ! \
         vp8enc deadline=1 ! webmmux ! filesink location={}",
        path.display()
    );
    let pipeline = gst::parse::launch(&description).expect("the clip's pipeline is made");
    pipeline
        .set_state(gst::State::Playing)
        .expect("the clip is written");
    let bus = pipeline.bus().expect("a pipeline has a bus");
    let done = bus.timed_pop_filtered(
        gst::ClockTime::from_seconds(20),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    assert!(
        done.as_ref()
            .is_some_and(|m| matches!(m.view(), gst::MessageView::Eos(_))),
        "the clip was written: {done:?}"
    );
    pipeline
        .set_state(gst::State::Null)
        .expect("the clip's pipeline stops");
}

/// A player of a new clip in `folder`, and the channel it wakes.
fn open(folder: &Path, options: Options) -> (Player, Receiver<()>) {
    let path = folder.join("clip.webm");
    clip(&path);
    let (woken, wakes) = channel();
    let source = Source::new(format!("file://{}", path.display()));
    let player = Player::open(source, options, move || {
        let _ = woken.send(());
    })
    .expect("the player opens");
    (player, wakes)
}

/// Polls `player` each time it wakes, until its status passes `done`;
/// fails after ten seconds.
fn wait(player: &mut Player, wakes: &Receiver<()>, done: impl Fn(&Status) -> bool) -> Status {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = player.poll().clone();
        if done(&status) {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "the player didn't get there: {status:?}"
        );
        let _ = wakes.recv_timeout(Duration::from_millis(100));
    }
}

/// Options that keep the tests quiet.
fn quiet() -> Options {
    Options {
        sound: Sound::Off,
        ..Options::default()
    }
}

#[test]
fn a_video_shows_its_first_frame_and_waits() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let (mut player, wakes) = open(folder.path(), quiet());
    let status = wait(&mut player, &wakes, |s| {
        s.playback == Playback::Paused && s.size.is_some()
    });
    assert_eq!(status.size, Some((64, 48)));
    let frame = player.take_frame().expect("the first frame came");
    assert_eq!((frame.width(), frame.height()), (64, 48));
    // The test pattern's first bar is a light grey, drawn opaque.
    let first = frame.as_bytes().get(..4).expect("a pixel");
    assert!(first.iter().take(3).all(|c| *c > 150), "{first:?}");
    assert_eq!(first.get(3), Some(&255));
    assert!(status.error.is_none());
    assert!(!status.has_sound);
}

#[test]
fn a_video_plays_to_its_end_and_again() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let options = Options {
        autoplay: true,
        ..quiet()
    };
    let (mut player, wakes) = open(folder.path(), options);
    let status = wait(&mut player, &wakes, |s| s.playback == Playback::Ended);
    let length = status.duration.expect("its length is known");
    assert!(
        length.abs_diff(Duration::from_secs(1)) < Duration::from_millis(100),
        "{length:?}"
    );
    player.play();
    let status = wait(&mut player, &wakes, |s| {
        s.playback == Playback::Playing && s.position < Duration::from_millis(500)
    });
    assert!(status.error.is_none());
}

#[test]
fn a_looping_video_starts_again_at_its_end() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let options = Options {
        autoplay: true,
        looping: true,
        ..quiet()
    };
    let (mut player, wakes) = open(folder.path(), options);
    wait(&mut player, &wakes, |s| {
        s.position > Duration::from_millis(700)
    });
    // Moving back pauses the pipeline for a moment; it then plays on.
    wait(&mut player, &wakes, |s| {
        s.position < Duration::from_millis(300) && s.playback == Playback::Playing
    });
}

#[test]
fn a_paused_video_moves_and_shows_the_frame_there() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let (mut player, wakes) = open(folder.path(), quiet());
    wait(&mut player, &wakes, |s| s.playback == Playback::Paused);
    let _ = player.take_frame();
    player.seek(Duration::from_millis(500));
    let status = wait(&mut player, &wakes, |s| {
        s.position.abs_diff(Duration::from_millis(500)) < Duration::from_millis(50)
    });
    assert_eq!(status.playback, Playback::Paused);
    let deadline = Instant::now() + Duration::from_secs(5);
    while player.take_frame().is_none() {
        assert!(Instant::now() < deadline, "no frame came after moving");
        let _ = wakes.recv_timeout(Duration::from_millis(100));
        player.poll();
    }
}

#[test]
fn the_processor_converts_when_asked() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let options = Options {
        conversion: Conversion::Cpu,
        ..quiet()
    };
    let (mut player, wakes) = open(folder.path(), options);
    let status = wait(&mut player, &wakes, |s| s.size.is_some());
    assert_eq!(status.conversion, Conversion::Cpu);
    assert!(player.take_frame().is_some());
}

#[test]
fn without_opengl_the_processor_converts() {
    // GStreamer reads this once per process, so the test runs again in a
    // process of its own where OpenGL can't start.
    if env::var("GST_GL_PLATFORM").as_deref() != Ok("none") {
        let ran = Command::new(env::current_exe().expect("the test's own program"))
            .args(["--exact", "without_opengl_the_processor_converts"])
            .env("GST_GL_PLATFORM", "none")
            .status()
            .expect("the test runs again");
        assert!(ran.success(), "without OpenGL: {ran}");
        return;
    }
    let folder = tempfile::tempdir().expect("a scratch folder");
    let (mut player, wakes) = open(folder.path(), quiet());
    let status = wait(&mut player, &wakes, |s| {
        s.playback == Playback::Paused && s.size.is_some()
    });
    assert_eq!(status.conversion, Conversion::Cpu);
    assert!(status.error.is_none(), "{:?}", status.error);
    assert!(player.take_frame().is_some());
}

#[test]
fn a_video_that_isnt_there_says_so() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let (woken, wakes) = channel();
    let source = Source::new(format!("file://{}/gone.webm", folder.path().display()));
    let mut player = Player::open(source, quiet(), move || {
        let _ = woken.send(());
    })
    .expect("the player opens");
    let status = wait(&mut player, &wakes, |s| s.error.is_some());
    assert_ne!(status.playback, Playback::Playing);
}
