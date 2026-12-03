//! Settings → Appearance: a dark and a light theme, chosen from cards, light
//! or dark, and the window taking the chosen colours at once. Every theme
//! gives its colours by role, bundled or read from a folder.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::{App, Message, Section, Setting, SettingChoice, SheetEvent, ThemeFileEvent};
use harlo::ui::{Motion, Size, State, Theme, ThemeCard};
use harlo_core::layout::{Appearance, ChatWidth, Preferences, Speed, TextSize};
use harlo_core::theme::{
    Contrast, DEFAULT_DARK, DEFAULT_LIGHT, DiffColors, HARLO_DARK, Look, Mode, Rgba, Tokens,
};
use slint::ComponentHandle as _;
use slint::Model as _;
use support::{Ui, demo, ui};

/// Settings open at Appearance.
fn appearance(app: App) -> Ui {
    let ui = ui(app);
    ui.send(Message::Sheet(SheetEvent::Open(Section::Appearance)));
    ui
}

/// Settings open at Appearance, searched for `query`: the rows under the
/// themes are far down the page.
fn appearance_found(app: App, query: &str) -> Ui {
    let ui = appearance(app);
    ui.send(Message::Sheet(SheetEvent::Query(query.into())));
    ui
}

/// The tokens of the bundled theme `id`.
fn tokens(id: &str) -> Tokens {
    harlo_core::theme::bundled()
        .into_iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("{id} is bundled"))
        .tokens()
}

/// The window's background colour now.
fn background(ui: &Ui) -> slint::Color {
    ui.window.global::<Theme>().get_background_base()
}

/// The names on the cards of `cards`, read whole: cards below the fold
/// aren't on screen.
fn names(cards: &slint::ModelRc<ThemeCard>) -> Vec<String> {
    cards.iter().map(|card| card.name.to_string()).collect()
}

/// The names of the light theme cards that show as chosen.
fn chosen_light(ui: &Ui) -> Vec<String> {
    ui.window
        .global::<State>()
        .get_light_theme_cards()
        .iter()
        .filter(|card| card.chosen)
        .map(|card| card.name.to_string())
        .collect()
}

/// Picks theme `id` as its card would, for cards below the fold.
fn pick(ui: &Ui, id: &str) {
    ui.send(Message::Sheet(SheetEvent::Theme(id.into())));
}

#[test]
fn only_the_windows_mode_shows_its_themes_with_the_starting_one_chosen() {
    let ui = appearance(demo::app());
    assert!(ui.shows("Light or dark"));
    assert_eq!(
        ui.button("Light or dark: System").accessible_checked(),
        Some(true)
    );
    let state = ui.window.global::<State>();

    // The desktop is dark, so only the dark themes show.
    assert!(ui.shows("Dark themes"));
    assert!(!ui.shows("Light themes"));
    let dark = names(&state.get_dark_theme_cards());
    assert_eq!(dark[0], "Harlo Dark", "Harlo's own first");
    for name in ["Dracula", "Nord", "Tokyo Night", "Gruvbox Dark", "One Dark"] {
        assert!(dark.iter().any(|n| n == name), "{name} is dark");
    }
    assert!(dark.iter().all(|n| !n.contains("Light")), "{dark:?}");
    assert_eq!(state.get_light_theme_cards().row_count(), 0);
    // Kanagawa Dragon is the dark theme Harlo starts with.
    assert_eq!(
        ui.button("Kanagawa Dragon").accessible_checked(),
        Some(true)
    );
    assert_eq!(ui.button("Harlo Dark").accessible_checked(), Some(false));
    assert_eq!(ui.button("Dracula").accessible_checked(), Some(false));

    // Light shows the light themes instead, at the top.
    ui.press("Light or dark: Light");
    assert!(ui.shows("Light themes"));
    assert!(!ui.shows("Dark themes"));
    assert_eq!(state.get_dark_theme_cards().row_count(), 0);
    let light = names(&state.get_light_theme_cards());
    assert_eq!(light[0], "Harlo Light", "Harlo's own first");
    for name in ["GitHub Light", "Solarized Light", "Catppuccin Latte"] {
        assert!(light.iter().any(|n| n == name), "{name} is light");
    }
    // GitHub Light is the light theme Harlo starts with.
    assert_eq!(ui.button("GitHub Light").accessible_checked(), Some(true));
    assert_eq!(ui.button("Harlo Light").accessible_checked(), Some(false));
    ui.press("Solarized Light");
    assert_eq!(ui.app().preferences.light_theme, "solarized-light");
    assert_eq!(chosen_light(&ui), ["Solarized Light"]);
}

