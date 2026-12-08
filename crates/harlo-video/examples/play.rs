//! Plays a video to its end without a window and says what came:
//!
//! ```text
//! cargo run -p harlo-video --example play -- file:///path/to/clip.mp4
//! ```
//!
//! A look at what GStreamer can play on a computer. Put inside Harlo's app
//! bundle in place of `harlo`, it uses the bundle's GStreamer as Harlo does,
//! which is how the bundle's own is checked.

// Rust guideline compliant 2026-10-09

use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use harlo_video::{Options, Playback, Player, Sound, Source};

/// How long a video may take to reach its end.
const PATIENCE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    #[cfg(target_os = "macos")]
    if let Some(bundled) = std::env::current_exe()
        .ok()
        .and_then(|program| harlo_video::Bundled::beside(&program))
    {
        for (name, value) in bundled.variables(&std::env::temp_dir().join("harlo-play")) {
            // SAFETY: nothing else runs yet: no thread has been started.
            unsafe { std::env::set_var(name, value) };
        }
    }
    let Some(uri) = std::env::args().nth(1) else {
        eprintln!("usage: play <uri>");
        return ExitCode::from(2);
    };
    let (wake, wakes) = mpsc::channel();
    let options = Options {
        sound: Sound::Off,
        autoplay: true,
        ..Options::default()
    };
    let mut player = match Player::open(Source::new(uri), options, move || {
        // Fails only once this program is ending.
        let _ = wake.send(());
    }) {
        Ok(player) => player,
        Err(e) => {
            eprintln!("play: {e}");
            return ExitCode::FAILURE;
        }
    };
    let deadline = Instant::now() + PATIENCE;
    let mut frames = 0_u32;
    loop {
        let status = player.poll().clone();
        if player.take_frame().is_some() {
            frames += 1;
        }
        if let Some(error) = &status.error {
            eprintln!("play: {error}");
            return ExitCode::FAILURE;
        }
        if status.playback == Playback::Ended {
            println!(
                "played: {frames} frames, size {:?}, length {:?}, sound {}",
                status.size, status.duration, status.has_sound
            );
            return ExitCode::SUCCESS;
        }
        if Instant::now() > deadline {
            eprintln!("play: not at its end after {PATIENCE:?}: {status:?}");
            return ExitCode::FAILURE;
        }
        let _ = wakes.recv_timeout(Duration::from_millis(100));
    }
}
