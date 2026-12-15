// Rust guideline compliant 2026-10-09

use super::{
    Lab, SIDE,
    input::{self, Command},
};
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chromiumoxide::{
    Browser, Page,
    cdp::browser_protocol::page::{
        EventScreencastFrame, ScreencastFrameAckParams, StartScreencastFormat,
        StartScreencastParams, StopScreencastParams,
    },
};
use futures_util::StreamExt as _;
use slint::{Rgb8Pixel, SharedPixelBuffer, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc::Receiver, oneshot};

struct Tab {
    page: Page,
    url: String,
    index: i32,
}

impl Tab {
    async fn local(&self) -> Result<bool> {
        let actual: String = self
            .page
            .evaluate_expression("location.href")
            .await?
            .into_value()?;
        Ok(known(&self.url, &actual))
    }

    async fn marks(&self, enabled: bool) -> Result<()> {
        self.page
            .evaluate_expression(format!("lab.marks({enabled})"))
            .await?;
        Ok(())
    }
}

fn known(expected: &str, actual: &str) -> bool {
    actual == expected
        || (expected.ends_with("/sales")
            && matches!(actual.strip_prefix(expected), Some("#q2" | "#q3")))
}

fn decode(encoded: &[u8]) -> Result<SharedPixelBuffer<Rgb8Pixel>> {
    let jpeg = STANDARD.decode(encoded)?;
    let image = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)?.into_rgb8();
    // Headed Chromium can capture the entire window surface rather than
    // the emulated viewport. CDP maxWidth would scale the surface first.
    ensure!(
        image.width() >= SIDE && image.height() >= SIDE,
        "Chromium content area smaller than the 720 px viewport"
    );
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(SIDE, SIDE);
    let stride = SIDE as usize * 3;
    for (source, dest) in image
        .as_raw()
        .chunks_exact(image.width() as usize * 3)
        .zip(pixels.make_mut_bytes().chunks_exact_mut(stride))
    {
        dest.copy_from_slice(&source[..stride]);
    }
    Ok(pixels)
}

struct Metrics {
    start: Instant,
    count: u32,
    pending: Option<(Instant, i32)>,
    stride: i64,
}

impl Metrics {
    async fn display(
        &mut self,
        ui: &Weak<Lab>,
        pixels: SharedPixelBuffer<Rgb8Pixel>,
    ) -> Result<()> {
        // Sample inside the requested quarter's pill, away from text and marks.
        let mut changed = None;
        if let Some((at, id)) = self.pending {
            let x = if id == 1 { 91 } else { 179 };
            if pixels.as_slice()[124 * 720 + x].r < 70 {
                changed = Some(at);
                self.pending = None;
            }
        }
        self.count += 1;
        let elapsed = self.start.elapsed().as_secs_f64();
        if elapsed >= 1.0 {
            println!(
                "stride={} frames={} seconds={elapsed:.3} fps={:.1}",
                self.stride,
                self.count,
                f64::from(self.count) / elapsed
            );
            self.start = Instant::now();
            self.count = 0;
        }
        let (sent, received) = oneshot::channel();
        ui.upgrade_in_event_loop(move |ui| {
            ui.set_frame(slint::Image::from_rgb8(pixels));
            if let Some(at) = changed {
                let ms = at.elapsed().as_secs_f64() * 1000.;
                println!("quarter_frame_ms={ms:.1}");
                ui.set_status(format!("Quarter frame received in {ms:.0} ms").into());
            }
            let _ = sent.send(());
        })?;
        // Backpressure Chromium rather than accumulating UI callbacks.
        tokio::time::timeout(Duration::from_secs(2), received)
            .await
            .context("Window stopped accepting frames")??;
        Ok(())
    }
}

enum Change {
    Select(i32),
    Pause,
    Hide,
}

