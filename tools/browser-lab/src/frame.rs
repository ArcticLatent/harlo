//! Import a CEF frame on the machine used for the Linux experiment.

use cef::{AcceleratedPaintInfo, osr_texture_import::SharedTextureHandle};
use slint::wgpu_30::wgpu;
use std::error::Error;

// Restrict the experiment to a single NVIDIA GPU. A general backend must
// match the actual exporting and importing devices rather than assume this.
pub(super) fn check_host() -> Result<(), Box<dyn Error>> {
    let entries = std::fs::read_dir("/sys/class/drm")?.collect::<Result<Vec<_>, _>>()?;
    let mut nodes = entries
        .iter()
        .filter(|node| node.file_name().as_encoded_bytes().starts_with(b"renderD"));
    let node = nodes.next().ok_or("No DRM render node")?;
    if nodes.next().is_some()
        || !node
            .path()
            .join("device/driver")
            .canonicalize()?
            .ends_with("nvidia")
    {
        return Err("This probe requires a single NVIDIA render device".into());
    }
    Ok(())
}

pub(super) struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    blitter: wgpu::util::TextureBlitter,
}

impl Renderer {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let adapter = device.adapter_info();
        eprintln!(
            "Slint: {} · {} · {:?}",
            adapter.name, adapter.driver, adapter.backend
        );
        if adapter.vendor != 0x10de
            || adapter.driver != "NVIDIA"
            || adapter.backend != wgpu::Backend::Vulkan
            || !device
                .features()
                .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
        {
            return None;
        }
        Some(Self {
            device: device.clone(),
            queue: queue.clone(),
            blitter: wgpu::util::TextureBlitter::new(device, wgpu::TextureFormat::Rgba8Unorm),
        })
    }

    /// Copies the current browser frame to a Slint-owned texture.
    ///
    /// # Safety
    ///
    /// Call only inside the originating CEF paint callback, on the same GPU and driver.
    #[expect(
        unsafe_code,
        reason = "cef-rs borrows DMA-BUF descriptors for the duration of the callback"
    )]
    pub(super) unsafe fn copy_frame(
        &self,
        info: &AcceleratedPaintInfo,
    ) -> Result<slint::Image, Box<dyn Error>> {
        let size = &info.extra.coded_size;
        // The high byte encodes DRM_FORMAT_MOD_VENDOR_NVIDIA.
        if info.plane_count != 1
            || size.width != 720
            || size.height != 720
            || info.modifier >> 56 != 3
        {
            return Err("Expected a 720x720 NVIDIA DMA-BUF".into());
        }
        let source = SharedTextureHandle::new(info);
        // SAFETY: The caller guarantees the live CEF frame and matching GPU;
        // Slint supplied this device/queue pair together. Import waits for the copy.
        let texture = unsafe { source.import_texture(&self.device, &self.queue)? };
        // Slint requires an RGBA render attachment. Chromium delivered BGRA.
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Browser frame"),
            size: texture.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let mut commands = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.blitter.copy(
            &self.device,
            &mut commands,
            &texture.create_view(&wgpu::TextureViewDescriptor::default()),
            &target.create_view(&wgpu::TextureViewDescriptor::default()),
        );
        self.queue.submit([commands.finish()]);
        Ok(slint::Image::try_from(target)?)
    }
}
