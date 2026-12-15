//! What plugins draw, as the window shows it: their panels' buttons on the
//! right rail, and the shown panel's view as lines.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::rc::Rc;

use harlo_core::server::{Tone, ViewField, ViewFieldKind, ViewVideo};
use harlo_video::{Options, Sound};
use lucide_icons::Icon;
use slint::{Model, ModelRc, SharedString, VecModel};

use super::pictures::Slots;
use super::videos::Videos;
use super::{glyph, sync};
use crate::app::{
    App, Load, Panel, ViewChip, ViewLineKind, ViewPlace, view_lines, view_picture_key,
};
use crate::markdown;
use crate::ui::{CallViewRows, RailEntry, State, ViewChip as UiChip, ViewOption, ViewPic, ViewRow};

/// The icon a plugin's panel has when it names none, or one Harlo lacks.
const PLAIN_ICON: Icon = Icon::Puzzle;

/// The lists of what plugins draw, kept for the window's lifetime.
pub struct Views {
    rail: Rc<VecModel<RailEntry>>,
    rows: Rc<VecModel<ViewRow>>,
    reply: Rc<VecModel<ViewRow>>,
    /// The views under calls in the open session, and each one's lines by
    /// tool entry and call, kept while it shows.
    calls: Rc<VecModel<CallViewRows>>,
    call_rows: HashMap<(String, usize), Rc<VecModel<ViewRow>>>,
}

impl Views {
    /// Makes the lists and hands them to the window.
    pub fn new(state: &State<'_>) -> Self {
        let views = Self {
            rail: Rc::new(VecModel::default()),
            rows: Rc::new(VecModel::default()),
            reply: Rc::new(VecModel::default()),
            calls: Rc::new(VecModel::default()),
            call_rows: HashMap::new(),
        };
        state.set_plugin_panels(ModelRc::from(Rc::clone(&views.rail)));
        state.set_view_rows(ModelRc::from(Rc::clone(&views.rows)));
        state.set_view_reply(ModelRc::from(Rc::clone(&views.reply)));
        state.set_call_views(ModelRc::from(Rc::clone(&views.calls)));
        views
    }

    /// Shows the rail's plugin panels, the one on screen and the views
    /// under the open session's calls, their pictures placed in `slots`
    /// and their videos in `videos`.
    pub fn show(&mut self, app: &App, state: &State<'_>, slots: &mut Slots, videos: &Videos) {
        self.calls(app, slots, videos);
        let on = app.maximized.or_else(|| app.shown_panel());
        let rail = app
            .plugin_panels()
            .iter()
            .enumerate()
            .map(|(at, p)| RailEntry {
                glyph: glyph(
                    (p.panel.icon.as_deref())
                        .and_then(|name| Icon::try_from(name).ok())
                        .unwrap_or(PLAIN_ICON),
                ),
                label: p.panel.title.as_str().into(),
                selected: u8::try_from(at).is_ok_and(|at| on == Some(Panel::Plugin(at))),
            })
            .collect();
        sync(&self.rail, rail);

        let Some(shown) = &app.views.panel else {
            same_rows(&self.rows, Vec::new());
            same_rows(&self.reply, Vec::new());
            return;
        };
        let note = match &shown.view {
            Load::Idle | Load::Loading => "Drawing…".to_owned(),
            Load::Failed(why) => why.clone(),
            Load::Loaded(view) if view.is_empty() => "Nothing to show yet.".to_owned(),
            Load::Loaded(_) => String::new(),
        };
        state.set_view_note(note.into());
        state.set_view_error(shown.error.clone().unwrap_or_default().into());
        state.set_view_busy(shown.drawing || shown.pressing);
        let drawn = Drawn {
            plugin: &shown.plugin,
            directory: &shown.directory,
        };
        for (place, model) in [
            (ViewPlace::Panel, &self.rows),
            (ViewPlace::Reply, &self.reply),
        ] {
            let rows = rows(app, &place, &drawn, slots, videos);
            same_rows(model, rows);
        }
    }
}

