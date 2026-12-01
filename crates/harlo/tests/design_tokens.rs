//! The UI takes its design values from the tokens in `ui/theme.slint`.
//!
//! This reads every other `.slint` file and counts the values written out
//! in it: colours, durations, text sizes, corner radii, shadow sizes and
//! other lengths. Two kinds are never allowed: a colour, and a duration in
//! an `animate` block (the motion setting couldn't reach it). The rest are
//! lengths measured from the design, and `design_tokens.baseline` records
//! how many each file has. The count of a file may fall but never rise, so
//! new layout uses the tokens.
//!
//! A line that must keep its value says why and ends in
//! `// token-lint: allow`. Run with `HARLO_WRITE_TOKEN_BASELINE=1` to write
//! the baseline again after replacing values with tokens.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The file the tokens live in, which may hold any value.
const TOKENS: &str = "theme.slint";

/// What lets a line keep a value written out.
const ALLOW: &str = "token-lint: allow";

/// A kind of value written out in a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A colour, such as `#1e1e2e`.
    Color,
    /// A duration in an `animate` block.
    Animation,
    /// Any other duration, such as a timer's interval.
    Duration,
    /// A text size.
    FontSize,
    /// A corner radius.
    Radius,
    /// A shadow's offset or blur.
    Shadow,
    /// Any other length.
    Length,
}

impl Kind {
    /// The kind's name in the baseline.
    fn name(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Animation => "animation",
            Self::Duration => "duration",
            Self::FontSize => "font-size",
            Self::Radius => "radius",
            Self::Shadow => "shadow",
            Self::Length => "length",
        }
    }

    /// Whether no component may hold one at all.
    fn forbidden(self) -> bool {
        matches!(self, Self::Color | Self::Animation)
    }
}

/// A value written out: where, what kind, and the line it is on.
#[derive(Debug)]
struct Finding {
    file: String,
    line: usize,
    kind: Kind,
    text: String,
}

/// The folder of the UI's `.slint` files.
fn ui() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ui")
}

/// Where the baseline is kept.
fn baseline_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/design_tokens.baseline")
}

/// `line` without its strings' contents and its `//` comment.
fn code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => {
                    quoted = false;
                    out.push('"');
                }
                _ => {}
            }
        } else if c == '"' {
            quoted = true;
            out.push('"');
        } else if c == '/' && chars.peek() == Some(&'/') {
            break;
        } else {
            out.push(c);
        }
    }
    out
}

/// The property a line sets, such as `font-size`, if it sets one.
fn property(code: &str) -> Option<&str> {
    let (name, _) = code.trim_start().split_once(':')?;
    let named = !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '-');
    named.then_some(name)
}

/// How many colours `code` writes out: `#` and three to eight hex digits.
fn colors(code: &str) -> usize {
    code.match_indices('#')
        .filter(|(at, _)| {
            let rest = &code[at + 1..];
            let digits = rest.chars().take_while(char::is_ascii_hexdigit).count();
            let ends = !rest[digits..].starts_with(|c: char| c.is_ascii_alphanumeric());
            (3..=8).contains(&digits) && ends
        })
        .count()
}

/// How many numbers other than zero `code` writes with `unit` after them.
fn with_unit(code: &str, unit: &str) -> usize {
    let bytes = code.as_bytes();
    code.match_indices(unit)
        .filter(|(at, _)| {
            let after = &code[at + unit.len()..];
            if after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-') {
                return false;
            }
            let start = bytes[..*at]
                .iter()
                .rposition(|b| !(b.is_ascii_digit() || *b == b'.'))
                .map_or(0, |i| i + 1);
            let number = &code[start..*at];
            // Part of a name, such as `x2px`, is no number.
            let named =
                start > 0 && (bytes[start - 1].is_ascii_alphabetic() || bytes[start - 1] == b'-');
            !named && number.parse::<f64>().is_ok_and(|n| n != 0.0)
        })
        .count()
}

/// Every value written out in the UI's components.
fn findings() -> Vec<Finding> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(ui())
        .expect("the UI's folder")
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "slint"))
        .filter(|path| path.file_name().is_some_and(|name| name != TOKENS))
        .collect();
    files.sort();
    let mut found = Vec::new();
    for path in files {
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a file's name")
            .to_owned();
        let text = std::fs::read_to_string(&path).expect("a UI file");
        let mut animating = false;
        for (index, line) in text.lines().enumerate() {
            if line.contains(ALLOW) {
                continue;
            }
            let code = code(line);
            // An `animate` block may run over several lines.
            let in_animate = animating || code.contains("animate ");
            animating = in_animate && !code.contains('}');
            let mut note = |kind: Kind, count: usize| {
                found.extend((0..count).map(|_| Finding {
                    file: file.clone(),
                    line: index + 1,
                    kind,
                    text: line.trim().to_owned(),
                }));
            };
            note(Kind::Color, colors(&code));
            let durations = with_unit(&code, "ms");
            note(
                if in_animate {
                    Kind::Animation
                } else {
                    Kind::Duration
                },
                durations,
            );
            let lengths = with_unit(&code, "px");
            let kind = match property(&code) {
                Some("font-size") => Kind::FontSize,
                Some("border-radius") => Kind::Radius,
                Some(name) if name.starts_with("drop-shadow") => Kind::Shadow,
                _ => Kind::Length,
            };
            note(kind, lengths);
        }
    }
    found
}

