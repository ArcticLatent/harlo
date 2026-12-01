//! Contrast of the resolved colours: in every bundled theme, with standard
//! and with more contrast, each foreground reads on what it is really drawn
//! on (a surface as it is, or under the pointer's, a control's or the
//! selection's wash; an item's name and body text also while it is pressed
//! or kept selected with the plain wash), and the terminal's and code's
//! colours stay the theme's own.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;

use harlo_core::theme::{self, Contrast, Look, Rgba, Scheme, Tokens};

/// What each kind of foreground needs at one contrast setting: WCAG's
/// minimums for text and for graphics, and its enhanced ones.
#[derive(Clone, Copy)]
struct Needs {
    text: f64,
    secondary: f64,
    faint: f64,
    graphics: f64,
}

/// The two contrast settings, with what each asks for.
const LOOKS: [(&str, Contrast, Needs); 2] = [
    (
        "Standard",
        Contrast::Standard,
        Needs {
            text: 4.5,
            secondary: 4.5,
            faint: 4.5,
            graphics: 3.0,
        },
    ),
    (
        "More contrast",
        Contrast::More,
        Needs {
            text: 7.0,
            secondary: 6.0,
            faint: 4.5,
            graphics: 4.5,
        },
    ),
];

/// A foreground, what it is drawn on, and the contrast it needs there.
struct Pair {
    /// The column of the report it belongs to.
    group: &'static str,
    name: &'static str,
    fore: Rgba,
    grounds: Vec<Rgba>,
    least: f64,
}

impl Pair {
    /// The lowest contrast of the foreground over its grounds.
    fn lowest(&self) -> f64 {
        self.grounds
            .iter()
            .map(|&ground| self.fore.contrast(ground))
            .fold(f64::INFINITY, f64::min)
    }
}

/// `wash`, a translucent colour, laid over each of `surfaces`.
fn washed(wash: Rgba, surfaces: &[Rgba]) -> Vec<Rgba> {
    surfaces
        .iter()
        .map(|&surface| wash.over(surface, wash.a))
        .collect()
}

/// What the theme draws on, by state.
struct Grounds {
    /// The surfaces as they are.
    plain: Vec<Rgba>,
    /// Those, and each under the pointer's and a control's wash.
    flat: Vec<Rgba>,
    /// Each surface under the pointer's wash alone.
    hovered: Vec<Rgba>,
    /// Each surface under a pressed item's wash.
    pressed: Vec<Rgba>,
    /// Each surface under the selection's wash.
    selected: Vec<Rgba>,
}

impl Grounds {
    fn of(t: &Tokens) -> Self {
        let plain = t.surfaces().to_vec();
        let hovered = washed(t.surface_base_hover, &plain);
        let mut flat = plain.clone();
        flat.extend(&hovered);
        flat.extend(washed(t.surface_control, &plain));
        Self {
            selected: washed(t.surface_selected, &plain),
            pressed: washed(t.surface_base_active, &plain),
            plain,
            flat,
            hovered,
        }
    }

    /// Everywhere an item can be: as it is, under the pointer, selected.
    fn all(&self) -> Vec<Rgba> {
        let mut all = self.flat.clone();
        all.extend(&self.selected);
        all
    }
}

