//! Harlo's themes, each colour named by what it is for: the bundled ones
//! are complete and used exactly as written, a file says its colours once
//! and uses them by name, other editors' files are read into the same
//! colours with what they leave out made, what must read is moved only
//! where it doesn't, and more contrast lifts text but not the terminal or
//! code.

// Rust guideline compliant 2026-10-09

use harlo_core::theme::semantic;
use harlo_core::theme::{self, Contrast, DiffColors, Look, Mode, Rgba, Scheme, Tokens};

/// No wash at all.
const CLEAR: Rgba = Rgba {
    a: 0.0,
    ..Rgba::WHITE
};

/// `hex` as a colour.
fn rgb(hex: &str) -> Rgba {
    Rgba::parse(hex).expect("a colour")
}

/// The bundled theme with `id`.
fn bundled(id: &str) -> Scheme {
    semantic::bundled()
        .into_iter()
        .find(|theme| theme.id == id)
        .unwrap_or_else(|| panic!("the theme {id}"))
}

/// `theme`'s colours with more contrast.
fn more(theme: &Scheme) -> Tokens {
    theme.tokens_with(Look {
        contrast: Contrast::More,
        ..Look::default()
    })
}

/// The lowest contrast of `fore` over each of `surfaces` under `wash`.
fn lowest(fore: Rgba, wash: Rgba, surfaces: &[Rgba]) -> f64 {
    surfaces
        .iter()
        .map(|&surface| fore.contrast(wash.over(surface, wash.a)))
        .fold(f64::INFINITY, f64::min)
}

/// A family, in another editor's format, with one theme whose style is
/// `style`.
fn family(appearance: &str, style: &str) -> String {
    format!(
        r#"{{"name": "Test", "author": "Someone", "themes": [
            {{"name": "Test Theme", "appearance": "{appearance}", "style": {style}}}
        ]}}"#
    )
}

/// The one theme of [`family`].
fn one(appearance: &str, style: &str) -> Scheme {
    semantic::parse(&family(appearance, style))
        .expect("a family")
        .remove(0)
}

/// A Harlo theme that gives `colors` and nothing else.
fn native(appearance: &str, colors: &str) -> String {
    format!(
        r##"{{"name": "Mine", "author": "Me", "appearance": "{appearance}",
            "palette": {{"ink": "#102030", "sky": "#88aaff"}},
            "colors": {colors}}}"##
    )
}

#[test]
fn the_bundled_themes_keep_their_ids_and_are_complete() {
    let themes = semantic::bundled();
    let mut ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "ayu-dark",
            "ayu-light",
            "ayu-mirage",
            "catppuccin-frappe",
            "catppuccin-latte",
            "catppuccin-macchiato",
            "catppuccin-mocha",
            "dayfox",
            "dracula",
            "everforest-dark-medium",
            "everforest-light-medium",
            "flexoki-dark",
            "flexoki-light",
            "github",
            "github-dark",
            "github-dark-dimmed",
            "gruvbox-dark-medium",
            "gruvbox-light-medium",
            "harlo-dark",
            "harlo-light",
            "kanagawa",
            "kanagawa-dragon",
            "material",
            "material-lighter",
            "material-palenight",
            "monokai",
            "nightfox",
            "nord",
            "nord-light",
            "one-light",
            "onedark",
            "rose-pine",
            "rose-pine-dawn",
            "rose-pine-moon",
            "solarized-dark",
            "solarized-light",
            "tokyo-night-dark",
            "tokyo-night-light",
            "tokyo-night-moon",
            "tokyo-night-storm",
        ]
    );
    for theme in &themes {
        assert!(!theme.author.is_empty(), "{}", theme.id);
    }
    assert_eq!(bundled("catppuccin-mocha").mode, Mode::Dark);
    assert_eq!(bundled("nord-light").mode, Mode::Light);
    assert_eq!(theme::harlo(Mode::Dark).id, theme::HARLO_DARK);
    assert_eq!(theme::harlo(Mode::Light).id, theme::HARLO_LIGHT);
    // The themes Harlo starts with are bundled, each in its own mode.
    let has = |id: &str, mode: Mode| {
        theme::bundled()
            .iter()
            .any(|t| t.id == id && t.mode == mode)
    };
    assert!(has(theme::DEFAULT_DARK, Mode::Dark));
    assert!(has(theme::DEFAULT_LIGHT, Mode::Light));

    // The whole list: Harlo's two first, the rest by name, forty in all.
    let all = theme::bundled();
    assert_eq!(all.len(), 40);
    assert_eq!(all[0].id, theme::HARLO_DARK);
    assert_eq!(all[1].id, theme::HARLO_LIGHT);
    for theme in &themes {
        let found: Vec<&Scheme> = all.iter().filter(|s| s.id == theme.id).collect();
        assert_eq!(found.len(), 1, "{}", theme.id);
    }
    let names: Vec<String> = all[2..].iter().map(|s| s.name.to_lowercase()).collect();
    assert!(names.is_sorted(), "{names:?}");
}

