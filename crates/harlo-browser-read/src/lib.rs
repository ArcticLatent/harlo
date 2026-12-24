//! What an agent reads of a page in Harlo's browser.
//!
//! Chromium describes a page as a tree for screen readers, with each thing's
//! role, name and state. [`outline`] writes it as text, a line for each
//! thing, and numbers those an agent can act on. What's in a password's
//! field is never written ([`is_secret`]), nor are the secrets an address
//! carries ([`plain_address`]).

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde_json::Value;
use url::Url;

/// The most text of one page. Far more than an agent is shown at once, and
/// enough for a script that looks for something in it.
const MOST: usize = 400 * 1024;

/// The deepest a line is set in: past it the depth says nothing more.
const DEEPEST: usize = 12;

/// The roles that take text.
const FIELDS: &[&str] = &["textbox", "searchbox", "combobox", "spinbutton"];

/// The roles an agent can act on, whatever the page says of focus.
const ACTED_ON: &[&str] = &[
    "button",
    "checkbox",
    "combobox",
    "link",
    "listbox",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "radio",
    "searchbox",
    "slider",
    "spinbutton",
    "switch",
    "tab",
    "textbox",
    "treeitem",
];

/// The roles that say how a page is put together, and get a line even
/// without a name.
const PARTS: &[&str] = &[
    "alert",
    "alertdialog",
    "article",
    "banner",
    "complementary",
    "contentinfo",
    "dialog",
    "form",
    "grid",
    "heading",
    "list",
    "listitem",
    "main",
    "menu",
    "navigation",
    "region",
    "row",
    "status",
    "table",
    "tablist",
    "tree",
];

/// Names of an address's parts that carry a sign-in or a key.
const CARRIERS: &[&str] = &[
    "access_token",
    "api_key",
    "apikey",
    "assertion",
    "auth",
    "code",
    "id_token",
    "key",
    "password",
    "passwd",
    "refresh_token",
    "samlresponse",
    "secret",
    "session",
    "sig",
    "signature",
    "state",
    "ticket",
    "token",
];

/// A field an agent may write in, as the tree tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Its number in the page.
    pub node: i64,
    /// Whether something is in it.
    pub filled: bool,
}

/// What a secret's field has in its name, without spaces and signs.
const SECRET_NAMES: [&str; 14] = [
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "cardnumber",
    "cardnum",
    "creditcard",
    "debitcard",
    "ccnum",
    "cardcvc",
    "cardcvv",
    "securitycode",
    "onetimecode",
    "verificationcode",
];

/// The words that name one by themselves.
const SECRET_WORDS: [&str; 7] = ["cvc", "cvv", "cvv2", "cvc2", "csc", "otp", "totp"];

/// A page as text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outline {
    /// The text, a line for each thing.
    pub text: String,
    /// The numbers in it.
    pub nodes: HashSet<i64>,
}

/// The fields of a page whose accessibility tree is `nodes`.
#[must_use]
pub fn fields(nodes: &[Value]) -> Vec<Field> {
    nodes
        .iter()
        .filter(|node| node["ignored"] != true && FIELDS.contains(&role(node)))
        .filter_map(|node| {
            Some(Field {
                node: node["backendDOMNodeId"].as_i64()?,
                filled: !said(&node["value"]).is_empty(),
            })
        })
        .collect()
}

/// Whether a field holds a password, a code to sign in with or a card's
/// number, by what its page calls it.
///
/// A page that shows a password as typed makes its field a plain one, so the
/// field's name counts as well as its type.
#[must_use]
pub fn is_secret(attribute: impl Fn(&str) -> Option<String>) -> bool {
    let lower = |name: &str| attribute(name).unwrap_or_default().to_ascii_lowercase();
    if lower("type") == "password" {
        return true;
    }
    let filled_in = lower("autocomplete");
    if filled_in.split_whitespace().any(|word| {
        word.ends_with("-password") || word == "one-time-code" || word.starts_with("cc-")
    }) {
        return true;
    }
    ["name", "id", "aria-label", "placeholder"]
        .iter()
        .filter_map(|name| attribute(name))
        .any(|called| names_secret(&called))
}

