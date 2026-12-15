//! Harlo's colours: a theme's own, resolved to the tokens the window draws
//! with.
//!
//! A theme ([`Scheme`]) names every colour by what it is for: the workspace,
//! the sidebar, the composer, muted text, a field's outline, an added line.
//! [`semantic`] reads theme files and resolves them; this module holds what
//! a theme is resolved to ([`Tokens`]), a colour ([`Rgba`]), the choices
//! that change how a theme is resolved ([`Look`]), and the checks that keep
//! what must be read readable.
//!
//! # Foregrounds
//!
//! A theme's colours are used as it gives them. Text, icons and outlines
//! are then checked against what they are really drawn on: each surface as
//! it is, under the pointer's wash, in a button's or a group's, and under
//! the selection's. Text reaches 4.5:1 there (7:1 with more contrast), and
//! what people must see without reading (icons, a field's boundary, the
//! focus outline) 3:1. One that falls short is moved only as far as it
//! must be.
//!
//! - **Text** in four strengths keeps the theme's own colours, each moved
//!   towards the stronger one only as far as it must. Body and secondary
//!   text (base, weak) read on every surface, under the pointer and on the
//!   selected item. Strong and body text, and the quiet icons such items
//!   carry, also read on an item that is pressed or kept selected with the
//!   plain wash (a file among the changes, a button whose menu is open);
//!   the window draws such an item's secondary text in the body colour.
//!   Muted text (weaker: placeholders, times, hints) is checked on the
//!   surfaces as they are, which keeps it a step below secondary text; on
//!   an item under the pointer or selected, the window draws it in the
//!   secondary colour.
//! - **Accent and status text** (links, an agent's name, success, warnings,
//!   errors, a diff's counts) keeps its hue: where the theme's colour is
//!   too faint as text, its lightness is moved, in Oklab, away from the
//!   surfaces until it reads. The accent as a *fill* stays the theme's.
//! - **On the selected item** the accent has a colour of its own
//!   (`text-interactive-selected`), since the wash under it is made of the
//!   accent: the accent itself would be a colour on its own tint. A diff's
//!   counts have theirs too (`text-added-selected`, `text-removed-selected`),
//!   which read on either wash a selected item has. Other accent and
//!   status colours are only marks there, beside the item's name.
//! - **Boundaries**: a field's and the composer's outline stands 3:1 from
//!   everything around it; a button, which its label names, keeps a quieter
//!   one.
//!
//! The terminal's sixteen colours and the colours of code are the theme's
//! own and take no part in this: a program's output is drawn in the palette
//! as it is, whatever contrast the window's text takes. (A code comment
//! alone is lifted, with more contrast, until it reads in a code well.)
//!
//! # Bundled themes
//!
//! The bundled themes are Harlo's own dark and light ones and thirty-eight
//! written for Harlo on widely used palettes, one file each in
//! `themes/native`. `themes/native/CREDITS` names each palette's project
//! and carries its notice.

// Rust guideline compliant 2026-10-09

use std::backtrace::Backtrace;
use std::fmt::{self, Display};

use serde::{Deserialize, Serialize};

pub mod semantic;

/// The id of Harlo's own dark theme.
pub const HARLO_DARK: &str = "harlo-dark";

/// The id of Harlo's own light theme.
pub const HARLO_LIGHT: &str = "harlo-light";

/// The id of the dark theme Harlo starts with: its own.
pub const DEFAULT_DARK: &str = HARLO_DARK;

/// The id of the light theme Harlo starts with: its own.
pub const DEFAULT_LIGHT: &str = HARLO_LIGHT;

/// How much lightness a well differs by when a theme read from another
/// format gives none: lighter in a dark theme, darker in a light one.
const WELL_STEP: f32 = 0.03;

/// How opaque the text colour's wash in a button, chip or group is: just
/// enough to set it off from what it sits on, its outline doing the rest.
const CONTROL_FILL: f32 = 0.03;

/// How opaque the background is in a text field, which sinks it a little
/// into a raised surface such as a dialog.
const FIELD_FILL: f32 = 0.55;

/// How far a control's outline stands from every surface controls sit on,
/// at the least: below this a button reads as bare text in a pale scheme.
const CONTROL_CONTRAST: f64 = 1.3;

/// The contrast of black and white: no upper limit, where a range needs one.
const MOST_CONTRAST: f64 = 21.0;

/// How far a switch's track stands from what it sits on while off, at the
/// least: its only mark besides the knob.
const SWITCH_CONTRAST: f64 = 1.45;