/// A bundled theme is written to be used as it is: at standard contrast
/// the resolver moves none of its colours, whichever colours diffs take.
#[test]
fn a_bundled_themes_colours_are_used_exactly_as_written() {
    for theme in semantic::bundled() {
        for diff in [DiffColors::GreenRed, DiffColors::BlueOrange] {
            let look = Look {
                diff,
                ..Look::default()
            };
            let moved = semantic::corrections(&theme, look);
            let green_red = diff == DiffColors::GreenRed;
            for (name, before, after) in moved {
                // With blue and orange a count takes a colour written as a
                // line's tint, which may be moved to read as text.
                let count = ["text-added", "text-removed"]
                    .iter()
                    .any(|kind| name.starts_with(kind));
                assert!(
                    !green_red && count,
                    "{} ({diff:?}): {name} was moved from {before} to {after}",
                    theme.id
                );
            }
        }
    }
    let t = bundled("catppuccin-mocha").tokens();
    for (what, color, written) in [
        ("the workspace", t.background_base, "#1e1e2e"),
        ("the sidebar", t.background_stronger, "#181825"),
        ("a well", t.surface_inset_base, "#181825"),
        ("a chip", t.surface_raised_strong, "#313244"),
        ("the main action", t.surface_brand_base, "#cba6f7"),
        ("the text on it", t.text_on_brand_base, "#11111b"),
        ("text", t.text_base, "#cdd6f4"),
        ("secondary text", t.text_weak, "#a6adc8"),
        ("muted text", t.text_weaker, "#9399b2"),
        ("a field's outline", t.border_input, "#7f849c"),
        ("the focus outline", t.border_interactive_focus, "#cba6f7"),
        ("an agent's name", t.text_accent, "#89b4fa"),
        ("the same as a mark", t.accent_base, "#89b4fa"),
        ("a warning", t.icon_warning_base, "#f9e2af"),
        ("a link in a reply", t.markdown_link, "#89b4fa"),
    ] {
        assert_eq!(color, rgb(written), "{what}");
    }
    // A colour of the palette at an opacity stays translucent, for the
    // window to lay over the item.
    assert_eq!(t.surface_selected, rgb("#cba6f7").alpha(0.12));
    assert_eq!(t.surface_base_hover, rgb("#cdd6f4").alpha(0.08));
}

/// Harlo's own two themes resolve to the colours of the workspace's
/// design, which the pictures of it are made of.
#[test]
fn harlos_own_themes_are_the_colours_they_were() {
    let dark = theme::harlo(Mode::Dark).tokens();
    for (what, color, was) in [
        ("the workspace", dark.background_base, "#191b20"),
        ("the sidebar", dark.background_stronger, "#15171b"),
        ("a dialog", dark.surface_dialog, "#1d2025"),
        ("a user's message", dark.surface_prompt, "#26292f"),
        ("text", dark.text_base, "#d4d7df"),
        ("muted text", dark.text_weaker, "#979eac"),
        ("the accent", dark.surface_brand_base, "#ccc0fc"),
        ("a field's outline", dark.border_input, "#737882"),
        ("a button's outline", dark.border_control, "#3c4048"),
        ("a switch turned off", dark.surface_switch, "#4a4f5a"),
        (
            "the terminal's bright red",
            dark.terminal_bright_red,
            "#feabad",
        ),
    ] {
        assert_eq!(color.to_string(), was, "dark: {what}");
    }
    let light = theme::harlo(Mode::Light).tokens();
    for (what, color, was) in [
        ("the workspace", light.background_base, "#fbfafd"),
        ("the composer", light.surface_composer, "#ffffff"),
        ("a user's message", light.surface_prompt, "#f0edf6"),
        ("text", light.text_base, "#423d4f"),
        (
            "a count on a selected item",
            light.text_added_selected,
            "#296447",
        ),
        ("the scrim", light.scrim, "#1f1b2a42"),
        ("a menu's outline", light.border_card, "#d9d6e1"),
    ] {
        assert_eq!(color.to_string(), was, "light: {what}");
    }
    // With blue and orange for diffs, as before.
    let other = theme::harlo(Mode::Dark).tokens_with(Look {
        diff: DiffColors::BlueOrange,
        ..Look::default()
    });
    assert_eq!(other.diff_added, rgb("#a7c5ea"), "blue");
    assert_eq!(other.diff_removed, rgb("#efb893"), "orange");
    assert_eq!(other.icon_success_base, dark.icon_success_base);
}

