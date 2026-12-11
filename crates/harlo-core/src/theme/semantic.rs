//! Harlo's themes: every colour named by what it is for.
//!
//! # A Harlo theme
//!
//! A theme is one JSON file (comments and trailing commas are allowed):
//!
//! ```json
//! {
//!   "id": "catppuccin-mocha",
//!   "name": "Catppuccin Mocha",
//!   "author": "Harlo, on the Catppuccin palette",
//!   "appearance": "dark",
//!   "palette": { "base": "#1e1e2e", "mauve": "#cba6f7" },
//!   "colors": { "workspace": "$base", "item.selected": "$mauve/18" },
//!   "syntax": { "keyword": "$mauve" },
//!   "terminal": { "red": "#f38ba8", "bright_red": "#f37799" }
//! }
//! ```
//!
//! `colors` names Harlo's own surfaces, text and marks: the workspace, the
//! sidebar, the composer, a user's message, a menu, an item under the
//! pointer, muted text, a field's outline, an added line. [`keys`] lists
//! them all. `syntax` colours code and `terminal` holds the sixteen ANSI
//! colours; neither is ever taken from the other colours.
//!
//! A colour is `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, or one of the
//! file's own `palette` by name: `$mauve`, or `$mauve/18` for it at 18%
//! opacity. The palette is only a way to write a theme: a colour said once
//! and used by name.
//!
//! The bundled themes are complete: each gives every colour but the few
//! that [`keys`] marks as optional, and a test checks that none of what
//! they give has to be moved to read.
//!
//! # Other editors' theme files
//!
//! A file in the Zed editor's theme format (a family: `name`, `author` and
//! `themes`, each with a `style` of roles such as `editor.background`, as
//! published at <https://zed.dev/schema/themes/v0.2.0.json>) is read too.
//! Each role sets the colour of Harlo's it stands for; roles Harlo has no
//! use for are ignored, and a value that isn't a colour counts as not
//! given. Such a style may also give any of Harlo's own colours as `harlo.`
//! and its key, such as `"harlo.composer"`.
//!
//! | Harlo | Role, in order of preference |
//! |---|---|
//! | workspace | `editor.background`, `background` |
//! | sidebar | `panel.background`, `surface.background`, `background` |
//! | card | `surface.background`, `elevated_surface.background` |
//! | well | `editor.subheader.background`, `surface.background`, `element.background`, `panel.background`: the first that differs from the workspace |
//! | composer, menu, dialog | `elevated_surface.background`, `surface.background` |
//! | chip, control | `element.background` |
//! | item.hover, .pressed, .selected | `ghost_element.hover`, `.active`, `.selected` (then `element.`) |
//! | text, text.muted, text.faint | `text`, `text.muted`, `text.placeholder` (then `text.disabled`) |
//! | icon, icon.muted | `icon`, `icon.muted` |
//! | border, border.subtle, focus | `border`, `border.variant`, `border.focused` |
//! | accent | `text.accent`, `icon.accent`, `border.focused`, the first of `accents` |
//! | success, warning, error, info | the roles of those names |
//! | diff.added, diff.removed | `created`, `deleted` |
//! | syntax, terminal | `syntax`, `terminal.ansi.*` |
//!
//! # One resolver
//!
//! Whatever a theme was read from, it is the colours it gives, by token,
//! and [`Scheme::tokens_with`] resolves them the same way:
//!
//! 1. A colour the theme gives is used.
//! 2. One it doesn't give is made from the ones nearest to it in meaning,
//!    always the same way: muted text from the text and the workspace, an
//!    outline from the text, a state's wash from the text. Only a file
//!    that leaves colours out gets these.
//! 3. Text, icons, the focus outline and a control's boundary are checked
//!    against what Harlo draws them on. One that falls short of its minimum
//!    (4.5:1 for text, 3:1 for what is seen without reading; higher with
//!    more contrast) is moved only as far as it must be: text towards the
//!    stronger text, a colour along its own lightness with its hue kept. A
//!    state's wash that takes the theme's own text under its minimum is
//!    thinned, its colour kept. [`corrections`] lists what was moved.
//!
//! Surfaces, code and the terminal are never moved; with more contrast only
//! code comments are. The code and terminal colours Harlo makes for a theme
//! that leaves them out are made last, from the text and status colours as
//! moved, so they read wherever those do.
//!
//! A translucent surface in another editor's file is laid over what is
//! under it and kept opaque; a state's wash stays translucent, and the
//! window lays it over the item's surface.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use jsonc_parser::ParseOptions;
use serde::Deserialize;
use serde_json::Value;

use super::{
    ACTIVE_WASH, CONTROL_CONTRAST, CONTROL_FILL, Contrast, DiffColors, FIELD_FILL, FILL_HOVER,
    FOCUS_CONTRAST, HOVER_WASH, LIGHT_SHADE, Look, MOST_CONTRAST, Mode, Needs, PROMPT_TINT, Rgba,
    SCRIM, SELECTED_WASH, SHADOW, SHADOW_WEAK, SPARE, STANDARD, SWITCH_CONTRAST, Scheme,
    ThemeError, Tokens, WEAK_FILL, WELL_STEP, grounds, legible, on, readable, shifted, toned,
    washed,
};

/// The bundled themes, each a complete Harlo theme: Harlo's dark and light
/// ones first.
const BUNDLED: [&str; 40] = [
    include_str!("../../themes/native/harlo-dark.json"),
    include_str!("../../themes/native/harlo-light.json"),
    include_str!("../../themes/native/ayu-dark.json"),
    include_str!("../../themes/native/ayu-light.json"),
    include_str!("../../themes/native/ayu-mirage.json"),
    include_str!("../../themes/native/catppuccin-frappe.json"),
    include_str!("../../themes/native/catppuccin-latte.json"),
    include_str!("../../themes/native/catppuccin-macchiato.json"),
    include_str!("../../themes/native/catppuccin-mocha.json"),
    include_str!("../../themes/native/dayfox.json"),
    include_str!("../../themes/native/dracula.json"),
    include_str!("../../themes/native/everforest-dark-medium.json"),
    include_str!("../../themes/native/everforest-light-medium.json"),
    include_str!("../../themes/native/flexoki-dark.json"),
    include_str!("../../themes/native/flexoki-light.json"),
    include_str!("../../themes/native/github.json"),
    include_str!("../../themes/native/github-dark.json"),
    include_str!("../../themes/native/github-dark-dimmed.json"),
    include_str!("../../themes/native/gruvbox-dark-medium.json"),
    include_str!("../../themes/native/gruvbox-light-medium.json"),
    include_str!("../../themes/native/kanagawa.json"),
    include_str!("../../themes/native/kanagawa-dragon.json"),
    include_str!("../../themes/native/material.json"),
    include_str!("../../themes/native/material-lighter.json"),
    include_str!("../../themes/native/material-palenight.json"),
    include_str!("../../themes/native/monokai.json"),
    include_str!("../../themes/native/nightfox.json"),
    include_str!("../../themes/native/nord.json"),
    include_str!("../../themes/native/nord-light.json"),
    include_str!("../../themes/native/one-light.json"),
    include_str!("../../themes/native/onedark.json"),
    include_str!("../../themes/native/rose-pine.json"),
    include_str!("../../themes/native/rose-pine-dawn.json"),
    include_str!("../../themes/native/rose-pine-moon.json"),
    include_str!("../../themes/native/solarized-dark.json"),
    include_str!("../../themes/native/solarized-light.json"),
    include_str!("../../themes/native/tokyo-night-dark.json"),
    include_str!("../../themes/native/tokyo-night-light.json"),
    include_str!("../../themes/native/tokyo-night-moon.json"),
    include_str!("../../themes/native/tokyo-night-storm.json"),
];