/// How dark the shade behind a dialog is, in a dark and in a light scheme.
/// Black at the dark strength would turn a light window grey; at less than
/// the light one a dialog lighter than the window wouldn't stand clear.
const SCRIM: (f32, f32) = (0.55, 0.26);

/// How dark the shadow under a menu or dialog is, dark and light.
const SHADOW: (f32, f32) = (0.45, 0.18);

/// How dark the shadow under a card or the composer is, dark and light.
const SHADOW_WEAK: (f32, f32) = (0.3, 0.1);

/// How much of black a light scheme's scrim and shadows mix into its
/// strongest text colour: dark enough to shade, still the scheme's hue.
const LIGHT_SHADE: f32 = 0.5;

/// How opaque the interactive colour's wash under the selected item is,
/// such as the open session: one that reads without shouting.
const SELECTED_WASH: f32 = 0.14;

/// How much lightness (Oklab's) an accent moves at a time while it is made
/// to read, and how many times at most: together the whole range.
const LEGIBLE_STEP: f32 = 0.01;

/// See [`LEGIBLE_STEP`].
const LEGIBLE_STEPS: u8 = 100;

/// How many steps a colour's strength is tried in, strongest first, to find
/// one a screen can show.
const GAMUT_STEPS: u8 = 20;

/// How far past what a screen shows a colour's light may be and still count
/// as shown: rounding's worth.
const GAMUT_SLACK: f32 = 0.002;

/// The contrast a focus outline needs against what it is drawn on: WCAG's
/// minimum for graphics people must see.
const FOCUS_CONTRAST: f64 = 3.0;

/// How opaque the text colour's wash under a hovered item is.
const HOVER_WASH: f32 = 0.08;

/// How opaque the text colour's wash under a pressed item is.
const ACTIVE_WASH: f32 = 0.14;

/// How much of the text colour a blue fill takes under the pointer.
const FILL_HOVER: f32 = 0.15;

/// How much of the interactive colour tints the user's own message over the
/// workspace, where a theme names no colour for it.
const PROMPT_TINT: f32 = 0.075;

/// How much of the blue a faint fill, such as behind the selected item,
/// takes over the background.
const WEAK_FILL: f32 = 0.2;

/// How much contrast each kind of text needs against the surfaces it sits on.
#[derive(Debug, Clone, Copy)]
struct Needs {
    /// The strongest text.
    body: f64,
    /// Ordinary text: a step above secondary text, so the two stay apart.
    text: f64,
    /// Secondary text: notes, hints, times. It's small, so it needs as much
    /// as body text does.
    secondary: f64,
    /// Placeholders and code comments, against the fields and wells they
    /// sit in.
    faint: f64,
    /// Icons and other graphics.
    icons: f64,
}

/// Standard contrast: WCAG AA's minimums for text (4.5), every level of it,
/// and for graphics (3).
const STANDARD: Needs = Needs {
    body: 4.5,
    text: 4.5,
    secondary: 4.5,
    faint: 4.5,
    icons: 3.0,
};

/// More contrast: WCAG AAA's minimum for text (7), and more for every
/// fainter level.
const MORE: Needs = Needs {
    body: 7.0,
    text: 7.0,
    secondary: 6.0,
    faint: 4.5,
    icons: 4.5,
};

/// How much more than its minimum each contrast is resolved to.
///
/// A screen shows a colour in 256 steps a channel, and a wash's opacity in
/// as many, so a pair resolved to exactly its minimum can measure a hair
/// under it in a picture of the window. This much covers that rounding.
const SPARE: f64 = 0.05;

/// How many steps a colour takes towards the text colour when it's too
/// faint; each moves it a tenth of the way.
const READABLE_STEPS: u8 = 10;

/// A colour with straight (not premultiplied) alpha, each channel in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Opacity.
    pub a: f32,
}

impl Rgba {
    /// Fully opaque black.
    pub const BLACK: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    /// Fully opaque white.
    pub const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    /// Parses `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
    #[must_use]
    pub fn parse(hex: &str) -> Option<Self> {
        let digits = hex.strip_prefix('#')?;
        if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |i: usize, width: usize| -> Option<f32> {
            let text = digits.get(i * width..(i + 1) * width)?;
            let value = u8::from_str_radix(text, 16).ok()?;
            // A one-digit channel `f` means `ff`.
            let value = if width == 1 { value * 17 } else { value };
            Some(f32::from(value) / 255.0)
        };
        let (width, count) = match digits.len() {
            3 => (1, 3),
            4 => (1, 4),
            6 => (2, 3),
            8 => (2, 4),
            _ => return None,
        };
        Some(Self {
            r: channel(0, width)?,
            g: channel(1, width)?,
            b: channel(2, width)?,
            a: if count == 4 { channel(3, width)? } else { 1.0 },
        })
    }

