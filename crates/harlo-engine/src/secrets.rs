//! Keys, passwords and tokens kept from models.
//!
//! What a session reads often holds a secret: an `.env` file, a command's
//! output, something the person pasted. A [`Vault`] finds them in a request
//! as it is about to leave and puts a word such as `HARLO_SECRET_1a2b3c4d`
//! in each one's place, the same word for the same secret, so what a
//! provider's cache holds of a conversation stays good. The session itself
//! keeps the real values: the person sees what is there.
//!
//! A model can still work with a secret it can't see. It writes the word
//! where the secret belongs, and the real value goes in as the call runs:
//! into a file, a command, a tool's input.
//!
//! What the model said itself is left as it said it: it knows what it made
//! up, such as a test's password. This lowers what leaves the computer by
//! accident. It is no barrier against an agent set on getting a secret out,
//! which could write one down in a form nothing here knows.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use aho_corasick::{AhoCorasick, MatchKind, PatternID};
use redact_secret::{BuiltInRegistry, DefaultPolicy, Finding};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

use crate::hidden_desktop::Act;
use crate::message::Message;
use crate::tools::Plan;

/// How the word standing for a secret begins; [`DIGITS`] follow.
const MARK: &str = "HARLO_SECRET_";

/// The hexadecimal digits that tell one secret's word from another's: few
/// enough for a model to copy without a slip.
const DIGITS: usize = 8;

/// The shortest value taken for a secret by its name or place alone.
/// Shorter ones are too likely to be a word used elsewhere, which would be
/// replaced everywhere.
const SHORTEST: usize = 8;

/// What the model is told once in a request, after the first text that has
/// a secret replaced.
const NOTE: &str = "\n\n[Harlo: words like HARLO_SECRET_… stand for secrets kept from you. Write \
    one as it is where the secret belongs, in a file or a command, and the real value is put in.]";

/// The parts of a request's body that hold what was said.
const PARTS: [&str; 4] = ["system", "instructions", "messages", "input"];

/// Fields that hold no text of a conversation: names, kinds, pictures and
/// what a provider signed, which must go back as it came.
const FIELDS: [&str; 15] = [
    "type",
    "role",
    "id",
    "call_id",
    "tool_call_id",
    "tool_use_id",
    "name",
    "data",
    "base64",
    "url",
    "uri",
    "image_url",
    "file_data",
    "signature",
    "encrypted_content",
];

/// The kinds of finding that rest on a name or a place, such as
/// `password = …`, rather than on the shape a provider gives its keys.
const BY_NAME: [&str; 4] = [
    "contextual_secret",
    "connection_string_password",
    "authorization_credential",
    "bearer_token",
];

/// Words that mark a value as an example.
const EXAMPLES: [&str; 8] = [
    "example",
    "changeme",
    "change-me",
    "change_me",
    "placeholder",
    "your-",
    "your_",
    "xxxx",
];

/// The secrets met so far, and the words that stand for them.
///
/// One serves every session of a server, so a word a session hands to
/// another, as in a subagent's task, is known there too. It keeps nothing
/// on disk: after a restart the secrets are found again where they were.
pub struct Vault {
    /// Mixed into each word, so a word can't be checked against a guess.
    salt: Vec<u8>,
    /// Finds secrets by shape, name and place.
    detectors: BuiltInRegistry,
    known: Mutex<Known>,
}

/// The secrets a vault knows.
#[derive(Default)]
struct Known {
    /// Each secret by the word that stands for it.
    values: HashMap<String, Arc<str>>,
    /// The words, in the order `finder` numbers the secrets.
    words: Vec<String>,
    /// Finds every known secret in a text.
    finder: Option<AhoCorasick>,
}

/// Where a revealed secret goes, which decides what may hold it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Text taken as it is: a file, a tool's input.
    Text,
    /// A regular expression that finds it.
    Pattern,
    /// A command or script, where some characters act.
    Code,
}

