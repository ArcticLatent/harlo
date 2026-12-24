//! Shared physical geometry for painting, hit testing and selection.

// Rust guideline compliant 2026-10-09

use core::ops::Range;

use parley::{
    Affinity, Alignment, AlignmentOptions, BoundingBox, Cluster, Cursor, FontStyle, FontWeight,
    Layout, LineHeight, OverflowWrap, Selection, StyleProperty as Style,
};
use skia_safe::{RRect, Rect};
use slint::{Color, Model as _, ModelRc, SharedString};

use super::{Cache, text};
use crate::markdown;
use crate::ui::{
    ReadingCell, ReadingFace as Face, ReadingLink, ReadingMark, ReadingSpan, ReadingStyle, Shape,
    TimelineRow,
};

/// Space between a list's items, and between its markers and their words.
const ITEM_GAP: f32 = 8.;

/// The size of code inside a sentence, as a share of the words around it.
const CODE_SHARE: f32 = 0.875;

/// The room inside each end of the frame around such code, as a share of its
/// size, and the frame's height and corners likewise.
const CHIP_PAD: f32 = 0.3;
const CHIP_HEIGHT: f32 = 1.45;
const CHIP_RADIUS: f32 = 0.3;

pub(super) struct Cell {
    bytes: Range<usize>,
    pub layout: Layout<Color>,
    pub x: f32,
    pub y: f32,
    right: f32,
    bottom: f32,
    /// Code inside the words, and links with their addresses.
    codes: Vec<Range<usize>>,
    links: Vec<(Range<usize>, SharedString)>,
}

/// A table's rounded edge, its heading row and the lines between its cells.
pub(super) struct Frame {
    pub edge: RRect,
    pub thickness: f32,
    pub head: Rect,
    pub lines: Vec<Rect>,
}

/// The side of a task's box, as a share of the words beside it.
const BOX_SHARE: f32 = 1.;

/// A task's box, and whether it's ticked.
pub(super) struct Check {
    pub edge: Rect,
    pub done: bool,
}

pub(super) struct Page {
    pub cells: Vec<Cell>,
    pub checks: Vec<Check>,
    pub height: f32,
    pub frame: Option<Frame>,
    pub caret: Option<Rect>,
}

/// The bytes a span covers in a text `len` bytes long, if any.
fn covered(span: &ReadingSpan, len: usize) -> Option<Range<usize>> {
    let start = usize::try_from(span.start).unwrap_or_default();
    let end = usize::try_from(span.end).unwrap_or_default().min(len);
    (start < end).then_some(start..end)
}

impl Cache {
    fn shape(
        &mut self,
        cell: &ReadingCell,
        style: &ReadingStyle,
        shape: Shape,
        bold: bool,
    ) -> Layout<Color> {
        let code = shape == Shape::Code;
        let mut builder =
            self.context
                .ranged_builder(&mut self.fonts, &cell.text, style.scale, true);
        let family = if code { &style.mono } else { &style.family };
        builder.push_default(Style::FontFamily(family.as_str().into()));
        builder.push_default(Style::FontSize(if code {
            style.code_size
        } else {
            style.size
        }));
        builder.push_default(Style::Brush(cell.tone));
        builder.push_default(Style::LineHeight(LineHeight::FontSizeRelative(if code {
            1.5
        } else {
            1.6
        })));
        builder.push_default(Style::OverflowWrap(OverflowWrap::Anywhere));
        if bold {
            builder.push_default(Style::FontWeight(FontWeight::BOLD));
        }
        for span in cell.spans.iter() {
            let Some(range) = covered(&span, cell.text.len()) else {
                continue;
            };
            match span.face {
                Face::Emphasis => builder.push(Style::FontStyle(FontStyle::Italic), range),
                Face::Strike => builder.push(Style::Strikethrough(true), range),
                Face::Strong => {
                    builder.push(Style::FontWeight(FontWeight::BOLD), range.clone());
                    builder.push(Style::Brush(span.ink), range);
                }
                Face::Code => {
                    let size = style.size * CODE_SHARE;
                    builder.push(Style::FontFamily(style.mono.as_str().into()), range.clone());
                    builder.push(Style::FontSize(size), range.clone());
                    // Keep the line as tall as its other words make it.
                    builder.push(
                        Style::LineHeight(LineHeight::FontSizeRelative(1.)),
                        range.clone(),
                    );
                    // The frame's room, as space after the letter before the
                    // code and after its last one: nothing a line breaks at.
                    let pad = Style::LetterSpacing(size * CHIP_PAD);
                    let words = cell.text.as_str();
                    for end in [range.start, range.end] {
                        if let Some(letter) = words[..end].chars().next_back() {
                            builder.push(pad.clone(), end - letter.len_utf8()..end);
                        }
                    }
                }
                Face::Link | Face::Syntax => builder.push(Style::Brush(span.ink), range),
            }
        }
        builder.build(&cell.text)
    }

