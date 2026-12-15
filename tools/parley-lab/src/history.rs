//! Window a Markdown conversation while keeping selection offsets independent of the cache.

// Rust guideline compliant 2026-10-09

use crate::{
    Highlight, Tile,
    document::Document,
    page::{Page, Painter},
};
use std::collections::{BTreeMap, btree_map};

const GAP: f32 = 22.;
const OVERSCAN: f32 = 160.;
const COUNT: usize = 5000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fixture {
    Single,
    History,
    Varied,
}

impl Fixture {
    pub fn answer(self) -> &'static str {
        match self {
            Self::Varied => include_str!("varied.md"),
            Self::Single | Self::History => crate::ANSWER,
        }
    }

    pub fn next(self, shown: usize) -> usize {
        // Keep the two replays near five seconds with a 70 ms timer.
        let chunk = if self == Self::Varied { 28 } else { 8 };
        self.answer().ceil_char_boundary(shown + chunk)
    }

    fn bodies(self) -> Vec<&'static str> {
        let (_, body) = self
            .answer()
            .split_once("\n\n")
            .expect("fixture has a heading");
        match self {
            Self::Single => Vec::new(),
            Self::History => vec![
                body.split_once("\n\n").expect("fixture has prose").0,
                body.split_once("\n\n| Event")
                    .expect("fixture has a table")
                    .0,
                body,
            ],
            Self::Varied => {
                // Each paragraph boundary in this fixture ends a complete Markdown block.
                let prefixes: Vec<_> = body
                    .match_indices("\n\n")
                    .map(|(end, _)| &body[..end])
                    .chain([body])
                    .collect();
                // Interleave short and long messages instead of sorting by length.
                (0..prefixes.len())
                    .map(|i| {
                        if i % 2 == 0 {
                            prefixes[i / 2]
                        } else {
                            prefixes[prefixes.len() - 1 - i / 2]
                        }
                    })
                    .collect()
            }
        }
    }
}

struct Entry {
    source: String,
    start: usize,
    top: f32,
    // Includes the gap after a static reply. Never use an estimate for painting.
    height: f32,
}

pub(super) struct Frame {
    pub offset: f32,
    // None translates the current model; Some(empty) clears it.
    pub tiles: Option<Vec<Tile>>,
}

pub(super) struct History {
    pub painter: Painter,
    entries: Vec<Entry>,
    pages: BTreeMap<usize, Page>,
    window: Option<(usize, usize)>,
    text: String,
    size: (f32, f32),
    viewport: f32,
    anchor: usize,
    focus: usize,
    pub height: f32,
}

impl History {
    pub fn new(fixture: Fixture) -> Self {
        Self::from_messages(
            fixture
                .bodies()
                .into_iter()
                .cycle()
                .take(COUNT - 1)
                .enumerate()
                .map(|(i, body)| format!("## Reply {:04}\n\n{body}", i + 1)),
        )
    }

    /// Normalize complete Markdown messages and append an initially empty live answer.
    pub fn from_messages(messages: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let messages = messages.into_iter();
        let mut entries = Vec::with_capacity(messages.size_hint().0 + 1);
        let mut text = String::new();
        let mut top = 0.;
        for message in messages {
            let source = message.into();
            let plain = Document::parse(&source).text;
            // Approximate 80 characters per line at the default paper width,
            // with the body font's 26 px line height. No glyph shaping here.
            let lines = plain
                .lines()
                .map(|line| line.chars().count().div_ceil(80).max(1))
                .sum::<usize>();
            let height = GAP + 26. * f32::from(u16::try_from(lines).unwrap_or(u16::MAX));
            entries.push(Entry {
                source,
                start: text.len(),
                top,
                height,
            });
            text.push_str(&plain);
            text.push_str("\n\n");
            top += height;
        }
        entries.push(Entry {
            source: String::new(),
            start: text.len(),
            top,
            height: 0.,
        });
        Self {
            painter: Painter::default(),
            entries,
            pages: BTreeMap::new(),
            window: None,
            text,
            size: (0., 0.),
            viewport: 0.,
            anchor: 0,
            focus: 0,
            height: top,
        }
    }

    pub fn reset_device(&mut self) {
        self.pages.clear();
        self.window = None;
        self.painter.gpu = None;
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn cached(&self) -> usize {
        self.pages.len()
    }
    pub fn index(&self, offset: f32) -> usize {
        self.entries
            .partition_point(|e| e.top <= offset)
            .saturating_sub(1)
    }

    fn static_height(&mut self, index: usize) -> Result<f32, &'static str> {
        let entry = &mut self.entries[index];
        if let btree_map::Entry::Vacant(slot) = self.pages.entry(index) {
            let mut page = Page::default();
            page.update(&mut self.painter, &entry.source, self.size.0, self.size.1)?;
            entry.height = (page.height + GAP).ceil();
            slot.insert(page);
        }
        Ok(entry.height)
    }

