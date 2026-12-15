//! A local Markdown selection experiment. No server or browser.

// Rust guideline compliant 2026-10-09

mod document;
mod gpu;
mod history;
mod page;

use core::{cell::RefCell, time::Duration};
use history::{Fixture, History};
use slint::{ComponentHandle as _, ModelRc, Timer, TimerMode};
use std::{rc::Rc, time::Instant};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

slint::slint! { #[edition = "1.19"] export { Lab, Tile, Highlight } from "src/lab.slint"; }
const ANSWER: &str = include_str!("../../transcript-lab/src/answer.md");

const HINT: &str =
    "Drag across the answer to select   ·   Ctrl+A select all   ·   Ctrl+C copy   ·   Esc clear";

struct State {
    page: History,
    ready: bool,
    fixture: Fixture,
    shown: usize,
    clipboard: Option<arboard::Clipboard>,
    timer: Timer,
}

impl State {
    fn refresh(&mut self, ui: &Lab) {
        let start = Instant::now();
        let width = ui.get_paper_width();
        if width < 100. || !self.ready {
            return;
        }
        if let Some(gpu) = &mut self.page.painter.gpu {
            gpu.draws = 0;
            gpu.pixels = 0;
        }
        self.scroll(ui);
        let (draws, pixels) = self
            .page
            .painter
            .gpu
            .as_ref()
            .map_or((0, 0), |g| (g.draws, g.pixels));
        eprintln!(
            "Parley: {} bytes, {} cached, {:.3} ms, {draws} GPU draws, {pixels} px",
            self.shown,
            self.page.cached(),
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    fn scroll(&mut self, ui: &Lab) {
        let width = ui.get_paper_width();
        if width < 100. || !self.ready {
            return;
        }
        match self.page.update(
            &self.fixture.answer()[..self.shown],
            width,
            ui.window().scale_factor(),
            ui.get_offset(),
            ui.get_page_height(),
        ) {
            Ok(frame) => {
                ui.set_content_height(self.page.height);
                ui.set_offset(frame.offset);
                if let Some(tiles) = frame.tiles {
                    ui.set_tiles(ModelRc::from(tiles.as_slice()));
                    self.highlight(ui);
                } else {
                    self.status(ui);
                }
            }
            Err(err) => ui.set_status(err.into()),
        }
    }
    fn highlight(&self, ui: &Lab) {
        ui.set_highlights(ModelRc::from(self.page.highlights().as_slice()));
        self.status(ui);
    }
    fn status(&self, ui: &Lab) {
        let selected = self.page.selected();
        ui.set_status(if !selected.is_empty() {
            format!("{} bytes selected   ·   Ctrl+C to copy", selected.len()).into()
        } else if ui.get_streaming() {
            "Streaming the sample answer…".into()
        } else if ui.get_history() {
            format!(
                "Message {} / {}   ·   {} cached   ·   Home / End to jump",
                self.page.index(ui.get_offset()) + 1,
                self.page.len(),
                self.page.cached()
            )
            .into()
        } else {
            HINT.into()
        });
    }
    fn copy(&mut self, ui: &Lab, markdown: bool) {
        let text = if markdown {
            &self.fixture.answer()[..self.shown]
        } else {
            self.page.selected()
        };
        if text.is_empty() {
            ui.set_status("Select some text first".into());
            return;
        }
        let result = match self.clipboard.as_mut() {
            Some(clipboard) => Ok(clipboard),
            None => arboard::Clipboard::new().map(|c| self.clipboard.insert(c)),
        }
        .and_then(|c| c.set_text(text));
        ui.set_status(match result {
            Ok(()) if markdown => "Markdown copied".into(),
            Ok(()) => "Selection copied".into(),
            Err(e) => format!("Clipboard: {e}").into(),
        });
    }
}
fn wire(ui: &Lab, fixture: Fixture) -> Rc<RefCell<State>> {
    ui.set_history(fixture != Fixture::Single);
    let state = Rc::new(RefCell::new(State {
        page: History::new(fixture),
        fixture,
        ready: !ui.get_gpu(),
        shown: fixture.answer().len(),
        clipboard: None,
        timer: Timer::default(),
    }));
    let weak = ui.as_weak();
    let s = Rc::clone(&state);
    ui.on_reflow(move || {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut s) = s.try_borrow_mut()
        {
            s.refresh(&ui);
        }
    });
    let weak = ui.as_weak();
    let s = Rc::clone(&state);
    ui.on_scroll(move || {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut state) = s.try_borrow_mut()
        {
            state.scroll(&ui);
        }
    });
    let weak = ui.as_weak();
    let s = Rc::clone(&state);
    ui.on_point(move |x, y, extend| {
        if let Some(ui) = weak.upgrade() {
            let mut s = s.borrow_mut();
            s.page.point(x, y, extend);
            s.highlight(&ui);
        }
    });
    let weak = ui.as_weak();
    let s = Rc::clone(&state);
    ui.on_clear(move || {
        if let Some(ui) = weak.upgrade() {
            let mut s = s.borrow_mut();
            s.page.clear();
            s.highlight(&ui);
        }
    });
    let weak = ui.as_weak();
    let s = Rc::clone(&state);
    ui.on_select_all(move || {
        if let Some(ui) = weak.upgrade() {
            let mut s = s.borrow_mut();
            s.page.all();
            s.highlight(&ui);
        }
    });
    let weak = ui.as_weak();
    let s = Rc::clone(&state);
    ui.on_copy(move |markdown| {
        if let Some(ui) = weak.upgrade() {
            s.borrow_mut().copy(&ui, markdown);
        }
    });
    let weak = ui.as_weak();
    let s = Rc::clone(&state);
    ui.on_replay(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut state = s.borrow_mut();
        if ui.get_streaming() {
            state.timer.stop();
            state.shown = fixture.answer().len();
            ui.set_streaming(false);
        } else {
            state.shown = 0;
            ui.set_streaming(true);
            let weak = ui.as_weak();
            let s = Rc::downgrade(&s);
            state
                .timer
                .start(TimerMode::Repeated, Duration::from_millis(70), move || {
                    if let (Some(ui), Some(s)) = (weak.upgrade(), s.upgrade()) {
                        let mut state = s.borrow_mut();
                        state.shown = fixture.next(state.shown);
                        if state.shown == fixture.answer().len() {
                            state.timer.stop();
                            ui.set_streaming(false);
                        }
                        state.refresh(&ui);
                    }
                });
        }
        state.refresh(&ui);
    });
    state
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let mut gpu = false;
    let mut fixture = Fixture::Single;
    let mut full = false;
    for flag in std::env::args().skip(1) {
        match flag.as_str() {
            "--gpu" => gpu = true,
            "--gpu-full" => {
                gpu = true;
                full = true;
            }
            "--history" => fixture = Fixture::History,
            "--varied" => fixture = Fixture::Varied,
            _ => {
                return Err(
                    "usage: harlo-parley-lab [--history | --varied] [--gpu | --gpu-full]".into(),
                );
            }
        }
    }
    let mut settings = slint::wgpu_30::WGPUSettings::default();
    if gpu {
        // Slint's WebGL2 limits disable the compute storage buffers Vello needs.
        settings.device_required_limits = vello::wgpu::Limits::default();
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia".into())
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::Automatic(settings))
        .select()?;
    let ui = Lab::new()?;
    ui.set_gpu(gpu);
    let state = wire(&ui, fixture);
    if gpu {
        state.borrow_mut().page.painter.batch_live = full;
        let weak = ui.as_weak();
        let s = Rc::clone(&state);
        ui.set_status("Starting GPU renderer…".into());
        ui.window().set_rendering_notifier(move |event, api| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match event {
                slint::RenderingState::RenderingSetup => {
                    let slint::GraphicsAPI::WGPU30 { device, queue, .. } = api else {
                        ui.set_status("WGPU 30 not available".into());
                        return;
                    };
                    eprintln!(
                        "Vello: {} ({:?})",
                        device.adapter_info().name,
                        device.adapter_info().backend
                    );
                    match gpu::Gpu::new(device, queue) {
                        Ok(renderer) => {
                            let mut state = s.borrow_mut();
                            state.page.painter.gpu = Some(renderer);
                            state.ready = true;
                            let weak = ui.as_weak();
                            Timer::single_shot(Duration::ZERO, move || {
                                if let Some(ui) = weak.upgrade() {
                                    ui.invoke_reflow();
                                }
                            });
                        }
                        Err(err) => ui.set_status(format!("GPU startup: {err}").into()),
                    }
                }
                slint::RenderingState::RenderingTeardown => {
                    let mut state = s.borrow_mut();
                    state.ready = false;
                    state.page.reset_device();
                    ui.set_tiles(ModelRc::default());
                }
                _ => {}
            }
        })?;
    }
    ui.show()?;
    state.borrow_mut().refresh(&ui);
    slint::run_event_loop()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::{
        LogicalPosition, Model as _, PhysicalSize,
        platform::{PointerEventButton, WindowEvent},
    };

    #[test]
    fn drag_across_the_answer_and_replay() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = Lab::new().unwrap();
        let state = wire(&ui, Fixture::Single);
        ui.window().set_size(PhysicalSize::new(860, 770));
        ui.show().unwrap();
        ui.invoke_reflow();
        let expected = document::Document::parse(ANSWER).text;
        let button = PointerEventButton::Left;
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position: LogicalPosition::new(41., 104.),
            button,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position: LogicalPosition::new(790., 680.),
            button,
        });
        assert_eq!(state.borrow().page.selected(), expected);
        assert!(ui.get_highlights().row_count() >= ui.get_tiles().row_count());
        ui.invoke_replay();
        assert!(ui.get_streaming());
        assert_eq!(state.borrow().page.selected(), "");
        ui.invoke_replay();
        assert!(!ui.get_streaming());
        ui.invoke_select_all();
        assert_eq!(state.borrow().page.selected(), expected);
    }

    #[test]
    fn navigate_and_clear_after_jumping_to_the_end() {
        use slint::platform::Key;
        i_slint_backend_testing::init_no_event_loop();
        let ui = Lab::new().unwrap();
        let state = wire(&ui, Fixture::History);
        ui.window().set_size(PhysicalSize::new(860, 770));
        ui.show().unwrap();
        ui.invoke_reflow();
        let key = |key: Key| {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            ui.invoke_scroll();
        };
        key(Key::PageDown);
        assert!(ui.get_offset() > 0.);
        key(Key::PageUp);
        assert!(ui.get_offset() < 1.);
        ui.invoke_select_all();
        key(Key::End);
        assert!((ui.get_offset() + ui.get_page_height() - ui.get_content_height()).abs() < 1.);
        assert!(ui.get_highlights().row_count() > 0);
        key(Key::Escape);
        assert_eq!(ui.get_highlights().row_count(), 0);
        assert_eq!(state.borrow().page.selected(), "");
        key(Key::Home);
        assert!(ui.get_offset() < 1.);
    }
}
