//! Answers as blocks the timeline lists one by one: paragraphs and lists,
//! headings, code, quotes, rules and tables.
//!
//! The window draws inline Markdown (emphasis, code spans, links, lists)
//! itself, but not headings, code blocks, quotes, rules or tables. Splitting
//! an answer into blocks lets the timeline draw those as rows of their own,
//! and keeps each row short however long the answer grows.
//!
//! Inline code keeps its Markdown delimiters so it uses the code font.

// Rust guideline compliant 2026-10-09

use core::ops::Range;
use std::borrow::Cow;
use std::fmt::Write as _;

use std::str::FromStr as _;

use harlo_core::theme::{Rgba, Tokens};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use syntect::easy::HighlightLines;
use syntect::highlighting::{
    Color, FontStyle, HighlightState, ScopeSelectors, StyleModifier, Theme, ThemeItem,
    ThemeSettings,
};
use syntect::parsing::{ParseState, SyntaxSet};

/// One block of an answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Block {
    /// A paragraph, as inline Markdown.
    Text(String),
    /// A list, its nested lists' items included, in reading order.
    List(Vec<ListItem>),
    /// A heading, as inline Markdown, and its level from 1 to 6.
    Heading {
        /// From 1, the largest, to 6.
        level: u8,
        /// The heading's inline Markdown.
        text: String,
    },
    /// A code block: its language, as the fence names it, and its text.
    Code {
        /// The fence's language, such as `rust`; empty when it names none.
        language: String,
        /// The code, without a final newline.
        text: String,
    },
    /// A quote, as inline Markdown.
    Quote(String),
    /// A horizontal rule.
    Rule,
    /// A table, row by row from its header, each cell as inline Markdown.
    Table(Vec<Vec<String>>),
    /// A block inside a list's item or a quote, which starts further in.
    Within {
        /// How far in, counted in list levels: 1 under an outermost item.
        depth: u8,
        /// The block, itself never a [`Block::Within`].
        block: Box<Block>,
    },
}

/// One item of a list in an answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListItem {
    /// How deeply it's nested: 0 in the outermost list.
    pub depth: u8,
    /// Its marker: a bullet, its number such as `2.`, or a task's box.
    ///
    /// Empty for the words an item goes on with after something nested in
    /// it, such as a list or code.
    pub marker: String,
    /// Its words as inline Markdown, up to anything nested in it.
    pub text: String,
}

/// The markers of a task that's done and of one that isn't, which the
/// timeline draws as boxes.
pub const DONE: &str = "☑";
/// See [`DONE`].
pub const OPEN: &str = "☐";

/// The Markdown the timeline reads: tables and struck-out text besides the
/// basics. Nothing that rewrites the words, such as curling quotes or turning
/// two hyphens into a dash, so a flag or a file name stays as it was written.
const OPTIONS: Options = Options::ENABLE_STRIKETHROUGH.union(Options::ENABLE_TABLES);

/// Splits `markdown` into the blocks the timeline lists.
///
/// Blocks come out in order. A code block that's still being written (no
/// closing fence yet) holds everything after its opening fence.
#[must_use]
pub fn blocks(markdown: &str) -> Vec<Block> {
    split(markdown, MOST_NESTED).blocks
}

/// How deep quotes are read for the lists, code and tables in them; what's
/// deeper shows as a quote's words. (Each level is read again.)
const MOST_NESTED: u8 = 8;

/// A text's blocks, and what stays of them when more is written after it.
struct Split {
    blocks: Vec<Block>,
    /// How many blocks come before the last two top-level elements.
    settled: usize,
    /// Where the line the first of those begins on starts.
    open: usize,
}

/// Splits `markdown`, reading `nested` levels of quotes for blocks in them.
fn split(markdown: &str, nested: u8) -> Split {
    let (markdown, open) = pictures_as_links(markdown);
    let markdown = &*markdown;
    // How many blocks come before each of the last two elements.
    let mut before = [0; 2];
    let mut out = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    let mut code: Option<(String, String)> = None;
    let mut table: Option<Table> = None;
    for (event, range) in Parser::new_ext(markdown, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    start = range.start;
                    before = [before[1], out.len()];
                    match &tag {
                        Tag::CodeBlock(kind) => code = Some((language(kind), String::new())),
                        Tag::Table(_) => table = Some(Table::default()),
                        _ => {}
                    }
                }
                if let Some(table) = &mut table {
                    table.start(&tag, &markdown[range.clone()]);
                }
                depth += 1;
            }
            Event::End(end) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let source = &markdown[start..range.end];
                    out.extend(finish(end, source, &mut code, &mut table, nested));
                }
            }
            Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) | Event::Html(text) => {
                if let Some((_, body)) = &mut code {
                    body.push_str(&text);
                } else if depth == 0 {
                    before = [before[1], out.len()];
                    out.push(Block::Text(text.into_string()));
                }
            }
            Event::Rule if depth == 0 => {
                before = [before[1], out.len()];
                out.push(Block::Rule);
            }
            _ => {}
        }
    }
    // A code block still being written has no end event yet.
    if let Some((language, text)) = code {
        out.push(code_block(language, &text));
    }
    Split {
        blocks: out,
        settled: before[0],
        open,
    }
}

/// The blocks of a text that mostly grows at its end, such as an answer
/// being written.
///
/// What's added can change only the last top-level element and the one before
/// it (a line that starts with a lone `|` joins a table once more follows),
/// so only the text from there on is read again, however long the text before.
#[derive(Debug, Default)]
pub struct Growing {
    text: String,
    /// Where the part to read again starts, and how many blocks come before.
    from: usize,
    settled: usize,
}

impl Growing {
    /// Takes in `text`, and returns how many of its first blocks are as they
    /// were after the last call, and the blocks after those.
    ///
    /// Together they are what [`blocks`] returns for `text`.
    pub fn follow(&mut self, text: &str) -> (usize, Vec<Block>) {
        if let Some(added) = text.strip_prefix(self.text.as_str()) {
            self.text.push_str(added);
        } else {
            text.clone_into(&mut self.text);
            (self.from, self.settled) = (0, 0);
        }
        // A picture may name its file by a definition anywhere in the text.
        if text.contains("![") && text.contains("]:") {
            (self.from, self.settled) = (0, 0);
            return (0, blocks(text));
        }
        let kept = self.settled;
        let split = split(&text[self.from..], MOST_NESTED);
        // An element that shows nothing, such as a definition, stays with
        // the block before it.
        if split.settled < split.blocks.len() {
            self.from += split.open;
            self.settled += split.settled;
        }
        (kept, split.blocks)
    }
}

/// `markdown` with each picture (`![words](path)`) written as a link to it,
/// and where in `markdown` the last two top-level elements start, at the
/// beginning of their line.
///
/// The window draws no pictures inside text, so a picture would show as its
/// raw Markdown. As a link it reads as its words, or its file's name when it
/// has none, and opens the file when pressed. Pictures in code are left as
/// they are written.
fn pictures_as_links(markdown: &str) -> (Cow<'_, str>, usize) {
    let mut depth = 0_usize;
    let mut starts = [0; 2];
    let mut pictures: Vec<(Range<usize>, String)> = Vec::new();
    let mut open: Option<(Range<usize>, String, String)> = None;
    for (event, range) in Parser::new_ext(markdown, OPTIONS).into_offset_iter() {
        match &event {
            Event::End(_) => depth = depth.saturating_sub(1),
            _ if depth == 0 => starts = [starts[1], range.start],
            _ => {}
        }
        if matches!(event, Event::Start(_)) {
            depth += 1;
        }
        match event {
            Event::Start(Tag::Image { dest_url, .. }) if open.is_none() => {
                open = Some((range, dest_url.into_string(), String::new()));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, _, words)) = &mut open {
                    words.push_str(&text);
                }
            }
            Event::End(TagEnd::Image) => {
                if let Some((range, path, words)) = open.take() {
                    pictures.push((range, link_to(&path, &words)));
                }
            }
            _ => {}
        }
    }
    // An element's place leaves out its line's indent, which counts.
    let open = markdown[..starts[0]].rfind('\n').map_or(0, |end| end + 1);
    if pictures.is_empty() {
        return (Cow::Borrowed(markdown), open);
    }
    let mut out = markdown.to_owned();
    // From the end, so the places still ahead stay right.
    for (range, link) in pictures.into_iter().rev() {
        out.replace_range(range, &link);
    }
    (Cow::Owned(out), open)
}

