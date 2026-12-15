//! The theme's tokens, pushed into the UI's `Theme` global.

// Rust guideline compliant 2026-10-09

use harlo_core::layout::{Preferences, TextSize};
use harlo_core::theme::{self, Mode, Rgba, Tokens};
use slint::{Color, ComponentHandle};

use crate::ui::{AppWindow, Fonts, Motion, Size, Theme};

/// The tokens of Harlo's own dark scheme, the default.
#[must_use]
pub fn default_tokens() -> Tokens {
    theme::harlo(Mode::Dark).tokens()
}

/// Converts a theme colour to Slint's.
#[must_use]
pub fn color(c: Rgba) -> Color {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=1 first, so the scaled value fits a u8"
    )]
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_argb_u8(channel(c.a), channel(c.r), channel(c.g), channel(c.b))
}

/// Sets every colour of `window`'s theme from `t`, the tokens of the theme
/// `theme_id`.
///
/// Harlo's own themes keep the logo's colours; any other tints it with the
/// theme's brand and accent colours.
pub fn apply(window: &AppWindow, t: &Tokens, theme_id: &str) {
    let g = window.global::<Theme>();
    g.set_own_logo(theme_id == theme::HARLO_DARK || theme_id == theme::HARLO_LIGHT);
    g.set_background_base(color(t.background_base));
    g.set_background_stronger(color(t.background_stronger));
    g.set_surface_inset_base(color(t.surface_inset_base));
    g.set_surface_raised_base(color(t.surface_raised_base));
    g.set_surface_raised_strong(color(t.surface_raised_strong));
    g.set_surface_composer(color(t.surface_composer));
    g.set_surface_base_hover(color(t.surface_base_hover));
    g.set_surface_base_active(color(t.surface_base_active));
    g.set_surface_brand_base(color(t.surface_brand_base));
    g.set_border_weaker_base(color(t.border_weaker_base));
    g.set_border_weak_base(color(t.border_weak_base));
    g.set_border_base(color(t.border_base));
    g.set_text_strong(color(t.text_strong));
    g.set_text_base(color(t.text_base));
    g.set_text_weak(color(t.text_weak));
    g.set_text_weaker(color(t.text_weaker));
    g.set_text_interactive_base(color(t.text_interactive_base));
    g.set_icon_base(color(t.icon_base));
    g.set_icon_quiet(color(t.icon_weak_base));
    g.set_icon_selected(color(t.icon_selected));
    g.set_icon_success_base(color(t.icon_success_base));
    g.set_icon_warning_base(color(t.icon_warning_base));
    g.set_icon_critical_base(color(t.icon_critical_base));
    g.set_icon_info_base(color(t.icon_info_base));
    g.set_surface_brand_hover(color(t.surface_brand_hover));
    g.set_surface_interactive_base(color(t.surface_interactive_base));
    g.set_surface_interactive_hover(color(t.surface_interactive_hover));
    g.set_surface_interactive_weak(color(t.surface_interactive_weak));
    g.set_text_on_brand_base(color(t.text_on_brand_base));
    g.set_text_on_interactive_base(color(t.text_on_interactive_base));
    g.set_border_interactive_base(color(t.border_interactive_base));
    g.set_border_interactive_hover(color(t.border_interactive_hover));
    g.set_border_interactive_focus(color(t.border_interactive_focus));
    g.set_brand_ink(color(t.ink(t.surface_brand_base)));
    g.set_accent_ink(color(t.text_interactive_base));
    g.set_selected_ink(color(t.text_interactive_selected));
    g.set_agent_ink(color(t.text_accent));
    g.set_link_ink(color(t.markdown_link));
    g.set_added_ink(color(t.text_added));
    g.set_removed_ink(color(t.text_removed));
    g.set_added_ink_selected(color(t.text_added_selected));
    g.set_removed_ink_selected(color(t.text_removed_selected));
    g.set_chip_hover(color(
        t.surface_base_hover
            .over(t.surface_raised_strong, t.surface_base_hover.a),
    ));
    g.set_control_fill(color(t.surface_control));
    g.set_control_edge(color(t.border_control));
    g.set_control_edge_hover(color(t.border_control_hover));
    g.set_switch_off(color(t.surface_switch));
    g.set_field_fill(color(t.surface_field));
    g.set_risky_edge(color(
        t.icon_critical_base.over(t.surface_raised_base, RISKY_EDGE),
    ));
    g.set_menu_fill(color(t.surface_menu));
    g.set_dialog_fill(color(t.surface_dialog));
    g.set_menu_edge(color(t.border_card));
    g.set_input_edge(color(t.border_input));
    g.set_shadow(color(t.shadow_base));
    g.set_shadow_weak(color(t.shadow_weak));
    g.set_glass_fill(if is_light(t) { GLASS_LIGHT } else { GLASS_DARK });
    g.set_selection(color(selection(t)));
    g.set_selected_tint(color(t.surface_selected));
    g.set_prompt_fill(color(t.surface_prompt));
    g.set_surface_panel(color(t.surface_panel));
    g.set_surface_bar(color(t.surface_bar));
    g.set_added_line(color(t.diff_added.over(t.surface_inset_base, PATCH_TINT)));
    g.set_removed_line(color(t.diff_removed.over(t.surface_inset_base, PATCH_TINT)));
    // A main action that can't be taken yet: a quiet fill, barely tinted.
    g.set_primary_off(color(
        t.surface_brand_base.over(t.border_weak_base, PRIMARY_OFF),
    ));
    g.set_warning_edge(color(waiting_edge(t, t.icon_warning_base)));
    g.set_question_edge(color(waiting_edge(t, t.text_interactive_base)));
    g.set_risky_ink(color(text_on(
        t,
        t.icon_critical_base,
        t.surface_raised_strong,
    )));
    g.set_scrim(color(t.scrim));
    g.set_on_warning(color(ink_on(t.icon_warning_base)));
}