impl Views {
    /// Shows the views under the open session's calls, with why an action
    /// pressed in one failed under it.
    fn calls(&mut self, app: &App, slots: &mut Slots, videos: &Videos) {
        let mut list = Vec::new();
        let mut kept = HashMap::new();
        let folder = app.folder();
        for (place, plugin) in app.call_views() {
            let drawn = Drawn {
                plugin,
                directory: &folder,
            };
            let mut lines = rows(app, &place, &drawn, slots, videos);
            let ViewPlace::Call(key, call) = place else {
                continue;
            };
            let at = (key, call);
            if let Some(why) = app.views.failures.get(&at) {
                lines.push(ViewRow {
                    kind: 2,
                    text: why.as_str().into(),
                    tone: tone_number(Tone::Bad),
                    value: -1.0,
                    ..ViewRow::default()
                });
            }
            let model = self.call_rows.remove(&at).unwrap_or_default();
            same_rows(&model, lines);
            list.push(CallViewRows {
                key: at.0.as_str().into(),
                call: i32::try_from(at.1).unwrap_or(i32::MAX),
                rows: ModelRc::from(Rc::clone(&model)),
            });
            kept.insert(at, model);
        }
        self.call_rows = kept;
        sync(&self.calls, list);
    }
}

/// Whose view it is, and the folder it's drawn for.
struct Drawn<'a> {
    plugin: &'a str,
    directory: &'a str,
}

/// Fills `row` as a progress line: its share, its label, and the words of
/// the button at its end, when it has one.
fn progress_row(row: &mut ViewRow, value: Option<f64>, label: Option<&str>, button: Option<&str>) {
    row.kind = 5;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a share from 0 to 1 needs no more than a float's precision"
    )]
    let share = value.map_or(-1.0, |v| v as f32);
    row.value = share;
    row.detail = label.unwrap_or_default().into();
    if let Some(words) = button {
        row.text = words.into();
        row.pressable = true;
    }
}

/// The lines of the view at `place`, as the window draws them.
fn rows(
    app: &App,
    place: &ViewPlace,
    drawn: &Drawn<'_>,
    slots: &mut Slots,
    videos: &Videos,
) -> Vec<ViewRow> {
    let plugin = drawn.plugin;
    let Some(view) = app.view_at(place) else {
        return Vec::new();
    };
    let t = &app.tokens;
    view_lines(view)
        .into_iter()
        .map(|line| {
            let mut row = ViewRow {
                depth: i32::from(line.depth),
                value: -1.0,
                ..ViewRow::default()
            };
            match line.kind {
                ViewLineKind::Heading(text) => row.text = text.into(),
                ViewLineKind::Title(text) => {
                    row.kind = 1;
                    row.text = text.into();
                }
                ViewLineKind::Text { text, tone, mono } => {
                    row.kind = 2;
                    row.text = text.into();
                    row.tone = tone_number(tone);
                    row.mono = mono;
                }
                ViewLineKind::Markdown(text) => {
                    row.kind = 3;
                    // Markup the window can't draw reads as its plain words.
                    row.styled = slint::StyledText::from_markdown(&markdown::painted(t, text))
                        .unwrap_or_else(|_| {
                            slint::StyledText::from_plain_text(&markdown::plain(text))
                        });
                }
                ViewLineKind::Chips(chips) => {
                    row.kind = 4;
                    row.chips = list(chips.iter().map(chip));
                }
                ViewLineKind::Progress {
                    value,
                    label,
                    button,
                } => progress_row(&mut row, value, label, button.map(|(words, _)| words)),
                ViewLineKind::Pictures(pictures) => {
                    row.kind = 6;
                    row.pictures = list(pictures.iter().map(|p| ViewPic {
                        slot: slots.place((
                            view_picture_key(plugin, &p.src),
                            crate::app::Preview::Plugin,
                        )),
                        alt: p.alt.as_deref().unwrap_or_default().into(),
                        // Its own action, or else the picture viewer.
                        pressable: true,
                    }));
                }
                ViewLineKind::Video(video) => video_row(&mut row, app, drawn, video, videos),
                ViewLineKind::Pair(key, value, tone) => {
                    row.kind = 7;
                    row.text = key.into();
                    row.detail = value.into();
                    row.tone = tone_number(tone);
                }
                ViewLineKind::Table { cells, head } => {
                    row.kind = 8;
                    row.cells = list(cells.iter().map(|c| SharedString::from(*c)));
                    row.head = head;
                }
                ViewLineKind::Item(item) => {
                    row.kind = 9;
                    row.text = item.text.as_str().into();
                    row.detail = item.detail.as_deref().unwrap_or_default().into();
                    row.badge = item.badge.as_deref().unwrap_or_default().into();
                    row.tone = tone_number(item.tone);
                    row.pressable = item.action.is_some();
                }
                ViewLineKind::Field { form, field } => {
                    field_row(&mut row, &app.field_value(place, form, field), field);
                }
                ViewLineKind::Submit { label, .. } => {
                    row.kind = 14;
                    row.text = label.into();
                }
                ViewLineKind::Divider => row.kind = 15,
                ViewLineKind::Empty(text) => {
                    row.kind = 16;
                    row.text = text.into();
                }
                ViewLineKind::Log(lines) => {
                    row.kind = 17;
                    row.text = lines.join("\n").into();
                }
            }
            row
        })
        .collect()
}

