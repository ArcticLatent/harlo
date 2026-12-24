//! Continuous selection across rich answer blocks in the virtualized timeline.

// Rust guideline compliant 2026-10-09

mod layout;
mod runs;

use core::{cell::RefCell, ops::Range};
use layout::{Check, Page};
pub(super) use runs::{code, prepare};
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
};

use parley::{FontContext, FontData, LayoutContext, PositionedLayoutItem};
use skia_safe::{
    AlphaType, Canvas, Color, ColorType, Data, Font, FontMgr, ImageInfo, Paint, PaintStyle, Point,
    RRect, Typeface, canvas::GlyphPositions, surfaces,
};
use slint::{
    ComponentHandle as _, Image, Model as _, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
};

use crate::ui::{
    AppWindow, Reading, ReadingCell, ReadingImage, ReadingStyle, Shape, State, TimelineRow,
};

// The tallest image drawn, 16 MiB of RGBA, and the most the cache keeps.
// Very tall blocks use native text instead. Slint also owns images for
// currently instantiated rows.
const PIXELS: usize = 4 * 1024 * 1024;

/// The pixels kept at `scale`: more than the rows in view need, since a
/// drag asks for their layouts with every move.
fn budget(scale: f32) -> usize {
    if scale > 1. { PIXELS } else { PIXELS / 2 }
}

pub(super) const MAX_BYTES: usize = 64 * 1024;

fn text(row: &TimelineRow) -> &str {
    if row.tabular.is_empty() {
        &row.label
    } else {
        &row.tabular
    }
}

/// Draws a task's box, with a tick in it once the task is done.
fn draw_check(canvas: &Canvas, paint: &mut Paint, check: &Check, style: &ReadingStyle) {
    let edge = check.edge;
    let side = edge.width();
    let thick = (side / 10.).max(1.);
    paint.set_color(ink(if check.done { style.done } else { style.open }));
    paint.set_style(PaintStyle::Stroke);
    paint.set_stroke_width(thick);
    let inside = edge.with_inset((thick / 2., thick / 2.));
    canvas.draw_rrect(RRect::new_rect_xy(inside, side / 5., side / 5.), paint);
    if check.done {
        let at = |x: f32, y: f32| (edge.left + side * x, edge.top + side * y);
        canvas.draw_line(at(0.28, 0.53), at(0.44, 0.68), paint);
        canvas.draw_line(at(0.44, 0.68), at(0.73, 0.35), paint);
    }
    paint.set_style(PaintStyle::Fill);
}

fn ink(c: slint::Color) -> Color {
    Color::from_argb(c.alpha(), c.red(), c.green(), c.blue())
}

/// Opens a font's face for drawing.
fn load(font: &FontData) -> Option<Typeface> {
    let whole = Data::new_with_owner(font.data.clone());
    let face = FontMgr::new().new_from_data(whole, Some(font.index));
    #[cfg(target_os = "macos")]
    let face = face.or_else(|| load_alone(font));
    face
}

/// Opens a face of a collection as a font of its own.
///
/// Skia opens only a collection's first face on a Mac
/// (<https://issues.skia.org/issues/310510989>), where the system's fonts
/// for Chinese and Japanese, and many bold ones, are later faces.
#[cfg(target_os = "macos")]
fn load_alone(font: &FontData) -> Option<Typeface> {
    use write_fonts::{FontBuilder, read::FontRef};

    let face = FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let alone = FontBuilder::new().copy_missing_tables(face).build();
    FontMgr::new().new_from_data(Data::new_with_owner(alone), None)
}

struct Block {
    text: SharedString,
    shape: Shape,
    style: ReadingStyle,
    source: ModelRc<ReadingCell>,
    page: Page,
    image: ReadingImage,
    pixels: usize,
}

struct Cache {
    fonts: FontContext,
    context: LayoutContext<slint::Color>,
    faces: HashMap<(u64, u32), Typeface>,
    blocks: VecDeque<Block>,
    pixels: usize,
}

impl Cache {
    fn new() -> Self {
        Self {
            fonts: FontContext {
                collection: slint::fontique_012::shared_collection(),
                source_cache: parley::fontique::SourceCache::default(),
            },
            context: LayoutContext::default(),
            faces: HashMap::new(),
            blocks: VecDeque::new(),
            pixels: 0,
        }
    }