#[test]
fn choosing_a_theme_recolours_the_window_and_is_saved() {
    let ui = appearance(demo::app());
    let before = background(&ui);
    ui.press("Dracula");
    assert_eq!(ui.app().preferences.dark_theme, "dracula");
    assert_eq!(ui.app().preferences.light_theme, DEFAULT_LIGHT, "kept");
    assert_eq!(ui.app().tokens, tokens("dracula"));
    assert_ne!(background(&ui), before, "the window takes its colours");
    assert_eq!(
        background(&ui),
        harlo::theme::color(tokens("dracula").background_base)
    );
    assert_eq!(ui.button("Dracula").accessible_checked(), Some(true));
    assert_eq!(
        ui.button("Kanagawa Dragon").accessible_checked(),
        Some(false)
    );

    // Light shows the light theme, and Dark brings Dracula back.
    ui.press("Light or dark: Light");
    assert_eq!(ui.app().preferences.appearance, Appearance::Light);
    assert_eq!(ui.app().tokens, tokens(DEFAULT_LIGHT));
    ui.press("Light or dark: Dark");
    assert_eq!(ui.app().tokens, tokens("dracula"));
}

#[test]
fn a_fixed_appearance_turns_to_the_theme_picked() {
    let ui = appearance(demo::app());
    ui.press("Light or dark: Dark");
    pick(&ui, "github");
    assert_eq!(ui.app().preferences.light_theme, "github");
    assert_eq!(chosen_light(&ui), ["GitHub Light"]);
    assert_eq!(
        ui.app().preferences.appearance,
        Appearance::Light,
        "so the pick shows"
    );
    assert_eq!(ui.app().tokens, tokens("github"));
}

#[test]
fn system_shows_the_theme_for_the_desktops_mode() {
    let ui = appearance(demo::app());
    ui.press("Nord");
    pick(&ui, "solarized-light");
    assert_eq!(
        ui.app().preferences.appearance,
        Appearance::System,
        "System stays"
    );
    ui.send(Message::SystemDark(false));
    assert_eq!(ui.app().tokens, tokens("solarized-light"));
    ui.send(Message::SystemDark(true));
    assert_eq!(ui.app().tokens, tokens("nord"));

    // A mode chosen outright stays, whatever the desktop does.
    ui.press("Light or dark: Dark");
    ui.send(Message::SystemDark(false));
    assert_eq!(ui.app().tokens, tokens("nord"));
}

#[test]
fn a_saved_choice_comes_back_and_a_missing_theme_falls_back() {
    let saved = demo::app().with_preferences(Preferences {
        light_theme: "nord-light".to_owned(),
        appearance: Appearance::Light,
        ..Preferences::default()
    });
    assert_eq!(saved.tokens, tokens("nord-light"));

    let gone = demo::app().with_preferences(Preferences {
        dark_theme: "no-such-theme".to_owned(),
        appearance: Appearance::Dark,
        ..Preferences::default()
    });
    assert_eq!(gone.theme().id, DEFAULT_DARK);
    assert_eq!(gone.tokens, tokens(DEFAULT_DARK));

    // A light theme saved as the dark one doesn't turn the window light.
    let mixed = demo::app().with_preferences(Preferences {
        dark_theme: "github".to_owned(),
        appearance: Appearance::Dark,
        ..Preferences::default()
    });
    assert_eq!(mixed.theme().id, DEFAULT_DARK);
}

/// A theme chosen in an earlier version is found again: the forty themes
/// keep the ids they have always had, and each is the theme its id names.
#[test]
fn every_bundled_theme_saved_by_its_id_comes_back() {
    let themes = harlo_core::theme::bundled();
    assert_eq!(themes.len(), 40);
    for theme in themes {
        let saved = demo::app().with_preferences(match theme.mode {
            Mode::Dark => Preferences {
                dark_theme: theme.id.clone(),
                appearance: Appearance::Dark,
                ..Preferences::default()
            },
            Mode::Light => Preferences {
                light_theme: theme.id.clone(),
                appearance: Appearance::Light,
                ..Preferences::default()
            },
        });
        assert_eq!(saved.theme().id, theme.id);
        assert_eq!(saved.tokens, theme.tokens(), "{}", theme.id);
    }
}

#[test]
fn search_finds_themes_by_name() {
    let ui = ui(demo::app());
    ui.send(Message::Sheet(SheetEvent::Open(Section::General)));
    ui.send(Message::Sheet(SheetEvent::Query("gruv".into())));
    assert!(ui.shows("Dark themes"));
    assert!(ui.shows("Gruvbox Dark"));
    assert!(
        !ui.shows("Gruvbox Light"),
        "only the window's mode's themes"
    );
    assert!(!ui.shows("Light themes"));
    assert!(!ui.shows("Dracula"), "only the themes found");
    ui.press("Gruvbox Dark");
    assert_eq!(ui.app().preferences.dark_theme, "gruvbox-dark-medium");

    ui.send(Message::Sheet(SheetEvent::Query("latte".into())));
    assert!(
        ui.shows("No setting matches “latte”."),
        "a light theme isn't found while the window is dark"
    );

    ui.send(Message::Sheet(SheetEvent::Query("light or".into())));
    assert!(ui.shows("Light or dark"), "the choice is found too");
    assert!(!ui.shows("Gruvbox Dark"));
}