/// Whether a field called `name` is for a secret, however it's written:
/// `cardNumber`, `card_number` and `Card number` are the same.
fn names_secret(name: &str) -> bool {
    let letters: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if SECRET_NAMES.iter().any(|secret| letters.contains(secret)) {
        return true;
    }
    // Short ones count only alone: "otp" is also in "hotpink".
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| SECRET_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)))
}

/// The address `address`, without the secrets it carries: the values of
/// parts such as `code` and `token`, and a name and password before the
/// site.
#[must_use]
pub fn plain_address(address: &str) -> String {
    let Ok(mut url) = Url::parse(address) else {
        return address.to_owned();
    };
    // Both fail only for an address without a site, which has neither.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    if let Some(query) = url.query().and_then(hidden) {
        url.set_query(Some(&query));
    }
    if let Some(fragment) = url.fragment().and_then(hidden) {
        url.set_fragment(Some(&fragment));
    }
    url.into()
}

/// `query` with its secrets' values left out; `None` when it has none.
fn hidden(query: &str) -> Option<String> {
    let mut found = false;
    let parts: Vec<String> = query
        .split('&')
        .map(|part| match part.split_once('=') {
            Some((name, _)) if CARRIERS.contains(&name.to_ascii_lowercase().as_str()) => {
                found = true;
                format!("{name}=hidden")
            }
            _ => part.to_owned(),
        })
        .collect();
    found.then(|| parts.join("&"))
}

/// The page whose accessibility tree is `nodes`, as text. What's in the
/// fields of `secret` isn't written.
#[must_use]
pub fn outline<S: std::hash::BuildHasher>(nodes: &[Value], secret: &HashSet<i64, S>) -> Outline {
    let by_id: HashMap<&str, &Value> = nodes
        .iter()
        .filter_map(|node| Some((node["nodeId"].as_str()?, node)))
        .collect();
    let mut writer = Writer {
        by_id,
        secret: |node| secret.contains(&node),
        out: Outline::default(),
        words: String::new(),
    };
    if let Some(root) = nodes.iter().find(|node| node["parentId"].is_null()) {
        writer.children(root, 0, "");
        writer.flush(0);
    }
    let out = &mut writer.out;
    if out.text.len() >= MOST {
        out.text
            .push_str("(The page goes on; the rest was left out.)\n");
    }
    writer.out
}

/// Writes a tree's lines.
struct Writer<'a, F> {
    by_id: HashMap<&'a str, &'a Value>,
    secret: F,
    out: Outline,
    /// Running text, until something else comes.
    words: String,
}

impl<'a, F: Fn(i64) -> bool> Writer<'a, F> {
    /// Writes what `node` holds. `named` is what the line above it says
    /// already.
    fn children(&mut self, node: &'a Value, depth: usize, named: &str) {
        for id in node["childIds"].as_array().into_iter().flatten() {
            if let Some(child) = id.as_str().and_then(|id| self.by_id.get(id)).copied() {
                self.node(child, depth, named);
            }
        }
    }

    fn node(&mut self, node: &'a Value, depth: usize, named: &str) {
        if self.out.text.len() >= MOST {
            return;
        }
        let role = role(node);
        if node["ignored"] == true {
            self.children(node, depth, named);
            return;
        }
        let name = tidy(&said(&node["name"]));
        if role == "StaticText" {
            if !name.is_empty() && !named.contains(&name) {
                if !self.words.is_empty() {
                    self.words.push(' ');
                }
                self.words.push_str(&name);
            }
            return;
        }
        if matches!(role, "InlineTextBox" | "LineBreak" | "ListMarker") {
            return;
        }
        if role == "Iframe" || role == "IframePresentational" {
            self.flush(depth);
            self.line(
                depth,
                &format!("frame{} (what's in it isn't read)", quoted(&name)),
            );
            return;
        }
        let number = node["backendDOMNodeId"].as_i64();
        let field = FIELDS.contains(&role);
        let acted_on = ACTED_ON.contains(&role)
            || (property(node, "focusable") == Some(&Value::Bool(true)) && role != "RootWebArea");
        let pictured = matches!(role, "image" | "img") && !name.is_empty();
        if !acted_on && !pictured && !PARTS.contains(&role) {
            self.children(node, depth, named);
            return;
        }
        self.flush(depth);
        let mut line = format!("{role}{}", quoted(&name));
        if acted_on && let Some(number) = number {
            // Fails only without memory.
            let _ = write!(line, " [{number}]");
            self.out.nodes.insert(number);
        }
        let secret = field && number.is_some_and(&self.secret);
        line.push_str(&state(node, role, secret));
        self.line(depth, &line);
        // What's typed in a field is its value, said above, or a secret. A
        // list's entries are worth having.
        if !field || (role == "combobox" && !secret) {
            let inside = if acted_on || role == "heading" {
                name.as_str()
            } else {
                ""
            };
            self.children(node, depth + 1, inside);
            self.flush(depth + 1);
        }
    }

