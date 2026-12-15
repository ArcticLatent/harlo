//! Draw Parley glyphs into a texture on Slint's WGPU device.

// Rust guideline compliant 2026-10-09

use core::num::NonZeroUsize;
use parley::{Layout, PositionedLayoutItem};
use vello::{
    AaConfig, AaSupport, Glyph, RenderParams, Renderer, RendererOptions, Scene,
    peniko::{Color, Fill},
    wgpu,
};

pub(super) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    scene: Scene,
    pub draws: usize,
    pub pixels: u64,
}

impl Gpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self, vello::Error> {
        let renderer = Renderer::new(
            device,
            RendererOptions {
                antialiasing_support: AaSupport::area_only(),
                num_init_threads: NonZeroUsize::new(2),
                ..RendererOptions::default()
            },
        )?;
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            renderer,
            scene: Scene::new(),
            draws: 0,
            pixels: 0,
        })
    }

    pub fn begin(&mut self) {
        self.scene.reset();
    }

    pub fn add(&mut self, layout: &Layout<()>, x: f32, y: f32, code: bool) {
        let color = if code {
            Color::from_rgb8(159, 224, 201)
        } else {
            Color::from_rgb8(225, 231, 241)
        };
        let mut coords = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                    continue;
                };
                let run = glyphs.run();
                coords.clear();
                coords.extend(run.normalized_coords().iter().map(|c| c.to_bits()));
                self.scene
                    .draw_glyphs(run.font())
                    .font_size(run.font_size())
                    .normalized_coords(&coords)
                    .brush(color)
                    .draw(
                        Fill::NonZero,
                        glyphs.positioned_glyphs().map(|g| Glyph {
                            id: g.id,
                            x: x + g.x,
                            y: y + g.y,
                        }),
                    );
            }
        }
    }

    pub fn finish(&mut self, width: u32, height: u32) -> Result<slint::Image, &'static str> {
        if width.max(height) > self.device.limits().max_texture_dimension_2d
            || width.min(height) == 0
        {
            return Err("Answer exceeds the GPU texture size limit");
        }
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Parley glyph layer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        self.renderer
            .render_to_texture(
                &self.device,
                &self.queue,
                &self.scene,
                &target.create_view(&wgpu::TextureViewDescriptor::default()),
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width,
                    height,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|_| "Vello could not render this answer")?;
        self.draws += 1;
        self.pixels += u64::from(width) * u64::from(height);
        slint::Image::try_from(target).map_err(|_| "Slint could not import the glyph layer")
    }
}