    pub(super) fn layout(
        &mut self,
        row: &TimelineRow,
        style: &ReadingStyle,
        width: f32,
    ) -> Option<Page> {
        let table = row.shape == Shape::Table;
        let columns = match row.shape {
            Shape::Table => row.table.row_data(0)?.cells.row_count(),
            // An item's marker, and its words.
            Shape::List => 2,
            _ => 1,
        };
        // Bound layout work for pathological grids before allocating per-cell layouts.
        if columns == 0
            || row.reading.row_count() > 1024
            || !row.reading.row_count().is_multiple_of(columns)
        {
            return None;
        }
        let mut cells = Vec::with_capacity(row.reading.row_count());
        let mut widths = vec![0_f32; columns];
        let mut start = 0;
        let content = text(row);
        for (i, part) in row.reading.iter().enumerate() {
            let end = start + part.text.len();
            if content.get(start..end)? != part.text.as_str() {
                return None;
            }
            let mut layout = self.shape(
                &part,
                style,
                row.shape,
                row.shape == Shape::Heading || (table && i < columns),
            );
            if columns > 1 {
                layout.break_all_lines(None);
                widths[i % columns] = widths[i % columns].max(layout.width().ceil());
            }
            let spans = |face| part.spans.iter().filter(move |span| span.face == face);
            let mut links: Vec<_> = spans(Face::Link)
                .filter_map(|span| Some((covered(&span, part.text.len())?, span.link)))
                .collect();
            // In reading order, which is Tab's: the spans come outermost first.
            links.sort_by_key(|(bytes, _)| bytes.start);
            cells.push(Cell {
                bytes: start..end,
                layout,
                x: 0.,
                y: 0.,
                right: width,
                bottom: 0.,
                codes: spans(Face::Code)
                    .filter_map(|span| covered(&span, part.text.len()))
                    .collect(),
                links,
            });
            start = end + 1; // one space, newline or tab between cells
        }
        if cells.last()?.bytes.end != content.len() {
            return None;
        }
        let mut page = Page {
            cells,
            checks: Vec::new(),
            frame: None,
            caret: None,
            height: 0.,
        };
        match row.shape {
            Shape::Table => page.grid(&mut widths, style, width)?,
            Shape::List => page.list(row, widths[0], style, width),
            _ => {
                for cell in &mut page.cells {
                    cell.y = page.height;
                    page.height += cell.wrap(width);
                    cell.bottom = page.height;
                }
            }
        }
        if row.working && row.shape == Shape::Text {
            let layout = &page.cells.first()?.layout;
            let end = Cursor::from_byte_index(layout, content.len(), Affinity::Upstream);
            let caret = rect(end.geometry(layout, style.scale));
            page.caret = Some(Rect::from_xywh(
                caret.left.min(width - style.scale),
                caret.top,
                style.scale,
                caret.height(),
            ));
        }
        Some(page)
    }
}

/// Parley's rectangle as Skia's.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Parley rectangles use f64, Skia uses f32"
)]
fn rect(r: BoundingBox) -> Rect {
    Rect::new(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32)
}

impl Cell {
    fn wrap(&mut self, width: f32) -> f32 {
        self.layout.break_all_lines(Some(width.max(1.)));
        self.layout
            .align(Alignment::Start, AlignmentOptions::default());
        self.layout.height().ceil()
    }