/// A Markdown link to `path` reading `words`, or the file's name without them.
fn link_to(path: &str, words: &str) -> String {
    let words = match words.trim() {
        "" => path
            .rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or(path),
        words => words,
    };
    let words = words.replace('[', "\\[").replace(']', "\\]");
    if path.contains([' ', '(', ')']) {
        format!("[{words}](<{path}>)")
    } else {
        format!("[{words}]({path})")
    }
}

/// A table's cells, row by row, as it's read.
#[derive(Debug, Default)]
struct Table {
    rows: Vec<Vec<String>>,
}

impl Table {
    /// Takes in the start of a part of the table, `source` its Markdown.
    fn start(&mut self, tag: &Tag<'_>, source: &str) {
        match tag {
            Tag::TableRow | Tag::TableHead => self.rows.push(Vec::new()),
            Tag::TableCell => {
                if let Some(row) = self.rows.last_mut() {
                    row.push(cell_source(source));
                }
            }
            _ => {}
        }
    }
}

/// The language a code block's fence names; empty when it names none.
fn language(kind: &CodeBlockKind<'_>) -> String {
    match kind {
        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_owned(),
        CodeBlockKind::Indented => String::new(),
    }
}

/// The block for code as it was read, without its final newline.
fn code_block(language: String, text: &str) -> Block {
    Block::Code {
        language,
        text: text.trim_end_matches('\n').to_owned(),
    }
}

/// A table cell's inline Markdown, from its place in the table's source.
///
/// A pipe escaped to keep it out of the table's own marks is a plain pipe
/// again, code spans included, as a table is read.
fn cell_source(source: &str) -> String {
    source.trim().replace("\\|", "|")
}

/// The blocks a top-level element that just ended makes: one for most, and
/// several for a list or a quote with code or a table in it.
fn finish(
    end: TagEnd,
    source: &str,
    code: &mut Option<(String, String)>,
    table: &mut Option<Table>,
    nested: u8,
) -> Vec<Block> {
    let block = match end {
        TagEnd::Paragraph | TagEnd::HtmlBlock => Some(Block::Text(source.trim_end().to_owned())),
        TagEnd::List(_) => return ListReader::new(source, nested).read(),
        TagEnd::Heading(level) => Some(Block::Heading {
            level: heading_level(level),
            text: heading_text(source),
        }),
        TagEnd::CodeBlock => code
            .take()
            .map(|(language, text)| code_block(language, &text)),
        TagEnd::BlockQuote(_) => return quote_blocks(source, nested),
        TagEnd::Table => table.take().map(|t| Block::Table(t.rows)),
        _ => None,
    };
    block.into_iter().collect()
}

/// `markdown` as plain text, such as for a notification: the words of its
/// paragraphs, headings, lists and code, with the markup gone.
#[must_use]
pub fn plain(markdown: &str) -> String {
    words(
        Parser::new_ext(markdown, OPTIONS),
        Breaks::Joined,
        |_, _| {},
    )
}

/// `markdown` as [`plain`] text that keeps its line breaks and paragraphs.
///
/// A line that only wraps in the source still joins the next.
#[must_use]
pub fn lines(markdown: &str) -> String {
    lines_with(markdown, |_, _| {})
}

/// [`lines`], reporting the output offset before each Markdown event.
pub(crate) fn lines_with(markdown: &str, visit: impl FnMut(&Event<'_>, usize)) -> String {
    words(Parser::new_ext(markdown, OPTIONS), Breaks::Kept, visit)
}

/// One line of inline Markdown, such as a heading's or a table cell's, as
/// plain text.
///
/// What would start a block at the head of a line is only words here: a
/// heading `24. Reading` keeps its number, and a cell `- 5` its sign.
#[must_use]
pub fn plain_line(source: &str) -> String {
    plain_line_with(source, |_, _| {})
}

/// [`plain_line`], reporting the output offset before each Markdown event.
pub(crate) fn plain_line_with(source: &str, visit: impl FnMut(&Event<'_>, usize)) -> String {
    // Markdown has no block that starts with a no-break space, and emphasis
    // may open right after one.
    let line = format!("{GUARD}{source}");
    let mut guarded = true;
    let events = Parser::new_ext(&line, OPTIONS).map(|event| match event {
        Event::Text(text) if guarded => {
            guarded = false;
            let kept = text.strip_prefix(GUARD).unwrap_or(&text).to_owned();
            Event::Text(kept.into())
        }
        event => event,
    });
    words(events, Breaks::Joined, visit)
}

/// Stands before a line so that nothing in it starts a block.
const GUARD: char = '\u{a0}';

/// What becomes of the line breaks written on purpose, and of the ends of
/// blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Breaks {
    /// Spaces, so all of it is one line.
    Joined,
    /// New lines, with an empty one after a paragraph.
    Kept,
}

/// Ends `out`'s last line, unless `out` is empty or ends with `end` already.
fn end_with(out: &mut String, end: &str) {
    if !out.is_empty() {
        while !out.ends_with(end) {
            out.push('\n');
        }
    }
}

/// The words of `events`, and `visit` told of each with the length so far.
fn words<'a>(
    events: impl Iterator<Item = Event<'a>>,
    breaks: Breaks,
    mut visit: impl FnMut(&Event<'_>, usize),
) -> String {
    let mut out = String::new();
    for event in events {
        visit(&event, out.len());
        match event {
            Event::Text(text) | Event::Code(text) => out.push_str(&text),
            Event::HardBreak if breaks == Breaks::Kept => out.push('\n'),
            Event::InlineHtml(tag) if is_break(&tag) => out.push(match breaks {
                Breaks::Joined => ' ',
                Breaks::Kept => '\n',
            }),
            Event::Html(tag) if is_break(tag.trim_end()) => {}
            // Any other tag is a word like the rest: `Vec<T>` isn't a `Vec`.
            Event::InlineHtml(tag) | Event::Html(tag) => match breaks {
                Breaks::Joined => out.push_str(&tag.replace('\n', " ")),
                Breaks::Kept => out.push_str(&tag),
            },
            // A list may start right after a paragraph's words, or an item's.
            Event::End(TagEnd::Item) | Event::Start(Tag::List(_)) if breaks == Breaks::Kept => {
                end_with(&mut out, "\n");
            }
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::HtmlBlock
                | TagEnd::List(_)
                | TagEnd::BlockQuote(_),
            ) if breaks == Breaks::Kept => end_with(&mut out, "\n\n"),
            // Its line ended already where a break tag stands before it.
            Event::SoftBreak if out.ends_with(['\n', ' ']) => {}
            // Breaks, and the ends of blocks, so words don't run together.
            Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::CodeBlock
                | TagEnd::TableCell
                | TagEnd::BlockQuote(_),
            ) => out.push(' '),
            _ => {}
        }
    }
    out
}