/// A theme is chosen by the id it always had, once among the cards, and
/// the window takes the colours the theme itself names.
#[test]
fn a_theme_gives_the_window_the_colours_it_names() {
    let ui = appearance(demo::app());
    let state = ui.window.global::<State>();
    let dark = names(&state.get_dark_theme_cards());
    let offered = dark.iter().filter(|n| *n == "Catppuccin Mocha").count();
    assert_eq!(offered, 1, "offered once: {dark:?}");
    assert_eq!(dark[0], "Harlo Dark", "Harlo's own stays first");
    assert_eq!(
        ui.button("Kanagawa Dragon").accessible_checked(),
        Some(true)
    );

    pick(&ui, "catppuccin-mocha");
    assert_eq!(ui.app().preferences.dark_theme, "catppuccin-mocha");
    let page = Rgba::parse("#1e1e2e").expect("a colour");
    let side = Rgba::parse("#181825").expect("a colour");
    let mauve = Rgba::parse("#cba6f7").expect("a colour");
    assert_eq!(
        background(&ui),
        harlo::theme::color(page),
        "the theme's page"
    );
    let g = ui.window.global::<Theme>();
    assert_eq!(g.get_background_stronger(), harlo::theme::color(side));
    assert_eq!(
        g.get_surface_brand_base(),
        harlo::theme::color(mauve),
        "its accent"
    );
    assert_eq!(ui.app().tokens, tokens("catppuccin-mocha"));

    // More contrast keeps its surfaces and lifts a field's outline.
    let edge = ui.app().tokens.border_input;
    choose(&ui, SettingChoice::Contrast, 1);
    assert_eq!(background(&ui), harlo::theme::color(page));
    assert!(ui.app().tokens.border_input.contrast(page) > edge.contrast(page));
    choose(&ui, SettingChoice::Contrast, 0);
    assert_eq!(ui.app().tokens.border_input, edge, "and back");
}

/// A card shows its theme as the window would take it. The colours are
/// kept from one drawing to the next, and made again when the contrast
/// changes or a theme joins the list.
#[test]
fn a_card_follows_the_contrast_chosen() {
    let ui = appearance(demo::app());
    let weak = |ui: &Ui, name: &str| {
        let cards = ui.window.global::<State>().get_dark_theme_cards();
        let card = cards.iter().find(|card| card.name == name);
        card.unwrap_or_else(|| panic!("{name} has a card")).weak
    };
    let standard = weak(&ui, "Catppuccin Mocha");
    assert_eq!(
        standard,
        harlo::theme::color(tokens("catppuccin-mocha").text_weak)
    );
    assert_eq!(weak(&ui, "Catppuccin Mocha"), standard, "the same again");
    assert_eq!(ui.app().previews().len(), ui.app().themes.len());

    choose(&ui, SettingChoice::Contrast, 1);
    let lifted = weak(&ui, "Catppuccin Mocha");
    assert_ne!(
        lifted, standard,
        "its secondary text is lifted with the window's"
    );
    choose(&ui, SettingChoice::Contrast, 0);
    assert_eq!(weak(&ui, "Catppuccin Mocha"), standard);
}

/// Theme files in a folder join the cards; one named like a theme already
/// there says it was imported, and a file that is no theme is left out.
#[test]
fn theme_files_in_a_folder_join_the_cards() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let family = |name: &str, page: &str| {
        format!(
            r##"{{"name": "Mine", "author": "Me", "themes": [{{"name": "{name}",
            "appearance": "dark", "style": {{"background": "{page}", "text": "#eeeeee"}}}}]}}"##
        )
    };
    std::fs::write(
        folder.path().join("mine.json"),
        family("Mine Dark", "#101820"),
    )
    .expect("a theme written");
    std::fs::write(
        folder.path().join("same.json"),
        family("Dracula", "#202020"),
    )
    .expect("a theme written");
    std::fs::write(folder.path().join("other.json"), r#"{"theme": {}}"#).expect("a file written");

    let mut app = demo::app();
    let before = app.themes.len();
    let failed = app.import_themes(folder.path());
    assert_eq!(failed.len(), 1, "the file that is no theme");
    assert!(failed[0].0.ends_with("other.json"));
    assert_eq!(app.themes.len(), before + 2);
    // A second reading adds nothing.
    assert_eq!(app.import_themes(folder.path()).len(), 1);
    assert_eq!(app.themes.len(), before + 2);

    let ui = appearance(app);
    let dark = names(&ui.window.global::<State>().get_dark_theme_cards());
    for name in ["Mine Dark", "Dracula", "Dracula (imported)"] {
        assert!(
            dark.iter().any(|n| n == name),
            "{name} is offered: {dark:?}"
        );
    }
    pick(&ui, "imported-mine-dark");
    let page = Rgba::parse("#101820").expect("a colour");
    assert_eq!(background(&ui), harlo::theme::color(page));
    assert_eq!(ui.app().preferences.dark_theme, "imported-mine-dark");
}