/// Whose palettes the bundled themes take as a reference, with their
/// notices and licence, for the app's About.
pub const CREDITS: &str = include_str!("../../themes/native/CREDITS");

/// What an imported theme's id starts with.
pub const IMPORTED_PREFIX: &str = "imported-";

/// What marks one of Harlo's own colours in another editor's style, before
/// its key.
const OWN_PREFIX: &str = "harlo.";

/// The colour of an added line where blue and orange stand for green and
/// red. A theme gives it; no part of the window takes it by this name.
const ALT_ADDED: &str = "diff-alt-added";

/// The colour of a removed line there. See [`ALT_ADDED`].
const ALT_REMOVED: &str = "diff-alt-removed";

/// A key of a theme's `colors`: its name, the tokens it sets, and whether
/// a complete theme must give it.
type Key = (&'static str, &'static [&'static str], bool);

/// Every key of a theme's `colors`.
const KEYS: &[Key] = &[
    // Surfaces.
    ("workspace", &["background-base"], true),
    ("sidebar", &["background-stronger"], true),
    ("well", &["surface-inset-base"], true),
    ("card", &["surface-raised-base"], true),
    ("chip", &["surface-raised-strong"], true),
    ("composer", &["surface-composer"], true),
    ("dialog", &["surface-dialog"], true),
    ("menu", &["surface-menu"], true),
    ("field", &["surface-field"], true),
    ("control", &["surface-control"], true),
    ("switch.off", &["surface-switch"], true),
    ("message.user", &["surface-prompt"], true),
    // An item's states.
    ("item.hover", &["surface-base-hover"], true),
    ("item.pressed", &["surface-base-active"], true),
    ("item.selected", &["surface-selected"], true),
    // The main action's fill, and an option turned on.
    ("primary", &["surface-brand-base"], true),
    ("primary.hover", &["surface-brand-hover"], true),
    ("primary.foreground", &["text-on-brand-base"], true),
    ("accent", &["surface-interactive-base"], true),
    ("accent.hover", &["surface-interactive-hover"], true),
    ("accent.foreground", &["text-on-interactive-base"], true),
    ("accent.subtle", &["surface-interactive-weak"], true),
    // Outlines.
    ("border.faint", &["border-weaker-base"], true),
    ("border.subtle", &["border-weak-base"], true),
    ("border", &["border-base"], true),
    ("border.field", &["border-input"], true),
    ("border.control", &["border-control"], true),
    ("border.control.hover", &["border-control-hover"], true),
    ("border.popover", &["border-card"], true),
    ("border.accent", &["border-interactive-base"], true),
    ("border.accent.hover", &["border-interactive-hover"], true),
    ("focus", &["border-interactive-focus"], true),
    // Text.
    ("text.strong", &["text-strong"], true),
    ("text", &["text-base"], true),
    ("text.muted", &["text-weak"], true),
    ("text.faint", &["text-weaker"], true),
    ("text.accent", &["text-interactive-base"], true),
    ("text.agent", &["text-accent", "accent-base"], true),
    ("text.added", &["text-added"], true),
    ("text.removed", &["text-removed"], true),
    // Icons and status.
    ("icon", &["icon-base"], true),
    ("icon.muted", &["icon-weak-base"], true),
    ("success", &["icon-success-base"], true),
    ("warning", &["icon-warning-base"], true),
    ("error", &["icon-critical-base"], true),
    ("info", &["icon-info-base"], true),
    ("diff.added", &["diff-added"], true),
    ("diff.removed", &["diff-removed"], true),
    ("diff.alt.added", &[ALT_ADDED], true),
    ("diff.alt.removed", &[ALT_REMOVED], true),
    // A reply's marked-up text.
    ("markdown.heading", &["markdown-heading"], true),
    ("markdown.strong", &["markdown-strong"], true),
    ("markdown.emphasis", &["markdown-emph"], true),
    ("markdown.code", &["markdown-code"], true),
    ("markdown.quote", &["markdown-quote"], true),
    ("markdown.link", &["markdown-link"], true),
    // Made from the others where a theme leaves them out.
    (
        "text.accent.selected",
        &["text-interactive-selected"],
        false,
    ),
    ("text.added.selected", &["text-added-selected"], false),
    ("text.removed.selected", &["text-removed-selected"], false),
    ("icon.selected", &["icon-selected"], false),
    ("scrim", &["scrim"], false),
    ("shadow", &["shadow-base"], false),
    ("panel", &["surface-panel"], false),
    ("bar", &["surface-bar"], false),
    ("shadow.subtle", &["shadow-weak"], false),
];

/// The kinds of code a theme's `syntax` colours.
const SYNTAX: [&str; 10] = [
    "comment",
    "keyword",
    "string",
    "function",
    "property",
    "type",
    "constant",
    "operator",
    "punctuation",
    "variable",
];

/// The terminal's colours, each also as `bright_` and its name.
const ANSI: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

/// How much of the text colour secondary text keeps over the workspace,
/// where the theme gives none.
const MADE_MUTED: f32 = 0.72;

/// How much of the secondary text colour muted text keeps over the
/// workspace, where the theme gives none.
const MADE_FAINT: f32 = 0.75;

/// How much of the text colour an outline takes over the workspace, where
/// the theme gives none.
const MADE_BORDER: f32 = 0.2;

/// How much of an outline its quieter kind keeps over the workspace.
const QUIETER: f32 = 0.6;

/// How much of the text colour a control's outline takes under the
/// pointer, over its outline at rest.
const EDGE_HOVER: f32 = 0.3;

/// How much of the text colour a chip's fill takes over the workspace,
/// where the theme gives none.
const MADE_FILL: f32 = 0.08;

/// How far two surfaces must stand apart, as a contrast, to be told apart
/// at all: a well the workspace's own colour is no well.
const APART: f64 = 1.03;

/// How much of its contrast on a bare surface a theme's text keeps under a
/// state's wash, at the least, where it has less than the standard minimum
/// there to begin with.
const WASH_KEEPS: f64 = 0.85;

/// In how many steps a state's wash is thinned until the text reads on it.
const WASH_STEPS: u8 = 20;

/// How much more than its minimum a colour needs to be kept as it is.
///
/// A colour that is moved is moved to its minimum and [`SPARE`], which
/// covers what rounding to a screen's 256 steps a channel can take from
/// it. A colour a theme gives is in those steps already, so it loses
/// nothing there; this much covers the rounding of a wash under it.
const KEPT_SPARE: f64 = 0.02;

/// The colours a file that gives nearly nothing starts from: a neutral
/// workspace, text, an accent and the three status colours.
struct Neutral {
    page: &'static str,
    text: &'static str,
    accent: &'static str,
    success: &'static str,
    warning: &'static str,
    error: &'static str,
}

/// [`Neutral`] for a dark theme.
const NEUTRAL_DARK: Neutral = Neutral {
    page: "#1c1c1f",
    text: "#e4e4e7",
    accent: "#6aa7ec",
    success: "#6cc070",
    warning: "#e0b84c",
    error: "#f07a72",
};

/// [`Neutral`] for a light theme.
const NEUTRAL_LIGHT: Neutral = Neutral {
    page: "#fafafa",
    text: "#27272a",
    accent: "#2f6fd0",
    success: "#2f7d32",
    warning: "#8a6500",
    error: "#c2372e",
};

/// A family of themes, as another editor's file gives it.
#[derive(Deserialize)]
struct Family {
    #[serde(default)]
    author: String,
    themes: Vec<FamilyTheme>,
}

/// One theme of a family.
#[derive(Deserialize)]
struct FamilyTheme {
    name: String,
    appearance: Appearance,
    style: serde_json::Map<String, Value>,
}

/// A Harlo theme, as its file gives it.
#[derive(Deserialize)]
struct Native {
    id: Option<String>,
    name: String,
    #[serde(default)]
    author: String,
    appearance: Appearance,
    #[serde(default)]
    palette: BTreeMap<String, String>,
    colors: BTreeMap<String, String>,
    #[serde(default)]
    syntax: BTreeMap<String, String>,
    #[serde(default)]
    terminal: BTreeMap<String, String>,
}

/// A theme's `appearance` field.
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    fn mode(self) -> Mode {
        match self {
            Self::Dark => Mode::Dark,
            Self::Light => Mode::Light,
        }
    }
}

/// The colours a theme gives, by token.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Style {
    given: BTreeMap<&'static str, Rgba>,
}