/// Whether an HTML tag is only a line break, such as `<br>` or `<br/>`.
fn is_break(tag: &str) -> bool {
    let name = tag
        .trim_start_matches('<')
        .trim_end_matches(['>', '/', ' ']);
    name.eq_ignore_ascii_case("br")
}

fn heading_level(level: pulldown_cmark::HeadingLevel) -> u8 {
    use pulldown_cmark::HeadingLevel as H;
    match level {
        H::H1 => 1,
        H::H2 => 2,
        H::H3 => 3,
        H::H4 => 4,
        H::H5 => 5,
        H::H6 => 6,
    }
}

/// A heading's text without its `#` marks, or without a setext underline.
fn heading_text(source: &str) -> String {
    let source = source.trim();
    if source.starts_with('#') {
        source
            .trim_start_matches('#')
            .trim_end_matches('#')
            .trim()
            .to_owned()
    } else {
        // A setext heading: the text, then a line of `=` or `-`.
        let mut lines: Vec<&str> = source.lines().collect();
        lines.pop();
        lines.join(" ").trim().to_owned()
    }
}

/// A quote's text without its `>` marks.
fn unquote(source: &str) -> String {
    source
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix('>').unwrap_or(line);
            line.strip_prefix(' ').unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// A quote's blocks: its words, and between them the code and tables in it.
///
/// Its lists show as lines of words, each after its marker.
fn quote_blocks(source: &str, nested: u8) -> Vec<Block> {
    let text = unquote(source);
    let Some(nested) = nested.checked_sub(1) else {
        return vec![Block::Quote(text)];
    };
    let inner = split(&text, nested).blocks;
    if inner.iter().all(|block| matches!(block, Block::Text(_))) {
        return vec![Block::Quote(text)];
    }
    let mut out = Vec::new();
    let mut words: Vec<String> = Vec::new();
    for block in inner {
        match block {
            Block::Text(text) | Block::Quote(text) => words.push(text),
            Block::Heading { text, .. } => words.push(bold(&text)),
            Block::List(items) => words.push(list_lines(&items)),
            block => {
                if !words.is_empty() {
                    out.push(Block::Quote(words.join("\n\n")));
                    words.clear();
                }
                out.push(block.further_in(1));
            }
        }
    }
    if !words.is_empty() {
        out.push(Block::Quote(words.join("\n\n")));
    }
    out
}

impl Block {
    /// The block, `by` levels further in than it was.
    fn further_in(self, by: u8) -> Self {
        let (depth, block) = match self {
            Self::Within { depth, block } => (depth, block),
            block => (0, Box::new(block)),
        };
        Self::Within {
            depth: depth.saturating_add(by),
            block,
        }
    }
}

/// A heading's inline Markdown as bold words, where no heading can stand.
fn bold(heading: &str) -> String {
    format!("**{}**", heading.trim_matches('*'))
}

/// A list as lines of inline Markdown, each after its marker.
fn list_lines(items: &[ListItem]) -> String {
    /// A nested list starts this much further in, where spaces would go.
    const INDENT: &str = "\u{a0}\u{a0}\u{a0}\u{a0}";
    (items.iter())
        .map(|item| {
            let indent = INDENT.repeat(usize::from(item.depth));
            // A number at the head of a line would start a list.
            let marker = match item.marker.strip_suffix('.') {
                Some(number) => format!("{number}\\."),
                None if item.marker.is_empty() => "\u{a0}\u{a0}".to_owned(),
                None => item.marker.clone(),
            };
            format!("{indent}{marker} {}", item.text)
        })
        .collect::<Vec<_>>()
        .join("  \n")
}

/// Reads a list into blocks: its items, the nested lists' included, in
/// reading order, and between them the code, tables and quotes in them.
struct ListReader<'a> {
    source: &'a str,
    /// How many levels of quotes are read for blocks in them.
    nested: u8,
    /// Each open list's next number, or `None` for a bulleted one.
    lists: Vec<Option<u64>>,
    open: Vec<OpenItem>,
    /// Where the source breaks a line on purpose or starts a paragraph.
    breaks: Vec<(usize, ItemBreak)>,
    /// The items since the last other block.
    items: Vec<ListItem>,
    out: Vec<Block>,
}

/// An item whose end isn't read yet.
struct OpenItem {
    depth: u8,
    /// Its marker, until its first words have taken it.
    marker: String,
    /// Where its words go on.
    from: usize,
}

impl<'a> ListReader<'a> {
    fn new(source: &'a str, nested: u8) -> Self {
        Self {
            source,
            nested,
            lists: Vec::new(),
            open: Vec::new(),
            breaks: Vec::new(),
            items: Vec::new(),
            out: Vec::new(),
        }
    }

    fn read(mut self) -> Vec<Block> {
        let options = OPTIONS | Options::ENABLE_TASKLISTS;
        let mut code: Option<(String, String)> = None;
        let mut table: Option<Table> = None;
        // The last element that was read whole.
        let mut read = 0..0;
        for (event, range) in Parser::new_ext(self.source, options).into_offset_iter() {
            if read.start <= range.start && range.end <= read.end {
                continue;
            }
            match event {
                Event::Start(Tag::List(first)) => {
                    // A nested list ends the words before it.
                    self.words_until(range.start);
                    self.lists.push(first);
                }
                Event::End(TagEnd::List(_)) => {
                    self.lists.pop();
                    self.go_on_from(range.end);
                }
                Event::Start(Tag::Item) => self.start_item(range),
                Event::End(TagEnd::Item) => {
                    self.words_until(range.end);
                    self.open.pop();
                }
                Event::HardBreak => self.breaks.push((range.start, ItemBreak::Line)),
                Event::Start(Tag::Paragraph) => {
                    self.breaks.push((range.start, ItemBreak::Paragraph));
                }
                // A task's box stands where its bullet would.
                Event::TaskListMarker(done) => {
                    if let Some(item) = self.open.last_mut() {
                        let marker = if done { DONE } else { OPEN };
                        marker.clone_into(&mut item.marker);
                        item.from = range.end;
                    }
                }
                Event::Start(Tag::Heading { .. }) => {
                    self.words_before(range.start);
                    let title = bold(&heading_text(&self.source[range.clone()]));
                    self.say(title);
                    self.go_on_from(range.end);
                    read = range;
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    let quote = quote_blocks(&self.source[range.clone()], self.nested);
                    read = range.clone();
                    self.blocks(range, quote);
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    code = Some((language(&kind), String::new()));
                }
                Event::Text(text) => {
                    if let Some((_, body)) = &mut code {
                        body.push_str(&text);
                    }
                }
                Event::End(TagEnd::CodeBlock) => {
                    if let Some((language, text)) = code.take() {
                        self.blocks(range, vec![code_block(language, &text)]);
                    }
                }
                Event::Start(Tag::Table(_)) => table = Some(Table::default()),
                Event::Start(tag) => {
                    if let Some(table) = &mut table {
                        table.start(&tag, &self.source[range]);
                    }
                }
                Event::End(TagEnd::Table) => {
                    if let Some(table) = table.take() {
                        self.blocks(range, vec![Block::Table(table.rows)]);
                    }
                }
                Event::Rule => self.blocks(range, vec![Block::Rule]),
                _ => {}
            }
        }
        self.end_items();
        self.out
    }

