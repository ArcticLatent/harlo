//! Drive Slint from GTK's main loop, without a second top-level window.

// Rust guideline compliant 2026-10-09

use core::cell::RefCell;
use std::rc::Rc;

use gtk::gdk::EventMask as Mask;
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use gtk::glib::Propagation::{Proceed, Stop};
use gtk::prelude::*;
use gtk::{DrawingArea, gdk};
use slint::platform::software_renderer::SoftwareRenderer;
use slint::platform::{
    Clipboard, Key, Platform, PointerEventButton, Renderer, WindowAdapter, WindowEvent,
};
use slint::{
    LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel, SharedPixelBuffer, SharedString,
    Window,
};

pub(super) fn install(shell: DrawingArea, dialog: DrawingArea) -> Result<(), PlatformError> {
    // Slint requests an adapter as each component is constructed (shell first).
    slint::platform::set_platform(Box::new(Host(RefCell::new(vec![dialog, shell]))))
        .map_err(|error| PlatformError::Other(error.to_string()))
}

struct Host(RefCell<Vec<DrawingArea>>);

impl Platform for Host {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let area = self.0.borrow_mut().pop().ok_or_else(|| {
            PlatformError::Other("No GTK surface for another Slint window".into())
        })?;
        let surface = Rc::new_cyclic(|weak: &std::rc::Weak<Surface>| Surface {
            window: Window::new(weak.clone()),
            area,
            renderer: SoftwareRenderer::new(),
        });
        surface.connect();
        Ok(surface)
    }

    fn set_clipboard_text(&self, text: &str, which: Clipboard) {
        if matches!(which, Clipboard::DefaultClipboard) {
            gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(text);
        }
    }

    fn clipboard_text(&self, which: Clipboard) -> Option<String> {
        if !matches!(which, Clipboard::DefaultClipboard) {
            return None;
        }
        gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD)
            .wait_for_text()
            .map(|s| s.to_string())
    }
}

struct Surface {
    window: Window,
    area: DrawingArea,
    renderer: SoftwareRenderer,
}

impl WindowAdapter for Surface {
    fn window(&self) -> &Window {
        &self.window
    }
    fn renderer(&self) -> &dyn Renderer {
        &self.renderer
    }
    fn size(&self) -> PhysicalSize {
        let scale = self.area.scale_factor();
        let pixels = |n: i32| u32::try_from(n.saturating_mul(scale)).unwrap_or_default();
        PhysicalSize::new(
            pixels(self.area.allocated_width()),
            pixels(self.area.allocated_height()),
        )
    }
    fn request_redraw(&self) {
        self.area.queue_draw();
    }
}

// Pixbuf keeps ownership of the Slint pixel storage until Cairo finishes painting.
struct Pixels(SharedPixelBuffer<Rgb8Pixel>);
impl AsMut<[u8]> for Pixels {
    fn as_mut(&mut self) -> &mut [u8] {
        self.0.make_mut_bytes()
    }
}

impl Surface {
    fn paint(&self, context: &gtk::cairo::Context) {
        let PhysicalSize { width, height } = self.size();
        let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else {
            return;
        };
        if w == 0 || h == 0 {
            return;
        }
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        self.renderer
            .render(pixels.make_mut_slice(), width as usize);
        let frame = Pixbuf::from_mut_slice(Pixels(pixels), Colorspace::Rgb, false, 8, w, h, w * 3);
        let scale = f64::from(self.area.scale_factor()).recip();
        context.scale(scale, scale);
        context.set_source_pixbuf(&frame, 0., 0.);
        if let Err(error) = context.paint() {
            eprintln!("Slint paint failed: {error}");
        }
    }

    fn connect(self: &Rc<Self>) {
        let area = &self.area;
        let weak = Rc::downgrade(self);
        area.connect_draw(move |_, context| {
            if let Some(surface) = weak.upgrade() {
                surface.paint(context);
            }
            Stop
        });
        let weak = Rc::downgrade(self);
        let send = move |event| {
            if let Some(surface) = weak.upgrade() {
                surface.window.dispatch_event(event);
            }
        };
        let resize = send.clone();
        area.connect_size_allocate(move |area, rect| {
            // GTK dimensions fit within Slint's exact integer range on desktop displays.
            let units = |n| f32::from(u16::try_from(n).unwrap_or(u16::MAX));
            let scale_factor = units(area.scale_factor());
            resize(WindowEvent::ScaleFactorChanged { scale_factor });
            resize(WindowEvent::Resized {
                size: slint::LogicalSize::new(units(rect.width()), units(rect.height())),
            });
        });
        area.set_can_focus(true);
        area.add_events(
            Mask::BUTTON_PRESS_MASK
                | Mask::BUTTON_RELEASE_MASK
                | Mask::POINTER_MOTION_MASK
                | Mask::LEAVE_NOTIFY_MASK
                | Mask::FOCUS_CHANGE_MASK,
        );
        let press = send.clone();
        area.connect_button_press_event(move |area, event| {
            if event.button() == 1 && event.event_type() == gdk::EventType::ButtonPress {
                area.grab_focus();
                press(WindowEvent::PointerPressed {
                    position: point(event.position()),
                    button: PointerEventButton::Left,
                });
            }
            Stop
        });
        let release = send.clone();
        area.connect_button_release_event(move |_, event| {
            if event.button() == 1 {
                release(WindowEvent::PointerReleased {
                    position: point(event.position()),
                    button: PointerEventButton::Left,
                });
            }
            Stop
        });
        let motion = send.clone();
        area.connect_motion_notify_event(move |_, event| {
            motion(WindowEvent::PointerMoved {
                position: point(event.position()),
            });
            Stop
        });
        let leave = send.clone();
        area.connect_leave_notify_event(move |_, _| {
            leave(WindowEvent::PointerExited);
            Proceed
        });
        let focus = send.clone();
        area.connect_focus_in_event(move |_, _| {
            focus(WindowEvent::WindowActiveChanged(true));
            Proceed
        });
        let blur = send.clone();
        area.connect_focus_out_event(move |_, _| {
            blur(WindowEvent::WindowActiveChanged(false));
            Proceed
        });
        let down = send.clone();
        area.connect_key_press_event(move |_, e| {
            let Some(text) = key(e.keyval()) else {
                return Proceed;
            };
            down(WindowEvent::KeyPressed { text });
            Stop
        });
        area.connect_key_release_event(move |_, e| {
            let Some(text) = key(e.keyval()) else {
                return Proceed;
            };
            send(WindowEvent::KeyReleased { text });
            Stop
        });
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "GTK reports logical pointer coordinates as doubles, Slint takes single precision"
)]
fn point((x, y): (f64, f64)) -> LogicalPosition {
    LogicalPosition::new(x as f32, y as f32)
}

fn key(value: gdk::keys::Key) -> Option<SharedString> {
    use gdk::keys::constants as k;
    Some(match value {
        k::Return | k::KP_Enter => Key::Return.into(),
        k::Control_L | k::Control_R => Key::Control.into(),
        k::Shift_L | k::Shift_R => Key::Shift.into(),
        k::Left => Key::LeftArrow.into(),
        k::Right => Key::RightArrow.into(),
        k::Up => Key::UpArrow.into(),
        k::Down => Key::DownArrow.into(),
        k::Home => Key::Home.into(),
        k::End => Key::End.into(),
        k::Delete => Key::Delete.into(),
        k::BackSpace => Key::Backspace.into(),
        _ => value
            .to_unicode()
            .filter(|ch| !ch.is_control())?
            .to_string()
            .into(),
    })
}
