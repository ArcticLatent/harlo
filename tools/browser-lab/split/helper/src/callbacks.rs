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
                let view = self.link.view();
                *rect = Rect { x: 0, y: 0, width: view.width.max(1), height: view.height.max(1) };
            }
        }
        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>)
            -> std::os::raw::c_int {
            let Some(info) = info else { return 0; };
            let view = self.link.view();
            info.device_scale_factor = view.scale;
            info.rect = Rect { x: 0, y: 0, width: view.width, height: view.height };
            info.available_rect = info.rect.clone();
            1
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

wrap_client! {
    pub(super) struct Page {
        paint: RenderHandler, life: LifeSpanHandler, title: DisplayHandler, load: RequestHandler,
    }
    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> { Some(self.paint.clone()) }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(self.life.clone()) }
        fn display_handler(&self) -> Option<DisplayHandler> { Some(self.title.clone()) }
        fn request_handler(&self) -> Option<RequestHandler> { Some(self.load.clone()) }
    }
}

wrap_task! {
    pub(super) struct Asked { link: Arc<Link>, browser: Browser, ask: Ask }
    impl Task {
        fn execute(&self) { self.link.act(&self.browser, &self.ask); }
    }
}