    fn start_item(&mut self, range: Range<usize>) {
        let depth = u8::try_from(self.lists.len().saturating_sub(1)).unwrap_or(u8::MAX);
        let marker = match self.lists.last_mut() {
            Some(Some(next)) => {
                let marker = format!("{next}.");
                *next += 1;
                marker
            }
            _ if depth == 0 => "•".to_owned(),
            _ => "◦".to_owned(),
        };
        let words = after_marker(&self.source[range.clone()]);
        self.open.push(OpenItem {
            depth,
            marker,
            from: range.end - words.len(),
        });
    }

    /// Ends the words of the item being read at `end`; an item without any
    /// shows its marker alone.
    fn words_until(&mut self, end: usize) {
        self.words_before(end);
        if self.open.last().is_some_and(|item| !item.marker.is_empty()) {
            self.say(String::new());
        }
    }

    /// Adds the item's words up to `end`, if there are any.
    fn words_before(&mut self, end: usize) {
        let Some(item) = self.open.last() else {
            return;
        };
        let words = item_text(self.source, item.from.min(end)..end, &self.breaks);
        if !words.is_empty() {
            self.say(words);
        }
        self.go_on_from(end);
    }

    /// Adds `words` to the list, after their item's marker if they're its
    /// first.
    fn say(&mut self, words: String) {
        if let Some(item) = self.open.last_mut() {
            self.items.push(ListItem {
                depth: item.depth,
                marker: std::mem::take(&mut item.marker),
                text: words,
            });
        }
    }

    /// Has the words of the item being read go on at `from`.
    fn go_on_from(&mut self, from: usize) {
        if let Some(item) = self.open.last_mut() {
            item.from = from;
        }
    }

    /// Adds `blocks`, which stand at `range` in the item being read.
    fn blocks(&mut self, range: Range<usize>, blocks: Vec<Block>) {
        self.words_until(range.start);
        self.go_on_from(range.end);
        self.end_items();
        let depth = (self.open.last()).map_or(0, |item| item.depth.saturating_add(1));
        (self.out).extend(blocks.into_iter().map(|block| block.further_in(depth)));
    }

    /// Ends the run of items that show as one list.
    fn end_items(&mut self) {
        if !self.items.is_empty() {
            self.out.push(Block::List(std::mem::take(&mut self.items)));
        }
    }
}

/// An item's source after its marker, such as `-` or `3.`.
fn after_marker(source: &str) -> &str {
    let source = source.trim_start();
    source.strip_prefix(['-', '*', '+']).unwrap_or_else(|| {
        let after = source.trim_start_matches(|c: char| c.is_ascii_digit());
        if after.len() < source.len() {
            after.strip_prefix(['.', ')']).unwrap_or(source)
        } else {
            source
        }
    })
}

/// A break in an item's words that isn't only its source wrapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemBreak {
    Line,
    Paragraph,
}

/// An item's words, from their place in `source`: its lines joined, but for
/// the `breaks` among them.
///
/// Only breaks the parser found count. Any other line, such as a fence's,
/// could start a block once it stands at the head of one.
fn item_text(source: &str, place: Range<usize>, breaks: &[(usize, ItemBreak)]) -> String {
    let mut out = String::new();
    // Where the last line with words on it starts.
    let mut before = place.start;
    let mut at = place.start;
    for line in source[place].split_inclusive('\n') {
        let starts = at + (line.len() - line.trim_start().len());
        at += line.len();
        let words = line.trim();
        if words.is_empty() {
            continue;
        }
        if !out.is_empty() {
            let kind = (breaks.iter().rev())
                .find(|(place, _)| (before + 1..=starts).contains(place))
                .map(|(_, kind)| kind);
            out.push_str(match kind {
                // The backslash that breaks the line is still there.
                Some(ItemBreak::Line) if out.ends_with('\\') => "\n",
                Some(ItemBreak::Line) => "  \n",
                Some(ItemBreak::Paragraph) => "\n\n",
                None => " ",
            });
        }
        out.push_str(words);
        before = starts;
    }
    out
}

/// Table rows as lines of text, each column padded to its widest cell, as
/// a screen reader reads a table out. The cells are inline Markdown, and
/// come out as their words.
#[must_use]
pub fn aligned(rows: &[Vec<String>]) -> String {
    let rows: Vec<Vec<String>> = (rows.iter())
        .map(|row| {
            row.iter()
                .map(|cell| plain_line(cell).trim().to_owned())
                .collect()
        })
        .collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|row| row.get(c))
                .map(|cell| cell.trim().chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let mut line = String::new();
        for (c, width) in widths.iter().enumerate() {
            if c > 0 {
                line.push_str("  ");
            }
            let cell = row.get(c).map_or("", |cell| cell.trim());
            let _ = write!(line, "{cell:<width$}");
        }
        out.push_str(line.trim_end());
        if index == 0 && rows.len() > 1 {
            out.push('\n');
            out.push_str(&"─".repeat(widths.iter().sum::<usize>() + 2 * columns.saturating_sub(1)));
        }
    }
    out
}

/// Colours code by its language, as Markdown the window draws.
///
/// Loading the syntaxes takes a moment, so one highlighter serves the whole
/// window.
pub struct Highlighter {
    syntaxes: SyntaxSet,
    theme: Theme,
    /// The tokens the code colours come from.
    tokens: Tokens,
}

/// Where colouring stands between two lines: what a comment or a string left
/// open, say. Equal states colour the lines after them the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeState(HighlightState, ParseState);

impl std::fmt::Debug for Highlighter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Highlighter").finish_non_exhaustive()
    }
}

impl Highlighter {
    /// Loads the bundled syntaxes, colouring code with `tokens`' colours.
    #[must_use]
    pub fn new(tokens: &Tokens) -> Self {
        Self {
            syntaxes: SyntaxSet::load_defaults_newlines(),
            theme: code_theme(tokens),
            tokens: *tokens,
        }
    }

    /// The tokens the colours come from.
    #[must_use]
    pub fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    /// Colours code with `tokens` from now on; returns whether that changes
    /// its colours.
    pub fn use_tokens(&mut self, tokens: &Tokens) -> bool {
        if self.tokens == *tokens {
            return false;
        }
        self.theme = code_theme(tokens);
        self.tokens = *tokens;
        true
    }

    /// `code` in `language` as Markdown: each line its own paragraph, the
    /// tokens wrapped in `<font color>` tags, and every other character
    /// escaped, so the code shows exactly as written.
    ///
    /// Code in a language it doesn't know comes out uncoloured.
    #[must_use]
    pub fn markup(&self, language: &str, code: &str) -> String {
        self.markup_with(language, code, |_, _| {})
    }

    /// Reports syntax colors against the original, unescaped code bytes.
    pub(crate) fn markup_with(
        &self,
        language: &str,
        code: &str,
        visit: impl FnMut(Range<usize>, Color),
    ) -> String {
        self.color_lines(&mut self.fresh_lines(language), code, visit)
    }

