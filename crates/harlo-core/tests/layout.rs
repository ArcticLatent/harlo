//! Saving and loading the window layout and Harlo's own settings.
//!
//! Each test uses a scratch folder outside the repository, never the user's state folder.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;

use harlo_core::layout::{
    Appearance, ChatWidth, Layout, Preferences, Speed, Store, Tabs, TextSize,
};
use harlo_core::theme::{Contrast, DiffColors};

fn sample() -> Layout {
    Layout {
        order: vec!["/home/u/code/harlo".into(), "/home/u".into()],
        hidden: vec!["/home/u/old".into()],
        sidebar: false,
        expanded: vec!["/home/u".into()],
        panel: Some("Notes".into()),
        sidebar_width: Some(320),
        panel_width: Some(410),
        browser_width: Some(1240),
        terminal_height: Some(240),
        tabs: BTreeMap::from([(
            "Local".to_owned(),
            Tabs {
                open: vec!["ses_a".into(), "ses_b".into()],
                active: Some("ses_b".into()),
                unread: vec!["ses_c".into()],
                cleared_subagents: BTreeMap::from([("ses_child".into(), 1_799_999_999_000)]),
                followed: 1_800_000_000_000,
            },
        )]),
    }
}

#[test]
fn a_missing_file_gives_the_default_layout() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let store = Store::new(scratch.path().join("nested/harlo.db"));
    let layout = store.load().expect("no file is fine");
    assert_eq!(layout, Layout::default());
    assert!(layout.sidebar);
    assert!(!store.path().exists(), "loading creates nothing");
}

#[test]
fn a_saved_layout_loads_back_and_overwrites() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let store = Store::new(scratch.path().join("nested/harlo.db"));
    store.save(&sample()).expect("the first save");
    assert_eq!(store.load().expect("the saved layout"), sample());

    let mut changed = sample();
    changed.sidebar = true;
    changed.expanded.clear();
    store.save(&changed).expect("the second save");
    assert_eq!(store.load().expect("the saved layout"), changed);
}

#[test]
fn an_older_layout_still_loads() {
    // Before the sizes were saved, the open right panel was already named.
    let json = r#"{"panel":"Context","tabs":{"Local":{"open":["ses_a"],"active":"ses_a"}}}"#;
    let layout: Layout = serde_json::from_str(json).expect("the older layout");
    assert_eq!(layout.panel.as_deref(), Some("Context"));
    assert_eq!(layout.sidebar_width, None);
    assert_eq!(layout.tabs.get("Local").expect("its tabs").open, ["ses_a"]);
}

#[test]
fn a_layout_saved_with_panes_keeps_its_tabs() {
    // While the main area could be split into panes, the arrangement was saved too.
    let json = r#"{"tabs":{"Local":{"open":["ses_a"],"active":"ses_a",
        "dock":{"tabs":{"name":"center","group":"documents","tabs":["session:ses_a"],
        "shown":"session:ses_a"}}}}}"#;
    let layout: Layout = serde_json::from_str(json).expect("the layout with panes");
    let tabs = layout.tabs.get("Local").expect("its tabs");
    assert_eq!(tabs.open, ["ses_a"]);
    assert_eq!(tabs.active.as_deref(), Some("ses_a"));
}

#[tokio::test]
async fn saving_later_runs_off_the_calling_thread() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let store = Store::new(scratch.path().join("harlo.db"));
    store.clone().save_later(sample()).await.expect("the save");
    assert_eq!(store.load().expect("the saved layout"), sample());
}

/// The save asked for last is the one that stays, in whatever order their
/// threads get to run.
#[tokio::test]
async fn an_older_save_never_replaces_a_newer_one() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let store = Store::new(scratch.path().join("harlo.db"));
    let older = store.clone().save_draft_later("older".to_owned());
    let newer = store.clone().save_draft_later("newer".to_owned());
    let layout = store.clone().save_later(sample());
    newer.await.expect("saved");
    older.await.expect("passed over");
    layout.await.expect("saved, as it's another row");
    assert_eq!(store.load_draft().expect("a draft"), "newer");
    assert_eq!(store.load().expect("a layout"), sample());

    let late = store.clone().save_draft_later("late".to_owned());
    store.save_draft("at once").expect("saved");
    late.await.expect("passed over");
    assert_eq!(store.load_draft().expect("a draft"), "at once");
}

/// A setting only a newer Harlo knows has its default; the others stay.
#[test]
fn a_setting_from_a_newer_harlo_costs_none_of_the_others() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("harlo.db");
    let store = Store::new(&path);
    let mut chosen = store.load_preferences().expect("no file is fine");
    chosen.keep_in_tray = !chosen.keep_in_tray;
    chosen.setup_done = true;
    store.save_preferences(&chosen).expect("saved");
    let changed = rusqlite::Connection::open(&path)
        .expect("opened")
        .execute(
            "UPDATE settings SET value = json_set(value, '$.tray_icon', 'hologram')
             WHERE key = 'preferences'",
            [],
        )
        .expect("changed");
    assert_eq!(changed, 1);
    assert_eq!(store.load_preferences().expect("loaded"), chosen);
}