impl Style {
    /// The colour the theme gives for `token`.
    fn get(&self, token: &str) -> Option<Rgba> {
        self.given.get(token).copied()
    }

    /// Gives `color` for the token called `name`; `false` if Harlo has no
    /// such token.
    pub(super) fn set(&mut self, name: &str, color: Rgba) -> bool {
        let token = Tokens::names()
            .iter()
            .chain(&[ALT_ADDED, ALT_REMOVED])
            .find(|known| **known == name);
        token.is_some_and(|token| {
            self.given.insert(token, color);
            true
        })
    }

    /// Gives `color` for `key` of a theme's `colors`; `false` if there is
    /// no such key.
    fn set_key(&mut self, key: &str, color: Rgba) -> bool {
        let Some((_, tokens, _)) = KEYS.iter().find(|(name, ..)| *name == key) else {
            return false;
        };
        tokens.iter().all(|token| self.set(token, color))
    }

    /// The colours a complete theme must give that this one doesn't, as
    /// its file would name them.
    fn missing(&self) -> Vec<String> {
        let colors = KEYS
            .iter()
            .filter(|(_, tokens, required)| *required && self.get(tokens[0]).is_none())
            .map(|(key, ..)| format!("colors.{key}"));
        let syntax = SYNTAX
            .iter()
            .filter(|kind| self.get(&format!("syntax-{kind}")).is_none())
            .map(|kind| format!("syntax.{kind}"));
        let terminal = ANSI.iter().flat_map(|name| {
            let normal = self.get(&format!("terminal-{name}")).is_none();
            let bright = self.get(&format!("terminal-bright-{name}")).is_none();
            normal
                .then(|| format!("terminal.{name}"))
                .into_iter()
                .chain(bright.then(|| format!("terminal.bright_{name}")))
        });
        colors.chain(syntax).chain(terminal).collect()
    }
}

/// The keys of a Harlo theme's `colors`, and whether a complete theme must
/// give each.
///
/// Beside them a complete theme gives every kind of code in `syntax`
/// (`comment`, `keyword`, `string`, `function`, `property`, `type`,
/// `constant`, `operator`, `punctuation`, `variable`) and the sixteen
/// colours of `terminal` (`black` to `white`, and each as `bright_`).
pub fn keys() -> impl Iterator<Item = (&'static str, bool)> {
    KEYS.iter().map(|(key, _, required)| (*key, *required))
}

/// Reads a theme file: a Harlo theme, or a family in the Zed editor's
/// theme format.
///
/// A Harlo theme's id is its `id`, or its name in lower case with hyphens.
/// A family's themes are each named so, such as `catppuccin-mocha`.
/// Colours a file leaves out are made when the theme is resolved.
///
/// # Errors
///
/// Returns an error if the text is neither kind of file, or names a colour
/// of Harlo's that Harlo doesn't have, or a Harlo theme gives something
/// that isn't a colour.
pub fn parse(json: &str) -> Result<Vec<Scheme>, ThemeError> {
    read(json, false)
}

/// Reads a Harlo theme that must give every colour, as the bundled ones do.
///
/// # Errors
///
/// As [`parse`], and if the theme leaves out a colour a complete theme
/// gives (see [`keys`]) or the file is another editor's.
pub fn parse_complete(json: &str) -> Result<Scheme, ThemeError> {
    let mut themes = read(json, true)?;
    match themes.len() {
        1 => Ok(themes.remove(0)),
        _ => Err(ThemeError::format("not one Harlo theme")),
    }
}

/// Reads a theme file; a Harlo theme must be `complete` when asked.
fn read(json: &str, complete: bool) -> Result<Vec<Scheme>, ThemeError> {
    let format = |e: &dyn std::fmt::Display| ThemeError::format(&e.to_string());
    let value: Value = jsonc_parser::parse_to_serde_value(json, &ParseOptions::default())
        .map_err(|e| format(&e))?;
    if value.get("themes").is_some() {
        if complete {
            return Err(ThemeError::format("another editor's themes, not Harlo's"));
        }
        let family: Family = serde_json::from_value(value).map_err(|e| format(&e))?;
        return family
            .themes
            .iter()
            .map(|theme| {
                let mode = theme.appearance.mode();
                let style = from_roles(&theme.name, &theme.style, mode)?;
                Ok(scheme(
                    slug(&theme.name),
                    &theme.name,
                    &family.author,
                    mode,
                    style,
                    None,
                ))
            })
            .collect();
    }
    if value.get("colors").is_none() {
        return Err(ThemeError::format(
            "neither a theme (`colors`) nor a family of themes (`themes`)",
        ));
    }
    let file: Native = serde_json::from_value(value).map_err(|e| format(&e))?;
    let style = from_keys(&file)?;
    if complete {
        let missing = style.missing();
        if !missing.is_empty() {
            return Err(ThemeError::incomplete(&file.name, missing));
        }
    }
    let id = file.id.clone().unwrap_or_else(|| slug(&file.name));
    let mode = file.appearance.mode();
    Ok(vec![scheme(
        id,
        &file.name,
        &file.author,
        mode,
        style,
        Some(json.into()),
    )])
}

/// A theme of `style`'s colours, read from the Harlo theme `file` if it
/// was.
fn scheme(
    id: String,
    name: &str,
    author: &str,
    mode: Mode,
    style: Style,
    file: Option<std::sync::Arc<str>>,
) -> Scheme {
    Scheme {
        id,
        name: name.to_owned(),
        author: author.to_owned(),
        mode,
        style: Box::new(style),
        file,
    }
}

