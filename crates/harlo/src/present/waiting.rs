//! Cards above the composer for what the open session waits on: a staged
//! undo to keep or cancel, an approval to allow or refuse, and questions to
//! answer.
//!
//! The oldest of each shows; a count says how many more are waiting.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::rc::Rc;

use harlo_core::approvals::{self, Draft};
use harlo_core::diff;
use harlo_core::server::{Field, FieldKind};
use harlo_core::workspace::{FileDiff, Form, Permission};
use slint::{Model as _, ModelRc, SharedString, VecModel};

use super::{
    sync,
    timeline::{diff_line, digits},
};
use crate::app::{App, StagedUndo};
use crate::file_icons::{self, Flavor};
use crate::ui::{
    Answer, ApprovalCard, CardFile, Choice, Fact, Question, QuestionCard, State, UndoCard,
};

/// The most lines a card shows of one thing once it's unfolded. Its rows
/// are all made at once, and a thousand is as many as open without a wait.
const WHOLE_LINES: usize = 1000;

/// The most patch lines a file shows on an approval card.
const PATCH_LINES: usize = 12;

/// The most lines of a command or path list an approval card shows.
const DETAIL_LINES: usize = 6;

/// The most lines of each restored file an undo card shows.
const UNDO_LINES: usize = 8;

/// Shows the cards for what the open session waits on; the questions go
/// into `questions`, row by row, so a field being typed in keeps its focus.
pub fn show(app: &App, state: &State<'_>, questions: &Rc<VecModel<Question>>) {
    let undo = app.staged_undo().map(|staged| undo_card(app, staged));
    let approvals = app.waiting_approvals();
    let approval = approvals
        .first()
        .map(|asked| approval_card(app, asked, approvals.len()));
    let forms = app.waiting_questions();
    let (card, asked) = forms
        .first()
        .map(|form| question_card(app, form, forms.len()))
        .unwrap_or_default();
    // Lists compare by identity, so a card is set again only when what it
    // holds changed; its file lists then keep their rows.
    let undo = undo.unwrap_or_default();
    let old = state.get_undo_card();
    if (UndoCard {
        files: old.files.clone(),
        ..undo.clone()
    }) != old
        || !files_eq(&undo.files, &old.files)
    {
        state.set_undo_card(undo);
    }
    // A list holding the same rows is kept, so the card isn't set again
    // with each update while it waits, and the window keeps the rows it
    // drew: its file lines, and what the call would act on.
    let mut approval = approval.unwrap_or_default();
    let old = state.get_approval_card();
    if files_eq(&approval.files, &old.files) {
        approval.files = old.files.clone();
    }
    if rows_eq(&approval.facts, &old.facts) {
        approval.facts = old.facts.clone();
    }
    if approval != old {
        state.set_approval_card(approval);
    }
    if card != state.get_question_card() {
        state.set_question_card(card);
    }
    // A question whose options didn't change keeps their list.
    let asked = asked
        .into_iter()
        .enumerate()
        .map(|(index, mut question)| {
            if let Some(old) = questions.row_data(index)
                && rows_eq(&old.choices, &question.choices)
            {
                question.choices = old.choices;
            }
            question
        })
        .collect();
    sync(questions, asked);
}

/// Whether two lists hold the same rows.
fn rows_eq<T: Clone + PartialEq + 'static>(a: &ModelRc<T>, b: &ModelRc<T>) -> bool {
    a.row_count() == b.row_count() && a.iter().eq(b.iter())
}

/// Whether two lists of files hold the same files and lines.
fn files_eq(a: &ModelRc<CardFile>, b: &ModelRc<CardFile>) -> bool {
    a.row_count() == b.row_count()
        && a.iter().zip(b.iter()).all(|(x, y)| {
            rows_eq(&x.lines, &y.lines)
                && CardFile {
                    lines: y.lines.clone(),
                    ..x
                } == y
        })
}

