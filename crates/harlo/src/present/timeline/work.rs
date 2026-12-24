//! A turn's work as the window's rows: the line saying what the agent does
//! now, then, once it's done, what it changed and the steps it took.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::time::Duration;

use harlo_core::diff;
use harlo_core::theme::Tokens;
use harlo_core::timeline::{Entry, Script, call_detail, names_script, summarize};
use harlo_core::workspace::{Failure, ToolStatus};
use lucide_icons::Icon;
use slint::{ModelRc, SharedString, VecModel};

use super::{
    Slots, blank, count, diff_line, digits, glyph, is_question, reason_row, styled, thumbs,
    view_row,
};
use crate::file_icons::{self, Flavor};
use crate::markdown::Highlighter;
use crate::theme::color;
use crate::timeline::{Activity, RowView, Work};
use crate::ui::{Shape, StepsLine, TimelineRow};

/// Files listed before "… more files".
const FILES: usize = 3;

/// Diff lines per row, so no row grows tall.
const DIFF_CHUNK: usize = 40;

/// Space above a step, and above what's under one.
const STEP_GAP: f32 = 2.0;

/// Space around the lines that divide a box.
pub(super) const BOX_GAP: f32 = 6.0;

/// A file the work changed, however many edits it took.
struct Changed<'a> {
    path: &'a str,
    added: u64,
    removed: u64,
    edits: Vec<Edit<'a>>,
}

/// One edit of a file: the call that made it, the file's place among the
/// call's files, and its lines.
struct Edit<'a> {
    call: &'a str,
    index: usize,
    lines: &'a [diff::Line],
}

/// One step as its row says it.
struct Step<'a> {
    verb: &'static str,
    /// What it acted on; several paths for a run of steps alike.
    objects: Vec<String>,
    /// Whether the objects are paths, which steps in a row share a line for.
    paths: bool,
    mono: bool,
    failed: bool,
    view: &'a RowView<'a>,
}

impl Step<'_> {
    /// The words after its verb.
    fn object(&self) -> String {
        if self.paths {
            listed(&self.objects)
        } else {
            self.objects.join(" ")
        }
    }
}

/// Adds to `hasher` all that the rows of `work` depend on.
pub(super) fn hash_work(work: &Work<'_>, hasher: &mut impl Hasher) {
    (work.key, work.took, work.running).hash(hasher);
    for step in &work.steps {
        (step.stamp, step.whole).hash(hasher);
    }
    work.is_open(work.key).hash(hasher);
    work.is_open(&files_key(work.key)).hash(hasher);
    for file in changed(work) {
        work.is_open(&file_key(work.key, file.path)).hash(hasher);
    }
}

/// The rows of work that's done: one box with the files it changed, or what
/// it did when it changed none, and its steps once opened.
pub(super) fn done_rows(
    t: &Tokens,
    work: &Work<'_>,
    gap: f32,
    slots: &mut Slots,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let files = changed(work);
    let steps = steps(work);
    let open = work.is_open(work.key);
    let mut head = blank(Shape::Work, work.key, gap);
    head.steps = steps_line(work, &steps, open);
    let mut rows = Vec::new();
    match files.as_slice() {
        [] => {
            let (icon, did) = summed_up(work);
            head.glyph = glyph(icon);
            head.glyph_color = color(t.icon_base);
            head.label = did.into();
            head.opens = work.key.into();
            head.open = open;
            rows.push(head);
        }
        [file] => {
            name_file(t, &mut head, work, file);
            let shown = head.open;
            rows.push(head);
            if shown {
                rows.extend(diff_rows(file));
            }
        }
        all => {
            head.label = format!("{} files changed", all.len()).into();
            head.counts = true;
            head.added = count(all.iter().map(|file| file.added).sum());
            head.removed = count(all.iter().map(|file| file.removed).sum());
            rows.push(head);
            rows.extend(file_rows(t, work, all));
        }
    }
    if open {
        let mut under = step_rows(t, &steps, slots, highlighter);
        if let Some(first) = under.first_mut() {
            first.gap = 2.0 * BOX_GAP;
            first.divided = true;
        }
        rows.extend(under);
    }
    boxed(&mut rows);
    rows
}

