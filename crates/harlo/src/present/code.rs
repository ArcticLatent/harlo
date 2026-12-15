//! The editor's colours, in pieces of some lines each.
//!
//! An edit colours again only the piece it fell in, and those after it whose
//! colours it changes, such as when it opens a comment. The rest keep what
//! they had, and the window lays out only the pieces in view.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::rc::Rc;

use harlo_core::theme::Tokens;
use slint::{Model as _, StyledText, VecModel};

use super::offset;
use crate::markdown::{CodeState, Highlighter, escaped};
use crate::ui::{CodePiece, State};

/// How many lines a piece is made with.
const LINES: usize = 64;

/// The most lines a piece keeps before it's split.
const MOST: usize = LINES + LINES / 2;

/// The most a file can hold and still be coloured as it's typed in.
const COLOURED_BYTES: usize = 256 * 1024;

/// Some whole lines of the text.
struct Piece {
    /// The lines, without the last one's break.
    source: String,
    lines: usize,
    /// Where colouring stood before its first line.
    before: Option<CodeState>,
}

/// How the pieces were coloured; another way colours them all again.
#[derive(PartialEq)]
struct Way {
    language: String,
    /// `None` leaves the text plain.
    tokens: Option<Tokens>,
}

/// The text the editor shows, coloured.
pub(super) struct Code {
    pieces: Vec<Piece>,
    way: Option<Way>,
    rows: Rc<VecModel<CodePiece>>,
}

/// What an edit left of the pieces.
struct Kept<'a> {
    /// How many at the start are as they were.
    first: usize,
    /// The lines between, if any.
    between: Option<&'a str>,
    /// How many at the end are as they were.
    last: usize,
}

impl Code {
    /// Gives the window the pieces' list.
    pub fn new(state: &State<'_>) -> Self {
        let rows = Rc::new(VecModel::default());
        state.set_editor_pieces(Rc::clone(&rows).into());
        Self {
            pieces: Vec::new(),
            way: None,
            rows,
        }
    }

    /// Shows `source`, coloured for the language `path` names; plain when
    /// it's large, or has tabs, whose width the coloured copy can't match.
    ///
    /// Returns how many pieces it coloured.
    pub fn show(&mut self, source: &str, path: &str, highlighter: &Highlighter) -> usize {
        let plain = source.len() > COLOURED_BYTES || source.contains('\t');
        let way = Way {
            language: path
                .rsplit_once('.')
                .map_or("", |(_, extension)| extension)
                .to_owned(),
            tokens: (!plain).then(|| *highlighter.tokens()),
        };
        if self.way.as_ref() != Some(&way) {
            self.pieces.clear();
            self.rows.clear();
            self.way = Some(way);
        }
        let kept = self.kept(source);
        let old = self.pieces.len() - kept.first - kept.last;
        let new: Vec<Piece> = kept.between.map(split).unwrap_or_default();
        if old == 0 && new.is_empty() {
            return 0;
        }
        self.replace(kept.first, old, new, highlighter)
    }