#[test]
fn a_theme_says_a_colour_once_and_uses_it_by_name() {
    let text = native(
        "dark",
        r##"{"workspace": "$ink", "text": "#f0f0f0", "accent": "$sky",
            "item.selected": "$sky/25", "text.agent": "#ff99ff"}"##,
    );
    let theme = semantic::parse(&text).expect("a theme").remove(0);
    assert_eq!(theme.id, "mine", "its name, as an id");
    assert_eq!(theme.author, "Me");
    assert_eq!(theme.mode, Mode::Dark);
    let t = theme.tokens();
    assert_eq!(t.background_base, rgb("#102030"));
    assert_eq!(t.surface_interactive_base, rgb("#88aaff"));
    assert_eq!(t.surface_selected, rgb("#88aaff").alpha(0.25));
    // One key can stand for a colour used as text and as a mark.
    assert_eq!(t.text_accent, rgb("#ff99ff"));
    assert_eq!(t.accent_base, rgb("#ff99ff"));
    // What it leaves out is made, and reads.
    assert!(lowest(t.text_weak, CLEAR, &t.surfaces()) >= 4.5);
    assert!(lowest(t.text_weaker, CLEAR, &t.surfaces()) >= 4.5);
    assert_ne!(t.surface_inset_base, t.background_base);

    let with_id = text.replacen("\"name\"", "\"id\": \"my-own\", \"name\"", 1);
    let theme = semantic::parse(&with_id).expect("a theme").remove(0);
    assert_eq!(theme.id, "my-own");
}