/// A saved choice of an imported theme shows once the folder is read.
#[test]
fn an_imported_theme_saved_as_the_choice_shows_once_read() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let text = r##"{"name": "Mine", "author": "Me", "themes": [{"name": "Mine Dark",
        "appearance": "dark", "style": {"background": "#101820", "text": "#eeeeee"}}]}"##;
    std::fs::write(folder.path().join("mine.json"), text).expect("a theme written");
    let mut app = demo::app().with_preferences(Preferences {
        dark_theme: "imported-mine-dark".into(),
        ..Preferences::default()
    });
    assert_eq!(
        app.tokens,
        tokens(DEFAULT_DARK),
        "not read yet: the one Harlo starts with"
    );
    assert!(app.import_themes(folder.path()).is_empty());
    let page = Rgba::parse("#101820").expect("a colour");
    assert_eq!(app.tokens.background_base, page);
}

/// A Harlo theme file, dark, named `name`, whose workspace is `page`.
fn theme_file(name: &str, page: &str) -> String {
    format!(
        r##"{{"name": "{name}", "author": "Me", "appearance": "dark",
            "colors": {{"workspace": "{page}", "text": "#eeeeee"}}}}"##
    )
}

#[test]
fn a_theme_file_imported_is_kept_beside_the_config_and_used() {
    let config = tempfile::tempdir().expect("a scratch config folder");
    let elsewhere = tempfile::tempdir().expect("a scratch folder");
    let file = elsewhere.path().join("mine.json");
    std::fs::write(&file, theme_file("Mine", "#101820")).expect("a theme written");
    let mut app = demo::app();
    app.config_folder = Some(config.path().to_path_buf());
    let ui = appearance_found(app, "import");
    assert!(ui.shows("Import a theme"));
    ui.press("Import…");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::Sheet(SheetEvent::ThemeFile(ThemeFileEvent::Import))
    )));

    let _ = ui.driver.take_tasks();
    let mut tasks = support::tasks::Tasks::new();
    ui.send(Message::Sheet(SheetEvent::ThemeFile(
        ThemeFileEvent::Chosen(Some(file)),
    )));
    assert!(tasks.until(&ui, std::time::Duration::from_secs(5), |ui| {
        ui.shows("Mine is in use.")
    }));
    let kept = config
        .path()
        .join(harlo::app::THEMES_FOLDER)
        .join("mine.json");
    assert_eq!(
        std::fs::read_to_string(&kept).expect("copied"),
        theme_file("Mine", "#101820")
    );
    assert_eq!(ui.app().preferences.dark_theme, "imported-mine");
    let page = Rgba::parse("#101820").expect("a colour");
    assert_eq!(background(&ui), harlo::theme::color(page));
    assert!(ui.app().themes.iter().any(|t| t.name == "Mine"));

    // The same theme changed in the builder and imported again takes its
    // place.
    let again = elsewhere.path().join("mine.json");
    std::fs::write(&again, theme_file("Mine", "#203040")).expect("a theme written");
    let before = ui.app().themes.len();
    ui.send(Message::Sheet(SheetEvent::ThemeFile(
        ThemeFileEvent::Chosen(Some(again)),
    )));
    let page = harlo::theme::color(Rgba::parse("#203040").expect("a colour"));
    assert!(tasks.until(&ui, std::time::Duration::from_secs(5), |ui| {
        background(ui) == page
    }));
    assert_eq!(ui.app().themes.len(), before);
}