/// The card for a staged undo: what it put back, whose edits that
/// overwrote, and Undo or Cancel undo.
fn undo_card(app: &App, staged: StagedUndo<'_>) -> UndoCard {
    let StagedUndo {
        revert,
        prompt,
        agent,
    } = staged;
    let session = app.active.clone().unwrap_or_default();
    let restores = harlo_core::undo::restores(revert, agent);
    let whole = app.whole_card.as_ref() == Some(&session);
    // The prompt in full, on a line of its own under the heading.
    let quote = prompt.map_or_else(String::new, |p| {
        format!("“{}”", p.split_whitespace().collect::<Vec<_>>().join(" "))
    });
    // The server puts the files back as soon as an undo is staged, so the card
    // says that first; only the conversation waits for the answer.
    let (title, note) = if restores.is_empty() {
        (
            "Undo this prompt?",
            "No files change. Undo permanently removes this prompt and all later messages.",
        )
    } else {
        (
            "Files restored to before this prompt",
            "Undo permanently removes this prompt and all later messages. Cancel undo to \
             restore the edits.",
        )
    };
    let files: Vec<CardFile> = restores
        .iter()
        .map(|restore| {
            let mut card = card_file(app, &restore.file, UNDO_LINES, whole);
            if let Some(lost) = restore.lost.filter(|n| *n > 0) {
                let lines = if lost == 1 { "line" } else { "lines" };
                card.warning = format!(
                    "This overwrites your own edits to {} ({lost} {lines}).",
                    restore.file.file
                )
                .into();
            }
            card
        })
        .collect();
    UndoCard {
        shown: true,
        busy: app.undos.busy.contains(&session),
        session: session.into(),
        title: title.into(),
        quote: quote.into(),
        note: note.into(),
        files: model(files),
        unchecked: restores.iter().any(|r| r.lost.is_none()),
    }
}

/// The card asking to allow or refuse an action.
fn approval_card(app: &App, asked: &Permission, count: usize) -> ApprovalCard {
    let said = approvals::describe(asked);
    let agent = app.agent_name();
    // The rule that decided is shown apart from what's asked.
    let said_why = asked.message.as_deref().unwrap_or_default();
    let (message, rule) = match said_why.strip_prefix("Asks because ") {
        Some(rule) => {
            let rule = rule.trim_end_matches('.');
            let plain = plain_rule(rule, &agent, &said.wants);
            ("", plain.map_or_else(|| Cow::Borrowed(rule), Cow::Owned))
        }
        None => (said_why, Cow::Borrowed("")),
    };
    let refusing = app.refusing.as_ref().filter(|(id, _)| *id == asked.id);
    // Asked by a script: where it stands in it, and leave for the rest.
    let script = app.script_call(asked);
    let position = match &script {
        Some((made, tool)) if *made > 1 => format!("{tool}, call {made} in this script"),
        _ => String::new(),
    };
    let script_note = script.as_ref().map_or_else(String::new, |(_, tool)| {
        format!("Allow for this script lets its next {tool} calls run without asking, until the script ends.")
    });
    let whole = app.whole_card.as_ref() == Some(&asked.id);
    let files: Vec<CardFile> = asked
        .files
        .iter()
        .map(|file| card_file(app, file, PATCH_LINES, whole))
        .collect();
    let (detail, detail_more) = if asked.files.is_empty() {
        clipped_detail(&said.detail, whole)
    } else {
        Default::default()
    };
    ApprovalCard {
        shown: true,
        id: asked.id.as_str().into(),
        title: format!("Allow {agent} to {}?", said.wants).into(),
        count: number(count),
        detail: detail.into(),
        detail_more,
        files: model(files),
        facts: model(asked.facts.iter().map(fact).collect()),
        once_note: if asked.facts.is_empty() {
            SharedString::new()
        } else {
            "Allow once lets only this call run; the next one asks again.".into()
        },
        message: message.into(),
        rule: rule.as_ref().into(),
        script: script.is_some(),
        position: position.into(),
        script_note: script_note.into(),
        always: "Always allow".into(),
        command: asked.action == "shell" && asked.files.is_empty(),
        // The scope in words, on a line of its own so it's never cut short.
        always_note: format!(
            "Always allow applies to {} in every session of this project.\n\
             Manage saved approvals in Settings → Agents.",
            approvals::always_scope(asked)
        )
        .into(),
        busy: app.answering.contains(&asked.id),
        refusing: refusing.is_some(),
        reason: refusing
            .map(|(_, reason)| reason.as_str())
            .unwrap_or_default()
            .into(),
        reason_hint: format!("Tell {agent} what to do instead").into(),
    }
}