    /// Forgets the blocks of a session left, and keeps the fonts: loading
    /// them again takes longer than drawing a screenful.
    fn clear(&mut self) {
        self.blocks = VecDeque::new();
        self.pixels = 0;
    }

    fn get(&mut self, row: &TimelineRow, style: &ReadingStyle) -> Option<&Block> {
        if !row.answer || row.label.is_empty() || row.label.len() > MAX_BYTES {
            return None;
        }
        let block = if let Some(i) = self.blocks.iter().position(|b| {
            b.shape == row.shape
                && b.text == row.label
                && b.style == *style
                && b.source == row.reading
        }) {
            self.blocks.remove(i)?
        } else {
            let new = self.render(row, style)?;
            self.pixels += new.pixels;
            while (self.pixels > budget(style.scale) || self.blocks.len() >= 64)
                && let Some(old) = self.blocks.pop_back()
            {
                self.pixels -= old.pixels;
            }
            new
        };
        self.blocks.push_front(block);
        self.blocks.front()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "Pixel dimensions are checked before allocating the Skia surface"
    )]
    fn render(&mut self, row: &TimelineRow, style: &ReadingStyle) -> Option<Block> {
        let width = (style.width * style.scale).floor() as u32;
        if width == 0 || width > 8192 {
            return None;
        }
        let page = self.layout(row, style, width as f32)?;
        let height = page.height.ceil() as u32;
        let pixels = usize::try_from(width.checked_mul(height)?).ok()?;
        if pixels == 0 || pixels > PIXELS || height > 8192 {
            return None;
        }
        let image = self.paint(&page, width, height, style)?;
        let head = (page.frame.as_ref()).map_or_else(skia_safe::Rect::default, |f| f.head);
        let links = page.links(text(row), style.scale);
        Some(Block {
            text: row.label.clone(),
            shape: row.shape,
            style: style.clone(),
            page,
            source: row.reading.clone(),
            pixels,
            image: ReadingImage {
                pixels: image,
                height: height as f32 / style.scale,
                head_width: head.width() / style.scale,
                head_height: head.height() / style.scale,
                links: ModelRc::from(links.as_slice()),
            },
        })
    }

    fn paint(
        &mut self,
        page: &Page,
        width: u32,
        height: u32,
        style: &ReadingStyle,
    ) -> Option<Image> {
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        let info = ImageInfo::new(
            (i32::try_from(width).ok()?, i32::try_from(height).ok()?),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );
        let mut surface = surfaces::wrap_pixels(&info, buffer.make_mut_bytes(), None, None)?;
        let canvas = surface.canvas();
        canvas.clear(Color::TRANSPARENT);
        let mut paint = Paint::default();
        if let Some(frame) = &page.frame {
            paint.set_anti_alias(true);
            canvas.save();
            canvas.clip_rrect(frame.edge, None, true);
            paint.set_color(ink(style.border));
            for line in &frame.lines {
                canvas.draw_rect(line, &paint);
            }
            canvas.restore();
            paint.set_style(PaintStyle::Stroke);
            paint.set_stroke_width(frame.thickness);
            canvas.draw_rrect(frame.edge, &paint);
            paint.set_style(PaintStyle::Fill);
        }
        paint.set_anti_alias(true);
        paint.set_color(ink(style.chip));
        for chip in page.cells.iter().flat_map(|cell| cell.chips(style)) {
            canvas.draw_rrect(chip, &paint);
        }
        if let Some(caret) = page.caret {
            paint.set_color(ink(style.caret));
            canvas.draw_rect(caret, &paint);
        }
        for check in &page.checks {
            draw_check(canvas, &mut paint, check, style);
        }
        let mut ids = Vec::new();
        let mut positions = Vec::new();
        for cell in &page.cells {
            for line in cell.layout.lines() {
                for item in line.items() {
                    let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                        continue;
                    };
                    let run = glyphs.run();
                    paint.set_color(ink(glyphs.style().brush));
                    if glyphs.style().strikethrough.is_some() {
                        let metrics = run.font_metrics();
                        canvas.draw_rect(
                            skia_safe::Rect::from_xywh(
                                cell.x + glyphs.offset(),
                                cell.y + glyphs.baseline() - metrics.strikethrough_offset,
                                glyphs.advance(),
                                metrics.strikethrough_size.max(1.),
                            ),
                            &paint,
                        );
                    }
                    let data = run.font();
                    let key = (data.data.id(), data.index);
                    let face = match self.faces.entry(key) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            entry.insert(load(data)?)
                        }
                    };
                    let mut font = Font::from_typeface(face.clone(), run.font_size());
                    font.set_subpixel(true);
                    font.set_embolden(run.synthesis().embolden());
                    if let Some(angle) = run.synthesis().skew() {
                        font.set_skew_x(-angle.to_radians().tan());
                    }
                    ids.clear();
                    positions.clear();
                    for glyph in glyphs.positioned_glyphs() {
                        ids.push(u16::try_from(glyph.id).ok()?);
                        positions.push(Point::new(glyph.x, glyph.y));
                    }
                    canvas.draw_glyphs_at(
                        &ids,
                        GlyphPositions::Points(&positions),
                        (cell.x, cell.y),
                        &font,
                        &paint,
                    );
                }
            }
        }
        drop(surface);
        Some(Image::from_rgba8_premultiplied(buffer))
    }
}