/// How many of each kind each file holds.
fn counts(found: &[Finding]) -> BTreeMap<(String, &'static str), usize> {
    let mut counts = BTreeMap::new();
    for finding in found.iter().filter(|f| !f.kind.forbidden()) {
        *counts
            .entry((finding.file.clone(), finding.kind.name()))
            .or_insert(0) += 1;
    }
    counts
}

/// The baseline: `file kind count` a line.
fn baseline() -> BTreeMap<(String, String), usize> {
    let text = std::fs::read_to_string(baseline_file())
        .expect("the baseline; write it with HARLO_WRITE_TOKEN_BASELINE=1");
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let mut parts = line.split_whitespace();
            let mut next = || parts.next().expect("file, kind and count");
            let (file, kind, count) = (next(), next(), next());
            (
                (file.to_owned(), kind.to_owned()),
                count.parse().expect("a count"),
            )
        })
        .collect()
}

#[test]
fn components_hold_no_colours_and_no_animation_times() {
    let found = findings();
    let mut report = String::new();
    for finding in found.iter().filter(|f| f.kind.forbidden()) {
        let _ = writeln!(
            report,
            "{}:{}: a {} written out: {}",
            finding.file,
            finding.line,
            finding.kind.name(),
            finding.text
        );
    }
    assert!(
        report.is_empty(),
        "take these from Theme and Motion in ui/theme.slint:\n{report}"
    );
}

#[test]
fn written_out_lengths_never_grow_in_number() {
    let found = findings();
    let now = counts(&found);
    if std::env::var_os("HARLO_WRITE_TOKEN_BASELINE").is_some() {
        let mut text = String::from(
            "# Design values written out in ui/*.slint, by file and kind: see tests/design_tokens.rs.\n\
             # A count may fall, never rise. Written with HARLO_WRITE_TOKEN_BASELINE=1.\n",
        );
        for ((file, kind), count) in &now {
            let _ = writeln!(text, "{file} {kind} {count}");
        }
        std::fs::write(baseline_file(), text).expect("the baseline written");
        return;
    }
    let before = baseline();
    let mut grown = String::new();
    for ((file, kind), count) in &now {
        let allowed = before
            .get(&(file.clone(), (*kind).to_owned()))
            .copied()
            .unwrap_or(0);
        if *count > allowed {
            let _ = writeln!(
                grown,
                "{file}: {count} {kind} values written out, {allowed} allowed"
            );
        }
    }
    assert!(
        grown.is_empty(),
        "new layout takes its values from Size, Space, Elevation and Motion in ui/theme.slint:\n{grown}"
    );
    let mut fallen = String::new();
    for ((file, kind), allowed) in &before {
        let count = now
            .get(&(file.clone(), kind.as_str()))
            .copied()
            .unwrap_or(0);
        if count < *allowed {
            let _ = writeln!(fallen, "{file} {kind}: {allowed} recorded, {count} now");
        }
    }
    assert!(
        fallen.is_empty(),
        "fewer values are written out than recorded; keep the gain with \
         HARLO_WRITE_TOKEN_BASELINE=1:\n{fallen}"
    );
}

#[test]
fn the_check_finds_what_it_looks_for() {
    assert_eq!(colors("background: #1e1e2e;"), 1);
    assert_eq!(colors("color: #fff; border-color: #ffffff80;"), 2);
    assert_eq!(colors("text: \"\";"), 0);
    assert_eq!(colors(&code("text: \"#123456\"; // #abcdef")), 0);
    assert_eq!(with_unit("width: 12px; height: 0px;", "px"), 1);
    assert_eq!(with_unit("x: parent.width - 3.5px;", "px"), 1);
    assert_eq!(with_unit("width: Size.rail;", "px"), 0);
    assert_eq!(with_unit("duration: 120ms;", "ms"), 1);
    assert_eq!(with_unit("duration: Motion.quick; delay: 0ms;", "ms"), 0);
    assert_eq!(property("    font-size: 12px;"), Some("font-size"));
    assert_eq!(property("    Text {"), None);
}