    /// Where `bytes` of the cell's words are, line by line, on the page.
    fn boxes(&self, bytes: &Range<usize>) -> Vec<Rect> {
        let first = Cursor::from_byte_index(&self.layout, bytes.start, Affinity::Downstream);
        let last = Cursor::from_byte_index(&self.layout, bytes.end, Affinity::Upstream);
        let mut boxes = Vec::new();
        Selection::new(first, last).geometry_with(&self.layout, |r, _| {
            boxes.push(rect(r).with_offset((self.x, self.y)));
        });
        boxes
    }

    /// The frames behind the code inside the cell's words.
    pub(super) fn chips(&self, style: &ReadingStyle) -> Vec<RRect> {
        let size = style.size * CODE_SHARE * style.scale;
        let half = size * CHIP_HEIGHT / 2.;
        let radius = size * CHIP_RADIUS;
        (self.codes.iter())
            .flat_map(|bytes| self.boxes(bytes))
            .map(|r| {
                // The room after the code is its last letter's own. At the
                // page's edge there's none before it.
                let left = (r.left - size * CHIP_PAD).max(0.);
                let middle = r.center_y();
                let frame = Rect::new(left, middle - half, r.right, middle + half);
                RRect::new_rect_xy(frame, radius, radius)
            })
            .collect()
    }
}

impl Page {
    /// Lays out a list: each item's words in a column of their own past its
    /// marker, and a nested list's markers under its parent's words.
    fn list(&mut self, row: &TimelineRow, marker: f32, style: &ReadingStyle, width: f32) {
        let gap = (ITEM_GAP * style.scale).round();
        let indent = (style.indent * style.scale).round().max(marker + gap);
        for (index, item) in self.cells.as_chunks_mut().0.iter_mut().enumerate() {
            let [marker, words] = item;
            let source = (row.reading.row_data(2 * index))
                .map(|cell| cell.text)
                .unwrap_or_default();
            let depth = row.items.row_data(index).map_or(0, |item| item.depth);
            let depth = f32::from(u8::try_from(depth).unwrap_or_default());
            if index > 0 {
                self.height += gap;
            }
            words.x = ((depth + 1.) * indent).min((width * 0.5).max(indent));
            marker.right = words.x;
            marker.x = (words.x - gap - marker.layout.width().ceil()).max(0.);
            marker.y = self.height;
            words.y = self.height;
            if matches!(source.as_str(), markdown::DONE | markdown::OPEN) {
                // In the middle of its words' first line.
                let side = (style.size * style.scale * BOX_SHARE).round();
                let line = words
                    .layout
                    .get(0)
                    .map_or(side, |line| line.metrics().line_height);
                self.checks.push(Check {
                    edge: Rect::from_xywh(
                        (words.x - gap - side).max(0.),
                        (self.height + (line - side) / 2.).round(),
                        side,
                        side,
                    ),
                    done: source == markdown::DONE,
                });
            }
            self.height += marker.wrap(width).max(words.wrap(width - words.x));
            marker.bottom = self.height;
            words.bottom = self.height;
        }
    }

    fn grid(&mut self, widths: &mut [f32], style: &ReadingStyle, width: f32) -> Option<()> {
        let edge = style.scale.round().max(1.);
        let pad_x = (style.pad_x * style.scale).round();
        let pad_y = (style.pad_y * style.scale).round();
        let count = f32::from(u16::try_from(widths.len()).ok()?);
        let mut room = width - edge - count * (2. * pad_x + edge);
        if room < count * style.size * style.scale {
            return None;
        }
        // Short columns keep their natural widths. Share the remaining space
        // between the long ones, wrapping each independently.
        let mut sorted = widths.to_vec();
        sorted.sort_by(f32::total_cmp);
        let mut limit = room;
        let mut spare = 0.;
        for (i, natural) in sorted.into_iter().enumerate() {
            limit = (room / f32::from(u16::try_from(widths.len() - i).ok()?)).floor();
            if natural >= limit {
                spare = 0.;
                break;
            }
            room -= natural;
            spare = room;
        }
        // A table narrower than the text widens to it, each column by as
        // much: a line of columns, not a box in a corner.
        let more = (spare / count).floor();
        for w in widths.iter_mut() {
            *w = w.min(limit.max(1.)).max(1.) + more;
        }
        if let Some(last) = widths.last_mut() {
            *last += spare - more * count;
        }
        let mut lines = Vec::new();
        let mut y = 0.;
        let mut head = 0.;
        for (index, line) in self.cells.chunks_exact_mut(widths.len()).enumerate() {
            let mut x = 0.;
            let mut height = 0_f32;
            for (cell, w) in line.iter_mut().zip(widths.iter()) {
                cell.x = x + pad_x + edge;
                cell.y = y + pad_y + edge;
                height = height.max(cell.wrap(*w));
                x += edge + 2. * pad_x + w;
                cell.right = x;
            }
            if index > 0 {
                lines.push(Rect::from_xywh(0., y, width, edge));
            }
            y += edge + 2. * pad_y + height;
            if index == 0 {
                head = y;
            }
            for cell in line {
                cell.bottom = y;
            }
        }
        self.height = y + edge;
        for cell in &self.cells[..widths.len() - 1] {
            lines.push(Rect::from_xywh(cell.right, 0., edge, self.height));
        }
        let right = self.cells[widths.len() - 1].right + edge;
        let outside = Rect::from_xywh(0., 0., right, self.height);
        let radius = style.radius * style.scale;
        self.frame = Some(Frame {
            edge: RRect::new_rect_xy(outside.with_inset((edge / 2., edge / 2.)), radius, radius),
            thickness: edge,
            head: Rect::from_xywh(0., 0., right, head),
            lines,
        });
        Some(())
    }