type Rows = ModelRc<TimelineRow>;

// Row indices are a fast path, not identities: prepending history or
// expanding a tool can move either end independently.
#[derive(Clone, PartialEq, Eq)]
struct Position {
    index: usize,
    key: SharedString,
    block: i32,
    byte: usize,
}

impl Position {
    fn new(index: usize, row: &TimelineRow, byte: usize) -> Self {
        Self {
            index,
            key: row.key.clone(),
            block: row.file,
            byte,
        }
    }

    fn locate(&mut self, rows: &Rows) -> bool {
        let matches =
            |row: &TimelineRow| row.answer && row.key == self.key && row.file == self.block;
        if !rows.row_data(self.index).as_ref().is_some_and(matches) {
            let Some(index) = rows.iter().position(|row| matches(&row)) else {
                return false;
            };
            self.index = index;
        }
        true
    }
}

struct Drag {
    anchor: Position,
    focus: Position,
}

impl Drag {
    fn ordered(&self) -> (&Position, &Position) {
        let (a, b) = (&self.anchor, &self.focus);
        if (a.index, a.byte) <= (b.index, b.byte) {
            (a, b)
        } else {
            (b, a)
        }
    }

    fn range(&self, index: usize, row: &TimelineRow) -> Option<Range<usize>> {
        let (first, last) = self.ordered();
        if !row.answer || !(first.index..=last.index).contains(&index) {
            return None;
        }
        let start = if index == first.index { first.byte } else { 0 };
        let end = if index == last.index {
            last.byte
        } else {
            text(row).len()
        };
        text(row).get(start..end)?;
        Some(start..end)
    }

    // Only answers participate. Intermediate prompts, tools and notices
    // keep their native controls and are never copied as assistant text.
    fn visit(&self, rows: &Rows, mut piece: impl FnMut(&str) -> Option<()>) -> Option<()> {
        let (first, last) = self.ordered();
        let mut seen = false;
        for index in first.index..=last.index {
            let row = rows.row_data(index)?;
            if !row.answer || text(&row).is_empty() {
                continue;
            }
            let bytes = self.range(index, &row)?;
            // An end on a block's edge takes nothing of it, its break neither.
            if bytes.is_empty() {
                continue;
            }
            if seen {
                piece("\n\n")?;
            }
            piece(&text(&row)[bytes])?;
            seen = true;
        }
        Some(())
    }

    fn text(&self, rows: &Rows) -> Option<SharedString> {
        let mut text = SharedString::new();
        self.visit(rows, |piece| {
            text.push_str(piece);
            Some(())
        })?;
        Some(text)
    }

    fn valid(&mut self, rows: &Rows, mut selected: &str) -> bool {
        if !self.anchor.locate(rows) || !self.focus.locate(rows) {
            return false;
        }
        self.visit(rows, |piece| {
            selected = selected.strip_prefix(piece)?;
            Some(())
        })
        .is_some()
            && selected.is_empty()
    }
}

fn at(rows: &Rows, index: i32) -> Option<(usize, TimelineRow)> {
    let index = usize::try_from(index).ok()?;
    Some((index, rows.row_data(index)?))
}