    /// Which pieces `source` still has, at its start and its end.
    fn kept<'a>(&self, source: &'a str) -> Kept<'a> {
        let mut first = 0;
        let mut rest = Some(source);
        while let (Some(text), Some(piece)) = (rest, self.pieces.get(first)) {
            let Some(after) = text.strip_prefix(piece.source.as_str()) else {
                break;
            };
            rest = match after.strip_prefix('\n') {
                Some(after) => Some(after),
                None if after.is_empty() => None,
                None => break,
            };
            first += 1;
        }
        let mut last = 0;
        while let Some(text) = rest
            && let Some(piece) = self.pieces[first..].iter().nth_back(last)
            && let Some(before) = text.strip_suffix(piece.source.as_str())
        {
            let more = match before.strip_suffix('\n') {
                Some(before) => Some(before),
                None if before.is_empty() => None,
                None => break,
            };
            // A few lines of their own would leave ever smaller pieces.
            if more.is_some_and(|text| text.split('\n').nth(LINES / 4).is_none())
                && piece.lines < MOST
            {
                break;
            }
            rest = more;
            last += 1;
        }
        Kept {
            first,
            between: rest,
            last,
        }
    }

    /// Puts `new` in place of the `old` pieces from `at` on, coloured, and
    /// colours on as far as that changes anything.
    fn replace(
        &mut self,
        at: usize,
        old: usize,
        new: Vec<Piece>,
        highlighter: &Highlighter,
    ) -> usize {
        // Where colouring stands before the first of them.
        let mut state = self
            .pieces
            .get(at)
            .map_or_else(|| self.end(at, highlighter), |piece| piece.before.clone());
        let made = new.len();
        self.pieces.splice(at..at + old, new);
        for _ in made..old {
            self.rows.remove(at);
        }
        for _ in old..made {
            self.rows.insert(at, CodePiece::default());
        }
        let mut line = self.pieces[..at].iter().map(|piece| piece.lines).sum();
        let mut coloured = 0;
        let mut open = true;
        for index in at..self.pieces.len() {
            let piece = &mut self.pieces[index];
            let first = offset(line);
            line += piece.lines;
            open = open && (index < at + made || piece.before != state);
            if open {
                piece.before.clone_from(&state);
                let text = colour(piece, self.way.as_ref(), &mut state, highlighter);
                coloured += 1;
                let row = CodePiece {
                    first,
                    lines: offset(piece.lines),
                    numbers: numbers(line - piece.lines, piece.lines).into(),
                    text,
                };
                self.rows.set_row_data(index, row);
            } else if let Some(mut row) = self.rows.row_data(index) {
                if row.first == first {
                    break;
                }
                row.first = first;
                row.numbers = numbers(line - piece.lines, piece.lines).into();
                self.rows.set_row_data(index, row);
            }
        }
        coloured
    }

    /// Where colouring stands after the piece before `at`, the last one.
    fn end(&self, at: usize, highlighter: &Highlighter) -> Option<CodeState> {
        let piece = self.pieces.get(at.checked_sub(1)?)?;
        let mut state = piece.before.clone();
        let way = self.way.as_ref().filter(|way| way.tokens.is_some())?;
        let _ = highlighter.markup_from(&way.language, &mut state, &piece.source);
        state
    }
}

/// `text`'s lines in pieces.
fn split(text: &str) -> Vec<Piece> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::with_capacity(lines.len() / LINES + 1);
    let mut rest = lines.as_slice();
    while !rest.is_empty() {
        let count = if rest.len() > MOST { LINES } else { rest.len() };
        let (piece, after) = rest.split_at(count);
        out.push(Piece {
            source: piece.join("\n"),
            lines: count,
            before: None,
        });
        rest = after;
    }
    out
}

fn colour(
    piece: &Piece,
    way: Option<&Way>,
    state: &mut Option<CodeState>,
    highlighter: &Highlighter,
) -> StyledText {
    let markup = match way {
        Some(way) if way.tokens.is_some() => {
            highlighter.markup_from(&way.language, state, &piece.source)
        }
        _ => escaped(&piece.source),
    };
    StyledText::from_markdown(&markup)
        .unwrap_or_else(|_| StyledText::from_plain_text(&piece.source))
}

