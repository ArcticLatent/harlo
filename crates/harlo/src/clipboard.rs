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

use std::path::{Path, PathBuf};

use futures_util::future::FutureExt as _;
use tokio::sync::oneshot;

/// Reads an image from the clipboard and encodes it as PNG.
///
/// Returns `None` when the clipboard holds no image, or can't be read. The
/// read runs on its own thread, since clipboard owners can be slow to answer.
#[cfg(not(target_os = "macos"))]
pub async fn image(path: Option<PathBuf>) -> Option<Vec<u8>> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("clipboard".to_owned())
        .spawn(move || {
            // The receiver is gone only if the paste was abandoned.
            let _ = sender.send(read(path).and_then(Source::png));
        })
        .ok()?;
    receiver.map(|read| read.ok().flatten()).await
}

/// Reads an image from the clipboard and encodes it as PNG.
///
/// Returns `None` when the clipboard holds no image, or can't be read. The
/// pixels are read on the window's thread, and encoded on another.
#[cfg(target_os = "macos")]
pub async fn image(path: Option<PathBuf>) -> Option<Vec<u8>> {
    let (sender, receiver) = oneshot::channel();
    slint::invoke_from_event_loop(move || {
        let Some(image) = read(path) else {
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

/// Recognizes a single local image path, never a path embedded in prose.
pub fn image_path(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    if text.contains(['\n', '\r', '\0']) {
        return None;
    }
    let path = if let Some(uri) = text.strip_prefix("file://") {
        let local = uri.strip_prefix("localhost").unwrap_or(uri);
        if !local.starts_with('/') || local.contains(['?', '#']) {
            return None;
        }
        PathBuf::from(
            percent_encoding::percent_decode_str(local)
                .decode_utf8()
                .ok()?
                .as_ref(),
        )
    } else {
        PathBuf::from(text)
    };
    is_image(&path).then_some(path)
}

fn is_image(path: &Path) -> bool {
    use image::ImageFormat;
    path.is_absolute()
        && !path.as_os_str().as_encoded_bytes().starts_with(br"\\")
        && !path.as_os_str().as_encoded_bytes().starts_with(b"//")
        && matches!(
            ImageFormat::from_path(path),
            Ok(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)
        )
}

/// File managers can offer a file list, a path, or both pixels and text.
enum Source {
    Pixels(arboard::ImageData<'static>),
    File(PathBuf),
}

fn read(path: Option<PathBuf>) -> Option<Source> {
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        if let Ok(image) = clipboard.get_image() {
            return Some(Source::Pixels(image));
        }
        if let Ok(files) = clipboard.get().file_list()
            && let [file] = files.as_slice()
            && is_image(file)
        {
            return Some(Source::File(file.clone()));
        }
    }
    path.map(Source::File)
}

impl Source {
    /// Decode on the worker and send only re-encoded image pixels, never a path.
    fn png(self) -> Option<Vec<u8>> {
        match self {
            Self::Pixels(image) => encode(
                u32::try_from(image.width).ok()?,
                u32::try_from(image.height).ok()?,
                &image.bytes,
            ),
            Self::File(path) => {
                // Reject devices, links and very large inputs before decoding.
                // A 32 MiB file and 128 MiB of pixels cover high-DPI screenshots.
                let metadata = path.symlink_metadata().ok()?;
                if !metadata.is_file() || metadata.len() > 32 * 1024 * 1024 {
                    return None;
                }
                let mut reader = image::ImageReader::open(path).ok()?;
                let mut limits = image::Limits::default();
                limits.max_alloc = Some(128 * 1024 * 1024);
                reader.limits(limits);
                let image = reader.decode().ok()?.into_rgba8();
                encode(image.width(), image.height(), image.as_raw())
            }
        }
    }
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
    use super::{Source, encode, image_path};

    #[test]
    fn only_standalone_local_image_paths_are_candidates() {
        let path = std::env::temp_dir().join("my screenshot.png");
        assert_eq!(image_path(&path.to_string_lossy()), Some(path));
        #[cfg(unix)]
        assert_eq!(
            image_path("file:///tmp/my%20screenshot.png"),
            Some("/tmp/my screenshot.png".into())
        );
        for text in [
            "open /tmp/x.png",
            "https://host/x.png",
            "file://host/x.png",
            "/tmp/x.txt",
            "/a.png\n/b.png",
        ] {
            assert!(image_path(text).is_none(), "{text}");
        }
    }

    #[test]
    fn pasted_files_must_contain_real_pixels() {
        let dir = tempfile::tempdir().expect("scratch directory");
        let path = dir.path().join("image.png");
        std::fs::write(&path, b"not an image").expect("invalid file");
        assert!(Source::File(path.clone()).png().is_none());
        let png = encode(1, 1, &[10, 20, 30, 255]).expect("one pixel");
        std::fs::write(&path, &png).expect("image file");
        assert_eq!(Source::File(path).png(), Some(png));
    }

    #[test]
    fn pixels_become_a_png() {
        let png = encode(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).expect("encodes");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(encode(2, 2, &[0; 4]), None, "too few pixels");
    }
}