/// Fills `row` for `video`, placed in `videos` to play.
fn video_row(row: &mut ViewRow, app: &App, drawn: &Drawn<'_>, video: &ViewVideo, videos: &Videos) {
    row.kind = 18;
    row.text = video.caption.as_deref().unwrap_or_default().into();
    let key = format!("view\0{}\0{}\0{}", drawn.plugin, drawn.directory, video.src);
    let options = Options {
        autoplay: video.autoplay,
        looping: video.looping,
        sound: if video.muted { Sound::Muted } else { Sound::On },
        ..Options::default()
    };
    let source = app.view_video(drawn.plugin, &video.src, drawn.directory);
    row.video = videos.place(&key, source, options);
}

/// Fills `row` for the form field `field`, holding `value` now.
fn field_row(row: &mut ViewRow, value: &str, field: &ViewField) {
    row.text = field.label.as_str().into();
    row.badge = field.placeholder.as_deref().unwrap_or_default().into();
    match field.kind {
        ViewFieldKind::Text | ViewFieldKind::Number => {
            row.kind = 10;
            row.detail = value.into();
        }
        ViewFieldKind::Select => {
            row.kind = 11;
            row.options = list(field.options.iter().map(|(v, label)| ViewOption {
                label: label.as_str().into(),
                picked: v == value,
            }));
        }
        ViewFieldKind::Toggle => {
            row.kind = 12;
            row.on = value == "true";
        }
        ViewFieldKind::Slider => {
            row.kind = 13;
            let (low, high, step) = field.range;
            let at = value.parse::<f64>().unwrap_or(low).clamp(low, high);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a slider's numbers are drawn, a float's precision is plenty"
            )]
            let (low, high, step, at) = (low as f32, high as f32, step as f32, at as f32);
            (row.low, row.high, row.step, row.value) = (low, high, step, at);
            row.detail = value.into();
        }
    }
}

/// A badge or button as the window draws it.
fn chip(chip: &ViewChip<'_>) -> UiChip {
    let (text, tone, button) = match chip {
        ViewChip::Badge(text, tone) => (*text, *tone, false),
        ViewChip::Button { label, tone, .. } => (*label, *tone, true),
    };
    UiChip {
        text: text.into(),
        tone: tone_number(tone),
        button,
    }
}

/// A tone's number in the UI.
fn tone_number(tone: Tone) -> i32 {
    match tone {
        Tone::Plain => 0,
        Tone::Muted => 1,
        Tone::Good => 2,
        Tone::Bad => 3,
        Tone::Warning => 4,
        Tone::Accent => 5,
    }
}

/// `items` as a list the window draws.
fn list<T: Clone + 'static>(items: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.collect::<Vec<T>>()))
}

/// Puts `rows` in `model`, leaving a row that reads the same as it was:
/// a field being typed in keeps its place, and the keyboard.
fn same_rows(model: &VecModel<ViewRow>, rows: Vec<ViewRow>) {
    let old = model.row_count();
    for (index, row) in rows.iter().enumerate().take(old) {
        if !model.row_data(index).is_some_and(|was| alike(&was, row)) {
            model.set_row_data(index, row.clone());
        }
    }
    if rows.len() > old {
        model.extend(rows.into_iter().skip(old));
    } else {
        for index in (rows.len()..old).rev() {
            model.remove(index);
        }
    }
}

/// Whether two rows read the same, their lists compared by what's in them.
fn alike(a: &ViewRow, b: &ViewRow) -> bool {
    fn same<T: Clone + PartialEq + 'static>(a: &ModelRc<T>, b: &ModelRc<T>) -> bool {
        a.row_count() == b.row_count() && a.iter().zip(b.iter()).all(|(x, y)| x == y)
    }
    (
        a.kind,
        a.depth,
        a.tone,
        a.mono,
        a.pressable,
        a.on,
        a.head,
        a.video,
    ) == (
        b.kind,
        b.depth,
        b.tone,
        b.mono,
        b.pressable,
        b.on,
        b.head,
        b.video,
    ) && (&a.text, &a.detail, &a.badge) == (&b.text, &b.detail, &b.badge)
        && a.styled == b.styled
        && (a.value, a.low, a.high, a.step) == (b.value, b.low, b.high, b.step)
        && same(&a.chips, &b.chips)
        && same(&a.options, &b.options)
        && same(&a.pictures, &b.pictures)
        && same(&a.cells, &b.cells)
}