/// The rule that made a call ask, as the server says it (`the config rule
/// "comfyui_download_model *" says ask`), in plain words: whose rule, and
/// what it covers. None for a rule it can't read so.
fn plain_rule(said: &str, agent: &str, wants: &str) -> Option<String> {
    let (layer, rest) = said.strip_prefix("the ")?.split_once(" rule \"")?;
    let (action, resource) = rest.strip_suffix("\" says ask")?.split_once(' ')?;
    let (whose, says) = match layer {
        "config" => ("Your harlo.jsonc".to_owned(), "says"),
        "session" => ("This session's rules".to_owned(), "say"),
        "saved" => ("Your saved approvals".to_owned(), "say"),
        "agent" => (format!("{agent}'s rules"), "say"),
        "project" => ("This project's harlo.jsonc".to_owned(), "says"),
        "project agent" => (format!("This project's rules for {agent}"), "say"),
        _ => (
            format!("A setting of the {} plugin", layer.strip_suffix(" plugin")?),
            "says",
        ),
    };
    Some(match (action, resource) {
        ("*", "*") => format!("{whose} {says} to ask before anything {agent} does."),
        (_, "*") => format!("{whose} {says} to ask each time {agent} would {wants}."),
        _ => format!("{whose} {says} to ask for {action} on \"{resource}\"."),
    })
}

/// A name and value a call would act on, with the whole value to copy
/// when its plugin shortened it; a file, path or address is set in the
/// code font.
fn fact(said: &harlo_core::server::CallFact) -> Fact {
    let value = said.value.as_str();
    let code = !value.contains(char::is_whitespace) && value.contains(['/', '.', '_']);
    Fact {
        label: said.label.as_str().into(),
        value: value.into(),
        kind: i32::from(code),
        full: said.full.as_deref().unwrap_or_default().into(),
    }
}

/// A command or list of paths, cut to its first lines unless `whole`, and
/// the button that shows the others.
fn clipped_detail(detail: &str, whole: bool) -> (String, SharedString) {
    let lines: Vec<&str> = detail.lines().collect();
    let (shown, more) = shown_lines(lines.len(), DETAIL_LINES, whole);
    let mut text = plainly(&lines[..shown].join("\n"));
    if whole && shown < lines.len() {
        text = format!("{text}\n{}", left_out(lines.len() - shown));
    }
    (text, more)
}

/// How many of `count` lines show, `first` of them unless `whole`, and the
/// button that shows the others or leaves them out again.
fn shown_lines(count: usize, first: usize, whole: bool) -> (usize, SharedString) {
    let more = match count.saturating_sub(first) {
        0 => return (count, SharedString::new()),
        _ if whole => "Show less".into(),
        1 => "Show 1 more line".into(),
        hidden => format!("Show {hidden} more lines").into(),
    };
    (if whole { count.min(WHOLE_LINES) } else { first }, more)
}

/// Says that `count` lines aren't shown, though all were asked for.
fn left_out(count: usize) -> String {
    format!("… {count} more lines are too many to show here.")
}