#[test]
fn a_theme_file_that_is_wrong_says_how() {
    let unknown = semantic::parse(&native("dark", r##"{"sofa": "#fff"}"##)).expect_err("no key");
    assert!(unknown.is_unknown_token(), "{unknown}");
    assert!(unknown.to_string().contains("colors.sofa"), "{unknown}");
    for bad in [
        r#"{"workspace": "blue"}"#,
        r#"{"workspace": "$nowhere"}"#,
        r#"{"workspace": "$ink/140"}"#,
    ] {
        let error = semantic::parse(&native("dark", bad)).expect_err("no colour");
        assert!(error.is_bad_color(), "{bad}: {error}");
    }
    let syntax = native("dark", "{}").replacen(
        "\"colors\"",
        "\"syntax\": {\"verb\": \"#fff\"}, \"colors\"",
        1,
    );
    let error = semantic::parse(&syntax).expect_err("no such kind of code");
    assert!(error.is_unknown_token(), "{error}");
    for bad in ["", "[]", "{nope", r#"{"name": "x"}"#] {
        let error = semantic::parse(bad).expect_err("not a theme");
        assert!(error.is_format(), "{bad:?}: {error}");
    }
}

/// A bundled theme gives every colour; one that doesn't is refused, and
/// the error names what it leaves out.
#[test]
fn a_complete_theme_gives_every_colour() {
    let text = native("light", r##"{"workspace": "#ffffff"}"##);
    assert!(semantic::parse(&text).is_ok(), "fine for anyone's theme");
    let error = semantic::parse_complete(&text).expect_err("not complete");
    assert!(error.is_incomplete(), "{error}");
    let said = error.to_string();
    for missing in [
        "colors.sidebar",
        "colors.message.user",
        "colors.text.muted",
        "colors.diff.alt.added",
        "syntax.keyword",
        "terminal.bright_red",
    ] {
        assert!(said.contains(missing), "{missing}: {said}");
    }
    assert!(!said.contains("colors.workspace,"), "given: {said}");
    assert!(!said.contains("colors.scrim"), "made when left out: {said}");
    // Another editor's file is never one of the bundled themes.
    let other = semantic::parse_complete(&family("dark", "{}")).expect_err("a family");
    assert!(other.is_format(), "{other}");

    let required: Vec<&str> = semantic::keys()
        .filter(|(_, required)| *required)
        .map(|(key, _)| key)
        .collect();
    assert!(required.contains(&"composer") && required.contains(&"focus"));
    assert!(semantic::keys().any(|(key, required)| key == "shadow" && !required));
}

/// What is moved to read is text, icons, the focus outline and a control's
/// boundary. Surfaces are the theme's; code and terminal colours it leaves
/// out are made from the text and status colours as moved, so they read
/// where those do.
#[test]
fn only_what_must_read_is_ever_moved() {
    let faint = one(
        "dark",
        r##"{"background": "#1e1e2e", "text": "#cdd6f4", "text.muted": "#585b70",
            "text.placeholder": "#45475a", "border": "#313244",
            "text.accent": "#5a4a8a", "error": "#7a2030"}"##,
    );
    let moved = semantic::corrections(&faint, Look::default());
    let names: Vec<&str> = moved.iter().map(|(name, ..)| *name).collect();
    for expected in ["text-weak", "text-weaker", "text-interactive-base"] {
        assert!(names.contains(&expected), "{expected}: {names:?}");
    }
    for (name, before, after) in moved {
        let kept = ["background-", "diff-", "shadow-", "scrim"]
            .iter()
            .any(|kind| name.starts_with(kind))
            || (name.starts_with("surface-")
                && !name.contains("brand")
                && !name.contains("interactive")
                && name != "surface-switch");
        assert!(!kept, "{name} moved from {before} to {after}");
    }
    let t = faint.tokens();
    assert_eq!(t.syntax_keyword, t.text_base, "code in the text as moved");
    assert_eq!(
        t.syntax_comment, t.text_weaker,
        "comments in faint text as moved"
    );
    assert_eq!(
        t.terminal_red, t.icon_critical_base,
        "the terminal's red, the error's"
    );
    assert!(lowest(t.text_weak, t.surface_base_hover, &t.surfaces()) >= 4.5);
    assert!(lowest(t.text_weaker, CLEAR, &t.surfaces()) >= 4.5);
    assert!(lowest(t.border_input, CLEAR, &t.surfaces()) >= 3.0);
    assert!(lowest(t.icon_critical_base, t.surface_base_hover, &t.surfaces()) >= 4.5);
}

/// A selection wash so heavy that the theme's own text can't be made out
/// under it is thinned: its colour stays, and the text reads again.
#[test]
fn a_wash_that_swallows_the_text_is_thinned() {
    let style = r##"{"background": "#fdf6e3", "text": "#586e75",
        "ghost_element.hover": "#268bd266", "ghost_element.selected": "#268bd2cc",
        "ghost_element.active": "#586e75"}"##;
    let theme = one("light", style);
    let t = theme.tokens();
    let (given, used) = (rgb("#268bd2cc"), t.surface_selected);
    assert_eq!(
        used.alpha(1.0),
        given.alpha(1.0),
        "the wash's colour is kept"
    );
    assert!(used.a < given.a, "and it is thinner: {used}");
    assert!(
        t.surface_base_active.a < 0.5,
        "a pressed item isn't a solid block"
    );
    for wash in [
        t.surface_selected,
        t.surface_base_hover,
        t.surface_base_active,
    ] {
        let reads = lowest(t.text_base, wash, &t.surfaces());
        assert!(reads >= 4.5, "text reads {reads:.2} under {wash}");
    }
    let moved = semantic::corrections(&theme, Look::default());
    assert!(
        moved.iter().any(|(name, ..)| *name == "surface-selected"),
        "and it is listed"
    );
    // One the text reads under stays as written.
    let mocha = bundled("catppuccin-mocha").tokens();
    assert_eq!(mocha.surface_base_active, rgb("#cdd6f4").alpha(0.14));
}

#[test]
fn the_terminal_and_code_are_the_themes_at_every_contrast() {
    let theme = bundled("catppuccin-mocha");
    for t in [theme.tokens(), more(&theme)] {
        assert_eq!(t.terminal_red, rgb("#f38ba8"));
        assert_eq!(t.terminal_black, rgb("#45475a"));
        assert_eq!(t.terminal_white, rgb("#a6adc8"));
        assert_eq!(t.terminal_bright_red, rgb("#f37799"));
        assert_eq!(t.terminal_bright_black, rgb("#585b70"));
        assert_eq!(t.syntax_keyword, rgb("#cba6f7"));
        assert_eq!(t.syntax_string, rgb("#a6e3a1"));
        assert_eq!(t.syntax_function, rgb("#89b4fa"));
    }
    for theme in semantic::bundled() {
        let (standard, lifted) = (theme.tokens(), more(&theme));
        assert_eq!(standard.terminal(), lifted.terminal(), "{}", theme.id);
        for name in [
            "keyword", "string", "function", "type", "constant", "variable",
        ] {
            let name = format!("syntax-{name}");
            assert_eq!(standard.get(&name), lifted.get(&name), "{}", theme.id);
        }
    }
    // Neither is taken from the window's colours: a theme whose error red
    // differs from its terminal's red keeps both.
    let dimmed = bundled("github-dark-dimmed").tokens();
    assert_ne!(dimmed.terminal_red, dimmed.icon_critical_base);
    assert_ne!(dimmed.syntax_keyword, dimmed.text_accent);
}

/// A translucent surface in another editor's file is laid over the page
/// and kept opaque.
#[test]
fn a_translucent_surface_is_laid_over_what_is_under_it() {
    let own = one(
        "dark",
        r##"{"background": "#101010", "editor.background": "#ffffff20", "text": "#ffffffcc",
            "element.background": "#656c7633"}"##,
    )
    .tokens();
    let over = rgb("#ffffff20");
    let page = over.over(rgb("#101010"), over.a);
    assert_eq!(own.background_base, page);
    let chip = rgb("#656c7633");
    assert_eq!(own.surface_raised_strong, chip.over(page, chip.a));
    assert!((own.surface_raised_strong.a - 1.0).abs() < f32::EPSILON);
    assert!(
        (own.text_base.a - 1.0).abs() < f32::EPSILON,
        "text is opaque"
    );
}