    /// Returns this colour with the given opacity.
    #[must_use]
    pub fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// How well this colour and `other` read against each other.
    ///
    /// WCAG's contrast ratio of their relative luminances, from 1 (the same)
    /// to 21 (black and white). Opacity is ignored.
    #[must_use]
    pub fn contrast(self, other: Self) -> f64 {
        let (x, y) = (self.luminance(), other.luminance());
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Mixes `amount` (0 to 1) of this colour into `base`, giving an opaque result.
    #[must_use]
    pub fn over(self, base: Self, amount: f32) -> Self {
        let mix = |top: f32, bottom: f32| bottom + (top - bottom) * amount;
        Self {
            r: mix(self.r, base.r),
            g: mix(self.g, base.g),
            b: mix(self.b, base.b),
            a: 1.0,
        }
    }

    /// This colour in Oklab: its lightness (0 to 1) and its two colour
    /// axes, whose length is how strong the colour is.
    ///
    /// The numbers are Oklab's own, from its definition:
    /// <https://bottosson.github.io/posts/oklab/>.
    fn oklab(self) -> [f32; 3] {
        let linear = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let (red, green, blue) = (linear(self.r), linear(self.g), linear(self.b));
        // What the eye's three kinds of cone take of the colour.
        let long = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
        let medium = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
        let short = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
        [
            0.210_454_26 * long + 0.793_617_8 * medium - 0.004_072_047 * short,
            1.977_998_5 * long - 2.428_592_2 * medium + 0.450_593_7 * short,
            0.025_904_037 * long + 0.782_771_77 * medium - 0.808_675_77 * short,
        ]
    }

    /// The red, green and blue light of these Oklab values, which a screen
    /// can show only where each is between 0 and 1.
    fn light_of([lightness, green_red, blue_yellow]: [f32; 3]) -> [f32; 3] {
        let long = (lightness + 0.396_337_78 * green_red + 0.215_803_76 * blue_yellow).powi(3);
        let medium = (lightness - 0.105_561_346 * green_red - 0.063_854_17 * blue_yellow).powi(3);
        let short = (lightness - 0.089_484_18 * green_red - 1.291_485_5 * blue_yellow).powi(3);
        [
            4.076_741_7 * long - 3.307_711_6 * medium + 0.230_969_94 * short,
            -1.268_438 * long + 2.609_757_4 * medium - 0.341_319_38 * short,
            -0.004_196_086_3 * long - 0.703_418_6 * medium + 1.707_614_7 * short,
        ]
    }

    /// The opaque colour with these Oklab values, kept inside what a screen
    /// shows.
    fn from_oklab(oklab: [f32; 3]) -> Self {
        let encoded = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            if v <= 0.003_130_8 {
                12.92 * v
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            }
        };
        let [red, green, blue] = Self::light_of(oklab);
        Self {
            r: encoded(red),
            g: encoded(green),
            b: encoded(blue),
            a: 1.0,
        }
    }

    /// How light this colour looks, from 0 (black) to 1 (white), in even
    /// steps to the eye: Oklab's lightness.
    #[must_use]
    pub fn lightness(self) -> f32 {
        self.oklab()[0]
    }

    /// The colour of this one's hue at `lightness` (Oklab's): as strong as
    /// this one where a screen can show that, else as strong as it can.
    ///
    /// Cutting a colour a screen can't show to one it can would turn its
    /// hue; fading it towards grey keeps it.
    #[must_use]
    pub fn at_lightness(self, lightness: f32) -> Self {
        let [_, green_red, blue_yellow] = self.oklab();
        let shows = |light: [f32; 3]| {
            light
                .iter()
                .all(|v| (-GAMUT_SLACK..=1.0 + GAMUT_SLACK).contains(v))
        };
        (0..=GAMUT_STEPS)
            .map(|n| {
                let keep = 1.0 - f32::from(n) / f32::from(GAMUT_STEPS);
                [lightness, green_red * keep, blue_yellow * keep]
            })
            .find(|&oklab| shows(Self::light_of(oklab)))
            .map_or_else(|| Self::from_oklab([lightness, 0.0, 0.0]), Self::from_oklab)
    }

    /// This colour `step` lighter (or, below zero, darker) in Oklab's
    /// lightness, its hue and strength kept.
    fn lit(self, step: f32) -> Self {
        let [lightness, green_red, blue_yellow] = self.oklab();
        Self::from_oklab([(lightness + step).clamp(0.0, 1.0), green_red, blue_yellow])
    }

