//! Images pasted from the system clipboard, as PNG bytes, and text copied
//! to it.
//!
//! The window's clipboard carries text only, so images come through
//! `arboard`. On Wayland it uses the data-control protocol, falling back to X11.
//!
//! On macOS every use of the clipboard happens on the window's own thread:
//! the system's pasteboard isn't safe to use from two threads at once, and
//! the window reads it there for a text field at the very moment a paste
//! also looks for an image.

// Rust guideline compliant 2026-10-09

use futures_util::future::FutureExt as _;
use tokio::sync::oneshot;

/// Reads an image from the clipboard and encodes it as PNG.
///
/// Returns `None` when the clipboard holds no image, or can't be read. The
/// read runs on its own thread, since clipboard owners can be slow to answer.
#[cfg(not(target_os = "macos"))]
pub async fn image() -> Option<Vec<u8>> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("clipboard".to_owned())
        .spawn(move || {
            // The receiver is gone only if the paste was abandoned.
            let _ = sender.send(pixels().and_then(|image| image.png()));
        })
        .ok()?;
    receiver.map(|read| read.ok().flatten()).await
}

/// Reads an image from the clipboard and encodes it as PNG.
///
/// Returns `None` when the clipboard holds no image, or can't be read. The
/// pixels are read on the window's thread, and encoded on another.
#[cfg(target_os = "macos")]
pub async fn image() -> Option<Vec<u8>> {
    let (sender, receiver) = oneshot::channel();
    slint::invoke_from_event_loop(move || {
        let Some(image) = pixels() else {
            // The receiver is gone only if the paste was abandoned.
            let _ = sender.send(None);
            return;
        };
        // A thread that can't start drops the sender: no image.
        let _ = std::thread::Builder::new()
            .name("clipboard".to_owned())
            .spawn(move || {
                let _ = sender.send(image.png());
            });
    })
    .ok()?;
    receiver.map(|read| read.ok().flatten()).await
}

/// Puts `text` on the clipboard, from the window's thread.
#[cfg(target_os = "macos")]
pub fn copy(text: String) {
    // A clipboard that can't be reached, or a window that is closing,
    // leaves it as it was.
    let _ = slint::invoke_from_event_loop(move || {
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(text);
        }
    });
}

/// Puts `text` on the clipboard.
///
/// On Linux the clipboard holds only what a program keeps offering, so a
/// thread offers it until something else is copied.
#[cfg(not(target_os = "macos"))]
pub fn copy(text: String) {
    // A clipboard that can't be reached leaves it as it was.
    let _ = std::thread::Builder::new()
        .name("clipboard copy".to_owned())
        .spawn(move || {
            let Ok(mut clipboard) = arboard::Clipboard::new() else {
                return;
            };
            #[cfg(target_os = "linux")]
            {
                use arboard::SetExtLinux as _;
                let _ = clipboard.set().wait().text(text);
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = clipboard.set_text(text);
            }
        });
}

/// An image as the clipboard gives it: 8-bit RGBA pixels.
struct Pixels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Pixels {
    /// The image as a PNG.
    fn png(&self) -> Option<Vec<u8>> {
        encode(self.width, self.height, &self.rgba)
    }
}

/// The image the clipboard holds, if it holds one.
fn pixels() -> Option<Pixels> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let image = clipboard.get_image().ok()?;
    Some(Pixels {
        width: u32::try_from(image.width).ok()?,
        height: u32::try_from(image.height).ok()?,
        rgba: image.bytes.into_owned(),
    })
}

/// Encodes 8-bit RGBA pixels as a PNG.
fn encode(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::encode;

    #[test]
    fn pixels_become_a_png() {
        let png = encode(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).expect("encodes");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(encode(2, 2, &[0; 4]), None, "too few pixels");
    }
}
