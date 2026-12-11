//! Settings → Providers: the ones the server uses and how each is signed in,
//! the best-known ones to connect, and the page that signs in to one.

// Rust guideline compliant 2026-10-09

use harlo_core::server::{Connection, FieldKind, Integration, SignInMethod};
use lucide_icons::Icon;
use slint::{Image, ModelRc, SharedString, VecModel};

use super::{LINK, PROJECT, glyph, heading, int, live_field, note, pair};
use crate::app::{App, Field, Load, ProviderPage as Page, SettingChoice, SignInAttempt};
use crate::known_providers::{KNOWN, host, known};
use crate::ui::SheetRow;
use crate::window;

/// The name of the page shown under the list of providers, if one is.
pub(super) fn under(app: &App) -> Option<String> {
    let page = &app.sheets.providers;
    if page.shown.is_some() {
        return Some(
            page.integration()
                .map_or_else(|| "Provider".to_owned(), |i| i.name.clone()),
        );
    }
    match page.page {
        Page::List => None,
        Page::Directory => Some("Provider directory".to_owned()),
        Page::Claude => Some("Claude plan".to_owned()),
        Page::Usage => Some("Provider usage".to_owned()),
    }
}

/// The row that leads a page under the list: the page's name, and the
/// button back to the list.
pub(super) fn back(title: &str) -> SheetRow {
    let mut back = pair(title, "", 3);
    back.action = "All providers".into();
    back.setting = window::ALL_PROVIDERS;
    back
}

/// A row that opens a page under the list.
fn opens(name: &str, about: &str, setting: i32) -> SheetRow {
    SheetRow {
        kind: PROJECT,
        name: name.into(),
        value: about.into(),
        setting,
        plain: true,
        ..SheetRow::default()
    }
}

/// What a Claude plan is called among the providers.
const CLAUDE_PLAN: &str = "Claude plan (Pro or Max)";

/// The providers the server uses and how each is signed in, a connected
/// Claude plan among them, then the ways on: the providers to connect, and
/// what the accounts tell of their limits.
pub(super) fn provider_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.providers;
    let mut rows = vec![heading("Connected")];
    let integrations = match &page.list {
        Load::Loaded(list) => list.as_slice(),
        _ => &[],
    };
    let providers = match &app.sheets.setup {
        Load::Loaded(setup) => setup.providers.clone().unwrap_or_default(),
        _ => Vec::new(),
    };
    // The providers in use, then signed-in integrations that aren't (yet).
    let mut shown: Vec<(String, String, bool)> = providers
        .iter()
        .map(|p| (p.id.clone(), p.name.clone(), p.enabled))
        .collect();
    for integration in integrations {
        let signed = integration
            .connections
            .iter()
            .any(|c| c.credential.is_some());
        if signed
            && integration.id != harlo_core::claude::INTEGRATION
            && !shown.iter().any(|(id, ..)| *id == integration.id)
        {
            shown.push((integration.id.clone(), integration.name.clone(), true));
        }
    }
    shown.sort_by_key(|(_, name, _)| name.to_lowercase());
    for (id, name, enabled) in &shown {
        let found = integrations.iter().position(|i| i.id == *id);
        let connections = found.map_or(&[][..], |at| integrations[at].connections.as_slice());
        let mut value = signed_in(connections);
        if !enabled {
            value.push_str(" · turned off");
        }
        let icon = if connections.is_empty() {
            Icon::SlidersHorizontal
        } else {
            Icon::KeyRound
        };
        let logo = logo(id);
        rows.push(match found {
            Some(at) => SheetRow {
                kind: PROJECT,
                name: name.as_str().into(),
                value: value.into(),
                glyph: if logo.is_some() {
                    SharedString::new()
                } else {
                    glyph(icon)
                },
                logo: logo.is_some(),
                picture: logo.unwrap_or_default(),
                setting: window::OPEN_PROVIDER,
                choice: int(at),
                ..SheetRow::default()
            },
            None => pair(name, &value, 3),
        });
    }
    let plan = app.claude.connected();
    if plan {
        let mut row = opens(CLAUDE_PLAN, "Through Claude Code", window::OPEN_CLAUDE_PLAN);
        if let Some(picture) = logo("anthropic") {
            row.plain = false;
            row.logo = true;
            row.picture = picture;
        }
        rows.push(row);
    }
    match &page.list {
        Load::Failed(why) => rows.push(pair("Couldn't list providers", why, 2)),
        Load::Idle | Load::Loading if shown.is_empty() && !plan => rows.push(note("Loading…")),
        Load::Loaded(_) if shown.is_empty() && !plan => rows.push(note("None yet.")),
        _ => {}
    }
    rows.push(heading("Connect"));
    let mut browse = pair("Add a provider", "", 3);
    browse.action = "Browse providers".into();
    browse.setting = window::BROWSE_PROVIDERS;
    rows.push(browse);
    rows.push(heading("Usage"));
    rows.push(opens(
        "Plan and provider limits",
        "Limits reported by connected accounts",
        window::OPEN_PROVIDER_USAGE,
    ));
    rows
}