#[test]
fn an_unreadable_layout_is_an_error() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("harlo.db");
    std::fs::write(&path, b"not a database").expect("a junk file");
    let error = Store::new(&path).load().expect_err("junk can't be read");
    assert!(
        error.to_string().starts_with("Harlo's database failed"),
        "{error}"
    );
}

#[test]
fn preferences_load_back_beside_the_layout() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let store = Store::new(scratch.path().join("harlo.db"));
    assert_eq!(
        store.load_preferences().expect("no file is fine"),
        Preferences::default()
    );
    assert!(
        Preferences::default().reopen_tabs,
        "tabs reopen unless turned off"
    );

    store.save(&sample()).expect("the layout");
    let chosen = Preferences {
        own_themes: true,
        reopen_tabs: false,
        keep_in_tray: false,
        tray_icon: harlo_core::layout::TrayIcon::White,
        setup_done: true,
        notifications: harlo_core::notifications::Notifications {
            while_focused: true,
            quiet: harlo_core::notifications::Quiet {
                on: true,
                ..harlo_core::notifications::Quiet::default()
            },
            ..harlo_core::notifications::Notifications::default()
        },
        dark_theme: "dracula".to_owned(),
        light_theme: "github".to_owned(),
        contrast: Contrast::More,
        diff_colors: DiffColors::BlueOrange,
        motion: Speed::Off,
        chat_width: ChatWidth::Full,
        text_size: TextSize::Larger,
        code_size: TextSize::Small,
        glass: true,
        browser: true,
        browser_agents: true,
        desktop_agents: true,
        interface_font: "Noto Sans".to_owned(),
        code_font: "Fira Code".to_owned(),
        models: std::collections::BTreeMap::from([("openai/gpt-5".to_owned(), false)]),
        voice_model: "small".to_owned(),
        voice_language: "de".to_owned(),
        voice_microphone: "pulseaudio:usb-mic".to_owned(),
        check_updates: false,
        update_announced: "2.1.0".to_owned(),
        local_engine: "llamacpp".to_owned(),
        computers: vec!["-p 2222 me@buildbox".to_owned()],
        phone: true,
        phone_relay: true,
        phone_paused: true,
        meter_pin: "openrouter".to_owned(),
        meter_last: "claude-agent".to_owned(),
        appearance: Appearance::Light,
        project_models: [(
            "/home/u/code/harlo".to_owned(),
            "fake/fake-coder".to_owned(),
        )]
        .into_iter()
        .collect(),
        commit_model: Some("fake/fake-small".to_owned()),
        gitlab_host: "gitlab.example.org".to_owned(),
        forgejo_host: "http://forgejo:3000".to_owned(),
        forgejo_account: Some("forgejo:3000 me".to_owned()),
    };
    store.save_preferences(&chosen).expect("the preferences");
    assert_eq!(store.load_preferences().expect("saved"), chosen);
    assert_eq!(
        store.load().expect("the layout"),
        sample(),
        "each keeps its own row"
    );
}

/// Preferences saved before a setting existed load with its default, and a
/// setting since dropped is ignored.
#[test]
fn older_preferences_load_with_defaults() {
    let old = r#"{"reopen_tabs": false, "theme": "dracula", "appearance": "light"}"#;
    let loaded: Preferences = serde_json::from_str(old).expect("an older save");
    assert_eq!(
        loaded,
        Preferences {
            reopen_tabs: false,
            appearance: Appearance::Light,
            // Saved before Harlo's own themes were the ones it starts with.
            own_themes: false,
            ..Preferences::default()
        }
    );
}

/// Preferences saved while Harlo started with other themes move on to its
/// own, once: a theme that was chosen stays, and so does an earlier
/// starting theme chosen again afterwards.
#[test]
fn earlier_starting_themes_move_on_to_harlos_own_once() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let store = Store::new(dir.path().join("harlo.db"));
    let earlier = Preferences {
        dark_theme: "kanagawa-dragon".into(),
        light_theme: "solarized-light".into(),
        own_themes: false,
        ..Preferences::default()
    };
    store.save_preferences(&earlier).expect("saved");
    let loaded = store.load_preferences().expect("loaded");
    assert_eq!(
        loaded.dark_theme, "harlo-dark",
        "the earlier start moves on"
    );
    assert_eq!(loaded.light_theme, "solarized-light", "a chosen one stays");
    assert!(loaded.own_themes);

    let again = Preferences {
        dark_theme: "kanagawa-dragon".into(),
        ..loaded
    };
    store.save_preferences(&again).expect("saved");
    assert_eq!(
        store.load_preferences().expect("loaded").dark_theme,
        "kanagawa-dragon",
        "chosen again, it stays"
    );
}

#[test]
fn text_and_code_start_at_their_designed_sizes() {
    let normal = TextSize::default();
    assert_eq!(normal, TextSize::Normal);
    assert!((normal.scale() - 1.0).abs() < 1e-6, "the design");
    assert!(TextSize::Small.scale() < 1.0);
    assert!(TextSize::Large.scale() > normal.scale());
    assert!(TextSize::Larger.scale() > TextSize::Large.scale());
    assert!((normal.code_scale() - 1.0).abs() < 1e-6);
    assert!(TextSize::Small.code_scale() < 1.0);
    assert!(TextSize::Large.code_scale() > 1.0);
}