async fn act(
    tab: &Tab,
    command: Command,
    ui: &Weak<Lab>,
    metrics: &mut Metrics,
    marked: &mut bool,
) -> Result<Option<Change>> {
    let page = &tab.page;
    match command {
        Command::Tab(index) => return Ok(Some(Change::Select(index))),
        Command::Pause(true) => return Ok(Some(Change::Pause)),
        Command::Collapse(true) => return Ok(Some(Change::Hide)),
        Command::Pause(false) | Command::Collapse(false) | Command::FullSpeed(_) => (),
        Command::Marks(enabled) => {
            tab.marks(enabled).await?;
            *marked = enabled;
            ui.upgrade_in_event_loop(move |ui| ui.set_marked(enabled))?;
        }
        Command::Wheel(x, y, dx, dy) => input::wheel(page, x, y, dx, dy).await?,
        Command::Key(text) => input::key(page, &text).await?,
        Command::Click(x, y, at) => {
            if tab.index == 0 && (106..144).contains(&y) && (30..196).contains(&x) {
                metrics.pending = Some((at, if x < 113 { 1 } else { 2 }));
            }
            input::click(page, x.into(), y.into()).await?;
        }
        Command::Target(id, at) => {
            if tab.index != 0 {
                return Ok(None);
            }
            let pos: Option<[f64; 2]> = page
                .evaluate_expression(format!("lab.resolve({id})"))
                .await?
                .into_value()?;
            if let Some([x, y]) = pos {
                metrics.pending = Some((at, id));
                input::click(page, x, y).await?;
            } else {
                ui.upgrade_in_event_loop(|ui| {
                    ui.set_status("Target not visible. Scroll up first.".into());
                })?;
            }
        }
    }
    Ok(None)
}

// Let clicks and short transitions settle at full speed. For sustained motion
// on a 60 Hz display, request ~10 frames/s at the source, before JPEG encoding.
const GRACE: Duration = Duration::from_secs(2);
const SAMPLE_STRIDE: i64 = 6;
const MOTION_GAP: Duration = Duration::from_millis(50);
const QUIET: Duration = Duration::from_millis(450);

#[derive(Default)]
struct Settings {
    marked: bool,
    full_speed: bool,
}

struct Pace {
    active_until: Instant,
    last_frame: Option<Instant>,
    monitoring: bool,
}

impl Pace {
    fn live(now: Instant) -> Self {
        Self {
            active_until: now + GRACE,
            last_frame: None,
            monitoring: false,
        }
    }

    fn frame(&mut self, now: Instant, full_speed: bool) {
        let moving = self
            .last_frame
            .is_some_and(|at| now.duration_since(at) <= MOTION_GAP);
        self.last_frame = Some(now);
        if !full_speed && moving && now >= self.active_until {
            self.monitoring = true;
        }
    }

    fn stride(&self) -> i64 {
        if self.monitoring { SAMPLE_STRIDE } else { 1 }
    }

    // Sampling can skip the final paint. Return to change-driven capture
    // once motion ceases, so sparse updates aren't lost on an idle page.
    async fn quiet(&self) {
        if self.monitoring
            && let Some(last) = self.last_frame
        {
            tokio::time::sleep_until((last + QUIET).into()).await;
        } else {
            core::future::pending::<()>().await;
        }
    }
}

async fn start(tab: &Tab, ui: &Weak<Lab>, metrics: &mut Metrics, pace: &Pace) -> Result<()> {
    if metrics.stride != 0 {
        tab.page.execute(StopScreencastParams::default()).await?;
    }
    let stride = pace.stride();
    tab.page
        .execute(StartScreencastParams {
            format: Some(StartScreencastFormat::Jpeg),
            quality: Some(82),
            max_width: None,
            max_height: None,
            every_nth_frame: Some(stride),
        })
        .await?;
    metrics.stride = stride;
    metrics.start = Instant::now();
    metrics.count = 0;
    println!("capture=on stride={stride}");
    ui.upgrade_in_event_loop(move |ui| ui.set_monitoring(stride != 1))?;
    Ok(())
}