    /// WCAG's relative luminance, from 0 (black) to 1 (white).
    fn luminance(self) -> f64 {
        let lift = |v: f32| {
            let v = f64::from(v.clamp(0.0, 1.0));
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.0722f64.mul_add(
            lift(self.b),
            0.2126f64.mul_add(lift(self.r), 0.7152 * lift(self.g)),
        )
    }
}

impl Display for Rgba {
    /// Writes `#rrggbb`, or `#rrggbbaa` when the colour is translucent.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 first"
        )]
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        write!(
            f,
            "#{:02x}{:02x}{:02x}",
            byte(self.r),
            byte(self.g),
            byte(self.b)
        )?;
        if self.a < 1.0 {
            write!(f, "{:02x}", byte(self.a))?;
        }
        Ok(())
    }
}

/// How strongly text stands out from the background.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Contrast {
    /// The scheme's own colours, lifted only where they'd be hard to read.
    #[default]
    Standard,
    /// Text, secondary text and hints lifted further towards black or white.
    More,
}

impl Contrast {
    /// How much contrast each kind of text is resolved to at this level.
    ///
    /// It is the level's minimums with [`SPARE`] added, so that they are
    /// still met on screen.
    fn needs(self) -> Needs {
        let least = match self {
            Self::Standard => STANDARD,
            Self::More => MORE,
        };
        Needs {
            body: least.body + SPARE,
            text: least.text + SPARE,
            secondary: least.secondary + SPARE,
            faint: least.faint + SPARE,
            icons: least.icons + SPARE,
        }
    }
}

/// The colours added and removed lines take in diffs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffColors {
    /// The scheme's green and red.
    #[default]
    GreenRed,
    /// The scheme's blue and orange, which people who can't tell green from
    /// red can.
    BlueOrange,
}

/// Choices that change how a scheme's colours are resolved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Look {
    /// How strongly text stands out.
    pub contrast: Contrast,
    /// The diff colours.
    pub diff: DiffColors,
}

/// Whether a scheme, or the window, is light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Dark text on a light background.
    Light,
    /// Light text on a dark background.
    Dark,
}