/// Why a word can't be replaced by its secret; what the model is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No secret goes by that word.
    Unknown(String),
    /// The secret has several lines, such as a private key.
    Lines(String),
    /// A shell or script would act on characters of the secret.
    Acts(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(word) => write!(
                f,
                "No secret goes by {word}. Read again where it comes from and use the word shown \
                 there."
            ),
            Self::Lines(word) => write!(
                f,
                "{word} stands for a secret of several lines, which can't be put in here. Use the \
                 file it is in."
            ),
            Self::Acts(word) => write!(
                f,
                "{word} stands for a secret with characters a shell or script would act on. Have \
                 the command read it from the file or variable it is in, or write it to a file \
                 with the write or edit tool."
            ),
        }
    }
}

/// Who wrote a piece of text in a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// The model.
    Model,
    /// Anyone else: a person, a tool, the project's instructions.
    Others,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // (Never the salt or a secret.)
        f.debug_struct("Vault")
            .field("known", &self.known().words.len())
            .finish_non_exhaustive()
    }
}

/// Two vaults are the same when they give a secret the same word.
impl PartialEq for Vault {
    fn eq(&self, other: &Self) -> bool {
        self.salt == other.salt
    }
}

impl Vault {
    /// An empty vault whose words depend on `salt`.
    ///
    /// The same salt gives a secret the same word again after a restart.
    ///
    /// # Panics
    ///
    /// Never: the detectors are built into the library, which refuses only
    /// a broken build of itself.
    #[must_use]
    pub fn new(salt: Vec<u8>) -> Self {
        Self {
            salt,
            detectors: BuiltInRegistry::with_built_in()
                .expect("the detectors built into the library are well formed"),
            known: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the secrets in request `body` by their words, less those
    /// the model wrote itself.
    pub(crate) fn hide(&self, body: &mut Value) {
        each_part(body, &mut |text, by| {
            if by == By::Others {
                self.learn(text);
            }
        });
        let known = self.known();
        let Some(finder) = &known.finder else {
            return;
        };
        let mut said = HashSet::new();
        each_part(body, &mut |text, by| {
            if by == By::Model {
                said.extend(finder.find_iter(text.as_str()).map(|m| m.pattern()));
            }
        });
        let mut noted = false;
        each_part(body, &mut |text, by| {
            if by == By::Model {
                return;
            }
            if let Some(mut hidden) = known.replaced(text, |secret| !said.contains(&secret)) {
                if !std::mem::replace(&mut noted, true) {
                    hidden.push_str(NOTE);
                }
                *text = hidden;
            }
        });
    }

    /// `text` with its secrets replaced by their words.
    #[must_use]
    pub fn hidden<'t>(&self, text: &'t str) -> Cow<'t, str> {
        self.learn(text);
        self.known()
            .replaced(text, |_| true)
            .map_or(Cow::Borrowed(text), Cow::Owned)
    }

    /// Replaces the secrets in the texts of `value` by their words, less
    /// those whose words are in `said`; returns whether there were any.
    ///
    /// It is for what goes to a program that sends its requests itself, and
    /// says nothing of what the words are.
    pub(crate) fn hide_in(&self, value: &mut Value, said: &HashSet<String>) -> bool {
        each_text(value, By::Others, &mut |text, _| self.learn(text));
        let known = self.known();
        let mut any = false;
        each_text(value, By::Others, &mut |text, _| {
            let hidden = known.replaced(text, |secret| {
                !said.contains(&known.words[secret.as_usize()])
            });
            if let Some(hidden) = hidden {
                *text = hidden;
                any = true;
            }
        });
        any
    }

    /// The words of the secrets in `value`, which a model wrote.
    pub(crate) fn said_in(&self, value: &Value) -> HashSet<String> {
        let mut value = value.clone();
        each_text(&mut value, By::Model, &mut |text, _| self.learn(text));
        let known = self.known();
        let mut words = HashSet::new();
        if let Some(finder) = &known.finder {
            each_text(&mut value, By::Model, &mut |text, _| {
                let found = finder.find_iter(text.as_str());
                words.extend(found.map(|m| known.words[m.pattern().as_usize()].clone()));
            });
        }
        words
    }