async fn stream(
    tab: &Tab,
    ui: &Weak<Lab>,
    rx: &mut Receiver<Command>,
    settings: &mut Settings,
) -> Result<Option<Change>> {
    let page = &tab.page;
    let mut frames = page.event_listener::<EventScreencastFrame>().await?;
    tab.marks(settings.marked).await?;
    let index = tab.index;
    ui.upgrade_in_event_loop(move |ui| {
        ui.set_frame(slint::Image::default());
        ui.set_active(index);
        ui.set_collapsed(false);
        ui.set_paused(false);
        ui.set_status("Preview · 720 × 720".into());
    })?;
    let mut metrics = Metrics {
        start: Instant::now(),
        count: 0,
        pending: None,
        stride: 0,
    };
    let mut cadence = Pace::live(Instant::now());
    loop {
        if cadence.stride() != metrics.stride {
            if !tab.local().await? {
                return Ok(Some(Change::Pause));
            }
            start(tab, ui, &mut metrics, &cadence).await?;
        }
        tokio::select! {
            command = rx.recv() => {
                let Some(command) = command else { return Ok(None) };
                if !tab.local().await? { return Ok(Some(Change::Pause)) }
                cadence = Pace::live(Instant::now());
                if let Command::FullSpeed(full) = command {
                    settings.full_speed = full;
                    ui.upgrade_in_event_loop(move |ui| ui.set_full_speed(full))?;
                } else if let Some(change) = act(tab, command, ui, &mut metrics, &mut settings.marked).await? {
                    return Ok(Some(change));
                }
            },
            () = cadence.quiet() => cadence = Pace::live(Instant::now()),
            event = frames.next() => {
                let event = event.context("Screencast disconnected")?;
                let ack = ScreencastFrameAckParams::new(event.session_id);
                if !tab.local().await? {
                    page.execute(ack).await?;
                    return Ok(Some(Change::Pause));
                }
                let pixels = tokio::task::spawn_blocking(move || decode(event.data.as_ref())).await??;
                metrics.display(ui, pixels).await?;
                page.execute(ack).await?;
                cadence.frame(Instant::now(), settings.full_speed);
            },
        }
    }
}

