//! Byte ranges for the reader, using the timeline's Markdown and syntax passes.

// Rust guideline compliant 2026-10-09

use core::ops::Range;

use harlo_core::theme::Tokens;
use pulldown_cmark::{Event, Tag, TagEnd};
use slint::{Color, Model as _, ModelRc, SharedString, VecModel};

use crate::markdown::{self, Block, Highlighter};
use crate::theme::color;
use crate::ui::{ReadingCell, ReadingFace as Face, ReadingSpan, TimelineRow};

fn span(bytes: Range<usize>, face: Face, ink: Color, address: &str) -> ReadingSpan {
    ReadingSpan {
        start: i32::try_from(bytes.start).unwrap_or(i32::MAX),
        end: i32::try_from(bytes.end).unwrap_or(i32::MAX),
        face,
        ink,
        link: address.into(),
    }
}

fn cell(text: &str, tone: Color, spans: Vec<ReadingSpan>) -> ReadingCell {
    ReadingCell {
        text: text.into(),
        tone,
        spans: if spans.is_empty() {
            ModelRc::default()
        } else {
            ModelRc::new(VecModel::from(spans))
        },
    }
}

/// Collect token colors while generating the native fallback, without highlighting twice.
pub(in crate::present) fn code(
    row: &mut TimelineRow,
    highlighter: &Highlighter,
    language: &str,
    text: &str,
) -> String {
    let mut spans = Vec::new();
    let markup = highlighter.markup_with(language, text, |range, ink| {
        spans.push(span(
            range,
            Face::Syntax,
            Color::from_rgb_u8(ink.r, ink.g, ink.b),
            "",
        ));
    });
    let code = cell(text, color(highlighter.tokens().text_base), spans);
    row.reading = ModelRc::from([code].as_slice());
    markup
}

/// What a cell's source is: words that may hold blocks, such as a quote's,
/// or one line, in which nothing starts a block.
#[derive(Clone, Copy)]
enum Source<'a> {
    Words(&'a str),
    Line(&'a str),
}

fn inline(source: Source<'_>, tone: Color, t: &Tokens) -> ReadingCell {
    let mut open: Vec<(usize, Face, SharedString)> = Vec::new();
    let mut spans = Vec::new();
    let link_ink = color(t.markdown_link);
    let visit = |event: &Event<'_>, at: usize| match event {
        Event::Start(Tag::Strong) => open.push((at, Face::Strong, SharedString::new())),
        Event::Start(Tag::Emphasis) => open.push((at, Face::Emphasis, SharedString::new())),
        Event::Start(Tag::Strikethrough) => open.push((at, Face::Strike, SharedString::new())),
        Event::Start(Tag::Link { dest_url, .. }) => {
            open.push((at, Face::Link, dest_url.as_ref().into()));
        }
        Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link) => {
            if let Some((start, face, link)) = open.pop() {
                // Bold words inside a link stay the link's colour.
                let linked = face == Face::Link || open.iter().any(|o| o.1 == Face::Link);
                let ink = if linked {
                    link_ink
                } else {
                    color(t.ink(t.text_strong))
                };
                spans.push(span(start..at, face, ink, &link));
            }
        }
        // Code keeps the colour of the words around it.
        Event::Code(code) => spans.push(span(at..at + code.len(), Face::Code, tone, "")),
        _ => {}
    };
    let plain = match source {
        Source::Words(source) => markdown::lines_with(source, visit),
        Source::Line(source) => markdown::plain_line_with(source, visit),
    };
    // Trim the same whitespace as the accessibility label.
    let shift = i32::try_from(plain.len() - plain.trim_start().len()).unwrap_or_default();
    for s in &mut spans {
        s.start = s.start.saturating_sub(shift).max(0);
        s.end = s.end.saturating_sub(shift).max(0);
    }
    // Apply outer styles first, so nested ones have the last word.
    spans.reverse();
    cell(plain.trim(), tone, spans)
}

/// Split a rendered row into separately wrappable regions in reading order.
pub(in crate::present) fn prepare(row: &mut TimelineRow, block: &Block, t: &Tokens) {
    let ink = color(t.text_base);
    let cells = match block {
        Block::Code { .. } | Block::Rule | Block::Within { .. } => return,
        Block::Text(s) | Block::Quote(s) => vec![inline(Source::Words(s), ink, t)],
        Block::Heading { text, .. } => {
            vec![inline(Source::Line(text), color(t.text_strong), t)]
        }
        // Each item's marker and words wrap apart, like two cells of a table.
        Block::List(items) => items
            .iter()
            .flat_map(|item| {
                // A task's box is drawn, not written.
                let tone = if matches!(item.marker.as_str(), markdown::DONE | markdown::OPEN) {
                    slint::Color::default()
                } else {
                    color(t.text_weak)
                };
                [
                    cell(&item.marker, tone, Vec::new()),
                    inline(Source::Words(&item.text), ink, t),
                ]
            })
            .collect(),
        Block::Table(lines) => {
            let mut cells = Vec::new();
            let mut text = String::new();
            for (r, (sources, line)) in lines.iter().zip(row.table.iter()).enumerate() {
                if r != 0 {
                    text.push('\n');
                }
                for (c, field) in line.cells.iter().enumerate() {
                    if c != 0 {
                        text.push('\t');
                    }
                    let source = sources.get(c).map_or("", String::as_str);
                    let part = inline(Source::Line(source), field.tone, t);
                    text.push_str(&part.text);
                    cells.push(part);
                }
            }
            row.tabular = text.into();
            cells
        }
    };
    row.reading = ModelRc::new(VecModel::from(cells));
}