/// A file that gives no accent, icons or status colours of some kinds gets
/// each from the nearest role it does give.
#[test]
fn a_missing_colour_comes_from_the_nearest_one_given() {
    let style = r##"{"background": "#ffffff", "text": "#24292e", "text.muted": "#6a737d",
        "border.focused": "#2188ff", "created": "#28a745", "deleted": "#d73a49",
        "terminal.ansi.yellow": "#bfa76b"}"##;
    let theme = one("light", style);
    let given = |name: &str| {
        // Before anything is moved to read.
        semantic::corrections(&theme, Look::default())
            .into_iter()
            .find(|(moved, ..)| *moved == name)
            .map_or_else(
                || theme.tokens().get(name).expect("a token"),
                |(_, before, _)| before,
            )
    };
    assert_eq!(
        given("surface-interactive-base"),
        rgb("#2188ff"),
        "the focus outline's"
    );
    assert_eq!(
        given("icon-base"),
        rgb("#24292e"),
        "icons take the text's colour"
    );
    assert_eq!(
        given("icon-weak-base"),
        rgb("#6a737d"),
        "quiet ones the muted text's"
    );
    let t = theme.tokens();
    assert_eq!(t.diff_removed, rgb("#d73a49"), "a deleted line's");
    assert_eq!(t.diff_added, rgb("#28a745"), "a created line's");
    assert_eq!(
        t.terminal_red, t.icon_critical_base,
        "the terminal's from those, as drawn"
    );
    assert_eq!(t.terminal_yellow, rgb("#bfa76b"), "but its own where given");
    // A theme with nearly nothing still resolves, from neutral colours of
    // its appearance.
    let bare = one("light", r##"{"background": "#ffffff"}"##).tokens();
    assert_eq!(bare.background_base, rgb("#ffffff"));
    assert!(bare.text_base.contrast(bare.background_base) >= 7.0);
    assert!(bare.text_weak.contrast(bare.background_base) >= 4.5);
    assert_ne!(bare.surface_inset_base, bare.background_base);
    let night = one("dark", "{}").tokens();
    assert!(night.text_base.contrast(night.background_base) >= 7.0);
}

/// Every colour of every bundled theme reads on what it is drawn on, also
/// the ones a theme may leave to Harlo: the accent on the selected item,
/// counts on it, the text on an accent fill.
#[test]
fn every_bundled_themes_colours_read() {
    for theme in semantic::bundled() {
        for (contrast, least) in [(Contrast::Standard, 4.5), (Contrast::More, 7.0)] {
            let t = theme.tokens_with(Look {
                contrast,
                ..Look::default()
            });
            let surfaces = t.surfaces();
            let id = format!("{} ({contrast:?})", theme.id);
            for (what, fore, wash) in [
                (
                    "the accent on the selected item",
                    t.text_interactive_selected,
                    t.surface_selected,
                ),
                (
                    "an added count on it",
                    t.text_added_selected,
                    t.surface_selected,
                ),
                (
                    "a removed count on it",
                    t.text_removed_selected,
                    t.surface_selected,
                ),
                (
                    "an added count on a held item",
                    t.text_added_selected,
                    t.surface_base_active,
                ),
            ] {
                let reads = lowest(fore, wash, &surfaces);
                assert!(reads >= least, "{id}: {what} reads {reads:.2}");
            }
            for (what, ink, fill) in [
                (
                    "the accent",
                    t.text_on_interactive_base,
                    t.surface_interactive_base,
                ),
                (
                    "the accent under the pointer",
                    t.text_on_interactive_base,
                    t.surface_interactive_hover,
                ),
                (
                    "the main action",
                    t.text_on_brand_base,
                    t.surface_brand_base,
                ),
                (
                    "the main action under the pointer",
                    t.text_on_brand_base,
                    t.surface_brand_hover,
                ),
            ] {
                let reads = ink.contrast(fill);
                assert!(reads >= least, "{id}: text on {what} reads {reads:.2}");
            }
        }
    }
}