/// Black or white, whichever stands out more on `fill`: marks drawn on a
/// small badge of that colour.
#[must_use]
pub fn ink_on(fill: Rgba) -> Rgba {
    let (black, white) = (
        Rgba {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        },
        Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        },
    );
    if black.contrast(fill) > white.contrast(fill) {
        black
    } else {
        white
    }
}

/// Sets how `window` moves and sizes things from Settings → Appearance:
/// motion, text and code sizes, the chat's width and glass.
pub fn apply_look(window: &AppWindow, preferences: &Preferences) {
    window
        .global::<Motion>()
        .set_speed(preferences.motion.factor());
    let size = window.global::<Size>();
    size.set_text_scale(preferences.text_size.scale());
    // Diff lines are a fixed height, which code up to Large fits.
    let code = preferences
        .code_size
        .code_scale()
        .min(TextSize::Large.code_scale());
    size.set_code_scale(code);
    size.set_chat_width(preferences.chat_width.pixels().unwrap_or(FULL_CHAT));
    window.global::<Theme>().set_glass(preferences.glass);
    let fonts = window.global::<Fonts>();
    let or_own = |chosen: &str, own: &str| {
        if chosen.is_empty() {
            own.into()
        } else {
            chosen.into()
        }
    };
    let interface = &preferences.interface_font;
    fonts.set_sans(or_own(interface, crate::model::OWN_INTERFACE_FONT));
    fonts.set_reading(or_own(interface, OWN_READING_FONT));
    fonts.set_heading(or_own(interface, OWN_HEADING_FONT));
    let code = &preferences.code_font;
    fonts.set_mono(or_own(code, crate::model::OWN_CODE_FONT));
    fonts.set_listing(or_own(code, OWN_LISTING_FONT));
    code_in_messages(if code.is_empty() {
        OWN_INLINE_FONT
    } else {
        code
    });
}

/// Draws the code inside a message's words in `family`.
///
/// Styled text asks for "a monospaced font" there, by no name, and would get
/// the computer's; this names the code font as that font. An unknown family
/// leaves the computer's in place.
fn code_in_messages(family: &str) {
    use slint::fontique_012::fontique::GenericFamily;

    let mut fonts = slint::fontique_012::shared_collection();
    if let Some(id) = fonts.family_id(family) {
        fonts.set_generic_families(GenericFamily::Monospace, std::iter::once(id));
    }
}

/// Harlo's interface font with lines 1.5 times its size apart, for messages.
///
/// Styled text takes no line height, so the room is in the font: a cut made
/// by `tools/reading-fonts.py`. A chosen font is drawn as it comes.
const OWN_READING_FONT: &str = "Harlo Reading";

/// Harlo's interface font at its semibold weight, for a message's headings.
const OWN_HEADING_FONT: &str = "Harlo Heading";

/// Harlo's code font with lines 1.45 times its size apart, for code blocks
/// and the editor.
const OWN_LISTING_FONT: &str = "Harlo Code";

/// Harlo's code font for code inside a sentence: its measures keep the frame
/// drawn around such code clear of the letters.
const OWN_INLINE_FONT: &str = "Harlo Inline";

/// The chat column's widest when it has no limit: wider than any window.
const FULL_CHAT: f32 = 100_000.0;

/// Whether `t` is a light theme's: its background is lighter than its text.
fn is_light(t: &Tokens) -> bool {
    Rgba::BLACK.contrast(t.background_base) > Rgba::BLACK.contrast(t.text_base)
}