    fn flush(&mut self, depth: usize) {
        if !self.words.is_empty() {
            let words = std::mem::take(&mut self.words);
            self.line(depth, &words);
        }
    }

    fn line(&mut self, depth: usize, line: &str) {
        for _ in 0..depth.min(DEEPEST) {
            self.out.text.push_str("  ");
        }
        self.out.text.push_str(line);
        self.out.text.push('\n');
    }
}

fn role(node: &Value) -> &str {
    node["role"]["value"].as_str().unwrap_or_default()
}

/// What one of the tree's values says, as text.
fn said(value: &Value) -> String {
    match &value["value"] {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `text` on one line.
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn quoted(name: &str) -> String {
    if name.is_empty() {
        String::new()
    } else {
        format!(" \"{name}\"")
    }
}

fn property<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    node["properties"]
        .as_array()?
        .iter()
        .find(|property| property["name"] == name)
        .map(|property| &property["value"]["value"])
}

/// How a thing stands, after its name: what's in it, whether it's on.
fn state(node: &Value, role: &str, secret: bool) -> String {
    let mut text = String::new();
    if secret {
        text.push_str(" (a secret: only the person fills it in)");
    } else if FIELDS.contains(&role) || role == "slider" {
        let value = tidy(&said(&node["value"]));
        if !value.is_empty() {
            // Fails only without memory.
            let _ = write!(text, " = \"{value}\"");
        }
    }
    if let Some(level) = property(node, "level").filter(|_| role == "heading") {
        let _ = write!(text, " (level {level})");
    }
    let is = |name: &str| match property(node, name) {
        Some(Value::Bool(on)) => Some(*on),
        Some(Value::String(on)) => Some(on == "true"),
        _ => None,
    };
    match is("checked") {
        Some(true) => text.push_str(" (checked)"),
        Some(false) => text.push_str(" (not checked)"),
        None => {}
    }
    match is("expanded") {
        Some(true) => text.push_str(" (open)"),
        Some(false) => text.push_str(" (closed)"),
        None => {}
    }
    for (name, word) in [
        ("selected", " (selected)"),
        ("pressed", " (pressed)"),
        ("disabled", " (disabled)"),
        ("required", " (required)"),
        ("invalid", " (not valid)"),
    ] {
        if is(name) == Some(true) {
            text.push_str(word);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A node as Chromium tells it: its ID, role, name and children.
    fn node(id: i64, role: &str, name: &str, children: &[i64]) -> Value {
        json!({
            "nodeId": id.to_string(),
            "parentId": if id == 1 { Value::Null } else { json!("0") },
            "ignored": role == "none",
            "role": { "value": role },
            "name": { "value": name },
            "backendDOMNodeId": id * 10,
            "childIds": children.iter().map(ToString::to_string).collect::<Vec<_>>(),
        })
    }

    fn with(mut node: Value, value: &str, properties: &Value) -> Value {
        node["value"] = json!({ "value": value });
        node["properties"] = properties
            .as_object()
            .expect("an object")
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": { "value": value } }))
            .collect();
        node
    }

    #[test]
    fn a_page_is_a_line_for_each_thing() {
        let page = [
            node(1, "RootWebArea", "Shop", &[2, 3, 8, 12, 14]),
            with(
                node(2, "heading", "Fresh fruit", &[20]),
                "",
                &json!({ "level": 1 }),
            ),
            node(20, "StaticText", "Fresh fruit", &[]),
            node(3, "none", "", &[4, 5, 6]),
            node(4, "StaticText", "Pick", &[40]),
            node(40, "InlineTextBox", "Pick", &[]),
            node(5, "StaticText", " some\n of ", &[]),
            node(6, "link", "our apples", &[7]),
            node(7, "StaticText", "our apples", &[]),
            node(8, "list", "", &[9]),
            node(9, "listitem", "", &[10, 11]),
            with(
                node(10, "checkbox", "Ripe", &[]),
                "",
                &json!({ "checked": "true", "focusable": true }),
            ),
            with(
                node(11, "textbox", "How many", &[13]),
                "4",
                &json!({ "required": true }),
            ),
            node(13, "StaticText", "4", &[]),
            node(12, "Iframe", "Advert", &[]),
            with(
                node(14, "generic", "", &[15]),
                "",
                &json!({ "focusable": true }),
            ),
            node(15, "StaticText", "Pay", &[]),
        ];
        let read = outline(&page, &HashSet::new());
        assert_eq!(
            read.text,
            "heading \"Fresh fruit\" (level 1)\n\
             Pick some of\n\
             link \"our apples\" [60]\n\
             list\n  listitem\n    checkbox \"Ripe\" [100] (checked)\n    \
             textbox \"How many\" [110] = \"4\" (required)\n\
             frame \"Advert\" (what's in it isn't read)\n\
             generic [140]\n  Pay\n"
        );
        assert_eq!(read.nodes, HashSet::from([60, 100, 110, 140]));
        assert_eq!(
            fields(&page),
            [Field {
                node: 110,
                filled: true
            }]
        );
    }

    #[test]
    fn a_secret_is_not_written_even_when_its_page_shows_it() {
        let page = [
            node(1, "RootWebArea", "Sign in", &[2]),
            with(
                node(2, "textbox", "Password", &[3]),
                "hunter2",
                &json!({ "focusable": true }),
            ),
            node(3, "StaticText", "hunter2", &[]),
        ];
        let read = outline(&page, &HashSet::from([20]));
        assert_eq!(
            read.text,
            "textbox \"Password\" [20] (a secret: only the person fills it in)\n"
        );
    }

    #[test]
    fn secrets_are_known_by_what_their_field_is_called() {
        let field = |attributes: &[(&str, &str)]| {
            is_secret(|name| {
                attributes
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, value)| (*value).to_owned())
            })
        };
        assert!(field(&[("type", "password")]));
        assert!(field(&[("type", "text"), ("name", "userPassword")]));
        assert!(field(&[("autocomplete", "section-a one-time-code")]));
        assert!(field(&[("autocomplete", "new-password")]));
        assert!(field(&[("autocomplete", "cc-number")]));
        assert!(field(&[("name", "cardNumber")]));
        assert!(field(&[("placeholder", "Card number")]));
        assert!(field(&[("id", "cc-num")]));
        assert!(field(&[("aria-label", "Security code (CVC)")]));
        assert!(field(&[("name", "user[otp]")]));
        assert!(!field(&[("type", "email"), ("autocomplete", "username")]));
        assert!(!field(&[("name", "hotpink"), ("placeholder", "Postcode")]));
        assert!(!field(&[
            ("name", "discount_code"),
            ("aria-label", "Card title")
        ]));
        assert!(!field(&[]));
    }

    #[test]
    fn an_address_keeps_its_secrets() {
        let cases = [
            (
                "http://localhost:3000/a?page=2",
                "http://localhost:3000/a?page=2",
            ),
            (
                "https://a.test/done?code=abc&page=2&State=x#access_token=y",
                "https://a.test/done?code=hidden&page=2&State=hidden#access_token=hidden",
            ),
            ("https://ada:pw@a.test/", "https://a.test/"),
            ("about:blank", "about:blank"),
        ];
        for (address, plain) in cases {
            assert_eq!(plain_address(address), plain);
        }
    }

    #[test]
    fn an_endless_page_is_cut() {
        let children: Vec<i64> = (2..20_000).collect();
        let mut page = vec![node(1, "RootWebArea", "", &children)];
        page.extend(
            children
                .iter()
                .map(|id| node(*id, "button", &"x".repeat(40), &[])),
        );
        let read = outline(&page, &HashSet::new());
        assert!(read.text.len() < MOST + 200);
        assert!(read.text.ends_with("left out.)\n"));
    }
}