/// Every semantic pair of the theme, with what `needs` asks of it.
#[expect(
    clippy::too_many_lines,
    reason = "the list of what is checked, one entry a pair, reads best in one place"
)]
fn pairs(t: &Tokens, needs: Needs) -> Vec<Pair> {
    let g = Grounds::of(t);
    let pair = |group, name, fore, grounds: &[Rgba], least| Pair {
        group,
        name,
        fore,
        grounds: grounds.to_vec(),
        least,
    };
    let all = g.all();
    // Secondary text also sits on chips; body text on a chip under the
    // pointer too.
    let mut with_chips = all.clone();
    with_chips.push(t.surface_raised_strong);
    let mut with_fills = with_chips.clone();
    with_fills.push(
        t.surface_base_hover
            .over(t.surface_raised_strong, t.surface_base_hover.a),
    );
    // An item's name, and the quiet icons beside it, also read while the
    // item is pressed, or kept selected with the plain wash.
    let mut named = with_fills.clone();
    named.extend(&g.pressed);
    let mut anywhere = all.clone();
    anywhere.extend(&g.pressed);
    // Either wash a selected item has.
    let mut chosen = g.selected.clone();
    chosen.extend(&g.pressed);
    let accent_fills = [t.surface_interactive_base, t.surface_interactive_hover];
    let brand_fills = [t.surface_brand_base, t.surface_brand_hover];
    let mut list = vec![
        pair("text", "text-strong", t.text_strong, &named, needs.text),
        pair("text", "text-base", t.text_base, &named, needs.text),
        pair(
            "secondary",
            "text-weak",
            t.text_weak,
            &with_chips,
            needs.secondary,
        ),
        // Muted text is on the surfaces as they are; an item under the
        // pointer or selected shows it in the secondary colour.
        pair("muted", "text-weaker", t.text_weaker, &g.plain, needs.faint),
        pair(
            "hovered",
            "text-base, hovered",
            t.text_base,
            &g.hovered,
            needs.text,
        ),
        pair(
            "hovered",
            "text-weak, hovered",
            t.text_weak,
            &g.hovered,
            needs.secondary,
        ),
        pair(
            "selected",
            "text-strong, selected",
            t.text_strong,
            &g.selected,
            needs.text,
        ),
        pair(
            "selected",
            "text-weak, selected",
            t.text_weak,
            &g.selected,
            needs.secondary,
        ),
        pair(
            "selected",
            "text-interactive-selected",
            t.text_interactive_selected,
            &all,
            needs.text,
        ),
        // An item selected with the plain wash: its name, its secondary
        // text (drawn in the body colour there) and its counts.
        pair(
            "selected",
            "text-strong, selected plainly",
            t.text_strong,
            &g.pressed,
            needs.text,
        ),
        pair(
            "selected",
            "text-base, selected plainly",
            t.text_base,
            &g.pressed,
            needs.text,
        ),
        pair(
            "selected",
            "text-added-selected",
            t.text_added_selected,
            &chosen,
            needs.text,
        ),
        pair(
            "selected",
            "text-removed-selected",
            t.text_removed_selected,
            &chosen,
            needs.text,
        ),
        pair(
            "icons",
            "icon-base",
            t.icon_base,
            &with_fills,
            needs.graphics,
        ),
        pair(
            "icons",
            "icon-weak-base",
            t.icon_weak_base,
            &anywhere,
            needs.graphics,
        ),
        pair(
            "on accent",
            "text-on-interactive-base",
            t.text_on_interactive_base,
            &accent_fills,
            needs.text,
        ),
        pair(
            "on accent",
            "text-on-brand-base",
            t.text_on_brand_base,
            &brand_fills,
            needs.text,
        ),
        pair(
            "focus",
            "border-interactive-focus",
            t.border_interactive_focus,
            &all,
            needs.graphics,
        ),
        pair(
            "boundaries",
            "border-input",
            t.border_input,
            &g.plain,
            needs.graphics,
        ),
        pair(
            "boundaries",
            "border-interactive-base",
            t.border_interactive_base,
            &g.plain,
            needs.graphics,
        ),
        pair(
            "boundaries",
            "surface-interactive-base",
            t.surface_interactive_base,
            &g.plain,
            needs.graphics,
        ),
    ];
    list.extend(accent_pairs(t, needs, &g));
    list
}

/// The accent, status and reply colours' pairs: text off the selected item,
/// marks beside its name on it.
fn accent_pairs(t: &Tokens, needs: Needs, g: &Grounds) -> Vec<Pair> {
    let pair = |group, name, fore, grounds: &[Rgba], least| Pair {
        group,
        name,
        fore,
        grounds: grounds.to_vec(),
        least,
    };
    let mut list = Vec::new();
    let accents = [
        ("accent", "text-interactive-base", t.text_interactive_base),
        ("accent", "text-accent", t.text_accent),
        ("status", "icon-success-base", t.icon_success_base),
        ("status", "icon-warning-base", t.icon_warning_base),
        ("status", "icon-critical-base", t.icon_critical_base),
        ("status", "icon-info-base", t.icon_info_base),
        ("status", "text-added", t.text_added),
        ("status", "text-removed", t.text_removed),
    ];
    for (group, name, fore) in accents {
        list.push(pair(group, name, fore, &g.flat, needs.text));
        // On the selected item these are marks beside its name.
        list.push(pair(
            "marks on selected",
            name,
            fore,
            &g.selected,
            needs.graphics,
        ));
    }
    let prose = [
        ("markdown-heading", t.markdown_heading),
        ("markdown-strong", t.markdown_strong),
        ("markdown-emph", t.markdown_emph),
        ("markdown-code", t.markdown_code),
        ("markdown-quote", t.markdown_quote),
        ("markdown-link", t.markdown_link),
    ];
    for (name, fore) in prose {
        list.push(pair("replies", name, fore, &g.plain, needs.text));
    }
    list
}

/// Every bundled theme at each contrast setting.
fn resolved() -> Vec<(Scheme, &'static str, Needs, Tokens)> {
    let mut all = Vec::new();
    for scheme in theme::bundled() {
        for (label, contrast, needs) in LOOKS {
            let look = Look {
                contrast,
                ..Look::default()
            };
            let tokens = scheme.tokens_with(look);
            all.push((scheme.clone(), label, needs, tokens));
        }
    }
    all
}