#[test]
fn a_file_that_is_no_theme_is_not_imported_and_says_why() {
    let config = tempfile::tempdir().expect("a scratch config folder");
    let file = config.path().join("notes.json");
    std::fs::write(&file, r#"{"notes": []}"#).expect("a file written");
    let mut app = demo::app();
    app.config_folder = Some(config.path().to_path_buf());
    let ui = appearance_found(app, "import");
    let _ = ui.driver.take_tasks();
    let mut tasks = support::tasks::Tasks::new();
    ui.send(Message::Sheet(SheetEvent::ThemeFile(
        ThemeFileEvent::Chosen(Some(file)),
    )));
    assert!(tasks.until(&ui, std::time::Duration::from_secs(5), |ui| {
        ui.shows("Not imported")
    }));
    assert!(
        !config
            .path()
            .join(harlo::app::THEMES_FOLDER)
            .join("notes.json")
            .exists()
    );
    assert_eq!(
        ui.app().preferences.dark_theme,
        Preferences::default().dark_theme
    );
}

#[test]
fn the_theme_showing_is_exported_as_its_file() {
    let ui = appearance_found(demo::app(), "export");
    assert!(ui.shows("Kanagawa Dragon, as a file to share or to change in the builder."));
    ui.press("Export…");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::Sheet(SheetEvent::ThemeFile(ThemeFileEvent::Export))
    )));
    ui.send(Message::Sheet(SheetEvent::ThemeFile(
        ThemeFileEvent::Exported(Some(Ok("/somewhere/kanagawa-dragon.json".into()))),
    )));
    assert!(ui.shows("/somewhere/kanagawa-dragon.json"));
    ui.send(Message::Sheet(SheetEvent::ThemeFile(
        ThemeFileEvent::Exported(Some(Err("Permission denied".into()))),
    )));
    assert!(ui.shows("Not exported"));
    assert!(ui.shows("Permission denied"));
    // Opening Appearance again starts clean.
    ui.send(Message::Sheet(SheetEvent::Section(Section::General)));
    ui.send(Message::Sheet(SheetEvent::Section(Section::Appearance)));
    ui.send(Message::Sheet(SheetEvent::Query("export".into())));
    assert!(ui.shows("Export this theme"));
    assert!(!ui.shows("Not exported"));
}

#[test]
fn the_theme_builder_opens_on_the_website() {
    let ui = appearance_found(demo::app(), "builder");
    assert!(ui.shows("Theme builder"));
    ui.press("Open: Theme builder");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::OpenLink(url) if url == "https://harlo.run/theme-builder"
    )));
}

#[test]
fn about_credits_the_schemes_and_their_licence() {
    let ui = ui(demo::app());
    ui.send(Message::Sheet(SheetEvent::Open(Section::About)));
    assert!(ui.shows("Colour themes"));
    ui.press("Licence: Colour themes");
    assert!(
        ui.shows("Copyright (c) Konstantin Pschera (kons.ch)"),
        "a palette's notice"
    );
    // Further down than the window shows at once: the page's rows have it.
    let rows = ui.window.global::<State>().get_sheet_rows();
    assert!(
        rows.iter()
            .any(|row| row.name.contains("Copyright (c) 2021 Catppuccin")),
        "whose palette a theme is written on"
    );
}

#[test]
fn the_shade_behind_settings_is_fainter_on_a_light_theme() {
    let ui = appearance(demo::app());
    let scrim = |ui: &Ui| ui.window.global::<Theme>().get_scrim();
    let dark = scrim(&ui);
    assert_eq!(dark, harlo::theme::color(tokens(DEFAULT_DARK).scrim));
    ui.press("Light or dark: Light");
    let light = scrim(&ui);
    assert!(
        light.alpha() < dark.alpha(),
        "{light:?} over a light window, {dark:?} over a dark one"
    );
}

/// The dialog, the composer, menus, controls and shadows each take their
/// own colour from the theme, and a light theme's glass keeps more of it.
#[test]
fn each_surface_takes_its_own_colour_from_the_theme() {
    let ui = appearance(demo::app());
    let check = |ui: &Ui, id: &str| {
        let (g, t) = (ui.window.global::<Theme>(), tokens(id));
        let color = harlo::theme::color;
        assert_eq!(g.get_dialog_fill(), color(t.surface_dialog), "{id}: dialog");
        assert_eq!(g.get_menu_fill(), color(t.surface_menu), "{id}: menu");
        assert_eq!(g.get_surface_composer(), color(t.surface_composer), "{id}");
        assert_eq!(g.get_field_fill(), color(t.surface_field), "{id}: field");
        assert_eq!(
            g.get_control_edge(),
            color(t.border_control),
            "{id}: button"
        );
        assert_eq!(g.get_switch_off(), color(t.surface_switch), "{id}: switch");
        assert_eq!(g.get_shadow(), color(t.shadow_base), "{id}: shadow");
        assert_eq!(g.get_shadow_weak(), color(t.shadow_weak), "{id}: shadow");
        // Solid cards: the fills as they are.
        assert_eq!(g.get_dialog(), g.get_dialog_fill(), "{id}");
        assert_eq!(g.get_card(), g.get_menu_fill(), "{id}");
        (g.get_shadow().alpha(), g.get_glass_fill())
    };
    let (dark_shadow, dark_glass) = check(&ui, DEFAULT_DARK);
    ui.press("Light or dark: Light");
    let (light_shadow, light_glass) = check(&ui, DEFAULT_LIGHT);
    assert!(
        light_shadow < dark_shadow,
        "a light window's shadow is fainter"
    );
    assert!(
        light_glass > dark_glass,
        "light glass keeps more of its colour"
    );
    // The selected item's wash tints what it lies on.
    let wash = ui.window.global::<Theme>().get_selected_tint();
    assert!(wash.alpha() < 255, "{wash:?}");
}

