//! Cached Parley layouts with a document-wide selection.

// Rust guideline compliant 2026-10-09

use crate::{
    Highlight, Tile,
    document::{Block, Document, Kind},
};
use core::ops::Range;
use parley::{
    Affinity, Alignment, AlignmentOptions, Cursor, FontContext, FontWeight, GenericFamily, Layout,
    LayoutContext, LineHeight, OverflowWrap, PositionedLayoutItem, Selection,
    StyleProperty as Style,
};
use skia_safe::{
    AlphaType, Color, ColorType, Data, Font, FontMgr, ImageInfo, Paint, Point, Typeface,
    canvas::GlyphPositions, surfaces,
};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;

struct Cell {
    bytes: Range<usize>,
    layout: Layout<()>,
    tile: Tile,
}

#[derive(Default)]
pub(super) struct Painter {
    pub gpu: Option<crate::gpu::Gpu>,
    pub batch_live: bool,
    fonts: FontContext,
    context: LayoutContext<()>,
    faces: HashMap<(u64, u32), Typeface>,
}

impl Painter {
    fn shape(
        &mut self,
        text: &str,
        block: &Block,
        bytes: &Range<usize>,
        width: f32,
        scale: f32,
    ) -> Layout<()> {
        let mut builder = self
            .context
            .ranged_builder(&mut self.fonts, text, scale, true);
        let size = match block.kind {
            Kind::Heading => 24.,
            Kind::Code | Kind::Header | Kind::Row => 15.,
            _ => 17.,
        };
        let family = if block.kind == Kind::Code {
            GenericFamily::Monospace
        } else {
            GenericFamily::SansSerif
        };
        builder.push_default(Style::FontFamily(family.into()));
        builder.push_default(Style::FontSize(size));
        builder.push_default(Style::LineHeight(LineHeight::FontSizeRelative(1.5)));
        builder.push_default(Style::OverflowWrap(OverflowWrap::Anywhere));
        if matches!(block.kind, Kind::Heading | Kind::Header) {
            builder.push_default(Style::FontWeight(FontWeight::BOLD));
        }
        for span in &block.strong {
            if bytes.start <= span.start && span.end <= bytes.end {
                builder.push(
                    Style::FontWeight(FontWeight::BOLD),
                    span.start - bytes.start..span.end - bytes.start,
                );
            }
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(Some(width));
        layout.align(Alignment::Start, AlignmentOptions::default());
        layout
    }

    // Only changed cells get new images. Moving the selection never rasterizes text.
    fn paint(
        &mut self,
        layout: &Layout<()>,
        width: u32,
        height: u32,
        code: bool,
    ) -> Result<Image, &'static str> {
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        let info = ImageInfo::new(
            (
                i32::try_from(width).map_err(|_| "Invalid width")?,
                i32::try_from(height).map_err(|_| "Invalid height")?,
            ),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );
        let mut surface = surfaces::wrap_pixels(&info, buffer.make_mut_bytes(), None, None)
            .ok_or("Cannot create text surface")?;
        let canvas = surface.canvas();
        canvas.clear(Color::TRANSPARENT);
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(if code {
            Color::from_rgb(159, 224, 201)
        } else {
            Color::from_rgb(225, 231, 241)
        });
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                    continue;
                };
                let run = glyphs.run();
                let data = run.font();
                let key = (data.data.id(), data.index);
                let face = match self.faces.entry(key) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let face = FontMgr::new()
                            .new_from_data(
                                Data::new_with_owner(data.data.clone()),
                                Some(data.index),
                            )
                            .ok_or("Cannot load font")?;
                        entry.insert(face)
                    }
                };
                let mut font = Font::from_typeface(face.clone(), run.font_size());
                font.set_subpixel(true);
                font.set_embolden(run.synthesis().embolden());
                let mut ids = Vec::new();
                let mut positions = Vec::new();
                for glyph in glyphs.positioned_glyphs() {
                    ids.push(u16::try_from(glyph.id).map_err(|_| "Unsupported glyph index")?);
                    positions.push(Point::new(glyph.x, glyph.y));
                }
                canvas.draw_glyphs_at(
                    &ids,
                    GlyphPositions::Points(&positions),
                    (0., 0.),
                    &font,
                    &paint,
                );
            }
        }
        drop(surface);
        Ok(Image::from_rgba8_premultiplied(buffer))
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The fixture and window bound the physical texture dimensions"
)]
fn glyph_layer(
    gpu: &mut crate::gpu::Gpu,
    cells: &[Cell],
    width: f32,
    height: f32,
    scale: f32,
) -> Result<Image, &'static str> {
    gpu.begin();
    for cell in cells {
        let t = &cell.tile;
        gpu.add(
            &cell.layout,
            (t.left + t.pad) * scale,
            (t.top + t.pad) * scale,
            t.code,
        );
    }
    gpu.finish(
        (width * scale).ceil() as u32,
        (height * scale).ceil() as u32,
    )
}

