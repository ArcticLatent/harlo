//! What the browser calls: its page's frames, title and end.

// Rust guideline compliant 2026-10-09

#![expect(
    clippy::transmute_ptr_to_ptr,
    reason = "cef-rs 156 generates reference transmutes in wrap_* macros"
)]

use super::Link;
use browser_wire::{Ask, Frame, Tell};
use cef::{rc::Rc as _, *};
use std::os::fd::BorrowedFd;
use std::sync::Arc;

wrap_render_handler! {
    pub(super) struct Paint { link: Arc<Link> }
    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let (width, height) = self.link.view().pixels();
                *rect = Rect { x: 0, y: 0, width, height };
            }
        }
        fn on_accelerated_paint(&self, _browser: Option<&mut Browser>, kind: PaintElementType,
            _dirty: Option<&[Rect]>, info: Option<&AcceleratedPaintInfo>) {
            let Some(info) = info else { return; };
            if kind != PaintElementType::VIEW { return; }
            let size = |n: i32| u32::try_from(n).unwrap_or(0);
            let plane = &info.planes[0];
            if info.plane_count != 1 || plane.fd < 0 {
                self.link.tell(&Tell::NoGpu);
                return;
            }
            let frame = Frame {
                number: 0,
                width: size(info.extra.coded_size.width),
                height: size(info.extra.coded_size.height),
                visible: (size(info.extra.visible_rect.width), size(info.extra.visible_rect.height)),
                stride: plane.stride,
                offset: plane.offset,
                modifier: info.modifier,
                bgra: info.format == ColorType::BGRA_8888,
            };
            // SAFETY: The browser keeps the descriptor open until this
            // callback returns, and `lend` doesn't keep it.
            #[expect(unsafe_code, reason = "the browser hands the descriptor over as a number")]
            let buffer = unsafe { BorrowedFd::borrow_raw(plane.fd) };
            self.link.lend(frame, buffer);
        }
        fn on_paint(&self, _browser: Option<&mut Browser>, _kind: PaintElementType,
            _dirty: Option<&[Rect]>, _buffer: *const u8, _width: i32, _height: i32) {
            self.link.tell(&Tell::NoGpu);
        }
    }
}

wrap_life_span_handler! {
    pub(super) struct Life { link: Arc<Link> }
    impl LifeSpanHandler {
        fn on_before_popup(&self, _browser: Option<&mut Browser>, _frame: Option<&mut cef::Frame>,
            _id: std::os::raw::c_int, address: Option<&CefString>, _name: Option<&CefString>,
            _place: WindowOpenDisposition, _gesture: std::os::raw::c_int, _features: Option<&PopupFeatures>,
            _window: Option<&mut WindowInfo>, _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>, _extra: Option<&mut Option<DictionaryValue>>,
            _script: Option<&mut std::os::raw::c_int>) -> std::os::raw::c_int {
            self.link.tell(&Tell::Popup(address.map_or_else(String::new, ToString::to_string)));
            1
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) { quit_message_loop(); }
    }
}

wrap_display_handler! {
    pub(super) struct Title { link: Arc<Link> }
    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(title) = title { self.link.tell(&Tell::Title(title.to_string())); }
        }
    }
}

wrap_request_handler! {
    pub(super) struct Load { link: Arc<Link> }
    impl RequestHandler {
        fn on_render_process_terminated(&self, _browser: Option<&mut Browser>,
            status: TerminationStatus, code: std::os::raw::c_int, _text: Option<&CefString>) {
            self.link.tell(&Tell::PageGone(format!("{status:?} ({code})")));
        }
    }
}

wrap_load_handler! {
    pub(super) struct Loaded { link: Arc<Link> }
    impl LoadHandler {
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>,
            _how: TransitionType) {
            if let (Some(browser), Some(frame)) = (browser, frame) && frame.is_main() != 0 {
                self.link.zoom(browser);
            }
        }
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>,
            _status: std::os::raw::c_int) {
            // Cookies wait half a minute in memory, and a browser that is
            // killed would lose the sign-in that was just made.
            if frame.is_some_and(|frame| frame.is_main() != 0)
                && let Some(cookies) = cookie_manager_get_global_manager(None) {
                cookies.flush_store(None);
            }
        }
    }
}

wrap_client! {
    pub(super) struct Page {
        paint: RenderHandler, life: LifeSpanHandler, title: DisplayHandler, load: RequestHandler,
        loaded: LoadHandler,
    }
    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> { Some(self.paint.clone()) }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(self.life.clone()) }
        fn display_handler(&self) -> Option<DisplayHandler> { Some(self.title.clone()) }
        fn load_handler(&self) -> Option<LoadHandler> { Some(self.loaded.clone()) }
        fn request_handler(&self) -> Option<RequestHandler> { Some(self.load.clone()) }
    }
}

wrap_task! {
    pub(super) struct Asked { link: Arc<Link>, browser: Browser, ask: Ask }
    impl Task {
        fn execute(&self) { self.link.act(&self.browser, &self.ask); }
    }
}