/// A window colour as the theme's kind, to measure it.
fn rgba(c: slint::Color) -> Rgba {
    let part = |v: u8| f32::from(v) / 255.0;
    Rgba {
        r: part(c.red()),
        g: part(c.green()),
        b: part(c.blue()),
        a: part(c.alpha()),
    }
}

/// `wash` as the window draws it over `surface`.
fn under(wash: Rgba, surface: Rgba) -> Rgba {
    wash.over(surface, wash.a)
}

/// Checks that the window draws the theme's resolved colours, not mixes of
/// its own.
fn takes_the_resolved_colours(g: &Theme<'_>, t: &Tokens, id: &str) {
    let color = harlo::theme::color;
    assert_eq!(g.get_accent_ink(), color(t.text_interactive_base), "{id}");
    assert_eq!(
        g.get_selected_ink(),
        color(t.text_interactive_selected),
        "{id}"
    );
    assert_eq!(g.get_selected_tint(), color(t.surface_selected), "{id}");
    assert_eq!(g.get_agent_ink(), color(t.text_accent), "{id}");
    assert_eq!(g.get_input_edge(), color(t.border_input), "{id}");
    assert_eq!(g.get_added_ink(), color(t.text_added), "{id}");
    assert_eq!(
        g.get_added_ink_selected(),
        color(t.text_added_selected),
        "{id}"
    );
    assert_eq!(
        g.get_removed_ink_selected(),
        color(t.text_removed_selected),
        "{id}"
    );
    assert_eq!(g.get_icon_quiet(), color(t.icon_weak_base), "{id}");
}

/// An item kept selected with the plain wash, such as a file among the
/// changes or a button whose menu is open: its name, its secondary text
/// (drawn in the body colour there) and its counts read on that wash, in
/// every theme and at both contrast settings.
#[test]
fn a_plainly_selected_items_text_reads_in_every_theme_and_contrast() {
    let ui = appearance(demo::app());
    let g = ui.window.global::<Theme>();
    let mut faint = Vec::new();
    for scheme in harlo_core::theme::bundled() {
        for (contrast, text) in [(Contrast::Standard, 4.5), (Contrast::More, 7.0)] {
            let look = Look {
                contrast,
                ..Look::default()
            };
            harlo::theme::apply(&ui.window, &scheme.tokens_with(look), &scheme.id);
            let active = rgba(g.get_surface_base_active());
            let tint = rgba(g.get_selected_tint());
            for (name, surface) in [
                ("window", g.get_background_base()),
                ("sidebar", g.get_background_stronger()),
                ("dialog", g.get_dialog_fill()),
                ("menu", g.get_menu_fill()),
            ] {
                let held = under(active, rgba(surface));
                let tinted = under(tint, rgba(surface));
                for (what, fore, ground) in [
                    ("the name", g.get_text_strong(), held),
                    ("the secondary text", g.get_text_base(), held),
                    ("an added count", g.get_added_ink_selected(), held),
                    ("a removed count", g.get_removed_ink_selected(), held),
                    (
                        "an added count on the tint",
                        g.get_added_ink_selected(),
                        tinted,
                    ),
                    (
                        "a removed count on the tint",
                        g.get_removed_ink_selected(),
                        tinted,
                    ),
                ] {
                    let reads = rgba(fore).contrast(ground);
                    if reads < text {
                        faint.push(format!(
                            "{} ({contrast:?}): {what} on the {name} reads {reads:.2}, needs {text}",
                            scheme.id
                        ));
                    }
                }
            }
        }
    }
    assert!(faint.is_empty(), "too faint:\n{}", faint.join("\n"));
}