    fn update_live(&mut self, source: &str, visible: bool) -> Result<(), &'static str> {
        let live = self.len() - 1;
        let entry = &mut self.entries[live];
        let changed = source != entry.source || !self.pages.contains_key(&live);
        let page = self.pages.entry(live).or_default();
        if visible && (changed || self.window.is_none_or(|(_, last)| last != live)) {
            self.window = None;
            page.live(&mut self.painter, source, self.size.0, self.size.1)?;
        } else if !visible && changed {
            page.measure(&mut self.painter, source, self.size.0, self.size.1)?;
        } else if !visible {
            page.release_images();
        }
        if changed {
            let selected_end = self.anchor.max(self.focus);
            if selected_end > entry.start
                && self.text.get(entry.start..selected_end)
                    != page.text().get(..selected_end - entry.start)
            {
                self.window = None;
                self.anchor = 0;
                self.focus = 0;
            }
            self.text.truncate(entry.start);
            self.text.push_str(page.text());
            source.clone_into(&mut entry.source);
        }
        entry.height = page.height;
        self.height = entry.top + entry.height;
        Ok(())
    }

    // Resolve the requested anchor against the old index, then fill outwards
    // using actual heights. A jump never has to shape the intervening pages.
    pub fn update(
        &mut self,
        source: &str,
        width: f32,
        scale: f32,
        offset: f32,
        viewport: f32,
    ) -> Result<Frame, &'static str> {
        let live = self.len() - 1;
        let follow = live > 0 && self.viewport > 0. && offset + self.viewport >= self.height - 1.;
        let row = if follow { live } else { self.index(offset) };
        let mut within = (offset - self.entries[row].top).max(0.);
        if self.size != (width, scale) {
            // Old heights remain useful estimates, but all images must reflow.
            self.pages.clear();
            self.window = None;
            self.size = (width, scale);
        }

        let mut last = row;
        let mut span = 0.;
        while last < live {
            let height = self.static_height(last)?;
            if last == row {
                within = within.min(height - 1.);
            }
            span += height;
            if span > within + viewport + OVERSCAN {
                break;
            }
            last += 1;
        }
        self.update_live(source, last == live)?;
        if last == live {
            // A short or shrinking tail may need earlier pages to fill the screen.
            let end = span + self.entries[live].height - viewport;
            within = if follow { end } else { within.min(end) };
        }
        let mut first = row;
        while first > 0 && within < OVERSCAN {
            first -= 1;
            within += self.static_height(first)?;
        }
        self.viewport = viewport;
        let offset = (self.entries[first].top + within).max(0.);
        let tiles = if self.window == Some((first, last)) {
            None
        } else {
            Some(self.publish(first, last))
        };
        Ok(Frame { offset, tiles })
    }

    fn publish(&mut self, first: usize, last: usize) -> Vec<Tile> {
        let live = self.len() - 1;
        self.pages
            .retain(|&i, _| i == live || (first..=last).contains(&i));
        // Apply all corrections in a single suffix pass. Entries before first
        // didn't change, so the screen position relative to first stays fixed.
        let mut top = self.entries[first].top;
        for entry in &mut self.entries[first..] {
            entry.top = top;
            top += entry.height;
        }
        self.height = top;
        let mut tiles = Vec::new();
        for (&index, page) in self.pages.range(first..=last) {
            tiles.extend(page.tiles.iter().cloned().map(|mut t| {
                t.top += self.entries[index].top;
                t
            }));
        }
        self.window = Some((first, last));
        tiles
    }

    pub fn point(&mut self, x: f32, y: f32, extend: bool) {
        let index = self.index(y);
        let entry = &self.entries[index];
        if let Some(page) = self.pages.get(&index) {
            self.focus = entry.start + page.hit(x, y - entry.top);
            if !extend {
                self.anchor = self.focus;
            }
        }
    }
    pub fn clear(&mut self) {
        self.anchor = self.focus;
    }
    pub fn all(&mut self) {
        self.anchor = 0;
        self.focus = self.text.len();
    }
    pub fn selected(&self) -> &str {
        &self.text[self.anchor.min(self.focus)..self.anchor.max(self.focus)]
    }
    pub fn highlights(&self) -> Vec<Highlight> {
        let mut marks = Vec::new();
        for (&index, page) in &self.pages {
            let entry = &self.entries[index];
            let start = self.anchor.min(self.focus).saturating_sub(entry.start);
            let end = self
                .anchor
                .max(self.focus)
                .saturating_sub(entry.start)
                .min(page.text().len());
            if start >= end || page.tiles.is_empty() {
                continue;
            }
            marks.extend(page.highlights(start..end).into_iter().map(|mut h| {
                h.top += entry.top;
                h
            }));
        }
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ANSWER;

    #[test]
    fn arbitrary_messages_normalize_independently_even_when_everything_fits() {
        let mut h = History::from_messages([
            "### Café 🦀",
            "",
            "```rust\nlet n = 2;",
            "**Next**",
            "| A | B |\n|---|---|\n| α | β |",
        ]);
        let frame = h.update("", 600., 1., 0., 900.).unwrap();
        assert!(frame.offset.abs() < 0.1);
        assert_eq!(h.cached(), h.len());
        h.all();
        assert_eq!(
            h.selected(),
            "Café 🦀\n\n\n\nlet n = 2;\n\nNext\n\nA\tB\nα\tβ\n\n"
        );
        h.update("`live`", 600., 1., 0., 900.).unwrap();
        h.point(600., h.height, false);
        h.point(0., h.entries[3].top, true);
        assert_eq!(h.selected(), "Next\n\nA\tB\nα\tβ\n\nlive");

        let mut empty = History::from_messages(core::iter::empty::<String>());
        empty.update("hello", 600., 1., 0., 900.).unwrap();
        empty.all();
        let cleared = empty.update("", 600., 1., 0., 900.).unwrap();
        assert_eq!(cleared.tiles.unwrap().len(), 0);
        assert_eq!(empty.selected(), "");
        assert!(empty.height.abs() < 0.1);
    }

    #[test]
    fn jumps_and_reflow_measure_only_nearby_unique_messages() {
        let mut h = History::from_messages((1..COUNT).map(|n| {
            let body = "wide words ".repeat(n.count_ones() as usize);
            format!("### {n} {body}\n\n**{n}**")
        }));
        let untouched = h.entries[1000].height;
        for (row, width, scale) in [
            (0, 780., 1.),
            (4087, 780., 1.),
            (4087, 310., 1.5),
            (25, 310., 1.5),
            (4087, 310., 1.5),
        ] {
            let requested = h.entries[row].top + 12.;
            let frame = h.update("tail", width, scale, requested, 550.).unwrap();
            let y = frame.offset;
            assert!((y - h.entries[row].top - 12.).abs() < 0.1);
            assert!((h.entries[1000].height - untouched).abs() < 0.1);
            assert!(h.cached() < 12);
            for i in h.index(y - OVERSCAN)..=h.index(y + 550. + OVERSCAN) {
                let entry = &h.entries[i];
                let next = &h.entries[i + 1];
                let page = &h.pages[&i];
                assert!((next.top - entry.top - (page.height + GAP).ceil()).abs() < 0.1);
                assert_eq!(&h.text[entry.start..next.start - 2], page.text());
            }
            assert!(
                h.update("tail", width, scale, y, 550.)
                    .unwrap()
                    .tiles
                    .is_none()
            );
        }
    }

    #[test]
    fn end_survives_reflow_and_offscreen_streaming_rebuilds_the_live_page() {
        let mut h = History::from_messages((0..100).map(|n| format!("{n} **apple**")));
        h.update("initial", 670., 1., 0., 500.).unwrap();
        let end = h
            .update("initial", 670., 1., h.height - 500., 500.)
            .unwrap();
        assert!((end.offset + 500. - h.height).abs() < 0.1);
        let resized = h.update("", 400., 1.5, end.offset, 215.).unwrap();
        assert!((resized.offset + 215. - h.height).abs() < 0.1);
        assert!(h.pages.contains_key(&h.index(resized.offset - OVERSCAN)));
        h.update("", 400., 1.5, 0., 215.).unwrap();
        h.update("**α**", 400., 1.5, 0., 215.).unwrap();
        h.all();
        let offscreen = h.update("**αβ**", 400., 1.5, 0., 215.).unwrap();
        assert!(offscreen.tiles.is_none());
        assert_eq!(h.pages[&100].tiles.len(), 0);
        assert!(h.selected().ends_with("99 apple\n\nα"));
        let tail = h
            .update("**αβ**", 400., 1.5, h.height - 215., 215.)
            .unwrap();
        assert!((tail.offset + 215. - h.height).abs() < 0.1);
        assert_eq!(h.pages[&100].tiles.len(), 1);
        assert!(h.highlights().iter().any(|m| m.top >= h.entries[100].top));
        h.point(400., h.height, true);
        assert!(h.selected().ends_with("99 apple\n\nαβ"));
    }

    #[test]
    fn stream_keeps_only_unchanged_utf8_prefixes() {
        let mut history = History::new(Fixture::Single);
        history.update("## Café 🦀", 620., 1., 0., 400.).unwrap();
        history.all();
        history
            .update("## Café 🦀\n\nNext", 620., 1., 0., 400.)
            .unwrap();
        assert_eq!(history.selected(), "Café 🦀");
        history
            .update("## City 🦀\n\nNext", 620., 1., 0., 400.)
            .unwrap();
        assert_eq!(history.selected(), "");
    }

    #[test]
    fn reverse_selection_spans_unseen_replies_after_eviction() {
        let mut h = History::new(Fixture::History);
        h.update(ANSWER, 780., 1., 0., 600.).unwrap();
        let tail = h.height - 600.;
        h.update(ANSWER, 780., 1., tail, 600.).unwrap();
        h.point(780., h.height, false);
        assert!(!h.pages.contains_key(&0));
        h.update(ANSWER, 780., 1., 0., 600.).unwrap();
        assert_eq!(h.pages[&(COUNT - 1)].tiles.len(), 0);
        h.point(0., 5., true);
        let expected = h
            .entries
            .iter()
            .map(|e| Document::parse(&e.source).text)
            .collect::<Vec<_>>()
            .join("\n\n");
        assert_eq!(h.selected().len(), expected.len());
        assert_eq!(h.selected(), expected);
        assert!(h.highlights().iter().any(|r| r.top < 600.));
        let tail = h
            .update(ANSWER, 780., 1., h.height - 600., 600.)
            .unwrap()
            .offset;
        assert!(h.highlights().iter().any(|r| r.top > tail));
        assert_eq!(h.selected(), expected);
    }

    #[test]
    fn window_is_bounded_and_resize_preserves_the_first_reply() {
        let mut h = History::new(Fixture::History);
        for row in [0, 1, 3000, 4997, 50, 2000] {
            let y = h.entries[row].top + 10.;
            let Frame { offset: y, tiles } = h.update(ANSWER, 780., 1., y, 826.).unwrap();
            let tiles = tiles.unwrap();
            assert!(tiles.iter().any(|t| t.top <= y && t.top + t.height > y));
            assert!(h.cached() <= 8);
            assert!(h.update(ANSWER, 780., 1., y, 826.).unwrap().tiles.is_none());
            for (&index, page) in &h.pages {
                if let Some(next) = h.entries.get(index + 1) {
                    assert!(
                        (next.top - h.entries[index].top - (page.height + GAP).ceil()).abs() < 0.1
                    );
                }
            }
        }
        let y = h.entries[2000].top + 10.;
        let anchored = h.update(ANSWER, 510., 1.5, y, 500.).unwrap().offset;
        assert_eq!(h.index(anchored), 2000);
        assert!((anchored - h.entries[2000].top - 10.).abs() < 0.1);
    }

    #[test]
    fn varied_heights_and_copy_offsets_match_individual_replies() {
        let fixture = Fixture::Varied;
        let mut h = History::new(fixture);
        let mut heights = std::collections::BTreeSet::new();
        h.update(fixture.answer(), 610., 1.5, 0., 500.).unwrap();
        for index in 4000..4000 + fixture.bodies().len() {
            let y = h.entries[index].top;
            let y = h
                .update(fixture.answer(), 610., 1.5, y, 500.)
                .unwrap()
                .offset;
            let page = &h.pages[&index];
            let next = &h.entries[index + 1];
            let height = next.top - y;
            assert!((height - (page.height + GAP).ceil()).abs() < 0.1);
            heights.insert(height.to_bits());
            assert_eq!(&h.text[h.entries[index].start..next.start - 2], page.text());
        }
        assert!(heights.len() > 10);
        let tail = h.height - 500.;
        h.update(fixture.answer(), 610., 1.5, tail, 500.).unwrap();
        h.point(610., h.height, false);
        h.point(0., h.entries[COUNT - 1].top, true);
        assert_eq!(h.selected(), Document::parse(fixture.answer()).text);
    }

    #[test]
    fn only_follow_live_changes_at_the_end() {
        let mut h = History::new(Fixture::History);
        h.update(ANSWER, 780., 1., 0., 600.).unwrap();
        let mut y = h.height - 600.;
        for prefix in ["", "## Hello", ANSWER] {
            y = h.update(prefix, 780., 1., y, 600.).unwrap().offset;
            assert!((h.height - y - 600.).abs() < 0.1);
        }
        let reading = h.entries[1234].top;
        let reading = h.update(ANSWER, 780., 1., reading, 600.).unwrap().offset;
        for prefix in ["", "## Hello", ANSWER] {
            let next = h.update(prefix, 780., 1., reading, 600.).unwrap();
            assert!((next.offset - reading).abs() < 0.1);
            assert!(next.tiles.is_none());
            assert_eq!(h.pages[&(COUNT - 1)].tiles.len(), 0);
        }
    }
}