async fn hidden(ui: &Weak<Lab>, rx: &mut Receiver<Command>) -> Result<bool> {
    println!("capture=off reason=hidden");
    ui.upgrade_in_event_loop(|ui| {
        ui.set_collapsed(true);
        ui.set_frame(slint::Image::default());
        ui.set_status("Browser hidden · Capture stopped".into());
    })?;
    while let Some(command) = rx.recv().await {
        if matches!(command, Command::Collapse(false)) {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn takeover(tab: &Tab, ui: &Weak<Lab>, rx: &mut Receiver<Command>) -> Result<bool> {
    println!("capture=off reason=takeover");
    ui.upgrade_in_event_loop(|ui| {
        ui.set_collapsed(false);
        ui.set_paused(true);
        ui.set_frame(slint::Image::default());
        ui.set_status("Native control · Preview and input stopped".into());
    })?;
    if tab.local().await? {
        tab.marks(false).await?;
        tab.page.bring_to_front().await?;
    }
    while let Some(command) = rx.recv().await {
        if matches!(command, Command::Pause(false)) {
            if tab.local().await? {
                tab.page.bring_to_front().await?;
                return Ok(true);
            }
            ui.upgrade_in_event_loop(|ui| {
                ui.set_status("Return to the original local page before resuming.".into());
            })?;
        }
    }
    Ok(false)
}

pub(super) async fn run(
    browser: &Browser,
    page: Page,
    origin: String,
    ui: &Weak<Lab>,
    mut rx: Receiver<Command>,
) -> Result<()> {
    let mut tabs = vec![Tab {
        page,
        url: format!("{origin}/sales"),
        index: 0,
    }];
    let mut current = 0;
    let mut settings = Settings::default();
    loop {
        let tab = &tabs[current];
        if !tab.local().await? {
            if !takeover(tab, ui, &mut rx).await? {
                break;
            }
            continue;
        }
        let change = stream(tab, ui, &mut rx, &mut settings).await?;
        tab.page.execute(StopScreencastParams::default()).await?;
        match change {
            None => break,
            Some(Change::Select(index)) => {
                if settings.marked && tab.local().await? {
                    tab.marks(false).await?;
                }
                current = usize::from(index == 1);
                if current == tabs.len() {
                    let url = format!("{origin}/notes");
                    let page = browser.new_page(url.clone()).await?;
                    page.find_element("input").await?;
                    tabs.push(Tab { page, url, index });
                }
                tabs[current].page.bring_to_front().await?;
            }
            Some(Change::Hide) => {
                if !hidden(ui, &mut rx).await? {
                    break;
                }
            }
            Some(Change::Pause) => {
                if !takeover(tab, ui, &mut rx).await? {
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{GRACE, Pace, SAMPLE_STRIDE, SIDE, STANDARD, decode, known};
    use base64::Engine as _;
    use std::time::{Duration, Instant};

    #[test]
    fn sustained_motion_slows_only_after_the_interaction_grace_period() {
        let now = Instant::now();
        let mut pace = Pace::live(now);
        let frame = Duration::from_millis(17);
        pace.frame(now + GRACE.saturating_sub(frame * 2), false);
        pace.frame(now + GRACE.saturating_sub(frame), false);
        assert_eq!(pace.stride(), 1);
        pace.frame(now + GRACE, false);
        assert_eq!(pace.stride(), SAMPLE_STRIDE);
        pace.frame(now + GRACE + frame * 6, false);
        assert_eq!(pace.stride(), SAMPLE_STRIDE);
    }

    #[test]
    fn sparse_updates_and_full_speed_keep_every_frame() {
        let now = Instant::now();
        let mut pace = Pace::live(now);
        pace.frame(now, false);
        pace.frame(now + GRACE, false);
        assert_eq!(pace.stride(), 1);
        pace.frame(now + GRACE + Duration::from_millis(16), true);
        assert_eq!(pace.stride(), 1);
    }

    #[tokio::test]
    async fn quiet_monitor_rearms_after_last_sample() {
        let start = Instant::now()
            .checked_sub(GRACE * 2)
            .expect("Past frame timestamp");
        let mut pace = Pace::live(start);
        pace.frame(start + GRACE, false);
        pace.frame(start + GRACE + Duration::from_millis(10), false);
        tokio::time::timeout(Duration::from_millis(100), pace.quiet())
            .await
            .expect("Expired monitor must wake");
    }

    #[test]
    fn resume_requires_the_same_fixture_and_allowed_fragment() {
        let url = "http://127.0.0.1:8123/sales";
        assert!(known(url, &format!("{url}#q3")));
        for other in [
            "http://127.0.0.1:8124/sales",
            "http://127.0.0.1:8123/notes",
            "about:blank",
            "http://127.0.0.1:8123/sales?next",
            "http://127.0.0.1:8123/sales#other",
        ] {
            assert!(!known(url, other), "Unexpected resume on {other}");
        }
    }

    #[test]
    fn browser_padding_does_not_shift_the_viewport() {
        let surface = image::RgbImage::from_fn(SIDE + 80, SIDE + 16, |x, _| {
            image::Rgb(if x < SIDE { [255, 255, 255] } else { [0, 0, 0] })
        });
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&surface)
            .expect("Encode fixture frame");
        let cropped = decode(STANDARD.encode(jpeg).as_bytes()).expect("Decode fixture frame");
        assert!(cropped.as_slice().iter().all(|pixel| pixel.r > 240));
        assert!(decode(b"not a jpeg").is_err());
    }
}
