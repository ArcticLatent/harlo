//! Linux rendering probe with two local, sandboxed Chromium tabs.

// Rust guideline compliant 2026-10-09

mod callbacks;
mod frame;

use callbacks::{Life, Page, Paint};
use cef::{
    BrowserHost, BrowserSettings, CefString, ImplBrowser, ImplBrowserHost, MouseButtonType,
    MouseEvent, PaintElementType, Settings, WindowInfo, api_hash, args::Args,
    browser_host_create_browser_sync, do_message_loop_work, execute_process, initialize, shutdown,
    sys,
};
use slint::ComponentHandle as _;
use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use url::Url;

slint::slint! { #[edition = "1.19"] export { Lab } from "src/lab.slint"; }

type Gpu = Arc<OnceLock<frame::Renderer>>;

struct Tab {
    host: BrowserHost,
    closed: Arc<AtomicBool>,
}

struct Tabs {
    window: slint::Weak<Lab>,
    gpu: Gpu,
    url: Url,
    pages: [Option<Tab>; 2],
}

impl Tabs {
    fn open(&self, index: i32) -> Result<Tab, Box<dyn Error>> {
        let closed = Arc::new(AtomicBool::new(false));
        let paint = Paint::new(self.window.clone(), Arc::clone(&self.gpu), index);
        let mut client = Page::new(paint, Life::new(Arc::clone(&closed)));
        let mut url = self.url.clone();
        url.set_fragment(Some(if index == 0 { "q2" } else { "notes" }));
        let options = WindowInfo {
            shared_texture_enabled: 1,
            ..WindowInfo::default().set_as_windowless(0)
        };
        let page = browser_host_create_browser_sync(
            Some(&options),
            Some(&mut client),
            Some(&CefString::from(url.as_str())),
            Some(&BrowserSettings::default()),
            None,
            None,
        )
        .ok_or("Cannot create Chromium view")?;
        let host = page.host().ok_or("Missing browser host")?;
        Ok(Tab { host, closed })
    }

    fn current(&self) -> Option<&BrowserHost> {
        let index = usize::try_from(self.window.upgrade()?.get_active()).ok()?;
        self.pages.get(index)?.as_ref().map(|tab| &tab.host)
    }

    fn select(&mut self, index: i32) -> Result<(), Box<dyn Error>> {
        let ui = self.window.upgrade().ok_or("Window closed")?;
        let slot = usize::try_from(index)?;
        if ui.get_active() == index && self.current().is_some() {
            return Ok(());
        }
        if self.pages.get(slot).ok_or("Unknown tab")?.is_none() {
            self.pages[slot] = Some(self.open(index)?);
        }
        if let Some(previous) = self.current() {
            previous.was_hidden(1);
        }
        ui.set_active(index);
        ui.set_frame(slint::Image::default());
        ui.set_status("Waiting for a GPU frame…".into());
        if let Some(host) = self.current() {
            host.was_hidden(0);
            host.invalidate(PaintElementType::VIEW);
        }
        Ok(())
    }

    fn click(&self, x: i32, y: i32) {
        let Some(host) = self.current() else {
            return;
        };
        let event = MouseEvent {
            x,
            y,
            ..MouseEvent::default()
        };
        host.set_focus(1);
        host.send_mouse_move_event(Some(&event), 0);
        host.send_mouse_click_event(Some(&event), MouseButtonType::LEFT, 0, 1);
        host.send_mouse_click_event(Some(&event), MouseButtonType::LEFT, 1, 1);
    }

    fn close(&self) {
        for page in self.pages.iter().flatten() {
            page.host.close_browser(1);
        }
        let start = Instant::now();
        while self
            .pages
            .iter()
            .flatten()
            .any(|tab| !tab.closed.load(Ordering::Acquire))
        {
            if start.elapsed() > Duration::from_secs(5) {
                eprintln!("CEF close timed out; cannot safely shut down");
                std::process::exit(1);
            }
            do_message_loop_work();
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

fn controls(ui: &Lab, tabs: &Rc<RefCell<Tabs>>) {
    let pages = Rc::clone(tabs);
    let weak = ui.as_weak();
    ui.on_choose(move |index| {
        if let Err(err) = pages.borrow_mut().select(index)
            && let Some(ui) = weak.upgrade()
        {
            ui.set_status(err.to_string().into());
        }
    });
    let pages = Rc::clone(tabs);
    ui.on_click(move |x, y| pages.borrow().click(x, y));
    let pages = Rc::clone(tabs);
    ui.on_compare(move || {
        let mut tabs = pages.borrow_mut();
        if tabs.select(0).is_ok() {
            tabs.click(155, 124);
        }
    });
    let pages = Rc::clone(tabs);
    ui.on_history(move |forward| {
        if let Some(browser) = pages.borrow().current().and_then(ImplBrowserHost::browser) {
            if forward {
                browser.go_forward();
            } else {
                browser.go_back();
            }
        }
    });
}

fn run(url: Url, shell_only: bool) -> Result<(), Box<dyn Error>> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia".into())
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::default())
        .select()?;
    let ui = Lab::new()?;
    if shell_only {
        ui.set_status("Shell only".into());
        ui.run()?;
        return Ok(());
    }
    let gpu = Gpu::default();
    let slot = Arc::clone(&gpu);
    let weak = ui.as_weak();
    ui.window().set_rendering_notifier(move |state, api| {
        if let (
            slint::RenderingState::RenderingSetup,
            slint::GraphicsAPI::WGPU30 { device, queue, .. },
        ) = (state, api)
        {
            if let Some(renderer) = frame::Renderer::new(device, queue) {
                let _ = slot.set(renderer);
            } else if let Some(ui) = weak.upgrade() {
                ui.set_status("No compatible NVIDIA Vulkan device".into());
            }
        }
    })?;
    let tabs = Rc::new(RefCell::new(Tabs {
        window: ui.as_weak(),
        gpu,
        url,
        pages: [None, None],
    }));
    controls(&ui, &tabs);
    tabs.borrow_mut().select(0)?;
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(10),
        do_message_loop_work,
    );
    let result = ui.run();
    timer.stop();
    tabs.borrow().close();
    result?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let status = execute_process(Some(args.as_main_args()), None, std::ptr::null_mut());
    if status >= 0 {
        std::process::exit(status);
    }
    let scratch = tempfile::tempdir()?;
    let root = scratch.path().canonicalize()?;
    let file = root.join("dashboard.html");
    std::fs::write(&file, include_bytes!("page.html"))?;
    let url = Url::from_file_path(file).map_err(|()| "Invalid local path")?;
    if std::env::args_os().any(|s| s == "--shell-only") {
        return run(url, true);
    }
    frame::check_host()?;
    let profile = root.join("profile");
    let path = CefString::from(profile.to_str().ok_or("Non-UTF8 profile path")?);
    let settings = Settings {
        windowless_rendering_enabled: 1,
        root_cache_path: path.clone(),
        cache_path: path,
        ..Settings::default()
    };
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        None,
        std::ptr::null_mut(),
    ) != 1
    {
        return Err("CEF initialization failed".into());
    }
    let result = run(url, false);
    shutdown();
    result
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
        ui.window().set_size(slint::LogicalSize::new(1160., 840.));
        click(571., 206.);
        assert_eq!(*events.borrow(), [(155, 124), (155, 124)]);
        assert_eq!(*tabs.borrow(), [1, 0]);
    }
}