/// The numbers of `lines` lines after the first `before`, one a line.
fn numbers(before: usize, lines: usize) -> String {
    let mut out = String::with_capacity(lines * 5);
    for n in before + 1..=before + lines {
        if n > before + 1 {
            out.push('\n');
        }
        let _ = write!(out, "{n}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pieces without a window, coloured with the default theme.
    fn code() -> (Code, Highlighter) {
        let code = Code {
            pieces: Vec::new(),
            way: None,
            rows: Rc::new(VecModel::default()),
        };
        (code, Highlighter::new(&crate::theme::default_tokens()))
    }

    /// Whether `code` is what showing `source` afresh gives, its text and
    /// line numbers included.
    fn check(code: &Code, source: &str, path: &str, highlighter: &Highlighter) {
        let joined: Vec<&str> = code.pieces.iter().map(|p| p.source.as_str()).collect();
        assert_eq!(joined.join("\n"), source);
        let mut line = 0;
        let mut state = None;
        assert_eq!(code.rows.row_count(), code.pieces.len());
        for (piece, row) in code.pieces.iter().zip(code.rows.iter()) {
            assert_eq!(piece.before, state, "before line {line}");
            assert_eq!(
                row.text,
                colour(piece, code.way.as_ref(), &mut state, highlighter)
            );
            assert_eq!(usize::try_from(row.first), Ok(line));
            assert_eq!(row.numbers, numbers(line, piece.lines));
            assert_eq!(piece.lines, piece.source.split('\n').count());
            line += piece.lines;
        }
        assert_eq!(line, source.split('\n').count());
        assert!(path.ends_with(&code.way.as_ref().expect("shown").language));
    }

    fn program(lines: usize) -> Vec<String> {
        (0..lines)
            .map(|n| match n % 4 {
                0 => format!("fn part_{n}() -> usize {{"),
                1 => format!("    let text = \"line {n}\"; // words"),
                2 => "    text.len()".to_owned(),
                _ => "}".to_owned(),
            })
            .collect()
    }

    #[test]
    fn an_edit_colours_only_its_piece_until_it_opens_a_comment() {
        let (mut code, h) = code();
        let mut lines = program(1000);
        let all = code.show(&lines.join("\n"), "a.rs", &h);
        assert_eq!(all, code.pieces.len());
        assert_eq!(code.show(&lines.join("\n"), "a.rs", &h), 0, "unchanged");

        lines[500].push_str(" // typed");
        assert_eq!(code.show(&lines.join("\n"), "a.rs", &h), 1);
        check(&code, &lines.join("\n"), "a.rs", &h);

        // Everything after it is a comment now, then no longer.
        lines[500].push_str(" /*");
        lines[500] = lines[500].replace("// typed", "");
        assert!(code.show(&lines.join("\n"), "a.rs", &h) > 5);
        check(&code, &lines.join("\n"), "a.rs", &h);
        lines[500].push_str(" */");
        assert!(code.show(&lines.join("\n"), "a.rs", &h) > 5);
        check(&code, &lines.join("\n"), "a.rs", &h);
    }

    #[test]
    fn any_edit_gives_what_opening_the_result_would() {
        let (mut code, h) = code();
        let mut lines = program(400);
        code.show(&lines.join("\n"), "a.rs", &h);
        // A fixed walk: lines in, lines out, at the ends and in between.
        let mut at = 7_usize;
        for step in 0..120_usize {
            at = (at * 31 + step) % (lines.len() + 1);
            match step % 6 {
                0 => lines.insert(at, "    /* opened".into()),
                1 => lines.insert(0, String::new()),
                2 => lines.push("closed */ let x = 1;".into()),
                3 => {
                    let to = (at + step).min(lines.len());
                    lines.drain(at.min(to)..to);
                }
                4 => lines.splice(at..at, program(step)).for_each(drop),
                _ => {
                    lines.pop();
                }
            }
            if lines.is_empty() {
                lines.push(String::new());
            }
            let source = lines.join("\n");
            code.show(&source, "a.rs", &h);
            check(&code, &source, "a.rs", &h);
        }
        for source in ["", "\n", "one", "one\n", "\none", "one\none", ""] {
            code.show(source, "a.rs", &h);
            check(&code, source, "a.rs", &h);
        }
    }

    #[test]
    fn another_language_or_theme_and_large_text_colour_it_all_again() {
        let (mut code, mut h) = code();
        let source = program(300).join("\n");
        let all = code.show(&source, "a.rs", &h);
        assert_eq!(code.show(&source, "a.py", &h), all);
        let mut tokens = *h.tokens();
        tokens.syntax_comment = tokens.syntax_string;
        assert!(h.use_tokens(&tokens));
        assert_eq!(code.show(&source, "a.py", &h), all);
        check(&code, &source, "a.py", &h);

        let large = program(20_000).join("\n");
        assert!(large.len() > COLOURED_BYTES);
        code.show(&large, "a.rs", &h);
        assert!(code.pieces.iter().all(|piece| piece.before.is_none()));
        let edited = large.replacen("part_4000", "part_x", 1);
        assert_eq!(code.show(&edited, "a.rs", &h), 1);
    }
}