/// Puts `rows` in one box.
pub(super) fn boxed(rows: &mut [TimelineRow]) {
    let last = rows.len().saturating_sub(1);
    for (at, row) in rows.iter_mut().enumerate() {
        row.boxed = true;
        row.first = at == 0;
        row.last = at == last;
    }
}

/// Kinds of step a box's line tells apart before it says "and more".
const KINDS: usize = 3;

/// What work that changed no file did, in a few words, such as "Ran 2
/// commands, read 1 file", and an icon for what it did first.
fn summed_up(work: &Work<'_>) -> (Icon, String) {
    // Each kind once, with how many; files read again count once.
    let mut kinds: Vec<(Icon, &str, &str, Vec<&str>)> = Vec::new();
    for view in &work.steps {
        let Entry::Tool {
            name,
            label,
            detail,
            status: ToolStatus::Completed,
            ..
        } = view.entry
        else {
            continue;
        };
        let (icon, did, what) = match name.to_ascii_lowercase().as_str() {
            "bash" | "shell" => (Icon::Terminal, "ran", "command"),
            "execute" => (Icon::Terminal, "ran", "script"),
            "read" => (Icon::FileText, "read", "file"),
            "webfetch" => (Icon::Globe, "read", "page"),
            "glob" | "grep" => (Icon::Search, "searched", "the project"),
            "websearch" => (Icon::Globe, "searched", "the web"),
            "search_sessions" => (Icon::Search, "searched", "past sessions"),
            "todowrite" | "todoread" | "todo" => (Icon::ListChecks, "updated", "the todos"),
            "skill" => (Icon::BookOpen, "loaded", "skill"),
            name if name.starts_with("harlo_desktop") => (Icon::Monitor, "used", "the desktop"),
            "hidden_desktop" => (Icon::Monitor, "used", "a hidden desktop"),
            "write" | "edit" | "multiedit" | "notebookedit" | "apply_patch" | "patch" => {
                (Icon::FileText, "edited", "file")
            }
            _ => (Icon::Wrench, "used", label.as_str()),
        };
        let at = (kinds.iter())
            .position(|(_, known, of, _)| (*known, *of) == (did, what))
            .unwrap_or_else(|| {
                kinds.push((icon, did, what, Vec::new()));
                kinds.len() - 1
            });
        let on = &mut kinds[at].3;
        if what != "file" || !on.contains(&detail.as_str()) {
            on.push(detail);
        }
    }
    let Some(&(icon, ..)) = kinds.first() else {
        let thought = (work.steps.iter()).all(|view| matches!(view.entry, Entry::Thought { .. }));
        return if thought {
            (Icon::Lightbulb, "Thought it over".to_owned())
        } else {
            (Icon::Wrench, "Nothing went through".to_owned())
        };
    };
    let said: Vec<String> = (kinds.iter().take(KINDS))
        .map(|(_, did, what, on)| match (*what, on.len()) {
            ("command" | "script" | "file" | "page" | "skill", 1) => format!("{did} 1 {what}"),
            ("command" | "script" | "file" | "page" | "skill", many) => {
                format!("{did} {many} {what}s")
            }
            _ => format!("{did} {what}"),
        })
        .collect();
    let mut said = said.join(", ");
    if kinds.len() > KINDS {
        said.push_str(" and more");
    }
    if let Some(first) = said.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    (icon, said)
}