/// `scheme` as a complete Harlo theme file: every colour as Harlo draws
/// it with the standard contrast, in hex.
pub(super) fn write(scheme: &Scheme) -> String {
    let tokens = scheme.tokens();
    let hex = |token: &str| {
        let color = scheme.style.get(token).or_else(|| tokens.get(token));
        Value::String(color.map(|c| c.to_string()).unwrap_or_default())
    };
    // The second diff colours aren't the window's tokens: where a theme
    // gives none, its first ones stand in.
    let colors: serde_json::Map<String, Value> = KEYS
        .iter()
        .map(|(key, tokens, _)| {
            let value = match tokens[0] {
                ALT_ADDED if scheme.style.get(ALT_ADDED).is_none() => hex("diff-added"),
                ALT_REMOVED if scheme.style.get(ALT_REMOVED).is_none() => hex("diff-removed"),
                token => hex(token),
            };
            ((*key).to_owned(), value)
        })
        .collect();
    let syntax: serde_json::Map<String, Value> = SYNTAX
        .iter()
        .map(|kind| ((*kind).to_owned(), hex(&format!("syntax-{kind}"))))
        .collect();
    let terminal: serde_json::Map<String, Value> = ANSI
        .iter()
        .flat_map(|name| {
            [
                ((*name).to_owned(), hex(&format!("terminal-{name}"))),
                (
                    format!("bright_{name}"),
                    hex(&format!("terminal-bright-{name}")),
                ),
            ]
        })
        .collect();
    let file = serde_json::json!({
        "id": scheme.id.strip_prefix(IMPORTED_PREFIX).unwrap_or(&scheme.id),
        "name": scheme.name,
        "author": scheme.author,
        "appearance": match scheme.mode {
            Mode::Dark => "dark",
            Mode::Light => "light",
        },
        "colors": colors,
        "syntax": syntax,
        "terminal": terminal,
    });
    let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
    text.push('\n');
    text
}

/// The colour `value` writes: a hex colour, or one of `palette` by name
/// (`$name`), which may be given an opacity in percent (`$name/40`).
fn written(value: &str, palette: &BTreeMap<&str, Rgba>) -> Option<Rgba> {
    let Some(reference) = value.strip_prefix('$') else {
        return Rgba::parse(value);
    };
    let (name, opacity) = match reference.split_once('/') {
        Some((name, percent)) => (name, Some(percent)),
        None => (reference, None),
    };
    let color = *palette.get(name)?;
    match opacity {
        None => Some(color),
        Some(percent) => {
            let percent: u8 = percent.parse().ok()?;
            (percent <= 100).then(|| color.alpha(f32::from(percent) / 100.0))
        }
    }
}

/// The colours a Harlo theme's file gives.
fn from_keys(file: &Native) -> Result<Style, ThemeError> {
    let name = file.name.as_str();
    let mut palette = BTreeMap::new();
    for (key, value) in &file.palette {
        let color = Rgba::parse(value)
            .ok_or_else(|| ThemeError::bad_color(name, &format!("palette.{key}"), value))?;
        palette.insert(key.as_str(), color);
    }
    let mut style = Style::default();
    let parts: [(&str, &BTreeMap<String, String>); 3] = [
        ("colors", &file.colors),
        ("syntax", &file.syntax),
        ("terminal", &file.terminal),
    ];
    for (part, given) in parts {
        for (key, value) in given {
            let place = format!("{part}.{key}");
            let color = written(value, &palette)
                .ok_or_else(|| ThemeError::bad_color(name, &place, value))?;
            let known = match part {
                "colors" => style.set_key(key, color),
                "syntax" => {
                    SYNTAX.contains(&key.as_str()) && style.set(&format!("syntax-{key}"), color)
                }
                _ => style.set(&format!("terminal-{}", key.replace('_', "-")), color),
            };
            if !known {
                return Err(ThemeError::unknown_token(name, &place));
            }
        }
    }
    Ok(style)
}

