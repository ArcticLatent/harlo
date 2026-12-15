//! Normalize the sample Markdown into a single, selectable UTF-8 buffer.

// Rust guideline compliant 2026-10-09

use core::{fmt::Write as _, ops::Range};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Heading,
    Body,
    Item,
    Code,
    Header,
    Row,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Block {
    pub kind: Kind,
    pub cells: Vec<Range<usize>>,
    pub strong: Vec<Range<usize>>,
}

#[derive(Default)]
pub(super) struct Document {
    pub text: String,
    pub blocks: Vec<Block>,
}

impl Document {
    fn begin(&mut self, kind: Kind) {
        if let Some(last) = self.blocks.last() {
            self.text.push('\n');
            if !(matches!(kind, Kind::Row) || kind == Kind::Item && last.kind == Kind::Item) {
                self.text.push('\n');
            }
        }
        self.blocks.push(Block {
            kind,
            cells: Vec::new(),
            strong: Vec::new(),
        });
    }

    // Only the constructs in the bundled answer are in scope. The parser closes
    // unfinished paragraphs, fenced code and tables as the input arrives.
    pub fn parse(source: &str) -> Self {
        let mut doc = Self::default();
        let mut number = None;
        let mut start = 0;
        let mut bold = 0;
        for event in Parser::new_ext(source, Options::ENABLE_TABLES) {
            match event {
                Event::Start(tag) => {
                    let kind = match tag {
                        Tag::List(first) => {
                            number = first;
                            continue;
                        }
                        Tag::Item => Kind::Item,
                        Tag::Heading { .. } => Kind::Heading,
                        Tag::CodeBlock(_) => Kind::Code,
                        Tag::TableHead => Kind::Header,
                        Tag::TableRow => Kind::Row,
                        Tag::Paragraph => Kind::Body,
                        Tag::TableCell => {
                            if doc.blocks.last().is_some_and(|b| !b.cells.is_empty()) {
                                doc.text.push('\t');
                            }
                            start = doc.text.len();
                            continue;
                        }
                        Tag::Strong => {
                            bold = doc.text.len();
                            continue;
                        }
                        _ => continue,
                    };
                    doc.begin(kind);
                    start = doc.text.len();
                    if kind == Kind::Item {
                        if let Some(n) = &mut number {
                            write!(doc.text, "{n}. ").expect("writing to a String cannot fail");
                            *n += 1;
                        } else {
                            doc.text.push_str("• ");
                        }
                    }
                }
                Event::End(tag) => {
                    let Some(block) = doc.blocks.last_mut() else {
                        continue;
                    };
                    match tag {
                        TagEnd::Strong => block.strong.push(bold..doc.text.len()),
                        TagEnd::Paragraph
                        | TagEnd::Heading(_)
                        | TagEnd::Item
                        | TagEnd::CodeBlock
                        | TagEnd::TableCell => {
                            if tag == TagEnd::CodeBlock
                                && doc.text.ends_with('\n')
                                && doc.text.len() > start
                            {
                                doc.text.pop();
                            }
                            block.cells.push(start..doc.text.len());
                        }
                        _ => {}
                    }
                }
                Event::Text(text) | Event::Code(text) => doc.text.push_str(&text),
                Event::SoftBreak => doc.text.push(' '),
                Event::HardBreak => doc.text.push('\n'),
                _ => {}
            }
        }
        doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_preserves_structure_without_markup() {
        let doc = Document::parse(crate::ANSWER);
        assert!(
            doc.text
                .starts_with("Keep the cache local\n\nUse one SQLite file")
        );
        assert!(doc.text.contains("\n2. Read the last successful"));
        assert!(
            doc.text
                .contains(";\nlet cached = cache.get(&key)?;\n\nEvent\tAction\tResult\nCache hit")
        );
        assert!(doc.text.ends_with("Only the cache changes."));
        assert_eq!(
            &doc.text[doc.blocks[1].strong[0].clone()],
            "one SQLite file per project"
        );
    }

    #[test]
    fn every_stream_prefix_has_ordered_utf8_cells() {
        for (end, _) in crate::ANSWER.char_indices() {
            let doc = Document::parse(&crate::ANSWER[..end]);
            let mut previous = 0;
            for block in doc.blocks {
                assert!(!block.cells.is_empty(), "prefix {end}");
                for range in block.cells {
                    assert!(
                        previous <= range.start && doc.text.get(range.clone()).is_some(),
                        "prefix {end}"
                    );
                    previous = range.end;
                }
            }
        }
    }
}