/// The line saying what the agent does now, and under it, once opened, the
/// steps it took so far.
pub(super) fn live_rows(
    t: &Tokens,
    activity: &Activity,
    work: Option<&Work<'_>>,
    gap: f32,
    slots: &mut Slots,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let mut row = blank(Shape::Live, "live", gap);
    let mut tone = t.text_interactive_base;
    let mut icon = Icon::LoaderCircle;
    row.working = true;
    match activity {
        Activity::Waiting { wants } => {
            tone = t.icon_warning_base;
            icon = Icon::ShieldAlert;
            row.working = false;
            row.label = format!("Waiting for your approval to {wants}").into();
        }
        Activity::Running { name, .. } if is_question(name) => {
            tone = t.icon_warning_base;
            icon = Icon::CircleQuestionMark;
            row.working = false;
            row.label = "Waiting for your answer".into();
        }
        Activity::Sending => row.label = "Sending".into(),
        Activity::Writing => row.label = "Writing".into(),
        Activity::Thinking(about) => {
            row.label = "Thinking".into();
            row.detail = about.as_str().into();
        }
        Activity::Running {
            name,
            label,
            detail,
            command,
        } => {
            let words = words(name);
            row.label = words.doing.into();
            let object = if words.named {
                with_name(label, detail)
            } else if words.paths {
                file_name(detail).to_owned()
            } else {
                detail.clone()
            };
            row.detail = object.into();
            row.mono = words.mono && !names_script(detail);
            // A command the agent waits for can go to the background.
            if let Some(command) = command {
                row.child = command.as_str().into();
                row.action = "Background".into();
            }
        }
    }
    row.glyph = glyph(icon);
    row.glyph_color = color(tone);
    let mut rows = Vec::new();
    if let Some(work) = work {
        row.opens = work.key.into();
        row.folds = true;
        row.open = work.is_open(work.key);
        if row.open {
            rows = step_rows(t, &steps(work), slots, highlighter);
        }
    }
    rows.insert(0, row);
    rows
}

/// How long something took, in whole seconds; `None` under one.
pub(in crate::present) fn spent(took: Duration) -> Option<String> {
    let seconds = (took + Duration::from_millis(500)).as_secs();
    Some(match seconds {
        0 => return None,
        1..60 => format!("{seconds} s"),
        60..3_600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3_600, seconds % 3_600 / 60),
    })
}

/// The key that opens the rest of the files `work` changed.
fn files_key(work: &str) -> String {
    format!("{work}/files")
}

/// The key that opens what `work` changed in `path`.
fn file_key(work: &str, path: &str) -> String {
    format!("{work}/file/{path}")
}

/// The files the steps of `work` changed, each once, in order.
fn changed<'a>(work: &'a Work<'_>) -> Vec<Changed<'a>> {
    let mut changed: Vec<Changed<'a>> = Vec::new();
    for step in &work.steps {
        let Entry::Tool { key, files, .. } = step.entry else {
            continue;
        };
        for (index, (file, lines)) in files.iter().zip(step.diffs).enumerate() {
            let at = (changed.iter())
                .position(|known| known.path == file.file)
                .unwrap_or_else(|| {
                    changed.push(Changed {
                        path: &file.file,
                        added: 0,
                        removed: 0,
                        edits: Vec::new(),
                    });
                    changed.len() - 1
                });
            let known = &mut changed[at];
            known.added += file.additions;
            known.removed += file.deletions;
            known.edits.push(Edit {
                call: key,
                index,
                lines,
            });
        }
    }
    changed
}

/// What opens the steps: how many, how long they took, and how many failed.
fn steps_line(work: &Work<'_>, steps: &[Step<'_>], open: bool) -> StepsLine {
    let failed = steps.iter().filter(|step| step.failed).count();
    let many = if steps.len() == 1 { "step" } else { "steps" };
    let mut words = format!("{} {many}", steps.len());
    if let Some(took) = spent(work.took) {
        words.push_str(" · ");
        words.push_str(&took);
    }
    StepsLine {
        key: work.key.into(),
        words: words.into(),
        failed: if failed > 0 {
            format!("{failed} failed").into()
        } else {
            SharedString::new()
        },
        open,
    }
}

/// Has `row` name `file`, with what it changed and what opens it.
fn name_file(t: &Tokens, row: &mut TimelineRow, work: &Work<'_>, file: &Changed<'_>) {
    let name = file_name(file.path);
    row.label = name.into();
    row.detail = file
        .path
        .strip_suffix(name)
        .unwrap_or_default()
        .trim_end_matches('/')
        .into();
    row.icon = file_icons::file(file.path).image(Flavor::of(t));
    row.counts = true;
    row.added = count(file.added);
    row.removed = count(file.removed);
    let opens = file_key(work.key, file.path);
    row.open = work.is_open(&opens);
    row.opens = opens.into();
    // Reviewed at its last edit, which says how it ended up.
    if let Some(edit) = file.edits.last() {
        row.key = edit.call.into();
        row.file = i32::try_from(edit.index).unwrap_or(i32::MAX);
    }
}