// Pack just the changed cells vertically. Slint clips each tile to its strip;
// unchanged tiles keep their previous texture even when the answer grows.
#[expect(
    clippy::cast_precision_loss,
    reason = "Offsets are bounded by GPU texture limits"
)]
fn paint_strips(
    gpu: &mut crate::gpu::Gpu,
    cells: &mut [Cell],
    dirty: &[(usize, u32, u32)],
) -> Result<(), &'static str> {
    if dirty.is_empty() {
        return Ok(());
    }
    let mut width = 0;
    let mut height: u32 = 0;
    gpu.begin();
    for &(index, w, h) in dirty {
        let cell = &mut cells[index];
        let tile = &mut cell.tile;
        tile.clip_y = i32::try_from(height).map_err(|_| "Invalid texture offset")?;
        tile.clip_width = i32::try_from(w).map_err(|_| "Invalid strip width")?;
        tile.clip_height = i32::try_from(h).map_err(|_| "Invalid strip height")?;
        gpu.add(&cell.layout, 0., height as f32, tile.code);
        width = width.max(w);
        height = height.checked_add(h).ok_or("Invalid texture height")?;
    }
    let image = gpu.finish(width, height)?;
    for &(index, _, _) in dirty {
        cells[index].tile.image = image.clone();
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Plan {
    Measure,
    Cells,
    Layer,
}

#[derive(Default)]
pub(super) struct Page {
    pub tiles: Vec<Tile>,
    doc: Document,
    cells: Vec<Cell>,
    width: f32,
    scale: f32,
    pub height: f32,
}

impl Page {
    pub fn release_images(&mut self) {
        self.tiles.clear();
        self.cells.clear();
    }

    pub fn measure(
        &mut self,
        painter: &mut Painter,
        source: &str,
        width: f32,
        scale: f32,
    ) -> Result<(), &'static str> {
        self.layout(painter, source, width, scale, Plan::Measure)?;
        self.release_images();
        Ok(())
    }

    pub fn update(
        &mut self,
        painter: &mut Painter,
        source: &str,
        width: f32,
        scale: f32,
    ) -> Result<(), &'static str> {
        // Static replies never change: one submission is cheaper than one per cell.
        let plan = if painter.gpu.is_some() {
            Plan::Layer
        } else {
            Plan::Cells
        };
        self.layout(painter, source, width, scale, plan)
    }

    pub fn live(
        &mut self,
        painter: &mut Painter,
        source: &str,
        width: f32,
        scale: f32,
    ) -> Result<(), &'static str> {
        if painter.batch_live {
            self.update(painter, source, width, scale)
        } else {
            self.layout(painter, source, width, scale, Plan::Cells)
        }
    }

    // Appending text to the last table cell need not invalidate its siblings.
    fn same_style(&self, row: usize, block: &Block) -> bool {
        self.doc.blocks.get(row).is_some_and(|old| {
            old.kind == block.kind
                && old.cells.len() == block.cells.len()
                && old.strong == block.strong
        })
    }

    // Positions in the layout are physical pixels; Slint uses logical pixels.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "Pixel sizes and column counts are bounded by the sample and the window"
    )]
    fn layout(
        &mut self,
        painter: &mut Painter,
        source: &str,
        width: f32,
        scale: f32,
        plan: Plan,
    ) -> Result<(), &'static str> {
        let doc = Document::parse(source);
        let mut top = 0.;
        let mut index = 0;
        let mut dirty = Vec::new();
        let same_size = (self.width, self.scale) == (width, scale);
        for (row, block) in doc.blocks.iter().enumerate() {
            let table = matches!(block.kind, Kind::Header | Kind::Row);
            let code = block.kind == Kind::Code;
            let pad = match block.kind {
                Kind::Header | Kind::Row => 9.,
                Kind::Code => 14.,
                _ => 0.,
            };
            if block.cells.is_empty() {
                continue;
            }
            let column = width / block.cells.len() as f32;
            let pixels = ((column - 2. * pad) * scale).floor().max(1.) as u32;
            let mut row_height = 0_f32;
            let reuse = same_size && self.same_style(row, block);
            for (col, bytes) in block.cells.iter().enumerate() {
                let text = &doc.text[bytes.clone()];
                if !reuse
                    || self.doc.text.get(bytes.clone()) != Some(text)
                    || self
                        .cells
                        .get(index)
                        .is_none_or(|cell| cell.bytes != *bytes)
                {
                    let layout = painter.shape(text, block, bytes, pixels as f32, scale);
                    let height = layout.height().ceil().max(1.) as u32;
                    let image = match plan {
                        Plan::Cells if painter.gpu.is_none() => {
                            painter.paint(&layout, pixels, height, code)?
                        }
                        Plan::Cells => {
                            dirty.push((index, pixels, height));
                            Image::default()
                        }
                        Plan::Layer | Plan::Measure => Image::default(),
                    };
                    let cell = Cell {
                        bytes: bytes.clone(),
                        layout,
                        tile: Tile {
                            image,
                            ..Tile::default()
                        },
                    };
                    if index == self.cells.len() {
                        self.cells.push(cell);
                    } else {
                        self.cells[index] = cell;
                    }
                }
                let cell = &mut self.cells[index];
                let tile = &mut cell.tile;
                tile.left = col as f32 * column;
                tile.top = top;
                tile.pad = pad;
                tile.width = column;
                tile.table = table;
                tile.header = block.kind == Kind::Header;
                tile.code = code;
                tile.height = cell.layout.height().ceil() / scale;
                row_height = row_height.max(tile.height + 2. * pad);
                index += 1;
            }
            for cell in &mut self.cells[index - block.cells.len()..index] {
                cell.tile.row_height = row_height;
            }
            top += row_height
                + match block.kind {
                    Kind::Header => 0.,
                    Kind::Row if doc.blocks.get(row + 1).is_some_and(|b| b.kind == Kind::Row) => 0.,
                    Kind::Item => 6.,
                    _ => 16.,
                };
        }
        self.cells.truncate(index);
        self.collect_tiles(painter, plan, width, top, scale, &dirty)?;
        self.doc = doc;
        self.width = width;
        self.scale = scale;
        self.height = top;
        Ok(())
    }

    fn collect_tiles(
        &mut self,
        painter: &mut Painter,
        plan: Plan,
        width: f32,
        height: f32,
        scale: f32,
        dirty: &[(usize, u32, u32)],
    ) -> Result<(), &'static str> {
        self.tiles.clear();
        if plan == Plan::Measure {
            return Ok(());
        }
        if let Some(gpu) = &mut painter.gpu {
            paint_strips(gpu, &mut self.cells, dirty)?;
        }
        self.tiles.extend(self.cells.iter().map(|c| c.tile.clone()));
        if let Some(gpu) = painter
            .gpu
            .as_mut()
            .filter(|_| plan == Plan::Layer && height > 0.)
        {
            // Draw the transparent glyph layer above the cell backgrounds.
            self.tiles.push(Tile {
                image: glyph_layer(gpu, &self.cells, width, height, scale)?,
                width,
                height,
                row_height: height,
                ..Tile::default()
            });
        }
        Ok(())
    }

    pub fn text(&self) -> &str {
        &self.doc.text
    }

    pub fn hit(&self, x: f32, y: f32) -> usize {
        if y < 0. {
            return 0;
        }
        for cell in &self.cells {
            let t = &cell.tile;
            if y >= t.top + t.row_height
                || (x >= t.left + t.width && t.left + t.width < self.width - 0.1)
            {
                continue;
            }
            if y < t.top {
                return cell.bytes.start;
            }
            let px = (x - t.left - t.pad) * self.scale;
            let py =
                ((y - t.top - t.pad) * self.scale).clamp(0., (cell.layout.height() - 0.1).max(0.));
            return cell.bytes.start + Cursor::from_point(&cell.layout, px, py).index();
        }
        self.doc.text.len()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "Parley rectangles use f64; Slint logical coordinates use f32"
    )]
    pub fn highlights(&self, range: Range<usize>) -> Vec<Highlight> {
        let mut highlights = Vec::new();
        for cell in &self.cells {
            let bytes = &cell.bytes;
            let start = range.start.max(bytes.start);
            let end = range.end.min(bytes.end);
            if start >= end {
                continue;
            }
            let layout = &cell.layout;
            let first = Cursor::from_byte_index(layout, start - bytes.start, Affinity::Downstream);
            let last = Cursor::from_byte_index(layout, end - bytes.start, Affinity::Upstream);
            let t = &cell.tile;
            Selection::new(first, last).geometry_with(layout, |r, _| {
                highlights.push(Highlight {
                    left: t.left + t.pad + r.x0 as f32 / self.scale,
                    top: t.top + t.pad + r.y0 as f32 / self.scale,
                    width: (r.x1 - r.x0) as f32 / self.scale,
                    height: (r.y1 - r.y0) as f32 / self.scale,
                });
            });
        }
        highlights
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_cells_reuse_images_until_text_style_or_size_changes() {
        let mut page = Page::default();
        let mut painter = Painter::default();
        let first = "## Title\n\n| A | B |\n|---|---|\n| left | right |";
        page.live(&mut painter, first, 620., 1.).unwrap();
        let before = page.tiles.clone();
        let next = first.replace("right", "right side");
        page.live(&mut painter, &next, 620., 1.).unwrap();
        assert_eq!(page.tiles.len(), 5);
        for (old, new) in before[..4].iter().zip(&page.tiles) {
            assert_eq!(old.image, new.image);
        }
        assert_ne!(page.tiles[4].image, before[4].image);
        let styled = next.replace("left", "**left**");
        page.live(&mut painter, &styled, 620., 1.).unwrap();
        assert_ne!(page.tiles[3].image, before[3].image);
        page.live(&mut painter, &styled, 620., 2.).unwrap();
        assert_eq!(
            page.tiles[0].image.size().width,
            2 * before[0].image.size().width
        );
    }

    #[test]
    fn incremental_frames_match_fresh_layouts_through_tables_and_code() {
        let fixture = crate::history::Fixture::Varied;
        let mut shown = 0;
        let mut live = Page::default();
        let mut painter = Painter::default();
        while shown < fixture.answer().len() {
            shown = fixture.next(shown);
            let prefix = &fixture.answer()[..shown];
            let mut fresh = Page::default();
            live.live(&mut painter, prefix, 620., 1.).unwrap();
            fresh.update(&mut painter, prefix, 620., 1.).unwrap();
            assert_eq!(live.tiles.len(), fresh.tiles.len());
            for (current, expected) in live.tiles.iter().zip(&fresh.tiles) {
                assert!((current.top - expected.top).abs() < 0.1);
                let image = current.image.to_rgba8_premultiplied().unwrap();
                let reference = expected.image.to_rgba8_premultiplied().unwrap();
                assert!(
                    image.as_bytes() == reference.as_bytes(),
                    "stale cell at byte {shown}"
                );
            }
        }
    }

    #[test]
    fn reverse_table_selection_survives_reflow_and_dpi_changes() {
        let mut page = Page::default();
        let mut painter = Painter::default();
        page.update(&mut painter, crate::ANSWER, 740., 1.).unwrap();
        let tiles = &page.tiles;
        let first = tiles.iter().find(|t| t.header).unwrap();
        let last = tiles.iter().rev().find(|t| t.table).unwrap();
        let end = page.hit(last.left + last.width - 1., last.top + last.pad + 4.);
        let start = page.hit(first.left + 1., first.top + first.pad + 4.);
        let table = "Event\tAction\tResult\nCache hit\tRead the entry\tNo extra work\nCache miss\tRebuild once\tSave the result";
        assert_eq!(&page.text()[start..end], table);
        page.update(&mut painter, crate::ANSWER, 500., 2.).unwrap();
        assert_eq!(&page.text()[start..end], table);
        assert!(page.highlights(start..end).len() >= 9);
    }

    #[test]
    fn drag_never_slices_through_a_unicode_character() {
        let mut page = Page::default();
        page.update(&mut Painter::default(), "naïve ✨ 你好 مرحبا", 510., 1.)
            .unwrap();
        for x in 0..510_u16 {
            assert!(page.text().is_char_boundary(page.hit(f32::from(x), 10.)));
        }
    }
}
