//! Takes a frame over from the browser's process, on a Mac's GPU.

// Rust guideline compliant 2026-10-09

use std::error::Error;

use harlo_browser_wire::Along;
use objc2_metal::{
    MTLDevice as _, MTLPixelFormat, MTLStorageMode, MTLTextureDescriptor, MTLTextureType,
    MTLTextureUsage,
};
use wgpu::hal::api::Metal;

use crate::Lent;

/// The window's GPU, taking the browser's frames.
#[derive(Debug)]
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    blitter: wgpu::util::TextureBlitter,
}

impl Gpu {
    /// The window's GPU, if it's drawn with Metal, which takes surfaces of
    /// other processes.
    #[must_use]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        (device.adapter_info().backend == wgpu::Backend::Metal).then(|| Self {
            device: device.clone(),
            queue: queue.clone(),
            blitter: wgpu::util::TextureBlitter::new(device, wgpu::TextureFormat::Rgba8Unorm),
        })
    }

    /// Copies a frame into a texture of the window's own, and waits until
    /// that's done: the browser draws the next one there afterwards.
    ///
    /// # Errors
    ///
    /// Returns an error when the GPU can't take the frame's buffer.
    pub fn take(&self, lent: &Lent) -> Result<wgpu::Texture, Box<dyn Error>> {
        let frame = &lent.frame;
        let (width, height) = frame.visible;
        let shared = self.import(lent)?;
        if !(1..=shared.width()).contains(&width) || !(1..=shared.height()).contains(&height) {
            return Err(format!("A frame of an impossible size: {frame:?}").into());
        }
        let target = |format, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Browser frame"),
                size: extent(width, height),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        // The drawn part first, without what the buffer has beyond it, then
        // the colours in the order the window's renderer takes them.
        let drawn = target(
            shared.format(),
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let texture = target(
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
        );
        let mut copy = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        copy.copy_texture_to_texture(
            shared.as_image_copy(),
            drawn.as_image_copy(),
            extent(width, height),
        );
        let view = wgpu::TextureViewDescriptor::default();
        self.blitter.copy(
            &self.device,
            &mut copy,
            &drawn.create_view(&view),
            &texture.create_view(&view),
        );
        let sent = self.queue.submit([copy.finish()]);
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(sent),
            timeout: None,
        })?;
        Ok(texture)
    }

    /// The surface as a texture. Both processes use the one GPU memory.
    fn import(&self, lent: &Lent) -> Result<wgpu::Texture, Box<dyn Error>> {
        let Along::Surface(lent) = &lent.buffer else {
            return Err("A frame without a surface".into());
        };
        let surface = lent.open().ok_or("The surface is gone")?;
        if surface.pixel_format() != u32::from_be_bytes(*b"BGRA") {
            return Err(format!("Pixels in the format {:#x}", surface.pixel_format()).into());
        }
        let (width, height) = (
            u32::try_from(surface.width())?,
            u32::try_from(surface.height())?,
        );
        let most = self.device.limits().max_texture_dimension_2d;
        if !(1..=most).contains(&width) || !(1..=most).contains(&height) {
            return Err(format!("A surface of {width} x {height}").into());
        }
        let format = wgpu::TextureFormat::Bgra8Unorm;
        // SAFETY: The descriptor is the surface's own size and format, and
        // the texture keeps the surface. The browser doesn't draw in it
        // until it's told this is done.
        #[expect(unsafe_code, reason = "importing a surface another process drew")]
        unsafe {
            let hal = self
                .device
                .as_hal::<Metal>()
                .ok_or("The window isn't drawn with Metal")?;
            let what =
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::BGRA8Unorm,
                    surface.width(),
                    surface.height(),
                    false,
                );
            what.setUsage(MTLTextureUsage::ShaderRead);
            what.setStorageMode(MTLStorageMode::Shared);
            let texture = hal
                .raw_device()
                .newTextureWithDescriptor_iosurface_plane(&what, &surface, 0)
                .ok_or("Metal doesn't take the surface")?;
            let texture = <Metal as wgpu::hal::Api>::Device::texture_from_raw(
                texture,
                format,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                None,
            );
            Ok(self.device.create_texture_from_hal::<Metal>(
                texture,
                &wgpu::TextureDescriptor {
                    label: Some("Browser's surface"),
                    size: extent(width, height),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::TextureUses::RESOURCE,
            ))
        }
    }
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