/// The colours another editor's `style` gives, each role as the colour of
/// Harlo's it stands for. See the module's table.
#[expect(
    clippy::too_many_lines,
    reason = "one line per role of the other format"
)]
fn from_roles(
    theme: &str,
    map: &serde_json::Map<String, Value>,
    mode: Mode,
) -> Result<Style, ThemeError> {
    let color = |value: &Value| value.as_str().and_then(Rgba::parse);
    let role = |names: &[&str]| names.iter().find_map(|name| color(map.get(*name)?));
    let code = |kinds: &[&str]| {
        let syntax = map.get("syntax")?;
        kinds
            .iter()
            .find_map(|kind| color(syntax.get(*kind)?.get("color")?))
    };
    let ansi = |name: &str| role(&[format!("terminal.ansi.{name}").as_str()]);
    let items = |key: &str| map.get(key).and_then(Value::as_array);
    let players: Vec<Rgba> = items("players")
        .into_iter()
        .flatten()
        .filter_map(|player| color(player.get("cursor")?))
        .collect();
    let accents: Vec<Rgba> = items("accents")
        .into_iter()
        .flatten()
        .filter_map(color)
        .collect();
    // A translucent colour, laid over what is under it; an opaque one is
    // the theme's own, to the digit.
    let flat = |color: Rgba, under: Rgba| {
        if color.a >= 1.0 {
            color
        } else {
            color.over(under, color.a)
        }
    };
    let canvas = match mode {
        Mode::Dark => Rgba::BLACK,
        Mode::Light => Rgba::WHITE,
    };
    let window = role(&["background", "editor.background", "surface.background"])
        .map_or(canvas, |c| flat(c, canvas));
    let page = role(&["editor.background", "background"]).map(|c| flat(c, window));
    let under = page.unwrap_or(window);
    let over_page = |names: &[&str]| role(names).map(|c| flat(c, under));

    let mut style = Style::default();
    let mut give = |tokens: &[&str], color: Option<Rgba>| {
        if let Some(color) = color {
            for token in tokens {
                style.set(token, color);
            }
        }
    };
    give(&["background-base"], page);
    give(
        &["background-stronger"],
        role(&["panel.background", "surface.background", "background"]).map(|c| flat(c, window)),
    );
    give(
        &["surface-raised-base"],
        over_page(&["surface.background", "elevated_surface.background"]),
    );
    let well = [
        "editor.subheader.background",
        "surface.background",
        "element.background",
        "panel.background",
    ]
    .iter()
    .filter_map(|name| over_page(&[*name]))
    .find(|c| c.contrast(under) >= APART);
    give(&["surface-inset-base"], well);
    give(
        &["surface-composer", "surface-dialog", "surface-menu"],
        over_page(&["elevated_surface.background", "surface.background"]),
    );
    give(
        &["surface-raised-strong"],
        over_page(&["element.background"]),
    );
    give(&["surface-control"], role(&["element.background"]));
    give(
        &["surface-base-hover"],
        role(&["ghost_element.hover", "element.hover"]),
    );
    give(
        &["surface-base-active"],
        role(&["ghost_element.active", "element.active"]),
    );
    give(
        &["surface-selected"],
        role(&["ghost_element.selected", "element.selected"]),
    );
    give(
        &["text-base", "text-strong"],
        over_page(&["text", "editor.foreground"]),
    );
    give(&["text-weak", "markdown-quote"], over_page(&["text.muted"]));
    give(
        &["text-weaker"],
        over_page(&["text.placeholder", "text.disabled"]),
    );
    give(&["icon-base"], over_page(&["icon"]));
    give(&["icon-weak-base"], over_page(&["icon.muted"]));
    give(
        &[
            "border-base",
            "border-input",
            "border-control",
            "border-card",
        ],
        over_page(&["border"]),
    );
    give(&["border-weak-base"], over_page(&["border.variant"]));
    let accent = role(&["text.accent", "icon.accent", "border.focused"])
        .or_else(|| accents.first().copied())
        .or_else(|| players.first().copied())
        .or_else(|| ansi("blue"))
        .map(|c| flat(c, under));
    give(
        &[
            "surface-interactive-base",
            "surface-brand-base",
            "text-interactive-base",
            "border-interactive-hover",
        ],
        accent,
    );
    give(
        &["border-interactive-focus", "border-interactive-base"],
        over_page(&["border.focused"]).or(accent),
    );
    // The second accent, an agent's: the terminal's magenta, then what else
    // the theme has beside its accent.
    let second = ansi("magenta")
        .or_else(|| accents.get(1).copied())
        .or_else(|| code(&["keyword"]))
        .or_else(|| players.get(1).copied());
    give(
        &["text-accent", "accent-base"],
        second.map(|c| flat(c, under)),
    );
    let status = |names: &[&str], terminal: &str| {
        role(names)
            .or_else(|| ansi(terminal))
            .map(|c| flat(c, under))
    };
    give(
        &["icon-critical-base"],
        status(&["error", "deleted"], "red"),
    );
    give(
        &["icon-warning-base"],
        status(&["warning", "modified"], "yellow"),
    );
    give(
        &["icon-success-base"],
        status(&["success", "created"], "green"),
    );
    give(&["icon-info-base"], status(&["info"], "blue"));
    give(
        &["diff-added", "text-added"],
        status(&["created", "success"], "green"),
    );
    give(
        &["diff-removed", "text-removed"],
        status(&["deleted", "error"], "red"),
    );
    give(&["markdown-heading"], code(&["title"]));
    give(&["markdown-strong"], code(&["emphasis.strong"]));
    give(&["markdown-emph"], code(&["emphasis"]));
    give(&["markdown-code"], code(&["text.literal", "string"]));
    give(&["markdown-link"], code(&["link_text", "link_uri"]));
    let plain_code = over_page(&["editor.foreground"]);
    for (kind, kinds) in [
        ("comment", &["comment"][..]),
        ("keyword", &["keyword"]),
        ("string", &["string"]),
        ("function", &["function"]),
        ("property", &["property", "variable.member", "attribute"]),
        ("type", &["type"]),
        ("constant", &["constant", "number", "boolean"]),
        ("operator", &["operator"]),
        ("punctuation", &["punctuation", "punctuation.delimiter"]),
        ("variable", &["variable"]),
    ] {
        let given = code(kinds).or(if kind == "comment" { None } else { plain_code });
        give(&[format!("syntax-{kind}").as_str()], given);
    }
    for name in ANSI {
        give(&[format!("terminal-{name}").as_str()], ansi(name));
        give(
            &[format!("terminal-bright-{name}").as_str()],
            ansi(&format!("bright_{name}")),
        );
    }
    // Harlo's own colours, given outright.
    for (key, value) in map {
        let (Some(key), Some(color)) = (key.strip_prefix(OWN_PREFIX), color(value)) else {
            continue;
        };
        if !style.set_key(key, color) {
            return Err(ThemeError::unknown_token(theme, key));
        }
    }
    Ok(style)
}

/// The bundled themes, each complete.
///
/// # Panics
///
/// Panics if a bundled file isn't a complete Harlo theme. The tests check
/// they all are, so this would be a build mistake.
#[must_use]
pub fn bundled() -> Vec<Scheme> {
    BUNDLED.iter().map(|file| complete(file)).collect()
}

/// Harlo's own theme for `mode`.
pub(super) fn harlo(mode: Mode) -> Scheme {
    complete(match mode {
        Mode::Dark => BUNDLED[0],
        Mode::Light => BUNDLED[1],
    })
}

/// The bundled theme `file` holds.
fn complete(file: &str) -> Scheme {
    match parse_complete(file) {
        Ok(theme) => theme,
        Err(e) => panic!("a bundled theme isn't valid: {e}"),
    }
}

/// Reads every theme file (`*.json`) in `folder`, by file name.
///
/// The themes' ids start with `imported-`. A file that can't be read, or
/// isn't a theme, is left out and returned with why, so one bad file
/// doesn't hide the others. A folder that doesn't exist holds none.
#[must_use]
pub fn import(folder: &Path) -> (Vec<Scheme>, Vec<(PathBuf, ThemeError)>) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    let (mut themes, mut failed) = (Vec::new(), Vec::new());
    for file in files {
        match import_file(&file) {
            Ok(found) => themes.extend(found),
            Err(e) => failed.push((file, e)),
        }
    }
    (themes, failed)
}

/// Reads the themes in the theme file `path`, a Harlo theme or a family in
/// the Zed editor's format.
///
/// The themes' ids start with `imported-`, as [`import`]'s do.
///
/// # Errors
///
/// Returns an error if the file can't be read, or isn't a theme file (see
/// [`parse`]).
pub fn import_file(path: &Path) -> Result<Vec<Scheme>, ThemeError> {
    let text = std::fs::read_to_string(path).map_err(|e| ThemeError::format(&e.to_string()))?;
    Ok(parse(&text)?
        .into_iter()
        .map(|mut theme| {
            theme.id = format!("{IMPORTED_PREFIX}{}", theme.id);
            theme
        })
        .collect())
}

/// `name` in lower case, its runs of anything but letters and digits as
/// one hyphen each.
fn slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// Resolves every colour Harlo uses from what `style` gives.
///
/// See the module's notes: a colour given is used, one left out is made,
/// and what must read is moved only where it doesn't.
pub(super) fn resolve(style: &Style, mode: Mode, look: Look) -> Tokens {
    let mut tokens = given(style, mode, look);
    sharpen(&mut tokens, style, look.contrast, mode);
    tokens
}

/// The colours of `theme` that were moved to read with `look`: each
/// token's name, the colour the theme gives or Harlo made for it, and the
/// colour used.
///
/// Empty for a bundled theme with standard contrast: the tests check
/// that.
#[must_use]
pub fn corrections(theme: &Scheme, look: Look) -> Vec<(&'static str, Rgba, Rgba)> {
    let style = &theme.style;
    let before = given(style, theme.mode, look);
    let after = resolve(style, theme.mode, look);
    Tokens::names()
        .iter()
        .filter_map(|name| Some((*name, before.get(name)?, after.get(name)?)))
        // As a screen shows them: a colour resolved twice can differ in a
        // digit no screen has.
        .filter(|(_, before, after)| before.to_string() != after.to_string())
        .collect()
}