    /// What colours a text in `language` line by line from its start.
    fn fresh_lines(&self, language: &str) -> HighlightLines<'_> {
        let syntax = self
            .syntaxes
            .find_syntax_by_token(language)
            .unwrap_or_else(|| self.syntaxes.find_syntax_plain_text());
        HighlightLines::new(syntax, &self.theme)
    }

    /// [`Highlighter::markup`] of a piece of a longer text, from where
    /// `state` says the lines before it left off; it moves on to this
    /// piece's end. `None` is the start of the text.
    pub(crate) fn markup_from(
        &self,
        language: &str,
        state: &mut Option<CodeState>,
        code: &str,
    ) -> String {
        let mut lines = state.take().map_or_else(
            || self.fresh_lines(language),
            |CodeState(colors, parser)| HighlightLines::from_state(&self.theme, colors, parser),
        );
        let out = self.color_lines(&mut lines, code, |_, _| {});
        let (colors, parser) = lines.state();
        *state = Some(CodeState(colors, parser));
        out
    }

    fn color_lines(
        &self,
        lines: &mut HighlightLines<'_>,
        code: &str,
        mut visit: impl FnMut(Range<usize>, Color),
    ) -> String {
        let plain = self.theme.settings.foreground;
        let mut out = String::with_capacity(code.len() * 2);
        let mut line_start = 0;
        for (index, line) in code.split('\n').enumerate() {
            if index > 0 {
                out.push('\n');
            }
            let source = format!("{line}\n");
            let regions = lines
                .highlight_line(&source, &self.syntaxes)
                .unwrap_or_default();
            let start = out.len();
            let mut leading = true;
            let mut byte = line_start;
            line_start += line.len() + 1;
            for (style, piece) in regions {
                let piece = piece.trim_end_matches('\n');
                if piece.is_empty() {
                    continue;
                }
                let colour = Some(style.foreground).filter(|c| Some(*c) != plain);
                if let Some(c) = colour {
                    visit(byte..byte + piece.len(), c);
                    let _ = write!(out, "<font color=\"{}\">", hex(c));
                }
                byte += piece.len();
                escape_into(&mut out, piece, &mut leading);
                if colour.is_some() {
                    out.push_str("</font>");
                }
            }
            if out.len() == start {
                // An empty line still takes its height.
                out.push('\u{a0}');
            }
        }
        out
    }
}

/// Picks one of a theme's code colours.
type CodeColor = fn(&Tokens) -> Rgba;

/// Which code each of the theme's code colours goes to: the grammar's
/// scopes, and the token for them. A narrower scope wins.
const CODE_SCOPES: &[(&str, CodeColor)] = &[
    ("comment, punctuation.definition.comment", |t| {
        t.syntax_comment
    }),
    ("keyword, storage, entity.name.tag, keyword.control", |t| {
        t.syntax_keyword
    }),
    ("keyword.operator, punctuation.accessor", |t| {
        t.syntax_operator
    }),
    ("string, markup.raw", |t| t.syntax_string),
    (
        "constant, constant.numeric, constant.language, constant.character, \
         string.regexp, entity.name.namespace, entity.name.module, entity.name.label",
        |t| t.syntax_constant,
    ),
    (
        "entity.name.function, support.function, meta.function-call variable.function, \
         variable.function",
        |t| t.syntax_function,
    ),
    (
        "entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, \
         entity.name.trait, entity.name.union, entity.name.interface, support.type, \
         support.class, storage.type.primitive, storage.type.numeric",
        |t| t.syntax_type,
    ),
    (
        "entity.other.attribute-name, support.type.property-name",
        |t| t.syntax_property,
    ),
    ("variable, variable.parameter, variable.other", |t| {
        t.syntax_variable
    }),
    ("punctuation", |t| t.syntax_punctuation),
    ("markup.heading, entity.name.section", |t| t.syntax_function),
];

/// A highlighting theme whose colours are `t`'s code colours.
fn code_theme(t: &Tokens) -> Theme {
    let scopes = CODE_SCOPES
        .iter()
        .filter_map(|(scopes, color)| {
            Some(ThemeItem {
                scope: ScopeSelectors::from_str(scopes).ok()?,
                style: StyleModifier {
                    foreground: Some(code_color(color(t))),
                    background: None,
                    font_style: None,
                },
            })
        })
        .chain(
            ScopeSelectors::from_str("markup.bold")
                .ok()
                .map(|scope| ThemeItem {
                    scope,
                    style: StyleModifier {
                        foreground: None,
                        background: None,
                        font_style: Some(FontStyle::BOLD),
                    },
                }),
        )
        .collect();
    Theme {
        name: Some("Harlo".to_owned()),
        author: None,
        settings: ThemeSettings {
            foreground: Some(code_color(t.text_base)),
            ..ThemeSettings::default()
        },
        scopes,
    }
}

/// A theme colour as the highlighter's, without its alpha.
fn code_color(c: Rgba) -> Color {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=1 first, so the scaled value fits a u8"
    )]
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color {
        r: channel(c.r),
        g: channel(c.g),
        b: channel(c.b),
        a: 255,
    }
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// Pushes `text` escaped so Markdown shows it as written: punctuation is
/// escaped, and spaces at the line's start become no-break spaces so they
/// aren't dropped.
fn escape_into(out: &mut String, text: &str, leading: &mut bool) {
    for c in text.chars() {
        match c {
            ' ' if *leading => out.push('\u{a0}'),
            '\t' if *leading => out.push_str("\u{a0}\u{a0}\u{a0}\u{a0}"),
            '\t' => out.push_str("    "),
            c if c.is_ascii_punctuation() => {
                *leading = false;
                out.push('\\');
                out.push(c);
            }
            c => {
                *leading = false;
                out.push(c);
            }
        }
    }
}

/// Emphasizes bold text with the theme's strongest text color.
#[must_use]
pub fn painted(t: &Tokens, source: &str) -> String {
    inline(t, source, None)
}

/// Colors inline code while preserving its monospace formatting.
pub(crate) fn transcript(t: &Tokens, source: &str) -> String {
    inline(t, source, Some(t.syntax_function))
}

/// A line break within a paragraph, as Markdown.
const HARD_BREAK: &str = "\\\n";

fn inline(t: &Tokens, source: &str, code: Option<Rgba>) -> String {
    // Parser offsets refer to the original Markdown. Copy intervening runs
    // verbatim so links, emphasis and escaped punctuation still parse.
    let mut out = String::with_capacity(source.len());
    let mut from = 0;
    for (event, range) in Parser::new(source).into_offset_iter() {
        let (at, end, markup) = match event {
            Event::Start(Tag::Strong) => (range.start, range.start, font(t, t.text_strong)),
            Event::End(TagEnd::Strong) => (range.end, range.end, "</font>".to_owned()),
            Event::Code(_) => {
                let Some(tone) = code else { continue };
                (range.start, range.end, colored(t, tone, &source[range]))
            }
            // The window's own markup is tags too, and it draws none of a
            // text in which it meets one it doesn't know.
            Event::InlineHtml(tag) if is_break(&tag) => {
                (range.start, range.end, HARD_BREAK.to_owned())
            }
            Event::InlineHtml(tag) => (range.start, range.end, escaped(&tag)),
            Event::Html(line) => {
                let line = line.trim_end();
                let shown = if is_break(line) {
                    String::new()
                } else {
                    escaped(line)
                };
                (range.start, range.start + line.len(), shown)
            }
            _ => continue,
        };
        out.push_str(&source[from..at]);
        out.push_str(&markup);
        from = end;
    }
    out.push_str(&source[from..]);
    out
}

/// `text` in `color`, made readable, as markup the window draws.
#[must_use]
pub fn colored(t: &Tokens, color: Rgba, text: &str) -> String {
    format!("{}{text}</font>", font(t, color))
}

