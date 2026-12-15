//! Settings → Models: which models the model menus offer. Current ones show
//! until the user chooses; a switch shows or hides each, and the menus
//! follow.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::{Duration, UNIX_EPOCH};

use harlo::app::{Message, Section, SheetEvent};
use harlo::model::Picker;
use harlo_core::server::{Catalog, Model};
use i_slint_backend_testing::AccessibleRole;
use support::{Ui, demo};

/// "pi update" in the demo data.
const PI_UPDATE: &str = "ses_demo_03";

fn folder() -> String {
    demo::snapshot()
        .sessions
        .into_iter()
        .find(|s| s.id == PI_UPDATE)
        .map(|s| s.directory)
        .expect("a demo session")
}

/// Milliseconds `days` before the demo's clock.
fn days_ago(days: u64) -> i64 {
    let at = demo::now() - Duration::from_hours(24 * days);
    i64::try_from(
        at.duration_since(UNIX_EPOCH)
            .expect("after 1970")
            .as_millis(),
    )
    .expect("a date")
}

fn model(id: &str, name: &str, family: &str, days: Option<u64>) -> Model {
    Model {
        provider_id: "openai".into(),
        id: id.into(),
        name: name.into(),
        variants: Vec::new(),
        images: false,
        context: None,
        family: Some(family.into()),
        released: days.map(days_ago),
        free: false,
        retired: false,
    }
}

/// The window with "pi update" open, its folder offering a new model, the
/// one it superseded, and an undated one.
fn window() -> Ui {
    offering(vec![
        model("gpt-5", "Old Model", "gpt", Some(120)),
        model("gpt-5.1", "New Model", "gpt", Some(10)),
        model("custom", "Plain Model", "custom", None),
    ])
}

/// The window with "pi update" open, its folder offering `models`.
fn offering(models: Vec<Model>) -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let catalog = Catalog {
        models,
        ..Catalog::default()
    };
    let _ = app.update(Message::Catalog(folder(), Ok(Box::new(catalog))));
    support::ui(app)
}

/// Whether the model menu offers `name`.
fn offered(ui: &Ui, name: &str) -> bool {
    ui.send(Message::TogglePicker(Picker::Model));
    let shown = ui
        .find(name)
        .iter()
        .any(|e| e.accessible_role() != Some(AccessibleRole::Checkbox));
    ui.send(Message::ClosePicker);
    shown
}

#[test]
fn a_legacy_text_only_listing_does_not_reject_a_pasted_image() {
    let ui = offering(vec![model("model", "GPT-6.3 Astra", "gpt", None)]);
    ui.send(Message::Pasted(Some(vec![1, 2, 3])));
    assert!(ui.app().send_error.is_none());
    assert_eq!(ui.app().draft.attached.len(), 1);
}

#[test]
fn recent_models_show_and_a_switch_shows_or_hides_each() {
    let ui = window();
    assert!(offered(&ui, "New Model"), "the newest of its family");
    ui.send(Message::TogglePicker(Picker::Model));
    assert!(ui.shows("OpenAI"), "its provider by name, not by ID");
    assert!(!ui.shows("openai"));
    ui.send(Message::ClosePicker);
    assert!(offered(&ui, "Plain Model"), "undated");
    assert!(!offered(&ui, "Old Model"), "superseded");

    ui.send(Message::Sheet(SheetEvent::Open(Section::Models)));
    let switch = |name: &str| {
        ui.find(name)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
            .unwrap_or_else(|| panic!("a switch for {name}"))
    };
    // The page lists what the menus offer; the rest shows on asking.
    assert!(ui.shows("Listing 2 models"));
    assert!(ui.shows("Not listed: 1 not in the menus"));
    assert!(ui.find("Old Model").is_empty(), "not offered, so folded");
    assert_eq!(switch("New Model").accessible_checked(), Some(true));
    // One switched off here stays listed, to be switched back on.
    switch("New Model").invoke_accessible_default_action();
    assert_eq!(switch("New Model").accessible_checked(), Some(false));
    ui.press("Show all");
    assert!(ui.shows("Listing all 3 models"));
    assert_eq!(switch("Old Model").accessible_checked(), Some(false));
    ui.press("Show fewer");
    assert!(ui.find("Old Model").is_empty(), "folded again");
    ui.press("Show all");
    switch("Old Model").invoke_accessible_default_action();
    assert_eq!(switch("Old Model").accessible_checked(), Some(true));
    assert_eq!(
        ui.app().preferences.models.get("openai/gpt-5.1"),
        Some(&false),
        "kept as chosen"
    );

    // The search narrows the list.
    ui.fill("Search models", "plain");
    assert!(ui.shows("Plain Model"));
    assert!(!ui.shows("Old Model"));
    ui.send(Message::Sheet(SheetEvent::Close));

    assert!(offered(&ui, "Old Model"), "shown by choice");
    assert!(!offered(&ui, "New Model"), "hidden by choice");
}

#[test]
fn models_their_provider_retired_wait_in_settings_until_switched_on() {
    // No dates, as Harlo's server sends them: every current model shows.
    let retired = Model {
        retired: true,
        ..model("gpt-4", "Retired Model", "gpt", None)
    };
    let ui = offering(vec![retired, model("gpt-6", "Current Model", "gpt", None)]);
    assert!(offered(&ui, "Current Model"));
    assert!(!offered(&ui, "Retired Model"), "not until it's wanted");

    ui.send(Message::Sheet(SheetEvent::Open(Section::Models)));
    assert!(ui.shows("Listing 1 model"));
    assert!(ui.shows("Not listed: 1 older"));
    assert!(
        ui.find("Retired Model").is_empty(),
        "folded with the older ones"
    );
    assert!(!ui.find("Current Model").is_empty());

    // A search finds it wherever it is, and its switch offers it.
    ui.fill("Search models", "retired");
    let switch = ui
        .find("Retired Model")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Checkbox))
        .expect("its switch");
    assert_eq!(switch.accessible_checked(), Some(false));
    switch.invoke_accessible_default_action();
    ui.fill("Search models", "");
    assert!(!ui.find("Retired Model").is_empty(), "listed once switched");
    ui.send(Message::Sheet(SheetEvent::Close));
    assert!(offered(&ui, "Retired Model"), "shown by choice");
}

/// The windows the context bar's menu offers a model, by the steps it's
/// built from.
#[test]
fn a_models_window_steps_stop_at_its_own_window() {
    use harlo::app::{window_label, window_steps};
    let labels = |context, kept| -> Vec<String> {
        window_steps(context, kept)
            .into_iter()
            .map(window_label)
            .collect()
    };
    assert_eq!(
        labels(Some(400_000), None),
        ["Auto", "100k", "200k", "300k", "400k"]
    );
    assert_eq!(
        labels(None, None),
        ["Auto", "100k", "200k", "300k", "400k", "500k", "750k", "1M"],
        "wider steps above 500k, so they fit a line"
    );
    assert_eq!(labels(None, None).last().map(String::as_str), Some("1M"));
    assert_eq!(
        labels(Some(400_000), Some(250_000)),
        ["Auto", "100k", "200k", "250k", "300k", "400k"],
        "one kept between steps is offered too"
    );
    assert_eq!(labels(Some(64_000), None), ["Auto"], "too small for any");
}