/// The providers to connect: the best-known ones not yet in use, then a
/// button that lists them all.
pub(super) fn directory_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.providers;
    let mut rows = Vec::new();
    // A plan connects through Claude Code, whatever the server lists.
    let integrations = match &page.list {
        Load::Loaded(list) => list.as_slice(),
        Load::Failed(why) => {
            rows.push(pair("Couldn't list providers", why, 2));
            &[]
        }
        Load::Idle | Load::Loading => {
            rows.push(note("Loading…"));
            &[]
        }
    };
    let used: Vec<&str> = match &app.sheets.setup {
        Load::Loaded(setup) => setup
            .providers
            .iter()
            .flatten()
            .map(|p| p.id.as_str())
            .collect(),
        _ => Vec::new(),
    };
    let mut popular: Vec<SheetRow> = KNOWN
        .iter()
        .filter(|k| k.popular && !used.contains(&k.id))
        .filter_map(|k| {
            let at = integrations.iter().position(|i| i.id == k.id)?;
            Some(SheetRow {
                kind: LINK,
                name: integrations[at].name.as_str().into(),
                logo: true,
                picture: logo(k.id).unwrap_or_default(),
                action: "Connect".into(),
                setting: window::OPEN_PROVIDER,
                choice: int(at),
                ..SheetRow::default()
            })
        })
        .collect();
    // A plan connects through Claude Code, on a page of its own: it goes
    // after the provider its models come from.
    if !app.claude.connected() {
        let after = popular
            .iter()
            .position(|row| row.name == "Anthropic")
            .map_or(popular.len(), |at| at + 1);
        popular.insert(
            after,
            SheetRow {
                kind: LINK,
                name: CLAUDE_PLAN.into(),
                logo: true,
                picture: logo("anthropic").unwrap_or_default(),
                action: "Connect".into(),
                setting: window::OPEN_CLAUDE_PLAN,
                ..SheetRow::default()
            },
        );
    }
    if !popular.is_empty() {
        rows.push(heading("Popular"));
        rows.extend(popular);
    }
    let mut more = pair("More providers", "", 3);
    more.action = "Show more".into();
    more.setting = window::ADD_PROVIDER;
    rows.push(more);
    rows
}

/// Provider `id`'s logo, a one-colour picture, if Harlo has one. The
/// logos' licences sit beside them in `ui/images/providers`.
fn logo(id: &str) -> Option<Image> {
    let svg: &[u8] = match id {
        "openai" => include_bytes!("../../../ui/images/providers/openai.svg"),
        "anthropic" => include_bytes!("../../../ui/images/providers/anthropic.svg"),
        "opencode" | "opencode-go" => {
            include_bytes!("../../../ui/images/providers/opencode.svg")
        }
        "openrouter" => include_bytes!("../../../ui/images/providers/openrouter.svg"),
        "google" => include_bytes!("../../../ui/images/providers/google.svg"),
        "xai" => include_bytes!("../../../ui/images/providers/xai.svg"),
        "deepseek" => include_bytes!("../../../ui/images/providers/deepseek.svg"),
        "mistral" => include_bytes!("../../../ui/images/providers/mistral.svg"),
        "minimax" => include_bytes!("../../../ui/images/providers/minimax-coding-plan.svg"),
        "zai" => include_bytes!("../../../ui/images/providers/zai-coding-plan.svg"),
        "moonshotai" => include_bytes!("../../../ui/images/providers/kimi-for-coding.svg"),
        "groq" => include_bytes!("../../../ui/images/providers/groq.svg"),
        "cerebras" => include_bytes!("../../../ui/images/providers/cerebras.svg"),
        "togetherai" => include_bytes!("../../../ui/images/providers/together.svg"),
        "fireworks-ai" => include_bytes!("../../../ui/images/providers/fireworks.svg"),
        harlo_core::claude::INTEGRATION => {
            include_bytes!("../../../ui/images/providers/claude-code.svg")
        }
        _ => return None,
    };
    Image::load_from_svg_data(svg).ok()
}

/// How a provider is signed in, in words, from its connections.
fn signed_in(connections: &[Connection]) -> String {
    if connections.iter().any(|c| c.needs_sign_in.is_some()) {
        return "Needs signing in again".to_owned();
    }
    let ways: Vec<String> = connections.iter().map(connection_words).collect();
    if ways.is_empty() {
        "No sign-in needed".to_owned()
    } else {
        ways.join(" · ")
    }
}