/// More contrast moves text, icons, accents and a field's outline until
/// they reach its minimums; standard contrast leaves the theme's own alone.
#[test]
fn more_contrast_lifts_what_the_theme_left_faint() {
    for theme in semantic::bundled() {
        let t = more(&theme);
        let surfaces = t.surfaces();
        let clear = CLEAR;
        let id = &theme.id;
        for (what, fore, wash, least) in [
            ("text", t.text_base, clear, 7.0),
            (
                "text under the pointer",
                t.text_base,
                t.surface_base_hover,
                7.0,
            ),
            (
                "a selected item's name",
                t.text_strong,
                t.surface_selected,
                7.0,
            ),
            (
                "a held item's name",
                t.text_strong,
                t.surface_base_active,
                7.0,
            ),
            ("secondary text", t.text_weak, clear, 6.0),
            (
                "secondary text, selected",
                t.text_weak,
                t.surface_selected,
                6.0,
            ),
            ("muted text", t.text_weaker, clear, 4.5),
            ("the accent", t.text_interactive_base, clear, 7.0),
            ("a warning", t.icon_warning_base, clear, 7.0),
            ("an error", t.icon_critical_base, t.surface_base_hover, 7.0),
            ("an icon", t.icon_base, clear, 4.5),
            ("a quiet icon", t.icon_weak_base, clear, 4.5),
            ("a field's outline", t.border_input, clear, 4.5),
            ("the focus outline", t.border_interactive_focus, clear, 4.5),
        ] {
            let reads = lowest(fore, wash, &surfaces);
            assert!(
                reads >= least,
                "{id}: {what} reads {reads:.2}, needs {least}"
            );
        }
        // Surfaces are the theme's in both.
        let standard = theme.tokens();
        assert_eq!(standard.surfaces(), t.surfaces(), "{id}");
    }
    // A field's outline is the theme's until more contrast is asked for.
    let latte = bundled("catppuccin-latte");
    assert_eq!(latte.tokens().border_input, rgb("#7c7f93"), "as written");
    assert_ne!(more(&latte).border_input, rgb("#7c7f93"), "lifted");
    // So is a comment in code, the one colour of code that is ever moved.
    assert_eq!(latte.tokens().syntax_comment, rgb("#7c7f93"), "as written");
    assert_ne!(more(&latte).syntax_comment, rgb("#7c7f93"), "lifted");
}

