//! CEF callbacks for a single tab.

#![expect(
    clippy::transmute_ptr_to_ptr,
    reason = "cef-rs 156 generates reference transmutes in wrap_* macros"
)]

use super::{Gpu, Lab};
use cef::{rc::Rc as _, *};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

wrap_render_handler! {
    pub(super) struct Paint { window: slint::Weak<Lab>, gpu: Gpu, index: i32 }
    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                rect.width = 720;
                rect.height = 720;
            }
        }
        fn on_accelerated_paint(&self, _browser: Option<&mut Browser>, kind: PaintElementType,
            _dirty: Option<&[Rect]>, info: Option<&AcceleratedPaintInfo>) {
            let (Some(ui), Some(info)) = (self.window.upgrade(), info) else { return; };
            if ui.get_active() != self.index || kind != PaintElementType::VIEW { return; }
            let Some(renderer) = self.gpu.get() else { return; };
            // SAFETY: Import synchronously in this callback. The probe requires a
            // single NVIDIA render node, NVIDIA modifier and matching Vulkan device.
            #[expect(unsafe_code, reason="Import before Chromium recycles its native buffer")]
            let image = unsafe { renderer.copy_frame(info) };
            match image {
                Ok(frame) => {
                    ui.set_frame(frame);
                    ui.set_status("Live · Chromium → DMA-BUF → Skia".into());
                }
                Err(error) => ui.set_status(format!("GPU import failed: {error}").into()),
            }
        }
        fn on_paint(&self, _browser: Option<&mut Browser>, _kind: PaintElementType,
            _dirty: Option<&[Rect]>, _buffer: *const u8, _width: i32, _height: i32) {
            if let Some(ui) = self.window.upgrade() && ui.get_active() == self.index {
                ui.set_status("CPU frame received · GPU import unavailable".into());
            }
        }
    }
}

wrap_life_span_handler! {
    pub(super) struct Life { closed: Arc<AtomicBool> }
    impl LifeSpanHandler {
        fn on_before_close(&self, _browser: Option<&mut Browser>) { self.closed.store(true, Ordering::Release); }
    }
}

wrap_client! {
    pub(super) struct Page { paint: RenderHandler, life: LifeSpanHandler }
    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> { Some(self.paint.clone()) }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(self.life.clone()) }
    }
}