/// A row for each file of several, the first few unless all are asked for.
fn file_rows(t: &Tokens, work: &Work<'_>, files: &[Changed<'_>]) -> Vec<TimelineRow> {
    let all = work.is_open(&files_key(work.key));
    // One more is named rather than counted.
    let shown = if all || files.len() == FILES + 1 {
        files.len()
    } else {
        files.len().min(FILES)
    };
    let mut rows = Vec::new();
    for (at, file) in files[..shown].iter().enumerate() {
        let mut row = blank(Shape::File, work.key, 0.0);
        name_file(t, &mut row, work, file);
        if at == 0 {
            row.gap = BOX_GAP;
            row.divided = true;
        }
        let open = row.open;
        rows.push(row);
        if open {
            rows.extend(diff_rows(file));
        }
    }
    if files.len() > FILES + 1 {
        let mut row = blank(Shape::File, work.key, 0.0);
        row.label = if all {
            "Show fewer files".into()
        } else {
            format!("{} more files", files.len() - shown).into()
        };
        row.opens = files_key(work.key).into();
        rows.push(row);
    }
    rows
}

/// What each edit of `file` changed, in pieces no taller than the list likes.
fn diff_rows(file: &Changed<'_>) -> Vec<TimelineRow> {
    let mut rows = Vec::new();
    for (edit, lines) in file.edits.iter().map(|edit| (edit, edit.lines)) {
        let width = digits(lines);
        let pieces = lines.len().div_ceil(DIFF_CHUNK);
        for (at, piece) in lines.chunks(DIFF_CHUNK).enumerate() {
            let mut row = blank(Shape::Diff, edit.call, if at == 0 { BOX_GAP } else { 0.0 });
            row.file = i32::try_from(edit.index).unwrap_or(i32::MAX);
            row.top = at == 0;
            row.bottom = at + 1 == pieces;
            row.lines = ModelRc::new(VecModel::from(
                (piece.iter())
                    .map(|line| diff_line(line, width))
                    .collect::<Vec<_>>(),
            ));
            // Each piece is told apart by its place.
            row.detail = format!("{}:{at}", edit.index).into();
            rows.push(row);
        }
    }
    rows
}

/// How a tool's steps are said.
struct Words {
    /// The verb while it runs, and once it did.
    doing: &'static str,
    did: &'static str,
    /// Whether it acts on a file, named by its path.
    paths: bool,
    /// Whether what it acts on is code.
    mono: bool,
    /// Whether the tool's name is part of what it did: one with no verb of
    /// its own is only used.
    named: bool,
}

/// How the tool `name` is said.
fn words(name: &str) -> Words {
    let verb = |doing, did| Words {
        doing,
        did,
        paths: false,
        mono: false,
        named: false,
    };
    let file = |doing, did| Words {
        paths: true,
        ..verb(doing, did)
    };
    match name.to_ascii_lowercase().as_str() {
        "bash" | "shell" => Words {
            mono: true,
            ..verb("Running", "Ran")
        },
        "execute" => verb("Running", "Ran"),
        "read" => file("Reading", "Read"),
        "webfetch" => verb("Reading", "Read"),
        "write" => file("Writing", "Wrote"),
        "edit" | "multiedit" | "notebookedit" | "apply_patch" | "patch" => {
            file("Editing", "Edited")
        }
        "glob" | "grep" => Words {
            mono: true,
            ..verb("Searching for", "Searched")
        },
        "websearch" | "search_sessions" => verb("Searching for", "Searched"),
        "todowrite" | "todoread" | "todo" => verb("Planning", "Planned"),
        "skill" => verb("Loading", "Loaded"),
        "question" | "askuserquestion" => verb("Asking", "Asked"),
        _ => Words {
            named: true,
            ..verb("Using", "Used")
        },
    }
}

/// `label` and what it acts on, in a line.
fn with_name(label: &str, detail: &str) -> String {
    if detail.is_empty() {
        label.to_owned()
    } else {
        format!("{label} {detail}")
    }
}

/// The steps of `work`, with those in a row that did the same to files in
/// one.
fn steps<'a>(work: &'a Work<'_>) -> Vec<Step<'a>> {
    let mut steps: Vec<Step<'a>> = Vec::new();
    for view in &work.steps {
        let step = step(view);
        match steps.last_mut() {
            Some(last) if step.paths && last.paths && last.verb == step.verb => {
                last.objects.extend(step.objects);
            }
            _ => steps.push(step),
        }
    }
    steps
}