/// Every colour as `style` gives it, or as made where it gives none,
/// before any is moved to read.
#[expect(
    clippy::too_many_lines,
    reason = "one line per token: the colour given, or how it is made"
)]
fn given(style: &Style, mode: Mode, look: Look) -> Tokens {
    let needs = look.contrast.needs();
    let dark = mode == Mode::Dark;
    let by_mode = |(in_dark, in_light): (f32, f32)| if dark { in_dark } else { in_light };
    let neutral = if dark { NEUTRAL_DARK } else { NEUTRAL_LIGHT };
    let fixed = |hex: &str| Rgba::parse(hex).unwrap_or(Rgba::WHITE);
    let e = |token: &str| style.get(token);

    // Surfaces.
    let page = e("background-base").unwrap_or_else(|| fixed(neutral.page));
    let text = e("text-base").unwrap_or_else(|| fixed(neutral.text));
    let strong = e("text-strong").unwrap_or(text);
    let step = if dark { WELL_STEP } else { -WELL_STEP };
    let side = e("background-stronger").unwrap_or(page);
    let raised = e("surface-raised-base").unwrap_or_else(|| page.lit(step));
    let well = e("surface-inset-base").unwrap_or_else(|| page.lit(-step));
    let composer = e("surface-composer").unwrap_or(raised);
    let dialog = e("surface-dialog").unwrap_or(raised);
    let menu = e("surface-menu").unwrap_or(raised);
    let fill = e("surface-raised-strong").unwrap_or_else(|| text.over(page, MADE_FILL));
    let plain = [page, side, well, raised, composer, dialog, menu];

    // The accent, and an item's states.
    let accent = e("surface-interactive-base").unwrap_or_else(|| fixed(neutral.accent));
    let primary = e("surface-brand-base").unwrap_or(accent);
    let hover_wash = e("surface-base-hover").unwrap_or(text.alpha(HOVER_WASH));
    let active_wash = e("surface-base-active").unwrap_or(text.alpha(ACTIVE_WASH));
    let selected_wash = e("surface-selected").unwrap_or(accent.alpha(SELECTED_WASH));
    let control_wash = e("surface-control").unwrap_or(text.alpha(CONTROL_FILL));
    let flat = grounds(&plain, &[hover_wash, control_wash]);
    let selected = washed(selected_wash, &plain);
    let held = washed(active_wash, &plain);
    let mut items = flat.clone();
    items.extend(&selected);
    let mut chosen = selected.clone();
    chosen.extend(&held);

    // Text and icons.
    let muted = e("text-weak")
        .unwrap_or_else(|| readable(text.over(page, MADE_MUTED), text, needs.secondary, &items));
    let faint = e("text-weaker")
        .unwrap_or_else(|| readable(muted.over(page, MADE_FAINT), muted, needs.faint, &plain));
    let accent_text = e("text-interactive-base").unwrap_or(accent);
    let agent = e("text-accent").unwrap_or(accent_text);

    // Outlines.
    let border = e("border-base").unwrap_or_else(|| text.over(page, MADE_BORDER));
    let border_weak = e("border-weak-base").unwrap_or_else(|| border.over(page, QUIETER));
    let border_control = e("border-control").unwrap_or(border);
    let focus = e("border-interactive-focus").unwrap_or(accent);

    // Status, and a diff's two colours as the look has them.
    let error = e("icon-critical-base").unwrap_or_else(|| fixed(neutral.error));
    let warning = e("icon-warning-base").unwrap_or_else(|| fixed(neutral.warning));
    let success = e("icon-success-base").unwrap_or_else(|| fixed(neutral.success));
    let info = e("icon-info-base").unwrap_or(accent_text);
    let own_diff = look.diff == DiffColors::GreenRed;
    let for_diff = |token: &str| if own_diff { e(token) } else { None };
    let (added, removed) = if own_diff {
        (
            e("diff-added").unwrap_or(success),
            e("diff-removed").unwrap_or(error),
        )
    } else {
        (
            e(ALT_ADDED).unwrap_or(info),
            e(ALT_REMOVED).unwrap_or(warning),
        )
    };
    let added_text = for_diff("text-added").unwrap_or(added);
    let removed_text = for_diff("text-removed").unwrap_or(removed);

    // A fill under the pointer, and the text on a fill.
    let hovered = |fill: Rgba| text.over(fill, FILL_HOVER);
    let accent_hover = e("surface-interactive-hover").unwrap_or_else(|| hovered(accent));
    let primary_hover = e("surface-brand-hover").unwrap_or_else(|| hovered(primary));
    let ink = |fill: Rgba, hover: Rgba| {
        on(&[fill, hover], page, text, needs.text).unwrap_or_else(|| {
            if Rgba::BLACK.contrast(fill) >= Rgba::WHITE.contrast(fill) {
                Rgba::BLACK
            } else {
                Rgba::WHITE
            }
        })
    };

    let shade = if dark {
        Rgba::BLACK
    } else {
        Rgba::BLACK.over(text, LIGHT_SHADE)
    };

    let mut tokens = Tokens {
        background_base: page,
        background_stronger: side,
        surface_inset_base: well,
        surface_raised_base: raised,
        surface_raised_strong: fill,
        surface_composer: composer,
        surface_dialog: dialog,
        surface_menu: menu,
        surface_field: e("surface-field").unwrap_or(page.alpha(FIELD_FILL)),
        surface_control: control_wash,
        // A switch's track while off: the outline's colour, where no theme
        // names it.
        surface_switch: e("surface-switch").unwrap_or(border),
        surface_prompt: e("surface-prompt").unwrap_or_else(|| accent.over(page, PROMPT_TINT)),
        // A theme that names neither keeps one background behind all three.
        surface_panel: e("surface-panel").unwrap_or(page),
        surface_bar: e("surface-bar").unwrap_or(page),
        surface_base_hover: hover_wash,
        surface_base_active: active_wash,
        surface_brand_base: primary,
        surface_brand_hover: primary_hover,
        surface_interactive_base: accent,
        surface_interactive_hover: accent_hover,
        surface_interactive_weak: e("surface-interactive-weak")
            .unwrap_or_else(|| accent.over(page, WEAK_FILL)),
        surface_selected: selected_wash,
        border_weaker_base: e("border-weaker-base")
            .unwrap_or_else(|| border_weak.over(page, QUIETER)),
        border_weak_base: border_weak,
        border_base: border,
        border_input: e("border-input").unwrap_or(border),
        border_control,
        border_control_hover: e("border-control-hover")
            .unwrap_or_else(|| text.over(border_control, EDGE_HOVER)),
        border_card: e("border-card").unwrap_or(border),
        scrim: e("scrim").unwrap_or(shade.alpha(by_mode(SCRIM))),
        shadow_base: e("shadow-base").unwrap_or(shade.alpha(by_mode(SHADOW))),
        shadow_weak: e("shadow-weak").unwrap_or(shade.alpha(by_mode(SHADOW_WEAK))),
        text_strong: strong,
        text_base: text,
        text_weak: muted,
        text_weaker: faint,
        text_interactive_base: accent_text,
        text_interactive_selected: e("text-interactive-selected")
            .unwrap_or_else(|| legible(accent_text, needs.text, &items, mode)),
        text_accent: agent,
        text_added: added_text,
        text_removed: removed_text,
        text_added_selected: for_diff("text-added-selected")
            .unwrap_or_else(|| legible(added_text, needs.text, &chosen, mode)),
        text_removed_selected: for_diff("text-removed-selected")
            .unwrap_or_else(|| legible(removed_text, needs.text, &chosen, mode)),
        text_on_brand_base: e("text-on-brand-base").unwrap_or_else(|| ink(primary, primary_hover)),
        text_on_interactive_base: e("text-on-interactive-base")
            .unwrap_or_else(|| ink(accent, accent_hover)),
        border_interactive_base: e("border-interactive-base").unwrap_or(focus),
        border_interactive_hover: e("border-interactive-hover").unwrap_or(accent),
        border_interactive_focus: focus,
        accent_base: e("accent-base").unwrap_or(agent),
        icon_base: e("icon-base").unwrap_or(text),
        icon_weak_base: e("icon-weak-base").unwrap_or(muted),
        icon_selected: e("icon-selected").unwrap_or(strong),
        icon_success_base: success,
        icon_warning_base: warning,
        icon_critical_base: error,
        diff_added: added,
        diff_removed: removed,
        icon_info_base: info,
        markdown_heading: e("markdown-heading").unwrap_or(strong),
        markdown_strong: e("markdown-strong").unwrap_or(strong),
        markdown_emph: e("markdown-emph").unwrap_or(text),
        markdown_code: e("markdown-code").unwrap_or(agent),
        markdown_quote: e("markdown-quote").unwrap_or(muted),
        markdown_link: e("markdown-link").unwrap_or(accent_text),
        // Code and the terminal: set by `made_code` below.
        syntax_comment: text,
        syntax_keyword: text,
        syntax_string: text,
        syntax_function: text,
        syntax_property: text,
        syntax_type: text,
        syntax_constant: text,
        syntax_operator: text,
        syntax_punctuation: text,
        syntax_variable: text,
        terminal_black: text,
        terminal_red: text,
        terminal_green: text,
        terminal_yellow: text,
        terminal_blue: text,
        terminal_magenta: text,
        terminal_cyan: text,
        terminal_white: text,
        terminal_bright_black: text,
        terminal_bright_red: text,
        terminal_bright_green: text,
        terminal_bright_yellow: text,
        terminal_bright_blue: text,
        terminal_bright_magenta: text,
        terminal_bright_cyan: text,
        terminal_bright_white: text,
        contrast: look.contrast,
    };
    made_code(style, mode, &mut tokens);
    tokens
}