/// One line of `text` as markup the window draws, with the characters at
/// the places `marked` (counted in characters, ascending) in `color`, made
/// readable.
///
/// It's how a search shows which letters of a name it fell on. A line
/// break in `text` shows as a space.
#[must_use]
pub fn marked(t: &Tokens, text: &str, marked: &[usize], color: Rgba) -> String {
    let open = font(t, color);
    let mut out = String::with_capacity(text.len() + marked.len() * (open.len() + 7));
    let mut leading = true;
    let mut inside = false;
    let mut buffer = [0; 4];
    for (place, character) in text.chars().enumerate() {
        let is_marked = marked.binary_search(&place).is_ok();
        if is_marked != inside {
            out.push_str(if is_marked { &open } else { "</font>" });
            inside = is_marked;
        }
        let character = if character == '\n' { ' ' } else { character };
        escape_into(&mut out, character.encode_utf8(&mut buffer), &mut leading);
    }
    if inside {
        out.push_str("</font>");
    }
    out
}

/// The opening colour tag for `color`, made readable.
fn font(t: &Tokens, color: Rgba) -> String {
    format!("<font color=\"{}\">", hex(code_color(t.ink(color))))
}

/// `text` escaped so Markdown shows it as written, on one paragraph per line.
#[must_use]
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let start = out.len();
        let mut leading = true;
        escape_into(&mut out, line, &mut leading);
        if out.len() == start {
            out.push('\u{a0}');
        }
    }
    out
}

/// `text` as written, except that what sits between two backticks on one
/// line shows as code.
///
/// It's for what a person typed: nothing else of Markdown applies, so a
/// star stays a star, but a command they set in backticks reads as the
/// agent's answer shows it. Only single backticks pair up; a run of them,
/// such as a fence, stays as typed.
#[must_use]
pub fn escaped_with_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let start = out.len();
        let mut leading = true;
        let mut from = 0;
        for (open, close) in code_spans(line) {
            escape_into(&mut out, &line[from..open], &mut leading);
            // A code span's text is literal already: no escapes inside it.
            out.push_str(&line[open..=close]);
            leading = false;
            from = close + 1;
        }
        escape_into(&mut out, &line[from..], &mut leading);
        if out.len() == start {
            out.push('\u{a0}');
        }
    }
    out
}