/// The window's own colours, in every theme and at both contrast settings:
/// the accent on the selected item is the one resolved against the
/// selection's tint, and reads there; a field's outline and the focus
/// outline show; and what is drawn in an accent off the selected item reads
/// on every surface, also under the pointer.
#[test]
fn the_windows_foregrounds_read_in_every_theme_and_contrast() {
    let ui = appearance(demo::app());
    let g = ui.window.global::<Theme>();
    let mut faint = Vec::new();
    for scheme in harlo_core::theme::bundled() {
        for (contrast, text, graphics) in
            [(Contrast::Standard, 4.5, 3.0), (Contrast::More, 7.0, 4.5)]
        {
            let look = Look {
                contrast,
                ..Look::default()
            };
            let t = scheme.tokens_with(look);
            harlo::theme::apply(&ui.window, &t, &scheme.id);
            let id = format!("{} ({contrast:?})", scheme.id);
            takes_the_resolved_colours(&g, &t, &id);
            // Measured on the colours the window holds, which are rounded
            // to a screen's 256 steps, the tint's opacity with them. The
            // resolver leaves room for that rounding, so nothing is
            // allowed for it here.
            let slack = 0.0;
            let tint = rgba(g.get_selected_tint());
            let surfaces = [
                ("window", rgba(g.get_background_base())),
                ("sidebar", rgba(g.get_background_stronger())),
                ("composer", rgba(g.get_surface_composer())),
                ("dialog", rgba(g.get_dialog_fill())),
                ("menu", rgba(g.get_menu_fill())),
            ];
            let hover = rgba(g.get_surface_base_hover());
            let mut check = |what: &str, fore: slint::Color, ground: Rgba, least: f64| {
                let reads = rgba(fore).contrast(ground);
                if reads < least - slack {
                    faint.push(format!("{id}: {what} reads {reads:.2}, needs {least}"));
                }
            };
            for (name, surface) in surfaces {
                let selected = under(tint, surface);
                check(
                    &format!("the selected item's accent on the {name}"),
                    g.get_selected_ink(),
                    selected,
                    text,
                );
                check(
                    &format!("the selected item's name on the {name}"),
                    g.get_text_strong(),
                    selected,
                    text,
                );
                for (state, ground) in [("", surface), (", hovered", under(hover, surface))] {
                    for (what, fore) in [
                        ("the accent", g.get_accent_ink()),
                        ("the brand", g.get_brand_ink()),
                        ("an agent's name", g.get_agent_ink()),
                        ("a warning", g.get_icon_warning_base()),
                        ("an error", g.get_icon_critical_base()),
                        ("success", g.get_icon_success_base()),
                        ("an added count", g.get_added_ink()),
                        ("a removed count", g.get_removed_ink()),
                    ] {
                        check(&format!("{what} on the {name}{state}"), fore, ground, text);
                    }
                }
                check(
                    &format!("a field's outline on the {name}"),
                    g.get_input_edge(),
                    surface,
                    graphics,
                );
                check(
                    &format!("the focus outline on the {name}"),
                    g.get_border_interactive_focus(),
                    surface,
                    graphics,
                );
                check(
                    &format!("secondary icons on the {name}"),
                    g.get_icon_quiet(),
                    surface,
                    graphics,
                );
            }
            check(
                "a link in a reply",
                g.get_link_ink(),
                rgba(g.get_background_base()),
                text,
            );
            check(
                "the main button's label",
                g.get_text_on_brand_base(),
                rgba(g.get_surface_brand_base()),
                text,
            );
        }
    }
    assert!(faint.is_empty(), "too faint:\n{}", faint.join("\n"));
}

#[test]
fn waiting_cards_outlines_stand_out_from_the_card_in_every_theme() {
    let mut faint = Vec::new();
    for theme in harlo_core::theme::bundled() {
        let t = theme.tokens();
        for (name, accent) in [
            ("approval", t.icon_warning_base),
            ("question", t.text_interactive_base),
        ] {
            let edge = harlo::theme::waiting_edge(&t, accent);
            let contrast = edge.contrast(t.surface_composer);
            if contrast < 3.0 {
                faint.push(format!("{} {name}: {contrast:.2}", theme.id));
            }
        }
    }
    assert!(
        faint.is_empty(),
        "outlines too faint:\n{}",
        faint.join("\n")
    );
}

#[test]
fn a_risky_buttons_label_reads_on_the_button_in_every_theme() {
    let mut faint = Vec::new();
    for theme in harlo_core::theme::bundled() {
        let t = theme.tokens();
        let ink = harlo::theme::text_on(&t, t.icon_critical_base, t.surface_raised_strong);
        let contrast = ink.contrast(t.surface_raised_strong);
        if contrast < 4.5 {
            faint.push(format!("{}: {contrast:.2}", theme.id));
        }
    }
    assert!(faint.is_empty(), "labels too faint:\n{}", faint.join("\n"));
}

#[test]
fn quiet_marks_and_key_hints_read_in_every_theme() {
    let mut faint = Vec::new();
    for theme in harlo_core::theme::bundled() {
        let t = theme.tokens();
        // The prompt rail's marks, at full strength on the session.
        let marks = t.icon_weak_base.contrast(t.background_base);
        if marks < 3.0 {
            faint.push(format!("{} rail marks: {marks:.2}", theme.id));
        }
        // "Alt+A" on the filled Allow once button.
        let hint = t.text_on_brand_base.contrast(t.surface_brand_base);
        if hint < 4.5 {
            faint.push(format!("{} key hint: {hint:.2}", theme.id));
        }
    }
    assert!(faint.is_empty(), "too faint:\n{}", faint.join("\n"));
}