/// One connection, in words.
fn connection_words(connection: &Connection) -> String {
    match connection.method.as_deref() {
        _ if connection.credential.is_none() => format!("From {}", connection.label),
        Some("key") => "Signed in with a key".to_owned(),
        Some("external") => "Signed in with the server's own credentials".to_owned(),
        _ => "Signed in".to_owned(),
    }
}

/// A provider's sign-in page: how it's signed in now, the ways to sign in,
/// the chosen way's form, and a sign-in that has started.
pub(super) fn sign_in_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.providers;
    let Some(integration) = page.integration() else {
        let mut back = pair("Provider", "No longer listed by the server", 3);
        back.action = "All providers".into();
        back.setting = window::ALL_PROVIDERS;
        return vec![back];
    };
    // The guide has no line saying where the page is: there the page
    // starts with its name and the way back.
    let mut rows = Vec::new();
    if app.sheets.open == Some(crate::app::Sheet::Setup) {
        rows.push(back(&integration.name));
    }
    if let Some(done) = &page.done {
        rows.push(pair("", done, 1));
    }
    if let Some(why) = &page.error {
        rows.push(pair("That didn't work", why, 2));
    }
    // One way to sign in at a time: which, where there are several, then
    // that way's one step.
    let methods = page.methods();
    if methods.len() > 1 {
        let options: Vec<SharedString> = methods
            .iter()
            .map(|(_, method)| method_label(method).into())
            .collect();
        rows.push(SheetRow {
            kind: 4,
            name: "Sign-in method".into(),
            setting: methods
                .iter()
                .position(|(at, _)| *at == page.method)
                .map_or(-1, int),
            options: ModelRc::new(VecModel::from(options)),
            choice: int(SettingChoice::ALL
                .iter()
                .position(|c| *c == SettingChoice::SignInMethod)
                .unwrap_or_default()),
            ..SheetRow::default()
        });
    }
    if let Some(method) = page.chosen().filter(|_| !methods.is_empty()) {
        method_rows(app, method, &mut rows);
    }
    connection_rows(app, integration, &mut rows);
    rows
}

/// How the provider is signed in now, each sign-in with Remove.
fn connection_rows(app: &App, integration: &Integration, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.providers;
    if integration.connections.is_empty() {
        return;
    }
    rows.push(heading("Connected account"));
    for (at, connection) in integration.connections.iter().enumerate() {
        let words = match &connection.needs_sign_in {
            Some(why) if why.is_empty() => "Needs signing in again".to_owned(),
            Some(why) => format!("Needs signing in again: {why}"),
            None => connection_words(connection),
        };
        let tone = if connection.needs_sign_in.is_some() {
            2
        } else {
            0
        };
        let Some(credential) = &connection.credential else {
            rows.push(pair(&connection.label, &words, tone));
            continue;
        };
        let asked = page.removing.as_deref() == Some(credential.as_str());
        let mut row = if asked {
            pair(&connection.label, "Remove it from the server?", 4)
        } else {
            pair(&connection.label, &words, tone)
        };
        row.action = if asked { "Remove for good" } else { "Remove" }.into();
        row.setting = window::REMOVE_CREDENTIAL;
        row.risky = true;
        row.choice = int(at);
        rows.push(row);
    }
}

/// The chosen method's form, its key or started sign-in, and its button.
fn method_rows(app: &App, method: &SignInMethod, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.providers;
    rows.extend(form_rows(app));
    match method {
        SignInMethod::Key { label, .. } => {
            let mut key = live_field(
                Field::SignInKey,
                label.as_deref().unwrap_or("API key"),
                &page.key,
                "Paste the key",
            );
            key.on = true;
            rows.push(key);
            if let Some(k) = page.integration().and_then(|i| known(&i.id))
                && !k.note.is_empty()
            {
                rows.push(note(k.note));
            }
        }
        SignInMethod::Command { command, .. } => {
            rows.push(pair("Runs", &command.join(" "), 3));
        }
        SignInMethod::OAuth { .. } | SignInMethod::External { .. } | SignInMethod::Env { .. } => {}
    }
    match &page.attempt {
        Some(SignInAttempt::OAuth(attempt)) => {
            if !attempt.instructions.is_empty() {
                rows.push(note(&attempt.instructions));
            }
            let mut url = pair("Page", &attempt.url, 0);
            url.action = "Open again".into();
            url.setting = window::OPEN_PROVIDER_PAGE;
            rows.push(url);
            if attempt.needs_code || attempt.paste {
                let (name, hint) = if attempt.needs_code {
                    ("Code", "Paste the code the page shows")
                } else {
                    (
                        "Address",
                        "If nothing happens, paste the address the browser landed on",
                    )
                };
                rows.push(live_field(Field::SignInCode, name, &page.code, hint));
                let mut finish = pair("", "", 3);
                finish.action = if page.busy { "Finishing…" } else { "Finish" }.into();
                finish.setting = window::FINISH_SIGN_IN;
                rows.push(finish);
            }
            rows.push(waiting_row());
        }
        Some(SignInAttempt::Command { said, .. }) => {
            if let Some(said) = said {
                rows.push(note(said));
            }
            rows.push(waiting_row());
        }
        None => {
            let mut go = pair(
                match method {
                    SignInMethod::OAuth { .. } => "Connect your account in the browser",
                    _ => "",
                },
                "",
                3,
            );
            go.action = if page.busy {
                "Signing in…"
            } else {
                match method {
                    SignInMethod::Key { .. } | SignInMethod::External { .. } => "Sign in",
                    SignInMethod::OAuth { .. } => "Open the sign-in page",
                    SignInMethod::Command { .. } => "Run it",
                    SignInMethod::Env { .. } => "",
                }
            }
            .into();
            go.setting = window::SIGN_IN_PROVIDER;
            rows.push(go);
            // Where a key is made, for who has none yet.
            if matches!(method, SignInMethod::Key { .. })
                && let Some(k) = page.integration().and_then(|i| known(&i.id))
            {
                let mut key = pair("No key yet?", host(k.key_page), 3);
                key.action = "Get a key ↗".into();
                key.setting = window::OPEN_PROVIDER_LINK;
                rows.push(key);
            }
        }
    }
}