/// Sets the code and terminal colours of `t` the theme gives, and makes the
/// ones it leaves out from `t`'s text and status colours.
///
/// Each is the theme's own or made, never one made from another theme
/// colour of code: code is in the text's colour and comments in faint
/// text's; the terminal's colours are the status colours, its black and
/// white the chip's fill and the text, and its bright ones the same again.
fn made_code(style: &Style, mode: Mode, t: &mut Tokens) {
    let e = |token: &str| style.get(token);
    let dark = mode == Mode::Dark;
    let text = t.text_base;
    let code = |kind: &str| e(&format!("syntax-{kind}")).unwrap_or(text);
    let ansi = |name: &str, made: Rgba| e(&format!("terminal-{name}")).unwrap_or(made);
    let (black, white) = if dark {
        (t.surface_raised_strong, text)
    } else {
        (text, t.surface_raised_strong)
    };
    let red = ansi("red", t.icon_critical_base);
    let green = ansi("green", t.icon_success_base);
    let yellow = ansi("yellow", t.icon_warning_base);
    let blue = ansi("blue", t.icon_info_base);
    let magenta = ansi("magenta", t.text_accent);
    let cyan = ansi("cyan", t.icon_info_base);
    let extreme = if dark { Rgba::WHITE } else { t.background_base };
    t.syntax_comment = e("syntax-comment").unwrap_or(t.text_weaker);
    t.syntax_keyword = code("keyword");
    t.syntax_string = code("string");
    t.syntax_function = code("function");
    t.syntax_property = code("property");
    t.syntax_type = code("type");
    t.syntax_constant = code("constant");
    t.syntax_operator = code("operator");
    t.syntax_punctuation = code("punctuation");
    t.syntax_variable = code("variable");
    t.terminal_black = ansi("black", black);
    t.terminal_red = red;
    t.terminal_green = green;
    t.terminal_yellow = yellow;
    t.terminal_blue = blue;
    t.terminal_magenta = magenta;
    t.terminal_cyan = cyan;
    t.terminal_white = ansi("white", white);
    t.terminal_bright_black = ansi(
        "bright-black",
        if dark { t.text_weaker } else { t.text_weak },
    );
    t.terminal_bright_red = ansi("bright-red", red);
    t.terminal_bright_green = ansi("bright-green", green);
    t.terminal_bright_yellow = ansi("bright-yellow", yellow);
    t.terminal_bright_blue = ansi("bright-blue", blue);
    t.terminal_bright_magenta = ansi("bright-magenta", magenta);
    t.terminal_bright_cyan = ansi("bright-cyan", cyan);
    t.terminal_bright_white = ansi("bright-white", extreme);
}

/// Moves what must read in `t` until each reaches what `contrast` asks on
/// what it is drawn on; one that already does is left as it is.
///
/// A state's wash is thinned first, where the theme's own text can't be
/// made out under it. Text is then moved towards the stronger text, and
/// that towards black or white; an accent or a status colour keeps its hue
/// and changes its lightness, and so does a fill no text would read on. A
/// field's outline, a control's and a switch's track are moved until they
/// show. The code and terminal colours `style` leaves out are then made
/// again from the moved text and status colours. With more contrast code
/// comments are moved too. Surfaces, the rest of code and the terminal are
/// left alone.
fn sharpen(t: &mut Tokens, style: &Style, contrast: Contrast, mode: Mode) {
    let needs = contrast.needs();
    thin_washes(t);
    sharpen_text(t, needs, mode);
    sharpen_controls(t, needs);
    sharpen_fills(t, needs, mode);
    made_code(style, mode, t);
    if contrast == Contrast::More {
        t.syntax_comment = kept_or(
            t.syntax_comment,
            needs.faint,
            &[t.surface_inset_base],
            |color, on| readable(color, t.text_weak, needs.faint, on),
        );
    }
}

/// Whether `color` has `least` on all of `on`, as a colour that was given
/// and not made needs it.
fn kept(color: Rgba, least: f64, on: &[Rgba]) -> bool {
    let least = least - SPARE + KEPT_SPARE;
    on.iter().all(|&ground| color.contrast(ground) >= least)
}

/// `color` where it has `least` on all of `on`, and otherwise what `moved`
/// makes of it.
fn kept_or(
    color: Rgba,
    least: f64,
    on: &[Rgba],
    moved: impl FnOnce(Rgba, &[Rgba]) -> Rgba,
) -> Rgba {
    if kept(color, least, on) {
        color
    } else {
        moved(color, on)
    }
}