#[derive(Default)]
struct Reader {
    session: SharedString,
    cache: Option<Cache>,
    drag: Option<Drag>,
    /// Where the pointer last pressed, kept once the selection is cleared.
    pressed: Option<Position>,
}

impl Reader {
    fn cache(&mut self) -> &mut Cache {
        self.cache.get_or_insert_with(Cache::new)
    }

    /// Starts a selection at a press, or with `extend` moves its end there.
    fn point(
        &mut self,
        window: &AppWindow,
        index: i32,
        style: &ReadingStyle,
        x: f32,
        y: f32,
        extend: bool,
    ) {
        let state = window.global::<State>();
        let rows = state.get_timeline();
        let Some((index, row)) = at(&rows, index) else {
            return;
        };
        let Some(byte) = self.hit(&row, style, x, y) else {
            return;
        };
        let at = Position::new(index, &row, byte);
        if extend && self.drag.is_some() {
            self.extend(window, at);
            return;
        }
        self.session = state.get_session_id();
        self.pressed = Some(at.clone());
        self.drag = Some(Drag {
            anchor: at.clone(),
            focus: at,
        });
        self.publish(window);
    }

    fn hit(&mut self, row: &TimelineRow, style: &ReadingStyle, x: f32, y: f32) -> Option<usize> {
        let block = self.cache().get(row, style)?;
        block.page.hit(x * style.scale, y * style.scale)
    }

    fn extend(&mut self, window: &AppWindow, at: Position) {
        if let Some(drag) = &mut self.drag
            && drag.focus != at
        {
            drag.focus = at;
            self.publish(window);
        }
    }

    /// Moves the selection's end to the row a drag is over.
    ///
    /// An answer block `drawn` natively, which can't tell its characters
    /// apart, is taken whole. Over any other row the selection goes as far as
    /// the answer before it, seen from where it starts.
    fn reach(
        &mut self,
        window: &AppWindow,
        index: i32,
        style: &ReadingStyle,
        (x, y): (f32, f32),
        drawn: bool,
    ) {
        let rows = window.global::<State>().get_timeline();
        let Some(anchor) = self.drag.as_ref().map(|drag| drag.anchor.index) else {
            return;
        };
        let Some((index, row)) = at(&rows, index) else {
            return;
        };
        if drawn {
            if let Some(byte) = self.hit(&row, style, x, y) {
                self.extend(window, Position::new(index, &row, byte));
            }
            return;
        }
        let whole = |index: usize| {
            let row = rows.row_data(index)?;
            (row.answer && !text(&row).is_empty()).then(|| {
                let byte = if index < anchor { 0 } else { text(&row).len() };
                Position::new(index, &row, byte)
            })
        };
        let end = if index < anchor {
            (index..anchor).find_map(whole)
        } else {
            (anchor + 1..=index).rev().find_map(whole)
        };
        // Nothing but other rows between: to the edge of the block it
        // started in.
        let end = end.or_else(|| {
            let row = rows.row_data(anchor)?;
            let byte = if index < anchor { 0 } else { text(&row).len() };
            Some(Position::new(anchor, &row, byte))
        });
        if let Some(end) = end {
            self.extend(window, end);
        }
    }

    /// Selects the whole answer last pressed.
    fn all(&mut self, window: &AppWindow) {
        let state = window.global::<State>();
        let rows = state.get_timeline();
        let Some(pressed) = self
            .pressed
            .as_mut()
            .filter(|_| self.session == state.get_session_id())
        else {
            return;
        };
        if !pressed.locate(&rows) {
            return;
        }
        let index = pressed.index;
        let Some(row) = rows.row_data(index) else {
            return;
        };
        let Some(base) = usize::try_from(row.file)
            .ok()
            .and_then(|n| index.checked_sub(n))
        else {
            return;
        };
        if !row.answer {
            return;
        }
        let Some(first) = rows.row_data(base) else {
            return;
        };
        let anchor = Position::new(base, &first, 0);
        let mut focus = Position::new(index, &row, text(&row).len());
        for i in index + 1..rows.row_count() {
            let Some(next) = rows.row_data(i) else {
                break;
            };
            if !next.answer || next.key != row.key {
                break;
            }
            focus = Position::new(i, &next, text(&next).len());
        }
        self.drag = Some(Drag { anchor, focus });
        self.publish(window);
    }