    /// Learns the secrets in `text`.
    fn learn(&self, text: &str) {
        let found = match self.detectors.scan(text, &DefaultPolicy) {
            Ok(found) => found,
            Err(error) => {
                tracing::error!(name: "secrets.scan.failed", %error, "couldn't look for secrets");
                return;
            }
        };
        let mut secrets = found
            .iter()
            .filter(|f| is_secret(text, f))
            .map(|f| &text[span(f)])
            .peekable();
        if secrets.peek().is_none() {
            return;
        }
        let mut known = self.known();
        let before = known.values.len();
        for secret in secrets {
            let word = self.word(&known, secret);
            known
                .values
                .entry(word)
                .or_insert_with(|| Arc::from(secret));
        }
        if known.values.len() > before {
            known.rebuild();
        }
    }

    /// Learns the secrets in `history`, what a request leaves out of it
    /// included.
    fn learn_from(&self, history: &[Message]) {
        for message in history {
            if let Ok(mut message) = serde_json::to_value(message) {
                each_text(&mut message, By::Others, &mut |text, _| self.learn(text));
            }
        }
    }

    /// The word for `secret`: its own, or the next free one where another
    /// secret has the same.
    fn word(&self, known: &Known, secret: &str) -> String {
        (0..u32::MAX)
            .map(|turn| {
                let mut hash = Sha256::new();
                hash.update(&self.salt);
                hash.update(turn.to_le_bytes());
                hash.update(secret);
                let mut word = MARK.to_owned();
                for byte in hash.finalize().iter().take(DIGITS / 2) {
                    let _ = write!(word, "{byte:02x}");
                }
                word
            })
            .find(|word| known.values.get(word).is_none_or(|v| **v == *secret))
            .unwrap_or_default()
    }

