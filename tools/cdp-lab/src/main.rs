//! Standalone Slint preview of a disposable, headed Chromium session.

// Rust guideline compliant 2026-10-09

mod input;
mod preview;

use anyhow::{Context as _, Result, ensure};
use axum::{Router, response::Html, routing::get};
use chromiumoxide::{Browser, BrowserConfig, Page, handler::viewport::Viewport};
use futures_util::StreamExt as _;
use slint::ComponentHandle as _;
use std::{env, path::Path, time::Duration};
use tokio::{net::TcpListener, sync::mpsc, time::timeout};

slint::slint! { #[edition = "1.19"] export { Lab } from "src/lab.slint"; }

// Keep one CSS pixel per logical Slint pixel, including on HiDPI displays.
const SIDE: u32 = 720;

async fn serve() -> Result<String> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let origin = format!("http://{}", listener.local_addr()?);
    let fixture = get(|| async { Html(include_str!("page.html")) });
    let app = Router::new()
        .route("/sales", fixture.clone())
        .route("/notes", fixture);
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            eprintln!("Fixture server stopped: {error}");
        }
    });
    Ok(origin)
}

async fn launch(profile: &Path) -> Result<Browser> {
    let mut builder = BrowserConfig::builder()
        .with_head()
        .respect_https_errors()
        .disable_default_args()
        .window_size(880, 912)
        .user_data_dir(profile)
        .port(0)
        .arg(("remote-debugging-address", "127.0.0.1"))
        .arg("no-first-run")
        .arg("no-default-browser-check")
        .arg("disable-background-networking")
        // A fully covered X11 browser otherwise stalls the screencast.
        .arg("disable-backgrounding-occluded-windows")
        .arg("mute-audio")
        .viewport(Viewport {
            width: SIDE,
            height: SIDE,
            device_scale_factor: Some(1.0),
            ..Viewport::default()
        });
    if let Some(binary) = env::var_os("HARLO_LAB_CHROME") {
        builder = builder.chrome_executable(binary);
    }
    if cfg!(target_os = "linux")
        && env::var_os("WAYLAND_DISPLAY").is_some()
        && env::var_os("DISPLAY").is_none()
    {
        builder = builder.arg(("ozone-platform", "wayland"));
    }
    let config = builder.build().map_err(anyhow::Error::msg)?;
    let (browser, mut handler) = Browser::launch(config)
        .await
        .context("Launching dedicated Chromium")?;
    tokio::spawn(async move {
        while let Some(event) = handler.next().await {
            if let Err(error) = event {
                eprintln!("CDP connection error: {error}");
                break;
            }
        }
    });
    Ok(browser)
}

async fn close(mut browser: Browser) -> Result<()> {
    let result = timeout(Duration::from_secs(6), async {
        browser.close().await?;
        browser.wait().await?;
        Ok::<_, anyhow::Error>(())
    })
    .await;
    if !matches!(result, Ok(Ok(()))) {
        browser.kill().await;
    }
    result?
}

async fn dashboard(browser: &Browser, origin: &str) -> Result<Page> {
    let page = browser.new_page(format!("{origin}/sales")).await?;
    // Remove the default welcome/new-tab page from this fresh process only.
    for other in browser.pages().await? {
        if other.target_id() != page.target_id() {
            other.close().await?;
        }
    }
    page.find_element("#bars").await?;
    Ok(page)
}