    fn publish(&self, window: &AppWindow) {
        let api = window.global::<Reading>();
        let text = self
            .drag
            .as_ref()
            .and_then(|drag| drag.text(&window.global::<State>().get_timeline()));
        api.set_selected(text.unwrap_or_default());
        if self.drag.is_none() {
            api.set_dragging(false);
        }
        api.set_revision(api.get_revision().wrapping_add(1));
    }
}

#[expect(clippy::too_many_lines, reason = "one short registration per callback")]
pub(super) fn connect(window: &AppWindow) {
    let api = window.global::<Reading>();
    // `HARLO_PARLEY=0` draws the answers with the native controls instead.
    api.set_enabled(std::env::var_os("HARLO_PARLEY").is_none_or(|flag| flag != "0"));
    let reader = Rc::new(RefCell::new(Reader::default()));
    let r = Rc::clone(&reader);
    api.on_draw(move |row, style| {
        r.borrow_mut()
            .cache()
            .get(&row, &style)
            .map(|b| b.image.clone())
            .unwrap_or_default()
    });
    let r = Rc::clone(&reader);
    api.on_covered(move |index, row, _| {
        r.borrow()
            .drag
            .as_ref()
            .and_then(|d| d.range(usize::try_from(index).ok()?, &row))
            .is_some_and(|bytes| !bytes.is_empty())
    });
    let r = Rc::clone(&reader);
    api.on_marks(move |index, row, style, _| {
        let mut reader = r.borrow_mut();
        let Some(bytes) = reader
            .drag
            .as_ref()
            .and_then(|d| d.range(usize::try_from(index).ok()?, &row))
            .filter(|bytes| !bytes.is_empty())
        else {
            return ModelRc::default();
        };
        reader
            .cache()
            .get(&row, &style)
            .map_or_else(ModelRc::default, |block| {
                block.page.marks(bytes, style.scale)
            })
    });
    let r = Rc::clone(&reader);
    api.on_link(move |row, style, x, y| {
        r.borrow_mut()
            .cache()
            .get(&row, &style)
            .and_then(|block| block.page.link(x * style.scale, y * style.scale))
            .unwrap_or_default()
    });
    api.on_copy_code(|text| crate::clipboard::copy(text.to_string()));
    let weak = window.as_weak();
    let r = Rc::clone(&reader);
    api.on_point(move |index, style, x, y, extend| {
        if let Some(window) = weak.upgrade() {
            r.borrow_mut().point(&window, index, &style, x, y, extend);
        }
    });
    let weak = window.as_weak();
    let r = Rc::clone(&reader);
    api.on_reach(move |index, style, x, y, drawn| {
        if let Some(window) = weak.upgrade() {
            r.borrow_mut().reach(&window, index, &style, (x, y), drawn);
        }
    });
    let weak = window.as_weak();
    let r = Rc::clone(&reader);
    api.on_all(move || {
        if let Some(window) = weak.upgrade() {
            r.borrow_mut().all(&window);
        }
    });
    let weak = window.as_weak();
    api.on_copy(move || {
        if let Some(window) = weak.upgrade() {
            let text = window.global::<Reading>().get_selected();
            if !text.is_empty() {
                crate::clipboard::copy(text.to_string());
            }
        }
    });
    let weak = window.as_weak();
    let r = Rc::clone(&reader);
    api.on_clear(move || {
        if let Some(window) = weak.upgrade() {
            let mut reader = r.borrow_mut();
            reader.drag = None;
            reader.publish(&window);
        }
    });
    let weak = window.as_weak();
    api.on_validate(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let mut reader = reader.borrow_mut();
        let state = window.global::<State>();
        let session = state.get_session_id();
        if reader.session != session {
            reader.session = session;
            if let Some(cache) = &mut reader.cache {
                cache.clear();
            }
        } else if let Some(drag) = reader.drag.as_mut() {
            let before = (drag.anchor.index, drag.focus.index);
            if drag.valid(
                &state.get_timeline(),
                &window.global::<Reading>().get_selected(),
            ) {
                if before != (drag.anchor.index, drag.focus.index) {
                    let api = window.global::<Reading>();
                    api.set_revision(api.get_revision().wrapping_add(1));
                }
                return;
            }
        }
        if reader.drag.take().is_some() {
            reader.publish(&window);
        }
    });
}