    /// `text` with the secrets in place of the words that stand for them.
    fn reveal<'t>(&self, text: &'t str, place: Place) -> Result<Cow<'t, str>, Refusal> {
        if !text.contains(MARK) {
            return Ok(Cow::Borrowed(text));
        }
        let known = self.known();
        let mut out = String::with_capacity(text.len());
        let mut rest = 0;
        for (at, _) in text.match_indices(MARK) {
            let end = at + MARK.len() + DIGITS;
            let Some(word) = text.get(at..end).filter(|word| {
                word[MARK.len()..]
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            }) else {
                continue;
            };
            let value = known
                .values
                .get(word)
                .ok_or_else(|| Refusal::Unknown(word.to_owned()))?;
            if value.contains('\n') {
                return Err(Refusal::Lines(word.to_owned()));
            }
            out.push_str(&text[rest..at]);
            match place {
                Place::Text => out.push_str(value),
                Place::Pattern => out.push_str(&regex::escape(value)),
                Place::Code if value.chars().all(inert) => out.push_str(value),
                Place::Code => return Err(Refusal::Acts(word.to_owned())),
            }
            rest = end;
        }
        out.push_str(&text[rest..]);
        Ok(Cow::Owned(out))
    }

    /// Puts the secrets in place of their words in every text of `value`,
    /// a tool's input.
    fn reveal_in(&self, value: &mut Value) -> Result<(), Refusal> {
        match value {
            Value::String(text) => {
                if let Cow::Owned(revealed) = self.reveal(text, Place::Text)? {
                    *text = revealed;
                }
                Ok(())
            }
            Value::Array(items) => items.iter_mut().try_for_each(|item| self.reveal_in(item)),
            Value::Object(fields) => fields
                .values_mut()
                .try_for_each(|field| self.reveal_in(field)),
            Value::Null | Value::Bool(_) | Value::Number(_) => Ok(()),
        }
    }

    /// The `input` of a call of tool `name`, with the secrets in it where
    /// the tool works on files, which hold them as they are.
    ///
    /// The other tools get theirs as they run ([`Self::running`]), so what
    /// a person is asked about and what is saved name no secret.
    pub(crate) fn planning<'i>(
        &self,
        name: &str,
        input: &'i Map<String, Value>,
        history: &[Message],
    ) -> Result<Cow<'i, Map<String, Value>>, Refusal> {
        let on_files = matches!(name, "read" | "write" | "edit" | "glob" | "grep");
        if !on_files || !input.values().any(has_word) {
            return Ok(Cow::Borrowed(input));
        }
        self.knowing(history, || self.reveal_fields(input, name).map(Cow::Owned))
    }

    /// The `input` Claude Code's tool `tool` is to run with, the secrets in
    /// it, where Harlo's own tool for the same would get them; `None` for
    /// one with nothing to put in.
    pub(crate) fn handing(
        &self,
        tool: &str,
        input: &Value,
        history: &[Message],
    ) -> Result<Option<Value>, Refusal> {
        let takes = matches!(
            tool,
            "Bash" | "Read" | "Write" | "Edit" | "NotebookEdit" | "Glob" | "Grep"
        ) || tool.starts_with("mcp__");
        let Some(fields) = input.as_object().filter(|_| takes && has_word(input)) else {
            return Ok(None);
        };
        self.knowing(history, || {
            self.reveal_fields(fields, tool)
                .map(|revealed| Some(Value::Object(revealed)))
        })
    }

    /// `input` of a call of `tool` with the secrets in place of their
    /// words, each as its field takes it.
    fn reveal_fields(
        &self,
        input: &Map<String, Value>,
        tool: &str,
    ) -> Result<Map<String, Value>, Refusal> {
        let mut input = input.clone();
        for (field, value) in &mut input {
            let place = match (tool, field.as_str()) {
                ("grep" | "Grep", "pattern") => Place::Pattern,
                ("Bash", "command") => Place::Code,
                _ => Place::Text,
            };
            match value {
                Value::String(text) => *text = self.reveal(text, place)?.into_owned(),
                _ => self.reveal_in(value)?,
            }
        }
        Ok(input)
    }

    /// `plan`, about to run, with the secrets in what it runs: a command, a
    /// script, the input of an MCP server's or a plugin's tool.
    pub(crate) fn running(&self, mut plan: Plan, history: &[Message]) -> Result<Plan, Refusal> {
        match &mut plan {
            Plan::Shell { command: code, .. } | Plan::Execute { code } if code.contains(MARK) => {
                *code = self.knowing(history, || {
                    self.reveal(code, Place::Code).map(Cow::into_owned)
                })?;
            }
            Plan::HiddenDesktop { call } => match &mut call.act {
                Act::Open { command } if command.contains(MARK) => {
                    *command = self.knowing(history, || {
                        self.reveal(command, Place::Code).map(Cow::into_owned)
                    })?;
                }
                Act::Fill { text, .. } if text.contains(MARK) => {
                    *text = self.knowing(history, || {
                        self.reveal(text, Place::Text).map(Cow::into_owned)
                    })?;
                }
                _ => {}
            },
            Plan::External { input, .. } if has_word(input) => {
                *input = self.knowing(history, || {
                    let mut revealed = input.clone();
                    self.reveal_in(&mut revealed).map(|()| revealed)
                })?;
            }
            _ => {}
        }
        Ok(plan)
    }

    /// What `f` makes, tried again with the secrets in all of `history`
    /// when it meets a word it doesn't know: after a restart, a word in a
    /// summary may stand for a secret in what was summarized.
    fn knowing<T>(
        &self,
        history: &[Message],
        f: impl Fn() -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        match f() {
            Err(Refusal::Unknown(_)) => {
                self.learn_from(history);
                f()
            }
            done => done,
        }
    }
}

impl Known {
    /// `text` with the secrets `hides` picks replaced by their words;
    /// `None` when that leaves it as it is.
    fn replaced(&self, text: &str, hides: impl Fn(PatternID) -> bool) -> Option<String> {
        let finder = self.finder.as_ref()?;
        if !finder.is_match(text) {
            return None;
        }
        let mut out = String::with_capacity(text.len());
        let mut any = false;
        finder.replace_all_with(text, &mut out, |found, value, out| {
            if hides(found.pattern()) {
                out.push_str(&self.words[found.pattern().as_usize()]);
                any = true;
            } else {
                out.push_str(value);
            }
            true
        });
        any.then_some(out)
    }

    /// Makes the finder again over every known secret.
    fn rebuild(&mut self) {
        let (words, values): (Vec<_>, Vec<_>) = self
            .values
            .iter()
            .map(|(word, value)| (word.clone(), Arc::clone(value)))
            .unzip();
        // (A secret that holds another is replaced whole.)
        match AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(values.iter().map(|value| value.as_bytes()))
        {
            Ok(finder) => {
                self.words = words;
                self.finder = Some(finder);
            }
            Err(error) => {
                tracing::error!(name: "secrets.finder.failed", %error, "couldn't hide new secrets");
            }
        }
    }
}