#[test]
fn every_foreground_reads_on_what_it_is_drawn_on() {
    let mut failures = Vec::new();
    let mut checked = 0;
    for (scheme, look, needs, t) in resolved() {
        for pair in pairs(&t, needs) {
            checked += 1;
            let lowest = pair.lowest();
            if lowest < pair.least {
                failures.push(format!(
                    "{} ({look}): {} {} reads {lowest:.2}, needs {}",
                    scheme.id, pair.name, pair.fore, pair.least
                ));
            }
        }
    }
    assert!(checked > 40 * 2 * 30, "{checked} pairs");
    // Muted text stays a step below secondary text.
    let apart = theme::bundled()
        .iter()
        .filter(|s| {
            let t = s.tokens();
            t.text_weaker != t.text_weak
        })
        .count();
    assert_eq!(apart, 40, "muted text is its own colour in every theme");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The name of the selected item reads on the selection's wash over every
/// surface an item sits on, a menu among them, in every theme.
#[test]
fn the_selected_items_accent_reads_on_its_own_wash() {
    for (scheme, look, needs, t) in resolved() {
        for surface in t.surfaces() {
            let ground = t.surface_selected.over(surface, t.surface_selected.a);
            let reads = t.text_interactive_selected.contrast(ground);
            assert!(
                reads >= needs.text,
                "{} ({look}): {reads:.2} on {ground}",
                scheme.id
            );
        }
    }
}

/// The hue of a colour: the angle of its red, green and blue around grey.
fn hue(c: Rgba) -> f32 {
    let (y, x) = (3.0_f32.sqrt() * (c.g - c.b), 2.0 * c.r - c.g - c.b);
    y.atan2(x).to_degrees()
}

/// How far apart two hues are, in degrees.
fn apart(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// How strongly coloured `c` is: the spread of its channels.
fn spread(c: Rgba) -> f32 {
    c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b)
}

/// An accent moved until it reads with more contrast is still that
/// accent: a lighter or a darker one of the same hue, not the text colour.
#[test]
fn an_accent_made_to_read_keeps_its_hue() {
    let more = Look {
        contrast: Contrast::More,
        ..Look::default()
    };
    let mut moved = 0;
    for scheme in theme::bundled() {
        let (own, t) = (scheme.tokens(), scheme.tokens_with(more));
        let accents = [
            ("accent", own.text_interactive_base, t.text_interactive_base),
            (
                "accent, selected",
                own.text_interactive_selected,
                t.text_interactive_selected,
            ),
            ("agent", own.text_accent, t.text_accent),
            ("success", own.icon_success_base, t.icon_success_base),
            ("warning", own.icon_warning_base, t.icon_warning_base),
            ("error", own.icon_critical_base, t.icon_critical_base),
            ("info", own.icon_info_base, t.icon_info_base),
        ];
        for (name, raw, made) in accents {
            if made == raw {
                continue;
            }
            moved += 1;
            // A colour too faint to have a hue, or made nearly white or
            // black, has none to compare.
            if spread(raw) < 0.15 || spread(made) < 0.08 {
                continue;
            }
            let turned = apart(hue(raw), hue(made));
            assert!(
                turned <= 25.0,
                "{}: {name} {raw} became {made}, {turned:.0} degrees away",
                scheme.id
            );
        }
    }
    assert!(moved > 0, "more contrast asks more of some accents");
}

/// The terminal draws a program's output in the theme's own sixteen
/// colours whatever contrast the window's text takes; so does code, but
/// for comments; and the accent as a fill stays the theme's.
#[test]
fn the_terminal_and_code_keep_the_themes_palette_at_every_contrast() {
    for (scheme, look, _, t) in resolved() {
        let own = scheme.tokens();
        assert_eq!(t.terminal(), own.terminal(), "{} ({look})", scheme.id);
        let code = [
            ("keyword", t.syntax_keyword, own.syntax_keyword),
            ("string", t.syntax_string, own.syntax_string),
            ("function", t.syntax_function, own.syntax_function),
            ("property", t.syntax_property, own.syntax_property),
            ("type", t.syntax_type, own.syntax_type),
            ("constant", t.syntax_constant, own.syntax_constant),
            ("variable", t.syntax_variable, own.syntax_variable),
            ("operator", t.syntax_operator, own.syntax_operator),
            ("punctuation", t.syntax_punctuation, own.syntax_punctuation),
            ("a diff's tint", t.diff_added, own.diff_added),
        ];
        for (name, color, theirs) in code {
            assert_eq!(color, theirs, "{} ({look}): {name}", scheme.id);
        }
    }
}

/// A colour the theme doesn't know, such as one an agent was given, is
/// made to read the same way.
#[test]
fn a_colour_from_outside_is_made_to_read() {
    let given = [
        Rgba::parse("#ffd700").expect("a colour"),
        Rgba::parse("#1a1a1a").expect("a colour"),
        Rgba::parse("#ff00ff").expect("a colour"),
        Rgba::parse("#f5f5f5").expect("a colour"),
    ];
    for (scheme, look, needs, t) in resolved() {
        let g = Grounds::of(&t);
        for color in given {
            let ink = t.ink(color);
            for &ground in &g.flat {
                let reads = ink.contrast(ground);
                assert!(
                    reads >= needs.text,
                    "{} ({look}): {color} as {ink} reads {reads:.2}",
                    scheme.id
                );
            }
        }
    }
    let dark = theme::harlo(theme::Mode::Dark).tokens();
    let own = dark.text_interactive_base;
    assert_eq!(dark.ink(own), own, "one that reads is left as it is");
}

/// Writes the contrast of every theme's pairs as a table, to the file
/// `HARLO_WRITE_CONTRAST_REPORT` names. Without it, this checks nothing.
#[test]
fn the_contrast_report_is_written_when_asked() {
    let Some(path) = std::env::var_os("HARLO_WRITE_CONTRAST_REPORT") else {
        return;
    };
    let groups = [
        "text",
        "secondary",
        "muted",
        "hovered",
        "selected",
        "accent",
        "status",
        "replies",
        "marks on selected",
        "icons",
        "on accent",
        "focus",
        "boundaries",
    ];
    let mut out = String::from("# Contrast of the resolved themes\n\n");
    out.push_str(
        "Each cell is the lowest contrast of that kind of foreground over everything it is \
         drawn on (each surface as it is and under the pointer's, a control's and the \
         selection's wash; an item's name, body text and quiet icons also while it is pressed or \
         kept selected with the plain wash; muted text on the surfaces as they are), with \
         how many pairs passed. The selected column is text on a selected item, with either \
         wash: its name, its secondary text, the accent and a diff's counts. The text columns (text to replies, and on \
         accent) need the text minimum; marks on selected (an accent or status mark beside \
         the selected item's name), icons, focus and boundaries the one for graphics.\n",
    );
    for (label, contrast, needs) in LOOKS {
        let _ = write!(
            out,
            "\n## {label}\n\nNeeds: text {}, secondary {}, muted {}, icons and boundaries {}.\n\n",
            needs.text, needs.secondary, needs.faint, needs.graphics
        );
        let _ = writeln!(out, "| Theme | {} | Result |", groups.join(" | "));
        let _ = writeln!(out, "|---|{}---|", "---|".repeat(groups.len()));
        let (mut themes_passing, mut pairs_all, mut pairs_passing) = (0, 0, 0);
        for scheme in theme::bundled() {
            let look = Look {
                contrast,
                ..Look::default()
            };
            let t = scheme.tokens_with(look);
            let list = pairs(&t, needs);
            let mut row = format!("| {} |", scheme.name);
            for group in groups {
                let lowest = list
                    .iter()
                    .filter(|p| p.group == group)
                    .map(Pair::lowest)
                    .fold(f64::INFINITY, f64::min);
                let _ = write!(row, " {lowest:.2} |");
            }
            let passed = list.iter().filter(|p| p.lowest() >= p.least).count();
            pairs_all += list.len();
            pairs_passing += passed;
            if passed == list.len() {
                themes_passing += 1;
            }
            let _ = writeln!(out, "{row} {passed}/{} |", list.len());
        }
        let _ = writeln!(
            out,
            "\n{themes_passing} of {} themes pass every pair; {pairs_passing} of {pairs_all} pairs pass.",
            theme::bundled().len()
        );
    }
    // The selected choice in a menu.
    out.push_str(
        "\n## The selected choice in a menu\n\nThe name of the selected row on the selection's \
         wash over the menu.\n\n| Theme | Colour | Contrast |\n|---|---|---|\n",
    );
    let mut passing = 0;
    for scheme in theme::bundled() {
        let t = scheme.tokens();
        let ground = t
            .surface_selected
            .over(t.surface_menu, t.surface_selected.a);
        let reads = t.text_interactive_selected.contrast(ground);
        passing += usize::from(reads >= 4.5);
        let _ = writeln!(
            out,
            "| {} | {} | {reads:.2} |",
            scheme.name, t.text_interactive_selected
        );
    }
    let _ = writeln!(out, "\nAt 4.5:1 or more: {passing} of 40.");
    std::fs::write(&path, out).expect("the report's folder exists");
}