/// How one call or thought is said.
fn step<'a>(view: &'a RowView<'a>) -> Step<'a> {
    let Entry::Tool {
        name,
        label,
        detail,
        status,
        files,
        pictures,
        failure,
        script,
        ..
    } = view.entry
    else {
        let about = match view.entry {
            Entry::Thought { text, .. } => summarize(text),
            _ => String::new(),
        };
        return Step {
            verb: "Thought",
            objects: vec![about],
            paths: false,
            mono: false,
            failed: false,
            view,
        };
    };
    let words = words(name);
    let failed = *status == ToolStatus::Failed && *failure != Some(Failure::Skipped);
    let detail = (script.as_deref()).map_or_else(
        || detail.clone(),
        |script| script.words(detail, *status == ToolStatus::Failed),
    );
    let (verb, named) = match status {
        // What didn't happen names what it would have been.
        ToolStatus::Failed if !failed => ("Skipped", true),
        ToolStatus::Failed => ("Failed", !words.mono),
        ToolStatus::Running | ToolStatus::Streaming => (words.doing, words.named),
        ToolStatus::Completed if words.did == "Read" && !pictures.is_empty() => {
            ("Looked at", false)
        }
        ToolStatus::Completed => (words.did, words.named),
    };
    let mono = words.mono && !names_script(&detail);
    // A patch names no file of its own: what it changed does.
    let objects = if words.paths && detail.is_empty() {
        files.iter().map(|file| file.file.clone()).collect()
    } else if named {
        vec![with_name(label, &detail)]
    } else if words.paths && !pictures.is_empty() {
        vec![file_name(&detail).to_owned()]
    } else {
        vec![detail]
    };
    Step {
        verb,
        objects,
        // (One with something under it keeps a line of its own.)
        paths: words.paths && !named && pictures.is_empty(),
        mono,
        failed,
        view,
    }
}

/// The last part of a path.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// Paths as a sentence names files: "cookie.ts and redirect.ts", each once
/// with how often, and whole where two share a name.
fn listed(paths: &[String]) -> String {
    let mut files: Vec<(&str, usize)> = Vec::new();
    for path in paths {
        match files.iter_mut().find(|(known, _)| known == path) {
            Some((_, times)) => *times += 1,
            None => files.push((path, 1)),
        }
    }
    let names: HashSet<&str> = files.iter().map(|(path, _)| file_name(path)).collect();
    let whole = names.len() < files.len();
    let alone = files.len() == 1;
    let mut said: Vec<String> = (files.iter())
        .map(|&(path, times)| {
            let name = if whole { path } else { file_name(path) };
            let comma = if alone { "," } else { "" };
            match times {
                1 => name.to_owned(),
                2 => format!("{name}{comma} twice"),
                times => format!("{name}{comma} {times} times"),
            }
        })
        .collect();
    match said.pop() {
        Some(last) if said.is_empty() => last,
        Some(last) => format!("{} and {last}", said.join(", ")),
        None => String::new(),
    }
}