macro_rules! tokens {
    ($( $(#[$doc:meta])* $field:ident = $name:literal ),* $(,)?) => {
        /// Every colour Harlo's interface uses, resolved from one scheme.
        ///
        /// Each also has a name, such as `text-weak` for `text_weak`, which
        /// [`Tokens::get`] looks up.
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Tokens {
            $( $(#[$doc])* pub $field: Rgba, )*
            /// The contrast these were resolved for.
            pub contrast: Contrast,
        }

        impl Tokens {
            /// The colour named `name`, such as `text-weak`.
            #[must_use]
            pub fn get(&self, name: &str) -> Option<Rgba> {
                match name {
                    $( $name => Some(self.$field), )*
                    _ => None,
                }
            }

            /// Every colour's name, in the order they're declared.
            #[must_use]
            pub fn names() -> &'static [&'static str] {
                &[$( $name, )*]
            }
        }
    };
}

tokens! {
    /// The main background: the conversation and side panels.
    background_base = "background-base",
    /// The background of the rails and the sidebar.
    background_stronger = "background-stronger",
    /// Wells: code blocks, and the list beside a dialog's page.
    surface_inset_base = "surface-inset-base",
    /// Cards, tabs and the editor: raised above the background.
    surface_raised_base = "surface-raised-base",
    /// The fill of chips, badges and tracks.
    surface_raised_strong = "surface-raised-strong",
    /// The composer.
    surface_composer = "surface-composer",
    /// A dialog's card.
    surface_dialog = "surface-dialog",
    /// A menu's card.
    surface_menu = "surface-menu",
    /// A text field's fill: translucent, so it sinks into what it sits on.
    surface_field = "surface-field",
    /// A button's or a group's faint wash; its outline does the rest.
    surface_control = "surface-control",
    /// A switch's track while it is off.
    surface_switch = "surface-switch",
    /// The user's own message.
    surface_prompt = "surface-prompt",
    /// A tool panel beside the conversation.
    surface_panel = "surface-panel",
    /// The strip of tabs over the conversation.
    surface_bar = "surface-bar",
    /// The wash under a hovered item.
    surface_base_hover = "surface-base-hover",
    /// The wash under a pressed or selected item.
    surface_base_active = "surface-base-active",
    /// The main action's fill, such as the send button.
    surface_brand_base = "surface-brand-base",
    /// The main action's fill under the pointer.
    surface_brand_hover = "surface-brand-hover",
    /// An option turned on, such as a switch.
    surface_interactive_base = "surface-interactive-base",
    /// An option turned on, under the pointer.
    surface_interactive_hover = "surface-interactive-hover",
    /// A faint fill in the interactive colour.
    surface_interactive_weak = "surface-interactive-weak",
    /// The wash under the selected item, such as the open session: the
    /// interactive colour, translucent, so it tints whatever it lies on.
    surface_selected = "surface-selected",
    /// The faintest separators.
    border_weaker_base = "border-weaker-base",
    /// Outlines of raised areas and panel dividers.
    border_weak_base = "border-weak-base",
    /// Stronger outlines.
    border_base = "border-base",
    /// A text field's and the composer's outline: their boundary.
    border_input = "border-input",
    /// A button's, chip's or field's outline.
    border_control = "border-control",
    /// A control's outline under the pointer, and a switch's track.
    border_control_hover = "border-control-hover",
    /// A menu's or dialog's outline.
    border_card = "border-card",
    /// The shade over the window behind a dialog.
    scrim = "scrim",
    /// The shadow under a menu or dialog.
    shadow_base = "shadow-base",
    /// The shadow under a card or the composer.
    shadow_weak = "shadow-weak",
    /// Headings and the most important text.
    text_strong = "text-strong",
    /// Body text.
    text_base = "text-base",
    /// Secondary text, such as ages and hints.
    text_weak = "text-weak",
    /// Placeholders and disabled text.
    text_weaker = "text-weaker",
    /// Links and other text in the interactive colour, made to read.
    text_interactive_base = "text-interactive-base",
    /// Text in the interactive colour on the selected item, whose wash is
    /// made of that colour. It reads off the selected item too.
    text_interactive_selected = "text-interactive-selected",
    /// Text in the scheme's second accent, such as an agent's name.
    text_accent = "text-accent",
    /// An added line's count, as text.
    text_added = "text-added",
    /// A removed line's count, as text.
    text_removed = "text-removed",
    /// An added line's count on a selected item, whichever wash it has.
    text_added_selected = "text-added-selected",
    /// A removed line's count on a selected item, whichever wash it has.
    text_removed_selected = "text-removed-selected",
    /// Text on the main action's fill.
    text_on_brand_base = "text-on-brand-base",
    /// Text on an option turned on.
    text_on_interactive_base = "text-on-interactive-base",
    /// Outlines in the interactive colour.
    border_interactive_base = "border-interactive-base",
    /// Interactive outlines under the pointer.
    border_interactive_hover = "border-interactive-hover",
    /// The outline of a focused field.
    border_interactive_focus = "border-interactive-focus",
    /// The scheme's second accent as it is: a fill or a mark, not text.
    accent_base = "accent-base",
    /// Icons.
    icon_base = "icon-base",
    /// Secondary icons.
    icon_weak_base = "icon-weak-base",
    /// The icon of the selected rail item.
    icon_selected = "icon-selected",
    /// Success, such as a connected server: words and icons alike.
    icon_success_base = "icon-success-base",
    /// Warnings: words and icons alike.
    icon_warning_base = "icon-warning-base",
    /// Errors: words and icons alike.
    icon_critical_base = "icon-critical-base",
    /// The tint of added lines in diffs: the scheme's own colour.
    diff_added = "diff-added",
    /// The tint of removed lines in diffs: the scheme's own colour.
    diff_removed = "diff-removed",
    /// Information: words and icons alike.
    icon_info_base = "icon-info-base",
    /// Headings in replies.
    markdown_heading = "markdown-heading",
    /// Bold text in replies.
    markdown_strong = "markdown-strong",
    /// Italic text in replies.
    markdown_emph = "markdown-emph",
    /// Inline code in replies.
    markdown_code = "markdown-code",
    /// Quotes in replies.
    markdown_quote = "markdown-quote",
    /// Links in replies.
    markdown_link = "markdown-link",
    /// Comments in code.
    syntax_comment = "syntax-comment",
    /// Keywords, such as `fn` and `if`.
    syntax_keyword = "syntax-keyword",
    /// Strings.
    syntax_string = "syntax-string",
    /// Functions and methods.
    syntax_function = "syntax-function",
    /// Properties, attributes and built-ins.
    syntax_property = "syntax-property",
    /// Type names.
    syntax_type = "syntax-type",
    /// Constants and numbers.
    syntax_constant = "syntax-constant",
    /// Operators.
    syntax_operator = "syntax-operator",
    /// Punctuation, such as brackets.
    syntax_punctuation = "syntax-punctuation",
    /// Variables and parameters.
    syntax_variable = "syntax-variable",
    /// The terminal's black, which is its background.
    terminal_black = "terminal-black",
    /// The terminal's red.
    terminal_red = "terminal-red",
    /// The terminal's green.
    terminal_green = "terminal-green",
    /// The terminal's yellow.
    terminal_yellow = "terminal-yellow",
    /// The terminal's blue.
    terminal_blue = "terminal-blue",
    /// The terminal's magenta.
    terminal_magenta = "terminal-magenta",
    /// The terminal's cyan.
    terminal_cyan = "terminal-cyan",
    /// The terminal's white, which is its text.
    terminal_white = "terminal-white",
    /// The terminal's bright black: its grey.
    terminal_bright_black = "terminal-bright-black",
    /// The terminal's bright red.
    terminal_bright_red = "terminal-bright-red",
    /// The terminal's bright green.
    terminal_bright_green = "terminal-bright-green",
    /// The terminal's bright yellow.
    terminal_bright_yellow = "terminal-bright-yellow",
    /// The terminal's bright blue.
    terminal_bright_blue = "terminal-bright-blue",
    /// The terminal's bright magenta.
    terminal_bright_magenta = "terminal-bright-magenta",
    /// The terminal's bright cyan.
    terminal_bright_cyan = "terminal-bright-cyan",
    /// The terminal's bright white.
    terminal_bright_white = "terminal-bright-white",
}

impl Tokens {
    /// Returns `color` as text on this theme's surfaces, its hue kept.
    ///
    /// It is `color` itself where it reads on every surface, also under the
    /// pointer's and the selection's wash; otherwise its lightness is moved
    /// away from them until it does. For a colour the theme doesn't know,
    /// such as one an agent was given.
    #[must_use]
    pub fn ink(&self, color: Rgba) -> Rgba {
        let needs = self.contrast.needs();
        let plain = self.surfaces();
        let flat = grounds(&plain, &[self.surface_base_hover, self.surface_control]);
        let selected = washed(self.surface_selected, &plain);
        let mode = if self.text_base.luminance() > self.background_base.luminance() {
            Mode::Dark
        } else {
            Mode::Light
        };
        let text = legible(color, needs.text, &flat, mode);
        legible(text, needs.icons, &selected, mode)
    }

    /// The surfaces text is drawn on: the window, the sidebar, wells,
    /// boxes, the composer, dialogs and menus.
    #[must_use]
    pub fn surfaces(&self) -> [Rgba; 7] {
        [
            self.background_base,
            self.background_stronger,
            self.surface_inset_base,
            self.surface_raised_base,
            self.surface_composer,
            self.surface_dialog,
            self.surface_menu,
        ]
    }

    /// The terminal's sixteen named colours, black to bright white, in the
    /// order programs number them.
    #[must_use]
    pub fn terminal(&self) -> [Rgba; 16] {
        [
            self.terminal_black,
            self.terminal_red,
            self.terminal_green,
            self.terminal_yellow,
            self.terminal_blue,
            self.terminal_magenta,
            self.terminal_cyan,
            self.terminal_white,
            self.terminal_bright_black,
            self.terminal_bright_red,
            self.terminal_bright_green,
            self.terminal_bright_yellow,
            self.terminal_bright_blue,
            self.terminal_bright_magenta,
            self.terminal_bright_cyan,
            self.terminal_bright_white,
        ]
    }
}

/// A theme: every colour Harlo draws with, named by what it is for (see
/// [`semantic`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Scheme {
    /// The slug, such as `gruvbox-dark-medium`.
    pub id: String,
    /// The name people see, such as `Gruvbox Dark`.
    pub name: String,
    /// Who made it, as the theme credits them.
    pub author: String,
    /// Whether it's a dark or a light theme.
    pub mode: Mode,
    /// The colours it gives, by token.
    style: Box<semantic::Style>,
    /// The Harlo theme file it was read from; none for one read from
    /// another editor's file.
    file: Option<std::sync::Arc<str>>,
}

impl Scheme {
    /// Whether this is one of Harlo's own themes.
    #[must_use]
    pub fn is_harlo(&self) -> bool {
        self.id == HARLO_DARK || self.id == HARLO_LIGHT
    }

    /// Resolves every colour Harlo uses from the theme's own, with the
    /// standard look.
    #[must_use]
    pub fn tokens(&self) -> Tokens {
        self.tokens_with(Look::default())
    }

    /// Resolves every colour Harlo uses from the theme's own, with
    /// `look`'s contrast and diff colours.
    #[must_use]
    pub fn tokens_with(&self, look: Look) -> Tokens {
        semantic::resolve(&self.style, self.mode, look)
    }

    /// The theme as a Harlo theme file, to share or to edit.
    ///
    /// A theme read from a Harlo theme file is that file, its palette and
    /// comments kept. One read from another editor's file is written out
    /// whole: every colour as Harlo draws it with the standard contrast.
    #[must_use]
    pub fn file(&self) -> String {
        self.file
            .as_deref()
            .map_or_else(|| semantic::write(self), str::to_owned)
    }
}

/// Every bundled theme: Harlo's dark and light ones first, then the rest
/// by name.
///
/// # Panics
///
/// Panics if a bundled file isn't a complete theme. The tests check they
/// all are, so this would be a build mistake.
#[must_use]
pub fn bundled() -> Vec<Scheme> {
    let mut themes = semantic::bundled();
    themes.sort_by_cached_key(|theme| (!theme.is_harlo(), theme.name.to_lowercase()));
    themes
}

/// Harlo's own theme for `mode`.
///
/// # Panics
///
/// Panics if Harlo's bundled themes don't parse. The tests check they do.
#[must_use]
pub fn harlo(mode: Mode) -> Scheme {
    semantic::harlo(mode)
}

/// `color` held within `range` of the surfaces it is drawn on: moved
/// towards the first of them while it stands further from it than the
/// range's end, then towards `toward` until it stands at least the range's
/// start from every one.
fn toned(color: Rgba, toward: Rgba, on: &[Rgba], range: &std::ops::RangeInclusive<f64>) -> Rgba {
    let Some(&first) = on.first() else {
        return color;
    };
    let steps = |from: Rgba, to: Rgba| {
        (0..=READABLE_STEPS * 2)
            .map(move |step| to.over(from, f32::from(step) / f32::from(READABLE_STEPS * 2)))
    };
    let near = steps(color, first)
        .find(|c| c.contrast(first) <= *range.end())
        .unwrap_or(first);
    let shows = |c: Rgba| on.iter().all(|&under| c.contrast(under) >= *range.start());
    steps(near, toward).find(|&c| shows(c)).unwrap_or(toward)
}

/// What `wash`, a translucent colour, looks like laid over each of
/// `surfaces`.
fn washed(wash: Rgba, surfaces: &[Rgba]) -> Vec<Rgba> {
    surfaces
        .iter()
        .map(|&surface| wash.over(surface, wash.a))
        .collect()
}

/// `surfaces` as they are, and under each of `washes`.
fn grounds(surfaces: &[Rgba], washes: &[Rgba]) -> Vec<Rgba> {
    let mut all = surfaces.to_vec();
    for &wash in washes {
        all.extend(washed(wash, surfaces));
    }
    all
}

/// `color` as a foreground that stands `min` from everything in `against`,
/// its hue kept: see [`shifted`].
fn legible(color: Rgba, min: f64, against: &[Rgba], mode: Mode) -> Rgba {
    shifted(color, mode, |c| {
        against.iter().all(|&back| c.contrast(back) >= min)
    })
}

/// `color` where `reads` accepts it, else its lightness moved until it does.
///
/// The lightness is Oklab's, moved a step at a time away from the scheme's
/// surfaces: lighter in a dark scheme, darker in a light one. The hue is
/// kept, and the colour stays as strong as a screen can show it there. A
/// colour nothing makes acceptable becomes white or black.
fn shifted(color: Rgba, mode: Mode, reads: impl Fn(Rgba) -> bool) -> Rgba {
    let color = color.alpha(1.0);
    if reads(color) {
        return color;
    }
    let [lightness, ..] = color.oklab();
    let (step, end) = match mode {
        Mode::Dark => (LEGIBLE_STEP, Rgba::WHITE),
        Mode::Light => (-LEGIBLE_STEP, Rgba::BLACK),
    };
    (1..=LEGIBLE_STEPS)
        .map(|n| color.at_lightness((lightness + step * f32::from(n)).clamp(0.0, 1.0)))
        .find(|&c| reads(c))
        .unwrap_or(end)
}

/// `color` where it reads against every background in `against` by at least
/// `min`, else moved towards `toward` until it does.
fn readable(color: Rgba, toward: Rgba, min: f64, against: &[Rgba]) -> Rgba {
    let reads = |c: Rgba| against.iter().all(|&back| c.contrast(back) >= min);
    std::iter::once(color)
        .chain(
            (1..=READABLE_STEPS)
                .map(|step| toward.over(color, f32::from(step) / f32::from(READABLE_STEPS))),
        )
        .find(|&c| reads(c))
        .unwrap_or(toward)
}

/// The text colour for `fills`, a fill at rest and under the pointer.
///
/// It is the scheme's background or brightest colour, whichever reads
/// better, or black or white when neither stands `min` from every fill;
/// `None` when those don't either.
fn on(fills: &[Rgba], background: Rgba, brightest: Rgba, min: f64) -> Option<Rgba> {
    let least = |c: Rgba| {
        fills
            .iter()
            .map(|&fill| c.contrast(fill))
            .fold(f64::INFINITY, f64::min)
    };
    let best = |a: Rgba, b: Rgba| if least(a) >= least(b) { a } else { b };
    [best(background, brightest), best(Rgba::BLACK, Rgba::WHITE)]
        .into_iter()
        .find(|&c| least(c) >= min)
}

/// Reading a theme failed.
#[derive(Debug)]
pub struct ThemeError {
    kind: ErrorKind,
    backtrace: Backtrace,
}

#[derive(Debug)]
enum ErrorKind {
    Json(serde_json::Error),
    Format(String),
    BadColor {
        scheme: String,
        name: String,
        value: String,
    },
    UnknownToken {
        scheme: String,
        name: String,
    },
    Incomplete {
        theme: String,
        missing: Vec<String>,
    },
}

impl ThemeError {
    fn incomplete(theme: &str, missing: Vec<String>) -> Self {
        Self {
            kind: ErrorKind::Incomplete {
                theme: theme.to_owned(),
                missing,
            },
            backtrace: Backtrace::capture(),
        }
    }

    fn format(why: &str) -> Self {
        Self {
            kind: ErrorKind::Format(why.to_owned()),
            backtrace: Backtrace::capture(),
        }
    }

    fn bad_color(scheme: &str, name: &str, value: &str) -> Self {
        Self {
            kind: ErrorKind::BadColor {
                scheme: scheme.to_owned(),
                name: name.to_owned(),
                value: value.to_owned(),
            },
            backtrace: Backtrace::capture(),
        }
    }

    fn unknown_token(scheme: &str, name: &str) -> Self {
        Self {
            kind: ErrorKind::UnknownToken {
                scheme: scheme.to_owned(),
                name: name.to_owned(),
            },
            backtrace: Backtrace::capture(),
        }
    }

    /// Whether a theme named a colour Harlo doesn't have.
    #[must_use]
    pub fn is_unknown_token(&self) -> bool {
        matches!(self.kind, ErrorKind::UnknownToken { .. })
    }

    /// Whether the text wasn't a theme file at all.
    #[must_use]
    pub fn is_format(&self) -> bool {
        matches!(self.kind, ErrorKind::Json(_) | ErrorKind::Format(_))
    }

    /// Whether a theme gave a colour that wasn't a hex colour.
    #[must_use]
    pub fn is_bad_color(&self) -> bool {
        matches!(self.kind, ErrorKind::BadColor { .. })
    }

    /// Whether a theme that must give every colour left some out.
    #[must_use]
    pub fn is_incomplete(&self) -> bool {
        matches!(self.kind, ErrorKind::Incomplete { .. })
    }

    /// Where the error was found, when backtraces are enabled.
    pub fn backtrace(&self) -> &Backtrace {
        &self.backtrace
    }
}

impl Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ErrorKind::Json(e) => write!(f, "not a theme file: {e}"),
            ErrorKind::Format(why) => write!(f, "not a theme file: {why}"),
            ErrorKind::BadColor {
                scheme,
                name,
                value,
            } => write!(f, "theme {scheme:?}: {name} isn't a hex colour: {value:?}"),
            ErrorKind::UnknownToken { scheme, name } => {
                write!(f, "theme {scheme:?}: there is no colour called {name:?}")
            }
            ErrorKind::Incomplete { theme, missing } => {
                write!(f, "theme {theme:?} leaves out {}", missing.join(", "))
            }
        }
    }
}

impl std::error::Error for ThemeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ErrorKind::Json(e) => Some(e),
            ErrorKind::Format(_)
            | ErrorKind::BadColor { .. }
            | ErrorKind::UnknownToken { .. }
            | ErrorKind::Incomplete { .. } => None,
        }
    }
}

impl From<serde_json::Error> for ThemeError {
    fn from(e: serde_json::Error) -> Self {
        Self {
            kind: ErrorKind::Json(e),
            backtrace: Backtrace::capture(),
        }
    }
}