#[test]
fn a_readable_accent_keeps_its_colour() {
    let t = tokens(HARLO_DARK);
    assert_eq!(
        t.ink(t.surface_brand_base),
        t.surface_brand_base,
        "Harlo's blue reads on its dark surfaces as it is"
    );
    assert_eq!(t.text_interactive_base, t.surface_brand_base);
}

/// Takes option `option` of `choice`, as its button would.
fn choose(ui: &Ui, choice: SettingChoice, option: usize) {
    ui.send(Message::Sheet(SheetEvent::Choose(choice, option)));
}

#[test]
fn the_choices_show_under_the_themes() {
    let ui = appearance(demo::app());
    let rows: Vec<String> = ui
        .window
        .global::<State>()
        .get_sheet_rows()
        .iter()
        .map(|row| row.name.to_string())
        .collect();
    let at = |name: &str| {
        rows.iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("{name} in {rows:?}"))
    };
    assert_eq!(at("Light or dark"), 0);
    assert_eq!(at("Dark themes"), 1, "the themes right under it");
    for name in [
        "Contrast",
        "Diff colours",
        "Glass",
        "Text size",
        "Code size",
        "Chat width",
        "Animation",
    ] {
        assert!(at(name) > 1, "{name} under the themes");
    }
}

#[test]
fn text_code_and_chat_sizes_reach_the_window() {
    let ui = appearance(demo::app());
    let size = ui.window.global::<Size>();
    let text = size.get_text();
    choose(&ui, SettingChoice::TextSize, 3);
    assert_eq!(ui.app().preferences.text_size, TextSize::Larger);
    assert!(size.get_text() > text * 1.15, "larger text");
    choose(&ui, SettingChoice::CodeSize, 0);
    assert_eq!(ui.app().preferences.code_size, TextSize::Small);
    assert!(size.get_code() < 12.5);
    choose(&ui, SettingChoice::ChatWidth, 2);
    assert_eq!(ui.app().preferences.chat_width, ChatWidth::Wide);
    assert!((size.get_chat_width() - 960.0).abs() < 0.5);
    choose(&ui, SettingChoice::ChatWidth, 3);
    assert!(size.get_chat_width() > 10_000.0, "no limit");
}

#[test]
fn saved_choices_apply_as_the_window_opens() {
    let ui = ui(demo::app().with_preferences(Preferences {
        text_size: TextSize::Large,
        motion: Speed::Off,
        chat_width: ChatWidth::Narrow,
        glass: true,
        ..Preferences::default()
    }));
    let size = ui.window.global::<Size>();
    assert!((size.get_text_scale() - 1.1).abs() < 1e-6);
    assert!((size.get_chat_width() - 640.0).abs() < 0.5);
    assert!(ui.window.global::<Motion>().get_speed().abs() < f32::EPSILON);
    assert!(ui.window.global::<Theme>().get_glass());
}

#[test]
fn animation_off_stops_motion_and_breathing() {
    let ui = appearance(demo::app());
    let motion = ui.window.global::<Motion>();
    assert!(motion.get_slide() > 0);
    choose(&ui, SettingChoice::Motion, 0);
    assert_eq!(ui.app().preferences.motion, Speed::Off);
    assert_eq!(motion.get_slide(), 0);
    assert!(
        (motion.get_breath_low() - 1.0).abs() < f32::EPSILON,
        "stays lit"
    );
    choose(&ui, SettingChoice::Motion, 3);
    assert!(motion.get_slide() > 200, "slow");
}

#[test]
fn contrast_and_diff_colours_recolour_the_window() {
    let ui = appearance(demo::app());
    let theme = ui.window.global::<Theme>();
    let (weak, added) = (theme.get_text_weak(), theme.get_added_ink());
    choose(&ui, SettingChoice::Contrast, 1);
    assert_eq!(ui.app().preferences.contrast, Contrast::More);
    assert_ne!(theme.get_text_weak(), weak, "secondary text lifted");
    choose(&ui, SettingChoice::DiffColors, 1);
    assert_eq!(ui.app().preferences.diff_colors, DiffColors::BlueOrange);
    assert_ne!(theme.get_added_ink(), added);
    assert_eq!(
        theme.get_added_ink(),
        harlo::theme::color(ui.app().tokens.text_added)
    );
}

#[test]
fn glass_turns_on_and_off() {
    let ui = appearance(demo::app());
    let theme = ui.window.global::<Theme>();
    assert!(!theme.get_glass());
    ui.send(Message::Sheet(SheetEvent::Switch(Setting::Glass)));
    assert!(ui.app().preferences.glass);
    assert!(theme.get_glass());
    assert!(theme.get_card().alpha() < 255, "translucent");
    ui.send(Message::Sheet(SheetEvent::Switch(Setting::Glass)));
    assert!(!theme.get_glass());
}