/// `text` with the characters that would make it read as something else
/// written out: control characters, and those that turn the text around or
/// take no room.
fn plainly(text: &str) -> String {
    let hides = |c: char| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c,
                '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}'
                | '\u{feff}' | '\u{ad}')
    };
    if !text.contains(hides) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if hides(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// The card with the agent's questions, and the questions it asks now.
fn question_card(app: &App, form: &Form, count: usize) -> (QuestionCard, Vec<Question>) {
    let draft = app.draft(form);
    let problems = app.problems.get(&form.id).map_or(&[][..], Vec::as_slice);
    let mut title = format!("{} has a question", app.agent_name());
    if !form.title.is_empty() && form.title != "Questions" {
        title = format!("{title}: {}", form.title);
    }
    let questions = form
        .fields
        .iter()
        .filter(|f| draft.asks(form, f))
        .map(|field| {
            let mut question = question(&form.id, field, &draft);
            question.problems = problems
                .iter()
                .filter(|p| p.key == field.key)
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
                .into();
            question
        })
        .collect();
    let card = QuestionCard {
        shown: true,
        id: form.id.as_str().into(),
        title: title.into(),
        count: number(count),
        busy: app.answering.contains(&form.id),
    };
    (card, questions)
}

/// One question: its options to pick, a text box, or a link.
fn question(form: &str, field: &Field, draft: &Draft) -> Question {
    let choices = |options: &[harlo_core::server::Choice]| -> Vec<Choice> {
        options
            .iter()
            .map(|option| Choice {
                label: option.label.as_str().into(),
                description: option.description.clone().unwrap_or_default().into(),
                value: option.value.as_str().into(),
                chosen: draft.is_chosen(&field.key, &option.value),
            })
            .collect()
    };
    let mut question = Question {
        form: form.into(),
        key: field.key.as_str().into(),
        title: field.title.clone().unwrap_or_default().into(),
        description: field.description.clone().unwrap_or_default().into(),
        typed: draft.typed(&field.key).into(),
        flag: draft.flag(&field.key).map_or(-1, i32::from),
        ..Question::default()
    };
    match &field.kind {
        FieldKind::Text {
            options,
            custom,
            placeholder,
            ..
        } => {
            question.answer = Answer::One;
            question.choices = model(choices(options));
            question.input = options.is_empty() || *custom;
            let fallback = if options.is_empty() {
                "Your answer"
            } else {
                "Something else…"
            };
            question.hint = placeholder.as_deref().unwrap_or(fallback).into();
        }
        FieldKind::Multiselect {
            options, custom, ..
        } => {
            question.answer = Answer::Many;
            question.choices = model(choices(options));
            question.input = *custom;
            question.hint = "Something else…".into();
        }
        FieldKind::Number { .. } => {
            question.answer = Answer::Number;
            question.input = true;
            question.hint = "A number".into();
        }
        FieldKind::Boolean { .. } => question.answer = Answer::YesNo,
        FieldKind::External { url } => {
            question.answer = Answer::Link;
            question.url = url.as_str().into();
        }
    }
    question
}

/// A file's name, counts and patch: its first `limit` lines unless `whole`.
fn card_file(app: &App, file: &FileDiff, limit: usize, whole: bool) -> CardFile {
    let lines = diff::lines(&file.patch);
    let (shown, more) = shown_lines(lines.len(), limit, whole);
    let width = digits(&lines);
    CardFile {
        name: plainly(&file.file).into(),
        icon: file_icons::file(&file.file).image(Flavor::of(&app.tokens)),
        added: count(file.additions),
        removed: count(file.deletions),
        lines: model(
            lines[..shown]
                .iter()
                .map(|line| diff_line(line, width))
                .collect(),
        ),
        more,
        warning: if whole && shown < lines.len() {
            left_out(lines.len() - shown).into()
        } else {
            SharedString::new()
        },
    }
}

/// A list for the UI.
fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

/// A count as the UI's `int`.
fn number(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// A line count as the UI's `int`.
fn count(n: u64) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_command_shows_its_first_lines_until_unfolded() {
        let command = (1..=20)
            .map(|n| format!("echo {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let (text, more) = clipped_detail(&command, false);
        assert!(text.ends_with("echo 6"), "{text}");
        assert_eq!(more, "Show 14 more lines");
        let (text, more) = clipped_detail(&command, true);
        assert_eq!(text, command);
        assert_eq!(more, "Show less");
        assert_eq!(clipped_detail("ls", true), ("ls".to_owned(), "".into()));

        let endless = "x\n".repeat(WHOLE_LINES + 5);
        let (text, _) = clipped_detail(&endless, true);
        assert!(
            text.ends_with("… 5 more lines are too many to show here."),
            "it says what's missing"
        );
    }

    #[test]
    fn what_would_hide_a_command_is_written_out() {
        assert_eq!(plainly("echo é ñ\n\tls"), "echo é ñ\n\tls");
        assert_eq!(
            plainly("ls \u{202e}fr- mr\r\u{200b}x"),
            r"ls \u{202e}fr- mr\u{d}\u{200b}x"
        );
    }
}