#[test]
fn another_editors_style_can_give_harlos_own_colours() {
    let style = r##"{"background": "#101010", "text": "#eeeeee",
        "harlo.composer": "#202020", "harlo.text.agent": "#ff99ff"}"##;
    let theme = one("dark", style);
    assert_eq!(theme.id, "test-theme");
    assert_eq!(theme.author, "Someone");
    for t in [theme.tokens(), more(&theme)] {
        assert_eq!(t.surface_composer, rgb("#202020"));
        assert_eq!(t.text_accent, rgb("#ff99ff"));
    }
    let unknown = semantic::parse(&family("dark", r##"{"harlo.no-such-colour": "#fff"}"##))
        .expect_err("no such colour");
    assert!(unknown.is_unknown_token(), "{unknown}");
}

#[test]
fn another_editors_files_are_read_leniently() {
    // Comments and trailing commas are allowed; a value that isn't a colour
    // counts as not given; unknown roles are ignored.
    let text = r##"{
        // A family.
        "name": "Loose", "author": "Someone",
        "themes": [{
            "name": "Loose One", "appearance": "light",
            "style": {
                "background": "#fafafa",
                "text": "not a colour",
                "some.future.role": "#123456",
                "accents": ["#0000ff", null],
                "syntax": {"keyword": {"color": "#aa00aa", "font_style": "italic"}},
            },
        }],
    }"##;
    let theme = semantic::parse(text).expect("a lenient file").remove(0);
    let t = theme.tokens();
    assert_eq!(t.background_base, rgb("#fafafa"));
    assert!(t.text_base.contrast(t.background_base) >= 7.0, "made");
    assert_eq!(t.syntax_keyword, rgb("#aa00aa"));
    assert_eq!(t.text_interactive_base, rgb("#0000ff"));

    let error = semantic::parse(r#"{"themes": [{"name": "x"}]}"#).expect_err("not a family");
    assert!(error.is_format(), "{error}");
}

#[test]
fn themes_are_imported_from_a_folder() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let write = |name: &str, text: &str| {
        std::fs::write(folder.path().join(name), text).expect("a file written");
    };
    write("b.json", &family("dark", r##"{"background": "#000000"}"##));
    write(
        "a.json",
        &family("light", r##"{"background": "#ffffff"}"##).replace("Test Theme", "First"),
    );
    write("c.json", &native("dark", r#"{"workspace": "$ink"}"#));
    write("broken.json", "{");
    write("notes.txt", "not a theme");
    let (themes, failed) = semantic::import(folder.path());
    let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        ids,
        ["imported-first", "imported-test-theme", "imported-mine"]
    );
    assert_eq!(failed.len(), 1);
    assert!(failed[0].0.ends_with("broken.json"));
    assert!(failed[0].1.is_format());

    let (none, nothing) = semantic::import(&folder.path().join("missing"));
    assert!(none.is_empty() && nothing.is_empty());
}

#[test]
fn a_theme_read_from_a_harlo_file_exports_as_that_file() {
    let file = native("dark", r#"{"workspace": "$ink", "text": "$sky/90"}"#);
    let theme = semantic::parse(&file).expect("a theme").remove(0);
    assert_eq!(theme.file(), file);
    let dragon = bundled("kanagawa-dragon");
    assert!(dragon.file().contains("\"dragon-black0\": \"#0d0c0c\""));
}

#[test]
fn another_editors_theme_exports_whole_as_harlo_draws_it() {
    let theme = one(
        "dark",
        r##"{"background": "#101418", "text": "#d0d4d8", "text.accent": "#6aa7ec",
            "terminal.ansi.red": "#e06c75"}"##,
    );
    let written = theme.file();
    let back = semantic::parse_complete(&written).expect("a complete Harlo theme");
    assert_eq!(back.id, "test-theme");
    assert_eq!((back.name.as_str(), back.mode), ("Test Theme", Mode::Dark));
    let (was, now) = (theme.tokens(), back.tokens());
    for name in Tokens::names() {
        assert_eq!(
            was.get(name).map(|c| c.to_string()),
            now.get(name).map(|c| c.to_string()),
            "{name}"
        );
    }
}

#[test]
fn one_theme_file_is_imported_with_its_id_marked() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let path = folder.path().join("mine.json");
    std::fs::write(&path, native("light", r#"{"workspace": "$sky"}"#)).expect("written");
    let themes = semantic::import_file(&path).expect("read");
    assert_eq!(themes.len(), 1);
    assert_eq!(themes[0].id, "imported-mine");
    assert!(themes[0].file().contains("\"Mine\""));
    std::fs::write(&path, "{").expect("written");
    assert!(
        semantic::import_file(&path)
            .expect_err("broken")
            .is_format()
    );
}

/// The website's theme builder offers every bundled theme as its file
/// gives it, and every key a theme's `colors` has (`tools/site-themes.py`
/// writes its data).
#[test]
fn the_websites_theme_builder_has_every_theme_and_key() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = std::fs::read_to_string(root.join("site/builder-themes.js"))
        .expect("site/builder-themes.js");
    let json = script
        .split_once('=')
        .map(|(_, data)| data.trim().trim_end_matches(';'))
        .expect("the data");
    let data: serde_json::Value = serde_json::from_str(json).expect("JSON");
    let stale = "out of date: run tools/site-themes.py";
    let keys: Vec<(String, bool)> = data["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .map(|k| {
            (
                k[0].as_str().expect("a key").to_owned(),
                k[1].as_bool().expect("required"),
            )
        })
        .collect();
    let harlos: Vec<(String, bool)> = semantic::keys().map(|(k, r)| (k.to_owned(), r)).collect();
    assert_eq!(keys, harlos, "{stale}");
    let folder = root.join("crates/harlo-core/themes/native");
    let mut files = 0;
    for entry in std::fs::read_dir(&folder).expect("the themes") {
        let path = entry.expect("a file").path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        files += 1;
        let text = std::fs::read_to_string(&path).expect("a theme");
        let theme: serde_json::Value =
            jsonc_parser::parse_to_serde_value(&text, &jsonc_parser::ParseOptions::default())
                .expect("JSONC");
        let offered = data["themes"]
            .as_array()
            .expect("themes")
            .iter()
            .find(|t| t["id"] == theme["id"])
            .unwrap_or_else(|| panic!("{} is offered: {stale}", theme["id"]));
        assert_eq!(*offered, theme, "{stale}");
    }
    assert_eq!(
        data["themes"].as_array().map(Vec::len),
        Some(files),
        "{stale}"
    );
}

/// How far apart `a` and `b` stand, `a` laid over `b` where it is
/// translucent.
fn apart(a: Rgba, b: Rgba) -> f64 {
    a.over(b, a.a).contrast(b)
}

/// Contrast alone doesn't make a theme: its surfaces must be told apart
/// and its outlines seen. Each bundled theme keeps the sidebar, a well and
/// a card a step from the workspace, a card a step from a dialog, a chip a
/// step from the card it sits on, and outlines that show on what they
/// bound; and no two themes are the same surfaces.
#[test]
fn every_bundled_themes_surfaces_and_outlines_show() {
    let themes = semantic::bundled();
    let mut faint = Vec::new();
    for theme in &themes {
        let t = theme.tokens();
        let (id, page) = (&theme.id, t.background_base);
        let steps = [
            (
                "the sidebar from the workspace",
                t.background_stronger,
                page,
                1.02,
            ),
            (
                "a well from the workspace",
                t.surface_inset_base,
                page,
                1.02,
            ),
            (
                // Harlo Light's white card on its near-white workspace
                // stands 1.036, and wears an outline.
                "a card from the workspace",
                t.surface_raised_base,
                page,
                1.03,
            ),
            (
                "a card from a dialog",
                t.surface_raised_base,
                t.surface_dialog,
                1.04,
            ),
            (
                "the list beside a dialog's page from it",
                t.surface_inset_base,
                t.surface_dialog,
                1.04,
            ),
            (
                "a chip from its card",
                t.surface_raised_strong,
                t.surface_raised_base,
                1.08,
            ),
            (
                "the selected item from the workspace",
                t.surface_selected,
                page,
                1.12,
            ),
            (
                "a quiet outline on the workspace",
                t.border_weak_base,
                page,
                1.15,
            ),
            ("an outline on the workspace", t.border_base, page, 1.2),
            (
                "a dialog's outline on it",
                t.border_card,
                t.surface_dialog,
                1.2,
            ),
            (
                "a switch's knob on its track",
                t.text_weak,
                t.surface_switch,
                1.5,
            ),
        ];
        for (what, a, b, least) in steps {
            let stands = apart(a, b);
            if stands < least {
                faint.push(format!("{id}: {what} stands {stands:.2}, needs {least}"));
            }
        }
        let outlines = [t.border_weaker_base, t.border_weak_base, t.border_base];
        if !outlines.map(|outline| apart(outline, page)).is_sorted() {
            faint.push(format!("{id}: the outlines grow stronger in their order"));
        }
        let dark = t.text_base.contrast(Rgba::BLACK) > t.background_base.contrast(Rgba::BLACK);
        assert_eq!(
            dark,
            theme.mode == Mode::Dark,
            "{id}: light text on dark, or dark on light"
        );
    }
    assert!(faint.is_empty(), "{}", faint.join("\n"));
    for (n, theme) in themes.iter().enumerate() {
        for other in &themes[n + 1..] {
            let (a, b) = (theme.tokens(), other.tokens());
            assert!(
                a.surfaces() != b.surfaces() || a.surface_brand_base != b.surface_brand_base,
                "{} and {} are the same surfaces",
                theme.id,
                other.id
            );
        }
    }
}

/// Code a theme leaves out reads wherever its text does: a file whose text
/// is too dark for its workspace gets code and terminal colours made from
/// the text as Harlo moves it, not as written.
#[test]
fn made_code_reads_where_moved_text_does() {
    let file = r##"{"name": "Dim", "appearance": "dark",
        "colors": {"workspace": "#202020", "text": "#2a2a2a", "text.muted": "#252525"}}"##;
    let theme = semantic::parse(file).expect("a theme").remove(0);
    for contrast in [Contrast::Standard, Contrast::More] {
        let t = theme.tokens_with(Look {
            contrast,
            ..Look::default()
        });
        for code in [t.syntax_keyword, t.syntax_variable, t.terminal_white] {
            assert_eq!(code, t.text_base, "{contrast:?}");
            assert!(code.contrast(t.surface_inset_base) >= 4.5, "{contrast:?}");
        }
        assert!(
            t.syntax_comment.contrast(t.surface_inset_base) >= 4.5,
            "{contrast:?}"
        );
    }
    // What a theme gives stays its own.
    let given = r##"{"name": "Dim", "appearance": "dark",
        "colors": {"workspace": "#202020", "text": "#2a2a2a"},
        "syntax": {"keyword": "#303030"}}"##;
    let t = semantic::parse(given).expect("a theme").remove(0).tokens();
    assert_eq!(t.syntax_keyword, rgb("#303030"));
}