/// How opaque a glass menu or dialog is on a dark theme: the window shows
/// through, blurred, and the card's own colour still carries its text.
const GLASS_DARK: f32 = 0.7;

/// How opaque a glass menu or dialog is on a light theme. Dark text and
/// icons show through a light card far more than light ones through a dark
/// card, so it keeps more of its own colour.
const GLASS_LIGHT: f32 = 0.82;

/// How much of the critical colour outlines a button for something that
/// can't be taken back.
const RISKY_EDGE: f32 = 0.3;

/// The contrast a card's outline needs against the card: WCAG's minimum
/// for graphics people must see.
const INK_CONTRAST: f64 = 3.0;

/// The contrast text needs against its surface: WCAG's minimum for body text.
const TEXT_CONTRAST: f64 = 4.5;

/// How many steps an accent takes towards the strongest text when it's too
/// faint to read; each keeps a tenth less of the accent.
const INK_STEPS: u8 = 10;

/// How much of its colour a main button keeps while it can't be pressed.
const PRIMARY_OFF: f32 = 0.1;

/// How much of its accent a waiting card's outline takes at least.
const WAITING_EDGE: f32 = 0.45;

/// How much more accent each step towards a readable outline adds.
const WAITING_EDGE_STEP: f32 = 0.05;

/// How much colour an added or removed diff line's background takes.
const PATCH_TINT: f32 = 0.16;

/// How far selected text's highlight stands from the page (a contrast
/// ratio): plain at a glance, as browsers and chat apps have it, without
/// glaring. More would cost the words on it their contrast.
const SELECTION_CONTRAST: f64 = 2.0;

/// How many steps the highlight tries between the page and the text.
const SELECTION_STEPS: u8 = 50;

/// The highlight behind selected text: opaque, in the accent's own hue.
///
/// It moves from the page's lightness towards the text's until it stands
/// out from the page, and stops where body text on it would read worse
/// than 4.5:1. The accent keeps its strength, where mixing it with the
/// page would leave a grey.
#[must_use]
pub fn selection(t: &Tokens) -> Rgba {
    let page = t.background_base;
    let (from, to) = (page.lightness(), t.text_base.lightness());
    let mut best = page;
    for step in 1..=SELECTION_STEPS {
        let amount = f32::from(step) / f32::from(SELECTION_STEPS);
        let wash = t
            .text_interactive_base
            .at_lightness(from + (to - from) * amount);
        if t.text_base.contrast(wash) < TEXT_CONTRAST {
            break;
        }
        best = wash;
        if wash.contrast(page) >= SELECTION_CONTRAST {
            break;
        }
    }
    best
}

/// The outline of a card waiting on the user, in `accent`.
///
/// It takes as little of the accent as it can while still standing 3:1
/// from the card (WCAG's minimum for graphics people must see), so it
/// stays quiet on dark themes and still shows on light ones, where amber
/// is faint. An accent too faint even at full strength is mixed towards
/// the strongest text until it stands out.
#[must_use]
pub fn waiting_edge(t: &Tokens, accent: Rgba) -> Rgba {
    let surface = t.surface_composer;
    let stands_out = |c: Rgba| c.contrast(surface) >= INK_CONTRAST;
    let mut amount = WAITING_EDGE;
    while amount < 1.0 {
        let edge = accent.over(surface, amount);
        if stands_out(edge) {
            return edge;
        }
        amount += WAITING_EDGE_STEP;
    }
    (0..=INK_STEPS)
        .map(|step| {
            let keep = 1.0 - f32::from(step) / f32::from(INK_STEPS);
            accent.over(t.text_strong, keep)
        })
        .find(|&c| stands_out(c))
        .unwrap_or(t.text_strong)
}

/// Text in `accent` that reads on `surface`: the accent itself when it
/// reaches 4.5:1 there, otherwise mixed towards the strongest text, and
/// past it towards black or white, until it does.
#[must_use]
pub fn text_on(t: &Tokens, accent: Rgba, surface: Rgba) -> Rgba {
    let black = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };
    let white = Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
    let far = if black.contrast(surface) > white.contrast(surface) {
        black
    } else {
        white
    };
    let steps = |from: Rgba, to: Rgba| {
        (0..=INK_STEPS).map(move |step| {
            let keep = 1.0 - f32::from(step) / f32::from(INK_STEPS);
            from.over(to, keep)
        })
    };
    steps(accent, t.text_strong)
        .chain(steps(accent.over(t.text_strong, 0.5), far))
        .find(|c| c.contrast(surface) >= TEXT_CONTRAST)
        .unwrap_or(far)
}