/// Where `line`'s code spans open and close: pairs of single backticks
/// with something other than spaces between them.
fn code_spans(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let alone = |at: usize| {
        bytes[at] == b'`' && (at == 0 || bytes[at - 1] != b'`') && bytes.get(at + 1) != Some(&b'`')
    };
    let ticks: Vec<usize> = (0..bytes.len()).filter(|at| alone(*at)).collect();
    let mut spans = Vec::new();
    let mut at = 0;
    while let (Some(&open), Some(&close)) = (ticks.get(at), ticks.get(at + 1)) {
        if line[open + 1..close].trim().is_empty() {
            at += 1;
        } else {
            spans.push((open, close));
            at += 2;
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_keeps_what_would_start_a_block_on_its_own() {
        for (source, words) in [
            ("24. Reading a *file* once", "24. Reading a file once"),
            ("- 5", "- 5"),
            ("> 90%", "> 90%"),
            ("# of `runs`", "# of runs"),
            ("---", "---"),
            ("__Total__", "Total"),
            ("~~old~~ new", "old new"),
            ("", ""),
        ] {
            assert_eq!(plain_line(source).trim(), words, "{source:?}");
        }
        // The offsets are those of the words alone.
        let mut bold = Vec::new();
        plain_line_with("1. **Two** three", |event, at| {
            if matches!(
                event,
                Event::Start(Tag::Strong) | Event::End(TagEnd::Strong)
            ) {
                bold.push(at);
            }
        });
        assert_eq!(bold, [3, 6]);
    }

    #[test]
    fn what_a_person_set_in_backticks_shows_as_code_and_nothing_else_changes() {
        assert_eq!(
            escaped_with_code("Run `git log --oneline -3` *now*"),
            "Run `git log --oneline -3` \\*now\\*"
        );
        // Two spans on a line, and one that never closes.
        assert_eq!(
            escaped_with_code("`a` or `b*` and `c"),
            "`a` or `b*` and \\`c"
        );
        // An empty pair and a fence stay as typed.
        assert_eq!(escaped_with_code("`` and ` `"), "\\`\\` and \\` \\`");
        assert_eq!(escaped_with_code("```js"), "\\`\\`\\`js");
        // A span never crosses a line.
        assert_eq!(escaped_with_code("`a\nb`"), "\\`a\nb\\`");
        // What it leaves alone is what `escaped` gives.
        let plain = "  indented, with_underscores and a # mark\n\nlast";
        assert_eq!(escaped_with_code(plain), escaped(plain));
    }

    #[test]
    fn marked_letters_are_coloured_and_the_rest_shows_as_written() {
        let t = crate::theme::default_tokens();
        let markup = marked(
            &t,
            "Settings: *Appearance*",
            &[0, 2, 11, 12, 13],
            t.accent_base,
        );
        assert_eq!(markup.matches("<font color=").count(), 3, "{markup}");
        assert_eq!(markup.matches("</font>").count(), 3);
        // The stars are text, not emphasis.
        assert!(markup.contains("\\*"), "{markup}");
        let styled = slint::StyledText::from_markdown(&markup).expect("valid markup");
        assert_ne!(styled, slint::StyledText::default());
        // Nothing marked is the text alone.
        assert!(!marked(&t, "plain", &[], t.accent_base).contains("<font"));
    }

    #[test]
    fn answers_split_into_blocks() {
        let text = "Intro with `code`.\n\n## Plan\n\n- one\n- two\n\n```rust\nfn main() {}\n```\n\n> quoted\n\n---\n\n| a | bb |\n|---|---|\n| 1 | 2 |\n";
        let blocks = blocks(text);
        assert_eq!(
            blocks,
            vec![
                Block::Text("Intro with `code`.".into()),
                Block::Heading {
                    level: 2,
                    text: "Plan".into()
                },
                Block::List(vec![
                    ListItem {
                        depth: 0,
                        marker: "•".into(),
                        text: "one".into()
                    },
                    ListItem {
                        depth: 0,
                        marker: "•".into(),
                        text: "two".into()
                    },
                ]),
                Block::Code {
                    language: "rust".into(),
                    text: "fn main() {}".into()
                },
                Block::Quote("quoted".into()),
                Block::Rule,
                Block::Table(vec![
                    vec!["a".into(), "bb".into()],
                    vec!["1".into(), "2".into()]
                ]),
            ]
        );
        assert_eq!(
            aligned(&[vec!["a".into(), "bb".into()], vec!["1".into(), "2".into()]]),
            "a  bb\n─────\n1  2"
        );
    }

    /// Text with the constructs whose meaning what follows them can change.
    const TRICKY: &str = "Intro\n===\ntext `co\nde` *a\n\n- one\n  - two\n\n    in it\n\n   \
        three\n\n1. a\n2\n2. b\n\n    code\n\n    more\n\npara\n    lazy\n---\n\n| a | b |\n|---|---|\n\
        | 1 | `x\\|y` |\nafter\n\n> quote\nlazy\n> - in\n\n>\n\n~~~md\n```\n![no](x.png)\n~~~\n\
        ![pic](a b.png) ![pic](</a b.png>)\n\n  ```rust\n  fn a() {}\n\n  ```\n***\n<div>\n\nhtml\n\
        </div>\n\n<!-- c\n\nd -->\n\n[ref]: /url\n[ref] and arr[0]: x\n\n[last]: /there\n\n* * *\n+ \n\n  z\n\
        \n# h #\n#no\n## \n\tשלום 日本 👩‍👩‍👧\r\n\r\nend\n\n```py\nopen\n\nstill";

    #[test]
    fn a_growing_text_splits_as_the_whole_would_at_every_length() {
        // Pictures and definitions apart: with both, the whole is read again.
        for text in [TRICKY.replace("]:", "] "), TRICKY.replace("![", "[")] {
            // Letter by letter, and in pieces as they stream in.
            for step in [1, 3, 24] {
                let mut growing = Growing::default();
                let mut shown: Vec<Block> = Vec::new();
                let ends = text.char_indices().map(|(at, _)| at).step_by(step);
                for end in ends.chain([text.len()]) {
                    let text = &text[..end];
                    let (kept, fresh) = growing.follow(text);
                    shown.truncate(kept);
                    shown.extend(fresh);
                    assert_eq!(shown, blocks(text), "after {text:?}");
                }
                assert!(growing.settled > 20, "{growing:?}");
            }
        }
    }

    #[test]
    fn a_growing_text_that_changes_or_defines_its_pictures_is_read_whole() {
        let mut growing = Growing::default();
        let mut shown: Vec<Block> = Vec::new();
        for text in [
            "one\n\ntwo\n\nthree",
            "one\n\nother",
            "one\n\nother\n\nthree",
            "",
            "![a][pic]\n\ntwo\n\nthree",
            "![a][pic]\n\ntwo\n\nthree\n\n[pic]: there.png",
            "![a][pic]\n\ntwo\n\nthree\n\n[pic]: there.png\n\nfour",
        ] {
            let (kept, fresh) = growing.follow(text);
            shown.truncate(kept);
            shown.extend(fresh);
            assert_eq!(shown, blocks(text), "after {text:?}");
        }
    }

    #[test]
    fn a_picture_in_an_answer_reads_as_a_link_to_its_file() {
        let text = "![A blue cabin](generated/a.png)\n\nSaved as ![](<out/b c.png>).\n\n```md\n![kept](x.png)\n```\n";
        assert_eq!(
            blocks(text),
            vec![
                Block::Text("[A blue cabin](generated/a.png)".into()),
                Block::Text("Saved as [b c.png](<out/b c.png>).".into()),
                Block::Code {
                    language: "md".into(),
                    text: "![kept](x.png)".into()
                },
            ]
        );
    }

    #[test]
    fn a_tables_cells_keep_what_was_written() {
        let source = "| File | Change |\n|---|---|\n| `ledger/__main__.py` | Add `--csv`, or --tsv \\| both |\n| **new** `a \\| b` | \\| |\n";
        let [Block::Table(rows)] = &*blocks(source) else {
            panic!("one table");
        };
        assert_eq!(
            rows,
            &[
                vec!["File".to_owned(), "Change".to_owned()],
                vec![
                    "`ledger/__main__.py`".to_owned(),
                    "Add `--csv`, or --tsv | both".to_owned()
                ],
                vec!["**new** `a | b`".to_owned(), "|".to_owned()],
            ]
        );
        // Without pipes at its edges, a table reads the same way.
        let [Block::Table(bare)] = &*blocks("a | b\n---|---\n`x_y` | --z\n") else {
            panic!("one table");
        };
        assert_eq!(bare[1], ["`x_y`", "--z"]);
        // As words, the names and flags are still the ones written.
        assert_eq!(plain(&rows[1][0]).trim(), "ledger/__main__.py");
        assert_eq!(plain(&rows[1][1]).trim(), "Add --csv, or --tsv | both");
        assert_eq!(
            aligned(rows),
            "File                Change\n\
             ──────────────────────────────────────────────\n\
             ledger/__main__.py  Add --csv, or --tsv | both\n\
             new a | b           |"
        );
    }

    #[test]
    fn a_tasks_words_keep_what_looks_like_a_marker() {
        let blocks = blocks("- [ ] **Limits** — a\n- [x] *One*\n- [ ] 2. Two\n- **Bold**\n");
        let Block::List(items) = &blocks[0] else {
            panic!("a list");
        };
        let words: Vec<_> = items.iter().map(|item| item.text.as_str()).collect();
        assert_eq!(words, ["**Limits** — a", "*One*", "2. Two", "**Bold**"]);
    }

    #[test]
    fn lists_keep_their_nesting_and_numbers() {
        let blocks = blocks("- Steered\n- Commands\n  - and **files**\n\n3. Bump\n4. Tag\n");
        let items = |block: &Block| match block {
            Block::List(items) => items
                .iter()
                .map(|i| (i.depth, i.marker.clone(), i.text.clone()))
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        assert_eq!(
            items(&blocks[0]),
            [
                (0, "•".to_owned(), "Steered".to_owned()),
                (0, "•".to_owned(), "Commands".to_owned()),
                (1, "◦".to_owned(), "and **files**".to_owned()),
            ]
        );
        assert_eq!(
            items(&blocks[1]),
            [
                (0, "3.".to_owned(), "Bump".to_owned()),
                (0, "4.".to_owned(), "Tag".to_owned()),
            ]
        );
    }

    #[test]
    fn a_break_written_on_purpose_stays_and_a_wrapped_line_does_not() {
        let quote = |source: &str| match blocks(source).as_slice() {
            [Block::Quote(text)] => lines(text).trim().to_owned(),
            other => panic!("not one quote: {other:?}"),
        };
        assert_eq!(quote("> Clicked  \n> **Typed**: hi"), "Clicked\nTyped: hi");
        assert_eq!(quote("> Clicked\\\n> Typed"), "Clicked\nTyped");
        assert_eq!(quote("> Clicked\n> Typed"), "Clicked Typed");
        assert_eq!(quote("> One\n>\n> Two"), "One\n\nTwo");
        assert_eq!(quote("> Steps:\n> - a\n> - b"), "Steps:\n\n• a\n• b");
        assert_eq!(lines("a<br>b").trim(), "a\nb");
        // A notification is one run of words.
        assert_eq!(plain("a  \nb\n\nc").trim(), "a b c");
    }

    #[test]
    fn a_list_items_breaks_and_paragraphs_stay() {
        let words = |source: &str| match blocks(source).as_slice() {
            [Block::List(items)] => (items.iter())
                .map(|item| lines(&item.text).trim().to_owned())
                .collect::<Vec<_>>(),
            other => panic!("not one list: {other:?}"),
        };
        assert_eq!(words("- a  \n  b\n- c\n  d"), ["a\nb", "c d"]);
        assert_eq!(words("- a\\\n  b"), ["a\nb"]);
        assert_eq!(words("1. a\n\n   b\n   c\n2. d"), ["a\n\nb c", "d"]);
        assert_eq!(words("- a  \n  b\n  - c  \n    d"), ["a\nb", "c\nd"]);
    }

    /// A list item, its marker empty where it goes on after a block.
    fn item(depth: u8, marker: &str, text: &str) -> ListItem {
        ListItem {
            depth,
            marker: marker.to_owned(),
            text: text.to_owned(),
        }
    }

    fn within(depth: u8, block: Block) -> Block {
        Block::Within {
            depth,
            block: Box::new(block),
        }
    }

    fn code(language: &str, text: &str) -> Block {
        Block::Code {
            language: language.to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn words_after_a_nested_list_stay() {
        assert_eq!(
            blocks("- a\n  - b\n\n  after\n- c"),
            [Block::List(vec![
                item(0, "•", "a"),
                item(1, "◦", "b"),
                item(0, "", "after"),
                item(0, "•", "c"),
            ])]
        );
        // A list that starts an item isn't also the item's words.
        assert_eq!(
            blocks("- - x"),
            [Block::List(vec![item(0, "•", ""), item(1, "◦", "x")])]
        );
    }

    #[test]
    fn blocks_in_a_list_item_are_blocks_of_their_own() {
        // Its fence closed or not.
        for end in [
            "\n   ```\n   Then go.\n2. Next",
            "\n   ```\n\n   Then go.\n2. Next",
        ] {
            assert_eq!(
                blocks(&format!("1. Run:\n   ```sh\n   ls\n     -a{end}")),
                [
                    Block::List(vec![item(0, "1.", "Run:")]),
                    within(1, code("sh", "ls\n  -a")),
                    Block::List(vec![item(0, "", "Then go."), item(0, "2.", "Next")]),
                ]
            );
        }
        assert_eq!(
            blocks("- a\n\n  ```sh\n  ls"),
            [
                Block::List(vec![item(0, "•", "a")]),
                within(1, code("sh", "ls")),
            ]
        );
        assert_eq!(
            blocks("- a\n\n  | x | y |\n  |---|---|\n  | 1 | 2 |\n"),
            [
                Block::List(vec![item(0, "•", "a")]),
                within(
                    1,
                    Block::Table(vec![
                        vec!["x".into(), "y".into()],
                        vec!["1".into(), "2".into()]
                    ])
                ),
            ]
        );
        assert_eq!(
            blocks("- a\n  - b\n    > quoted\n    > more\n"),
            [
                Block::List(vec![item(0, "•", "a"), item(1, "◦", "b")]),
                within(2, Block::Quote("quoted\nmore".into())),
            ]
        );
        assert_eq!(
            blocks("- ## Title\n\n  words"),
            [Block::List(vec![
                item(0, "•", "**Title**"),
                item(0, "", "words")
            ])]
        );
    }

    #[test]
    fn a_quotes_lists_code_and_tables_show_as_such() {
        let quote = |source: &str| match blocks(source).as_slice() {
            [Block::Quote(text)] => lines(text).trim().to_owned(),
            other => panic!("not one quote: {other:?}"),
        };
        assert_eq!(
            quote("> - a\n> - b\n>   - c"),
            "• a\n• b\n\u{a0}\u{a0}\u{a0}\u{a0}◦ c"
        );
        assert_eq!(quote("> 1. a\n> 2. b"), "1. a\n2. b");
        assert_eq!(
            blocks("> Run:\n> ```sh\n> ls\n> ```\n> Then go."),
            [
                Block::Quote("Run:".into()),
                within(1, code("sh", "ls")),
                Block::Quote("Then go.".into()),
            ]
        );
        assert_eq!(
            blocks("> | x |\n> |---|\n> | 1 |"),
            [within(
                1,
                Block::Table(vec![vec!["x".into()], vec!["1".into()]])
            )]
        );
    }

    #[test]
    fn a_line_after_a_break_tag_starts_at_its_first_word() {
        assert_eq!(lines("a<br>\nb").trim(), "a\nb");
        assert_eq!(plain("a<br>\nb").trim(), "a b");
    }

    #[test]
    fn an_unclosed_fence_holds_the_rest() {
        let blocks = blocks("Look:\n\n```py\nprint(1)\nprint(2");
        assert_eq!(
            blocks.last(),
            Some(&Block::Code {
                language: "py".into(),
                text: "print(1)\nprint(2".into()
            })
        );
    }

    #[test]
    fn code_markup_parses_and_keeps_the_text() {
        let highlighter = Highlighter::new(&crate::theme::default_tokens());
        let code = "fn main() {\n    let x = a * b; // <tag> & `tick`\n\n}";
        let markup = highlighter.markup("rust", code);
        let styled = slint::StyledText::from_markdown(&markup).expect("valid markup");
        let shown = format!("{styled:?}");
        assert!(
            shown.contains("let x = a * b; // <tag> & `tick`"),
            "{shown}"
        );
        assert!(markup.contains("<font color="));
    }

    #[test]
    fn code_takes_the_themes_colours() {
        let dracula = harlo_core::theme::bundled()
            .into_iter()
            .find(|t| t.id == "dracula")
            .expect("dracula")
            .tokens();
        let mut highlighter = Highlighter::new(&crate::theme::default_tokens());
        assert!(highlighter.use_tokens(&dracula), "another theme");
        assert!(!highlighter.use_tokens(&dracula), "the same theme");
        let markup = highlighter.markup("rust", "fn main() { let s = \"hi\"; } // done");
        for (what, colour) in [
            ("keyword", dracula.syntax_keyword),
            ("string", dracula.syntax_string),
            ("comment", dracula.syntax_comment),
            ("function", dracula.syntax_function),
        ] {
            let colour = format!("<font color=\"{colour}\">");
            assert!(markup.contains(&colour), "{what} in {colour}: {markup}");
        }
    }

    #[test]
    fn only_bold_text_takes_a_colour_the_strongest_text() {
        let t = crate::theme::default_tokens();
        let source = "Plain, `code`, **bold with `code`**, *italic* and ***both***.";
        let markup = painted(&t, source);
        let strong = font(&t, t.text_strong);
        assert!(
            markup.contains(&format!("{strong}**bold with `code`**</font>")),
            "bold, with its code left to the code font: {markup}"
        );
        assert!(
            markup.contains("Plain, `code`, "),
            "code keeps the text's colour: {markup}"
        );
        assert!(
            markup.contains(&format!("*{strong}**both**</font>*")),
            "bold italics: {markup}"
        );
        assert_eq!(
            markup.matches("<font").count(),
            2,
            "nothing else is coloured: {markup}"
        );
        let styled = slint::StyledText::from_markdown(&markup).expect("valid markup");
        let shown = format!("{styled:?}");
        assert!(
            shown.contains("bold with code"),
            "the text is kept: {shown}"
        );
        assert_eq!(painted(&t, "no spans here"), "no spans here");
    }

    #[test]
    fn transcript_code_stays_literal_inside_emphasis_and_links() {
        let t = crate::theme::default_tokens();
        let markup = transcript(&t, "**Run `a_b <c> *d*`** or [`x`](https://example.org)");
        assert!(markup.contains("`a_b <c> *d*`"));
        assert!(markup.contains("`x`"));
        assert_eq!(markup.matches(&font(&t, t.syntax_function)).count(), 2);
        let styled = slint::StyledText::from_markdown(&markup).expect("valid markup");
        let shown = format!("{styled:?}");
        assert!(shown.contains("Run a_b <c> *d* or x"), "{shown}");
        assert!(shown.contains("https://example.org"), "{shown}");
    }

    #[test]
    fn a_tag_in_an_answer_is_a_word_like_the_rest() {
        let t = crate::theme::default_tokens();
        for (source, words) in [
            (
                "It takes a `Vec<T>` and a Vec<T> too.",
                "It takes a Vec<T> and a Vec<T> too.",
            ),
            ("Press <kbd>F1</kbd>, **now**.", "Press <kbd>F1</kbd>, now."),
            ("<div>\nHello\n</div>", "<div>\nHello\n</div>"),
            ("one<br>two", "one\ntwo"),
        ] {
            assert_eq!(lines(source).trim(), words);
            let markup = transcript(&t, source);
            assert!(
                slint::StyledText::from_markdown(&markup).is_ok(),
                "{markup}"
            );
        }
        assert_eq!(
            plain("a Vec<T>\n\n<b>\nbold\n</b>").trim(),
            "a Vec<T> <b> bold </b>"
        );
    }

    #[test]
    fn escaped_text_shows_as_written() {
        let styled = slint::StyledText::from_markdown(&escaped("# not a heading\n  *x* <b>"))
            .expect("valid");
        let shown = format!("{styled:?}");
        assert!(shown.contains("# not a heading"), "{shown}");
        assert!(shown.contains("*x* <b>"), "{shown}");
    }
}