/// Thins a state's wash until the theme's own text can be made out under
/// it on every surface.
fn thin_washes(t: &mut Tokens) {
    let plain = t.surfaces();
    let text = t.text_base;
    let bearable = |wash: Rgba| {
        plain.iter().all(|&surface| {
            let least = STANDARD.text.min(text.contrast(surface) * WASH_KEEPS);
            text.contrast(wash.over(surface, wash.a)) >= least
        })
    };
    for wash in [
        &mut t.surface_base_hover,
        &mut t.surface_base_active,
        &mut t.surface_selected,
    ] {
        let given = *wash;
        let thinned = |n: u8| given.alpha(given.a * (1.0 - f32::from(n) / f32::from(WASH_STEPS)));
        *wash = (0..WASH_STEPS)
            .map(thinned)
            .find(|&thinner| bearable(thinner))
            .unwrap_or_else(|| thinned(WASH_STEPS - 1));
    }
}

/// Moves text, icons, accents and the outlines drawn in an accent until
/// each reads on what it is drawn on.
fn sharpen_text(t: &mut Tokens, needs: Needs, mode: Mode) {
    let readable = |color: Rgba, toward: Rgba, least: f64, on: &[Rgba]| {
        kept_or(color, least, on, |color, on| {
            readable(color, toward, least, on)
        })
    };
    let legible = |color: Rgba, least: f64, on: &[Rgba]| {
        kept_or(color, least, on, |color, on| {
            legible(color, least, on, mode)
        })
    };
    let extreme = match mode {
        Mode::Dark => Rgba::WHITE,
        Mode::Light => Rgba::BLACK,
    };
    // What each is drawn on. An item is as it is, under the pointer, in a
    // control or selected; secondary text also sits on a chip, and body
    // text and icons on a chip under the pointer; an item's name and the
    // quiet icons beside it also show while it is pressed.
    let plain = t.surfaces();
    let flat = grounds(&plain, &[t.surface_base_hover, t.surface_control]);
    let selected = washed(t.surface_selected, &plain);
    let held = washed(t.surface_base_active, &plain);
    let chip = t.surface_raised_strong;
    let mut items = flat.clone();
    items.extend(&selected);
    let mut secondary = items.clone();
    secondary.push(chip);
    let mut filled = secondary.clone();
    filled.push(t.surface_base_hover.over(chip, t.surface_base_hover.a));
    let mut named = filled.clone();
    named.extend(&held);
    let mut anywhere = items.clone();
    anywhere.extend(&held);
    let mut chosen = selected.clone();
    chosen.extend(&held);

    t.text_strong = readable(t.text_strong, extreme, needs.body.max(needs.text), &named);
    t.text_base = readable(t.text_base, t.text_strong, needs.text, &named);
    t.text_weak = readable(t.text_weak, t.text_base, needs.secondary, &secondary);
    t.text_weaker = readable(t.text_weaker, t.text_weak, needs.faint, &plain);
    t.icon_base = readable(t.icon_base, t.text_base, needs.icons, &filled);
    t.icon_weak_base = readable(t.icon_weak_base, t.text_weak, needs.icons, &anywhere);
    t.icon_selected = readable(t.icon_selected, t.text_strong, needs.icons, &named);
    // An accent as text: on the selected item it is at least an icon's
    // strength; as the item's own text it has a colour for that.
    for accent in [
        &mut t.text_interactive_base,
        &mut t.text_accent,
        &mut t.text_added,
        &mut t.text_removed,
        &mut t.icon_success_base,
        &mut t.icon_warning_base,
        &mut t.icon_critical_base,
        &mut t.icon_info_base,
    ] {
        let text = legible(*accent, needs.text, &flat);
        *accent = legible(text, needs.icons, &selected);
    }
    for prose in [
        &mut t.markdown_heading,
        &mut t.markdown_strong,
        &mut t.markdown_emph,
        &mut t.markdown_code,
        &mut t.markdown_quote,
        &mut t.markdown_link,
    ] {
        *prose = legible(*prose, needs.text, &plain);
    }
    t.text_interactive_selected = legible(t.text_interactive_selected, needs.text, &items);
    t.text_added_selected = legible(t.text_added_selected, needs.text, &chosen);
    t.text_removed_selected = legible(t.text_removed_selected, needs.text, &chosen);
    let focus = FOCUS_CONTRAST.max(needs.icons);
    t.border_interactive_focus = legible(t.border_interactive_focus, focus, &items);
    t.border_interactive_base = legible(t.border_interactive_base, needs.icons, &plain);
}

/// Moves what a control is made out by until it shows: a field's outline,
/// a button's, a switch's track.
fn sharpen_controls(t: &mut Tokens, needs: Needs) {
    let plain = t.surfaces();
    let under = [
        t.background_base,
        t.background_stronger,
        t.surface_raised_base,
        t.surface_dialog,
    ];
    let toward = t.text_base;
    let shown = |color: Rgba, least: f64, on: &[Rgba]| {
        if on.iter().all(|&ground| color.contrast(ground) >= least) {
            color
        } else {
            toned(color, toward, on, &(least..=MOST_CONTRAST))
        }
    };
    if !kept(t.border_input, needs.icons, &plain) {
        t.border_input = shown(t.border_input, needs.icons, &plain);
    }
    t.border_control = shown(t.border_control, CONTROL_CONTRAST, &under);
    t.border_control_hover = shown(t.border_control_hover, CONTROL_CONTRAST, &under);
    t.surface_switch = shown(t.surface_switch, SWITCH_CONTRAST, &under);
}

/// Moves a fill until the workspace's colour or the text's reads on it, at
/// rest and under the pointer.
///
/// An option turned on is told by its fill alone, so the accent's fill also
/// stands out from every surface.
fn sharpen_fills(t: &mut Tokens, needs: Needs, mode: Mode) {
    let plain = t.surfaces();
    let (page, text) = (t.background_base, t.text_base);
    for (fill, hover, ink, apart) in [
        (
            &mut t.surface_brand_base,
            &mut t.surface_brand_hover,
            &mut t.text_on_brand_base,
            false,
        ),
        (
            &mut t.surface_interactive_base,
            &mut t.surface_interactive_hover,
            &mut t.text_on_interactive_base,
            true,
        ),
    ] {
        let stands = !apart || kept(*fill, needs.icons, &plain);
        if stands && kept(*ink, needs.text, &[*fill, *hover]) {
            continue;
        }
        let hovered = |fill: Rgba| text.over(fill, FILL_HOVER);
        let found = |fill: Rgba| on(&[fill, hovered(fill)], page, text, needs.text);
        // The theme's own fills first, with another colour on them.
        if let Some(other) = on(&[*fill, *hover], page, text, needs.text).filter(|_| stands) {
            *ink = other;
            continue;
        }
        let apart_from_all = |fill: Rgba| {
            !apart
                || plain
                    .iter()
                    .all(|&ground| fill.contrast(ground) >= needs.icons)
        };
        let moved = shifted(*fill, mode, |fill| {
            found(fill).is_some() && apart_from_all(fill)
        });
        if let Some(other) = found(moved) {
            (*fill, *hover, *ink) = (moved, hovered(moved), other);
        }
    }
}