/// The row that waits on a started sign-in, with Cancel.
fn waiting_row() -> SheetRow {
    let mut row = pair("Waiting for the sign-in…", "", 3);
    row.action = "Cancel".into();
    row.setting = window::CANCEL_PROVIDER_SIGN_IN;
    row
}

/// The chosen method's form: a choice for a few options or yes or no, a
/// text field otherwise, each with its description.
fn form_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.providers;
    let form = page.form();
    let mut rows = Vec::new();
    for (at, field) in form.fields.iter().enumerate() {
        if !page.answers.asks(&form, field) {
            continue;
        }
        let title = field.title.as_deref().unwrap_or(&field.key);
        let index = u8::try_from(at).unwrap_or_default();
        let choose = |options: Vec<SharedString>, chosen: Option<usize>| SheetRow {
            kind: 4,
            name: title.into(),
            setting: chosen.map_or(-1, int),
            options: ModelRc::new(VecModel::from(options)),
            choice: int(SettingChoice::ALL
                .iter()
                .position(|c| *c == SettingChoice::SignInAnswer(index))
                .unwrap_or_default()),
            ..SheetRow::default()
        };
        match &field.kind {
            FieldKind::Text {
                options,
                custom: false,
                ..
            } if !options.is_empty() && options.len() <= 4 => {
                let chosen = options
                    .iter()
                    .position(|o| page.answers.is_chosen(&field.key, &o.value));
                rows.push(choose(
                    options.iter().map(|o| o.label.as_str().into()).collect(),
                    chosen,
                ));
            }
            FieldKind::Boolean { .. } => {
                let chosen = page.answers.flag(&field.key).map(|yes| usize::from(!yes));
                rows.push(choose(vec!["Yes".into(), "No".into()], chosen));
            }
            FieldKind::Text {
                options,
                placeholder,
                ..
            } => {
                let typed = page.answers.typed(&field.key);
                let value = if typed.is_empty() {
                    options
                        .iter()
                        .find(|o| page.answers.is_chosen(&field.key, &o.value))
                        .map_or("", |o| o.value.as_str())
                } else {
                    typed
                };
                rows.push(live_field(
                    Field::SignInAnswer(index),
                    title,
                    value,
                    placeholder.as_deref().unwrap_or_default(),
                ));
                if !options.is_empty() {
                    let some: Vec<&str> = options.iter().map(|o| o.value.as_str()).collect();
                    rows.push(note(&format!("For example {}", some.join(", "))));
                }
            }
            FieldKind::Number { .. } => rows.push(live_field(
                Field::SignInAnswer(index),
                title,
                page.answers.typed(&field.key),
                "",
            )),
            FieldKind::Multiselect { .. } | FieldKind::External { .. } => {
                rows.push(pair(title, "Answer it in the sign-in page", 3));
                continue;
            }
        }
        if let Some(about) = field.description.as_deref().filter(|d| !d.is_empty()) {
            rows.push(note(about));
        }
    }
    rows
}

/// A method's name, or a plain one when it has none.
fn method_label(method: &SignInMethod) -> String {
    match method {
        SignInMethod::Key { label, .. } => label.clone().unwrap_or_else(|| "API key".to_owned()),
        SignInMethod::OAuth { label, .. }
        | SignInMethod::Command { label, .. }
        | SignInMethod::External { label, .. } => label.clone(),
        SignInMethod::Env { .. } => "Environment variable".to_owned(),
    }
}