async fn prepare(profile: &Path, restart: bool) -> Result<(Browser, Page, String, String)> {
    let origin = serve().await?;
    if restart {
        let first = launch(profile).await?;
        let page = dashboard(&first, &origin).await?;
        ensure!(
            page.evaluate("lab.visits === 1 && !lab.returned")
                .await?
                .into_value::<bool>()?,
            "Expected a clean profile"
        );
        close(first).await?;
    }
    let browser = launch(profile).await?;
    let page = dashboard(&browser, &origin).await?;
    let (visits, cookie, secure, api): (u32, bool, bool, bool) = page
        .evaluate("[lab.visits, lab.returned, isSecureContext, typeof PublicKeyCredential === 'function']")
        .await?.into_value()?;
    ensure!(
        !restart || visits == 2 && cookie,
        "Profile restart did not restore both markers"
    );
    println!("visits={visits} fixture_cookie={cookie} secure_context={secure} webauthn_api={api}");
    let storage = if restart {
        "Cookie + storage restored"
    } else {
        "Temporary profile"
    };
    let webauthn = if api { "exposed" } else { "unavailable" };
    Ok((
        browser,
        page,
        origin,
        format!("{storage} · WebAuthn API {webauthn}"),
    ))
}

fn main() -> Result<()> {
    let mut restart = false;
    let mut shell = false;
    for flag in env::args_os().skip(1) {
        match flag.to_str() {
            Some("--shell-only") => shell = true,
            Some("--profile-test") => restart = true,
            _ => anyhow::bail!("Usage: harlo-cdp-lab [--shell-only | --profile-test]"),
        }
    }
    ensure!(!(restart && shell), "Choose one mode");
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia".into())
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::default())
        .select()?;
    let ui = Lab::new()?;
    if shell {
        ui.set_status("Shell only".into());
        ui.run()?;
        return Ok(());
    }
    let scratch = tempfile::tempdir()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let (browser, page, origin, profile) = runtime.block_on(prepare(scratch.path(), restart))?;
    ui.set_profile(profile.into());
    let (tx, rx) = mpsc::channel(64);
    let (stop, stopped) = tokio::sync::oneshot::channel();
    input::bind(&ui, &tx);
    let weak = ui.as_weak();
    let worker = runtime.spawn(async move {
        let result = tokio::select! {
            _ = stopped => Ok(()),
            outcome = preview::run(&browser, page, origin, &weak, rx) => outcome,
        };
        if let Err(error) = &result {
            eprintln!("Preview stopped: {error:#}");
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_paused(true);
                ui.set_status("Browser disconnected. Close and restart the lab.".into());
            });
        }
        let shutdown = close(browser).await;
        result.and(shutdown)
    });
    let result = ui.run();
    let _ = stop.send(());
    runtime.block_on(worker)??;
    result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Lab;
    use slint::{
        ComponentHandle as _,
        platform::{PointerEventButton, WindowEvent},
    };
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn browser_receives_local_coordinates_and_native_controls_stay_outside() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = Lab::new().expect("test window");
        ui.show().expect("show lab");
        let events = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&events);
        ui.on_click(move |x, y| log.borrow_mut().push((x, y)));
        let tabs = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&tabs);
        ui.on_choose(move |index| log.borrow_mut().push(index));
        let pauses = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&pauses);
        ui.on_takeover(move |paused| log.borrow_mut().push(paused));
        let speeds = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&speeds);
        ui.on_speed(move |full| log.borrow_mut().push(full));
        let collapses = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&collapses);
        ui.on_collapse(move |hidden| log.borrow_mut().push(hidden));
        let click = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            ui.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        ui.window().set_size(slint::LogicalSize::new(1360., 960.));
        click(771., 266.);
        click(826., 116.);
        click(685., 116.);
        click(435., 767.);
        click(138., 767.);
        click(171., 819.);
        ui.set_collapsed(true);
        click(771., 266.);
        click(826., 116.);
        click(171., 819.);
        assert_eq!(*speeds.borrow(), [true, false]);
        assert_eq!(*collapses.borrow(), [true, false]);
        ui.set_collapsed(false);
        ui.window().set_size(slint::LogicalSize::new(1160., 840.));
        click(571., 206.);
        click(1060., 55.);
        ui.set_paused(true);
        click(571., 206.);
        click(620., 55.);
        click(1060., 55.);
        assert_eq!(*pauses.borrow(), [true, false]);
        assert_eq!(*events.borrow(), [(155, 124), (155, 124)]);
        assert_eq!(*tabs.borrow(), [1, 0]);
    }
}
