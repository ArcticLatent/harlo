//! Takes a frame over from the browser's process, on the GPU.

// Rust guideline compliant 2026-10-09

use std::error::Error;
use std::os::fd::OwnedFd;

use ash::vk;
use browser_wire::Frame;
use wgpu::hal::api::Vulkan;

/// How an imported buffer is used; the two together keep it in the layout
/// that buffers shared between processes are in.
const SHARED: wgpu::TextureUses = wgpu::TextureUses::COPY_SRC.union(wgpu::TextureUses::RESOURCE);

/// The window's GPU.
pub(super) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    blitter: wgpu::util::TextureBlitter,
}

/// A frame's copy, the window's own.
pub(super) struct Taken {
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
}

impl Gpu {
    /// The window's GPU, if buffers can be shared with it.
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        device
            .features()
            .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
            .then(|| Self {
                device: device.clone(),
                queue: queue.clone(),
                blitter: wgpu::util::TextureBlitter::new(device, wgpu::TextureFormat::Rgba8Unorm),
            })
    }

    pub(super) fn name(&self) -> String {
        let info = self.device.adapter_info();
        format!("{} ({})", info.name, info.driver)
    }

    /// Copies `frame` out of `buffer`, and waits until that's done: the
    /// browser draws the next one there afterwards.
    pub(super) fn take(&self, frame: &Frame, buffer: OwnedFd) -> Result<Taken, Box<dyn Error>> {
        let most = self.device.limits().max_texture_dimension_2d;
        let (width, height) = frame.visible;
        if !(1..=frame.width).contains(&width)
            || !(1..=frame.height).contains(&height)
            || frame.width > most
            || frame.height > most
        {
            return Err(format!("A frame of an impossible size: {frame:?}").into());
        }
        let shared = self.import(frame, buffer)?;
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
        copy.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: &shared,
                selector: None,
                state: SHARED,
            }),
        );
        let view = wgpu::TextureViewDescriptor::default();
        self.blitter.copy(
            &self.device,
            &mut copy,
            &drawn.create_view(&view),
            &texture.create_view(&view),
        );
        let take = self.hand_over(&shared, true)?;
        let give = self.hand_over(&shared, false)?;
        let sent = self.queue.submit([take, copy.finish(), give]);
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(sent),
            timeout: None,
        })?;
        Ok(Taken {
            device: self.device.clone(),
            queue: self.queue.clone(),
            texture,
        })
    }

    fn import(&self, frame: &Frame, buffer: OwnedFd) -> Result<wgpu::Texture, Box<dyn Error>> {
        let format = if frame.bgra {
            wgpu::TextureFormat::Bgra8Unorm
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let size = extent(frame.width, frame.height);
        let raw = wgpu::hal::TextureDescriptor {
            label: Some("Browser's buffer"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: SHARED,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: vec![],
        };
        // SAFETY: The descriptor and its layout come from the browser's
        // process as they are; the driver refuses what it can't import. The
        // browser doesn't draw in the buffer until it's told this is done.
        #[expect(unsafe_code, reason = "importing a buffer another process drew")]
        unsafe {
            let hal = self
                .device
                .as_hal::<Vulkan>()
                .ok_or("The window isn't drawn with Vulkan")?;
            let texture = hal.texture_from_dmabuf_fd(
                buffer,
                &raw,
                frame.modifier,
                frame.stride.into(),
                frame.offset,
            )?;
            Ok(self.device.create_texture_from_hal::<Vulkan>(
                texture,
                &wgpu::TextureDescriptor {
                    label: Some("Browser's buffer"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                SHARED,
            ))
        }
    }

    /// Takes `shared` over from the other process, or gives it back.
    fn hand_over(
        &self,
        shared: &wgpu::Texture,
        take: bool,
    ) -> Result<wgpu::CommandBuffer, Box<dyn Error>> {
        let mut commands = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        // SAFETY: The image, the device and the encoder live through the
        // recording, and the barrier keeps the layout wgpu expects.
        #[expect(
            unsafe_code,
            reason = "wgpu has no barrier for another process's images"
        )]
        unsafe {
            let hal = self
                .device
                .as_hal::<Vulkan>()
                .ok_or("The window isn't drawn with Vulkan")?;
            let image = shared
                .as_hal::<Vulkan>()
                .ok_or("The buffer isn't Vulkan's")?
                .raw_handle();
            let outside = if hal
                .enabled_device_extensions()
                .contains(&ash::ext::queue_family_foreign::NAME)
            {
                vk::QUEUE_FAMILY_FOREIGN_EXT
            } else {
                vk::QUEUE_FAMILY_EXTERNAL
            };
            let ours = hal.queue_family_index();
            let read = vk::AccessFlags::MEMORY_READ;
            let nothing = vk::AccessFlags::empty();
            let (from, to) = if take {
                (outside, ours)
            } else {
                (ours, outside)
            };
            let barrier = vk::ImageMemoryBarrier::default()
                .image(image)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(1)
                        .layer_count(1),
                )
                .src_queue_family_index(from)
                .dst_queue_family_index(to)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_access_mask(if take { nothing } else { read })
                .dst_access_mask(if take { read } else { nothing });
            let all = vk::PipelineStageFlags::ALL_COMMANDS;
            let (before, after) = if take {
                (vk::PipelineStageFlags::TOP_OF_PIPE, all)
            } else {
                (all, vk::PipelineStageFlags::BOTTOM_OF_PIPE)
            };
            commands.as_hal_mut::<Vulkan, _, _>(|encoder| {
                let encoder = encoder.ok_or("The commands aren't Vulkan's")?;
                hal.raw_device().cmd_pipeline_barrier(
                    encoder.raw_handle(),
                    before,
                    after,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier],
                );
                Ok::<_, &str>(())
            })?;
        }
        Ok(commands.finish())
    }
}

impl Taken {
    pub(super) fn image(&self) -> Result<slint::Image, Box<dyn Error>> {
        Ok(slint::Image::try_from(self.texture.clone())?)
    }

    pub(super) fn size(&self) -> (u32, u32) {
        (self.texture.width(), self.texture.height())
    }

    /// The colour at a point, read back from the GPU.
    pub(super) fn pixel(&self, x: u32, y: u32) -> Result<[u8; 4], Box<dyn Error>> {
        if x >= self.texture.width() || y >= self.texture.height() {
            return Err("outside the frame".into());
        }
        let out = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut copy = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        copy.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..self.texture.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &out,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
            },
            extent(1, 1),
        );
        self.queue.submit([copy.finish()]);
        out.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let bytes = out.slice(..4).get_mapped_range()?;
        Ok([bytes[0], bytes[1], bytes[2], bytes[3]])
    }
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