/// The steps' rows, each with what's under it.
fn step_rows(
    t: &Tokens,
    steps: &[Step<'_>],
    slots: &mut Slots,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let mut rows = Vec::new();
    for step in steps {
        let view = step.view;
        let key = view.entry.key();
        let mut row = blank(Shape::Step, key, STEP_GAP);
        row.label = step.verb.into();
        row.detail = step.object().into();
        row.mono = step.mono;
        row.glyph_color = color(if step.failed {
            t.icon_critical_base
        } else {
            t.text_weaker
        });
        row.opens = key.into();
        row.open = view.whole;
        let mut under = Vec::new();
        match view.entry {
            Entry::Thought { text, .. } => {
                let words = thought_words(text);
                row.folds = !words.is_empty();
                if row.folds && view.whole {
                    let mut words_row = blank(Shape::Reason, key, 0.0);
                    words_row.label = words.into();
                    under.push(words_row);
                }
            }
            Entry::Tool {
                pictures,
                error,
                failure,
                script,
                command,
                ..
            } => {
                row.folds = script.is_some() || command.is_some();
                if let Some(command) = command
                    && view.whole
                {
                    under.push(code_row(key, "bash", command, highlighter));
                }
                if let Some(script) = script
                    && view.whole
                {
                    under.extend(script_rows(t, key, script, !view.in_chat, highlighter));
                }
                // (One that never ran has its reason at the call before it.)
                if step.failed {
                    under.extend(reason_row(key, *failure, error.as_deref(), view.whole));
                }
                if !pictures.is_empty() {
                    let mut row = blank(Shape::Pictures, key, BOX_GAP);
                    row.pictures = thumbs(slots, pictures, false);
                    under.push(row);
                }
            }
            _ => {}
        }
        rows.push(row);
        rows.extend(under.into_iter().map(|mut row| {
            row.under = true;
            row
        }));
    }
    rows
}

/// What a step ran, whole and in colour.
fn code_row(key: &str, language: &str, code: &str, highlighter: &Highlighter) -> TimelineRow {
    let mut row = blank(Shape::Code, key, BOX_GAP);
    row.text = styled(&highlighter.markup(language, code));
    row.label = code.into();
    // Told apart from the diffs, which count from 0.
    row.file = -1;
    row
}

/// A Code Mode script, once asked for: its JavaScript, then each tool it
/// called with what it was given and, when `drawn`, what plugins drew.
pub(super) fn script_rows(
    t: &Tokens,
    key: &str,
    script: &Script,
    drawn: bool,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let mut rows = vec![code_row(key, "javascript", &script.code, highlighter)];
    for (index, call) in script.calls.iter().enumerate() {
        let mut row = blank(
            Shape::Step,
            key,
            if index == 0 { BOX_GAP } else { STEP_GAP },
        );
        row.label = match call.status {
            ToolStatus::Completed => "Called",
            ToolStatus::Failed => "Failed",
            ToolStatus::Running | ToolStatus::Streaming => "Calling",
        }
        .into();
        row.glyph_color = color(if call.status == ToolStatus::Failed {
            t.icon_critical_base
        } else {
            t.text_weaker
        });
        row.detail = with_name(&call.tool, &call_detail(&call.input)).into();
        row.mono = true;
        // Each call is told apart by its place.
        row.file = -2 - i32::try_from(index).unwrap_or(i32::MAX - 2);
        rows.push(row);
        if drawn {
            rows.extend(view_row(key, index, call, BOX_GAP));
        }
    }
    rows
}

/// A thought's words under its step: as plain text, without the line the
/// step already shows. Empty when the step says it all.
fn thought_words(text: &str) -> String {
    let plain = text.replace("**", "").replace('`', "");
    let plain = plain.trim();
    match plain.split_once('\n') {
        Some((first, rest)) if summarize(text) == first.trim_start_matches('#').trim() => {
            rest.trim().to_owned()
        }
        None if summarize(text) == plain => String::new(),
        _ => plain.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|&path| path.to_owned()).collect()
    }

    #[test]
    fn files_are_listed_as_a_sentence_names_them() {
        assert_eq!(listed(&paths(&["src/cookie.ts"])), "cookie.ts");
        assert_eq!(listed(&paths(&["a/b.md", "a/b.md"])), "b.md, twice");
        assert_eq!(listed(&paths(&["b.md"; 3])), "b.md, 3 times");
        assert_eq!(
            listed(&paths(&["a.rs", "b.rs", "b.rs", "c.rs"])),
            "a.rs, b.rs twice and c.rs"
        );
        // Two of one name need their folders.
        assert_eq!(
            listed(&paths(&["x/mod.rs", "y/mod.rs"])),
            "x/mod.rs and y/mod.rs"
        );
        assert_eq!(listed(&[]), "");
    }

    #[test]
    fn time_is_said_in_whole_seconds() {
        assert_eq!(spent(Duration::from_millis(400)), None);
        assert_eq!(spent(Duration::from_millis(7_600)).as_deref(), Some("8 s"));
        assert_eq!(
            spent(Duration::from_secs(72)).as_deref(),
            Some("1 min 12 s")
        );
        assert_eq!(spent(Duration::from_mins(65)).as_deref(), Some("1 h 5 min"));
    }
}