/// Whether a text in `value` has a word that stands for a secret.
fn has_word(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains(MARK),
        Value::Array(items) => items.iter().any(has_word),
        Value::Object(fields) => fields.values().any(has_word),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// Calls `f` with each text said in request `body` and who wrote it.
fn each_part(body: &mut Value, f: &mut impl FnMut(&mut String, By)) {
    for part in PARTS {
        if let Some(said) = body.get_mut(part) {
            each_text(said, By::Others, f);
        }
    }
}

/// Calls `f` with each text in `value` and who wrote it.
fn each_text(value: &mut Value, by: By, f: &mut impl FnMut(&mut String, By)) {
    match value {
        Value::String(text) if !text.starts_with("data:") => f(text, by),
        Value::Array(items) => {
            for item in items {
                each_text(item, by, f);
            }
        }
        Value::Object(fields) => {
            let by = if fields.get("role").is_some_and(|role| role == "assistant")
                || fields
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| matches!(kind, "function_call" | "tool_use" | "reasoning"))
            {
                By::Model
            } else {
                by
            };
            for (name, field) in fields {
                if !FIELDS.contains(&name.as_str()) {
                    each_text(field, by, f);
                }
            }
        }
        Value::String(_) | Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Where in its text `finding` is.
fn span(finding: &Finding) -> Range<usize> {
    finding.range().start()..finding.range().end()
}

/// Whether `finding` in `text` is a secret to hide, rather than code or an
/// example that sits where one would.
fn is_secret(text: &str, finding: &Finding) -> bool {
    let at = span(finding);
    let value = &text[at.clone()];
    if value.contains(MARK) {
        return false;
    }
    !BY_NAME.contains(&finding.type_name()) || holds_secret(&text[..at.start], value)
}

/// Whether `value`, found by the name or place `before` it, looks like a
/// secret.
///
/// It stands for a whole class of mistakes that would confuse an agent:
/// `password = user.password`, a label such as "Forgot your password?", a
/// path, a development default such as `postgres`.
fn holds_secret(before: &str, value: &str) -> bool {
    let acts = |c: char| c.is_whitespace() || "(){}[]<>;,\"'`\\".contains(c);
    let lower = value.to_ascii_lowercase();
    if value.len() < SHORTEST
        || value.starts_with(['-', '/', '.', '~', '$', '%', '&', '*'])
        || value.contains(acts)
        || value.contains("::")
        || value.contains("${")
        || !value.contains(|c: char| c.is_alphabetic())
        || EXAMPLES.iter().any(|word| lower.contains(word))
    {
        return false;
    }
    let joins = |c: char| matches!(c, '.' | '_' | '-' | ':' | '/');
    let letters_only = value.chars().all(|c| c.is_alphabetic() || joins(c));
    !letters_only && (is_literal(before) || !value.split(joins).all(is_name))
}

/// Whether the value after `before` is written out there: in quotes, or
/// after an environment variable's name and `=`.
fn is_literal(before: &str) -> bool {
    before.ends_with(['"', '\'', '`'])
        || before.strip_suffix('=').is_some_and(|name| {
            name.ends_with(|c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        })
}

/// Whether `piece` could be a name in code: letters with a few digits
/// after them, such as `user1`, or a short number.
fn is_name(piece: &str) -> bool {
    /// More digits than these make a value, not a name's number.
    const NUMBERED: usize = 3;
    let digits = piece.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    digits.len() <= NUMBERED && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `c` means nothing to a shell or a script, wherever it stands.
fn inert(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-./+=:@%,".contains(c)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const KEY: &str = "ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";

    fn vault() -> Vault {
        Vault::new(vec![7; 16])
    }

    /// The word `vault` gives `secret`.
    fn word(vault: &Vault, secret: &str) -> String {
        vault.word(&vault.known(), secret)
    }

    /// `text` as a model is sent it when a tool returned it, the note left
    /// out.
    fn sent(vault: &Vault, text: &str) -> String {
        let mut body = json!({ "messages": [{ "role": "tool", "content": text }] });
        vault.hide(&mut body);
        let content = body["messages"][0]["content"].as_str().expect("text");
        content.strip_suffix(NOTE).unwrap_or(content).to_owned()
    }

    #[test]
    fn a_secret_is_the_same_word_wherever_it_stands() {
        let vault = vault();
        let mut body = json!({
            "system": "Work well.",
            "messages": [
                { "role": "user", "content": format!("use {KEY}") },
                { "role": "assistant", "content": "Reading.", "tool_calls": [{ "id": "c",
                    "function": { "name": "read", "arguments": "{\"path\":\".env\"}" } }] },
                { "role": "tool", "tool_call_id": "c", "content": format!("1\tGITHUB_TOKEN={KEY}\n2\tPORT=80") },
            ],
        });
        vault.hide(&mut body);
        let word = word(&vault, KEY);
        let messages = &body["messages"];
        assert_eq!(messages[0]["content"], format!("use {word}{NOTE}"));
        assert_eq!(
            messages[2]["content"],
            format!("1\tGITHUB_TOKEN={word}\n2\tPORT=80")
        );
        assert_eq!(body["system"], "Work well.");
        assert!(body.get("input").is_none(), "nothing is added to a request");
    }

    #[test]
    fn a_request_without_secrets_stays_as_it_is() {
        let vault = vault();
        let mut body = json!({
            "model": "m",
            "input": [{ "role": "user", "content": [
                { "type": "input_text", "text": "fix `password = server.password` in auth.rs" },
                { "type": "input_image", "image_url": format!("data:image/png;base64,{KEY}") },
            ] }, { "type": "reasoning", "encrypted_content": KEY }],
        });
        let before = body.clone();
        vault.hide(&mut body);
        assert_eq!(body, before);
    }

    #[test]
    fn what_the_model_made_up_is_left_to_it() {
        let vault = vault();
        let test = "login({ password: \"Summer123\" })";
        let mut body = json!({ "messages": [
            { "role": "assistant", "content": [{ "type": "tool_use", "id": "c", "name": "write",
                "input": { "path": "login.test.ts", "content": test } }] },
            { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "c",
                "content": format!("{test}\nTOKEN={KEY}") }] },
        ] });
        vault.hide(&mut body);
        let back = body["messages"][1]["content"][0]["content"]
            .as_str()
            .expect("text");
        assert!(
            back.contains(test) && !back.contains(KEY),
            "the model knows its own password: {back}"
        );
    }

    #[test]
    fn values_found_by_name_are_told_from_code_and_examples() {
        let vault = vault();
        for secret in [
            "     4\tDB_PASSWORD=Summer123",
            "password: Winter2026!",
            "{\"apiKey\": \"9f8e7d6c5b4a39281706f5e4d3c2b1a0\"}",
            "postgres://app:Pa55w0rdHere@db:5432/prod",
            "Authorization: Bearer 7f3b2a1c9d8e4f5061728394a5b6c7d8",
        ] {
            assert!(sent(&vault, secret).contains(MARK), "{secret}");
        }
        for plain in [
            "password = server.password",
            "let password = user1.password2;",
            "\"password\": \"Forgot your password?\"",
            "api_key: \"fake-key\"",
            "postgres://postgres:postgres@localhost:5432/app",
            "api_key=/home/u/.ssh/id_rsa1",
            "password: 12345678",
            "SECRET=changeme123",
            "API_KEY=your-api-key-1",
        ] {
            assert_eq!(sent(&vault, plain), plain);
        }
    }

    #[test]
    fn a_word_is_not_taken_for_a_secret_itself() {
        let vault = vault();
        let hidden = sent(&vault, &format!("API_KEY={KEY}"));
        assert_eq!(sent(&vault, &hidden), hidden);
    }

    #[test]
    fn a_secret_goes_back_where_it_can_stand() {
        let vault = vault();
        vault.learn("DB_PASSWORD=Tr0ub4dor&3.x");
        vault.learn(KEY);
        let (sharp, key) = (word(&vault, "Tr0ub4dor&3.x"), word(&vault, KEY));
        let reveal = |text: &str, place| vault.reveal(text, place).map(Cow::into_owned);

        assert_eq!(
            reveal(&format!("a {key}, b {sharp}!"), Place::Text),
            Ok(format!("a {KEY}, b Tr0ub4dor&3.x!"))
        );
        assert_eq!(
            reveal(&sharp, Place::Pattern),
            Ok("Tr0ub4dor\\&3\\.x".to_owned())
        );
        assert_eq!(
            reveal(&format!("curl -H 'X-Key: {key}'"), Place::Code),
            Ok(format!("curl -H 'X-Key: {KEY}'"))
        );
        assert_eq!(
            reveal(&format!("mysql -p{sharp}"), Place::Code),
            Err(Refusal::Acts(sharp))
        );
        let unknown = format!("{MARK}00000000");
        assert_eq!(
            reveal(&unknown, Place::Text),
            Err(Refusal::Unknown(unknown.clone()))
        );
        assert_eq!(
            reveal("HARLO_SECRET_KEY=1", Place::Text),
            Ok("HARLO_SECRET_KEY=1".to_owned()),
            "a name that only begins like a word is no word"
        );
    }

    #[test]
    fn a_private_key_is_hidden_whole_and_not_put_back() {
        let vault = vault();
        let key = "-----BEGIN OPENSSH PRIVATE KEY-----\n     2\tb3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\n     3\t-----END OPENSSH PRIVATE KEY-----";
        let hidden = sent(&vault, &format!("     1\t{key}\n     4\tend"));
        let word = word(&vault, key);
        assert_eq!(hidden, format!("     1\t{word}\n     4\tend"));
        assert_eq!(
            vault.reveal(&word, Place::Text),
            Err(Refusal::Lines(word.clone()))
        );
    }

    #[test]
    fn words_last_over_a_restart_and_depend_on_the_salt() {
        let (one, again, other) = (vault(), vault(), Vault::new(vec![8; 16]));
        assert_eq!(word(&one, KEY), word(&again, KEY));
        assert_ne!(word(&one, KEY), word(&other, KEY));
    }

    #[test]
    fn a_word_from_before_a_restart_is_found_in_the_history() {
        let vault = vault();
        let word = word(&vault, KEY);
        let history = [crate::generate::user(&format!("token {KEY}"))];
        let input = json!({ "path": ".env", "content": format!("TOKEN={word}\n") });
        let input = input.as_object().expect("fields");
        let planned = vault.planning("write", input, &history).expect("known");
        assert_eq!(planned["content"], format!("TOKEN={KEY}\n"));
        assert!(
            vault
                .planning("remember", input, &history)
                .expect("as it is")["content"]
                .as_str()
                .is_some_and(|text| text.contains(&word)),
            "a note keeps the word"
        );
    }

    #[test]
    fn debugging_a_vault_shows_no_secret() {
        let vault = vault();
        vault.learn(KEY);
        assert_eq!(format!("{vault:?}"), "Vault { known: 1, .. }");
    }

    #[test]
    fn claude_codes_own_tools_get_the_secret_and_others_the_word() {
        let vault = vault();
        vault.learn(&format!("GITHUB_TOKEN={KEY}"));
        let word = word(&vault, KEY);
        let input = json!({ "command": format!("curl -H 'Authorization: {word}'"), "timeout": 5 });
        let handed = |tool: &str, input: &Value| vault.handing(tool, input, &[]);
        assert_eq!(
            handed("Bash", &input).ok().flatten(),
            Some(json!({ "command": format!("curl -H 'Authorization: {KEY}'"), "timeout": 5 }))
        );
        let nested = json!({ "headers": { "Authorization": word } });
        assert_eq!(
            handed("mcp__site__get", &nested).ok().flatten(),
            Some(json!({ "headers": { "Authorization": KEY } }))
        );
        // A page's address goes out as written, and so does a call without
        // a word.
        let fetched = json!({ "url": format!("https://example.com/?key={word}") });
        assert_eq!(handed("WebFetch", &fetched).ok(), Some(None));
        assert_eq!(handed("Bash", &json!({ "command": "ls" })).ok(), Some(None));
        // One that stands for nothing known is refused, not run as it is.
        let unknown = json!({ "command": format!("echo {MARK}00000000") });
        assert!(matches!(handed("Bash", &unknown), Err(Refusal::Unknown(_))));
    }
}