    /// The address of the link whose words are at a place on the page.
    pub(super) fn link(&self, x: f32, y: f32) -> Option<SharedString> {
        self.cells.iter().find_map(|cell| {
            let (cluster, _) = Cluster::from_point_exact(&cell.layout, x - cell.x, y - cell.y)?;
            let at = cluster.text_range().start;
            let (_, link) = cell.links.iter().find(|(bytes, _)| bytes.contains(&at))?;
            Some(link.clone())
        })
    }

    /// Every link: where its words are, over all their lines, and what they
    /// say.
    pub(super) fn links(&self, text: &str, scale: f32) -> Vec<ReadingLink> {
        let mut links = Vec::new();
        for cell in &self.cells {
            for (bytes, address) in &cell.links {
                let around = (cell.boxes(bytes).into_iter()).reduce(Rect::join2);
                let words = text.get(cell.bytes.start + bytes.start..cell.bytes.start + bytes.end);
                if let (Some(around), Some(words)) = (around, words) {
                    links.push(ReadingLink {
                        left: around.left / scale,
                        top: around.top / scale,
                        width: around.width() / scale,
                        height: around.height() / scale,
                        words: words.into(),
                        address: address.clone(),
                    });
                }
            }
        }
        links
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<usize> {
        // The gap above a block is before all of it, a table's first row too.
        if y < 0. {
            return Some(0);
        }
        let line = self.cells.partition_point(|c| c.bottom <= y);
        let Some(first) = self.cells.get(line) else {
            return Some(self.cells.last()?.bytes.end);
        };
        let cell = self.cells[line..]
            .iter()
            .take_while(|c| c.bottom <= first.bottom)
            .find(|c| x < c.right);
        let Some(cell) = cell else {
            return Some(
                self.cells[self.cells.partition_point(|c| c.bottom <= first.bottom) - 1]
                    .bytes
                    .end,
            );
        };
        if cell.bytes.is_empty() || y < cell.y {
            return Some(cell.bytes.start);
        }
        if y >= cell.y + cell.layout.height() {
            return Some(cell.bytes.end);
        }
        Some(cell.bytes.start + Cursor::from_point(&cell.layout, x - cell.x, y - cell.y).index())
    }

    pub(super) fn marks(&self, bytes: Range<usize>, scale: f32) -> ModelRc<ReadingMark> {
        let mut marks = Vec::new();
        for cell in &self.cells {
            let start = bytes.start.max(cell.bytes.start);
            let end = bytes.end.min(cell.bytes.end);
            if start >= end {
                continue;
            }
            let within = start - cell.bytes.start..end - cell.bytes.start;
            marks.extend(cell.boxes(&within).into_iter().map(|r| ReadingMark {
                left: r.left / scale,
                top: r.top / scale,
                width: r.width() / scale,
                height: r.height() / scale,
            }));
        }
        ModelRc::from(marks.as_slice())
    }
}
