//! The website's theme builder draws a theme as Harlo does: its copy of
//! Harlo's colour rules (`site/theme-harlo.js`, run here with node) makes
//! every colour Harlo makes, for every bundled theme as written, with all
//! of its `colors` left out and with half of them, at both contrasts and
//! with both diff colours, before and after colours are moved to read.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use harlo_core::theme::semantic;
use harlo_core::theme::{Contrast, DiffColors, Look, Tokens};
use serde_json::{Value, json};

/// Runs the website's rules on each case and prints every colour by name.
const RUN: &str = r#"
globalThis.window = globalThis;
const [site] = process.argv.slice(1);
require(`${site}/builder-themes.js`);
require(`${site}/theme-harlo.js`);
let input = "";
process.stdin.on("data", (d) => (input += d)).on("end", () => {
  const { keys } = window.HARLO_THEMES;
  const out = JSON.parse(input).map(({ theme, options }) => {
    const t = window.HarloColors.resolve(theme, keys, options);
    return Object.fromEntries(Object.entries(t).map(([k, c]) => [k, window.HarloColors.format(c)]));
  });
  process.stdout.write(JSON.stringify(out));
});
"#;

/// The repository's root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every bundled theme's file, comments dropped.
fn bundled_files() -> Vec<Value> {
    let folder = root().join("crates/harlo-core/themes/native");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .expect("the themes")
        .map(|entry| entry.expect("a file").path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).expect("a theme");
            jsonc_parser::parse_to_serde_value(&text, &jsonc_parser::ParseOptions::default())
                .expect("JSONC")
        })
        .collect()
}

/// `theme` as written, with no `colors`, and with every other one left out.
fn variants(theme: &Value) -> [Value; 3] {
    let mut none = theme.clone();
    none["colors"] = json!({});
    let mut half = theme.clone();
    if let Some(colors) = half["colors"].as_object_mut() {
        let keys: Vec<String> = colors.keys().step_by(2).cloned().collect();
        for key in keys {
            colors.remove(&key);
        }
    }
    [theme.clone(), none, half]
}

/// Every colour Harlo makes for `theme` with `look`, written as Harlo
/// writes colours: moved to read when `sharpen`, else as given or made.
fn harlos(theme: &Value, look: Look, sharpen: bool) -> BTreeMap<String, String> {
    let scheme = semantic::parse(&theme.to_string())
        .expect("Harlo reads it")
        .remove(0);
    let tokens = scheme.tokens_with(look);
    let mut all: BTreeMap<String, String> = Tokens::names()
        .iter()
        .map(|name| {
            let color = tokens.get(name).expect("a token");
            ((*name).to_owned(), color.to_string())
        })
        .collect();
    if !sharpen {
        for (name, before, _) in semantic::corrections(&scheme, look) {
            all.insert(name.to_owned(), before.to_string());
        }
    }
    all
}

/// What the website makes for each of `cases`, run by node.
fn websites(cases: &[Value]) -> Vec<BTreeMap<String, String>> {
    let mut node = Command::new("node")
        .arg("-e")
        .arg(RUN)
        .arg(root().join("site"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("node runs the website's script: install Node.js");
    node.stdin
        .take()
        .expect("node's input")
        .write_all(Value::Array(cases.to_vec()).to_string().as_bytes())
        .expect("the cases are sent");
    let output = node.wait_with_output().expect("node finishes");
    assert!(output.status.success(), "the website's script fails");
    serde_json::from_slice(&output.stdout).expect("every colour, by name")
}

#[test]
fn the_websites_picture_has_harlos_colours() {
    let looks = [
        (Look::default(), "standard", "first"),
        (
            Look {
                contrast: Contrast::More,
                diff: DiffColors::BlueOrange,
            },
            "more",
            "alt",
        ),
    ];
    let mut cases = Vec::new();
    let mut expected = Vec::new();
    for file in bundled_files() {
        for theme in variants(&file) {
            for (look, contrast, diff) in looks {
                for sharpen in [true, false] {
                    expected.push((theme["id"].clone(), harlos(&theme, look, sharpen)));
                    cases.push(json!({
                        "theme": theme,
                        "options": { "contrast": contrast, "diff": diff, "sharpen": sharpen },
                    }));
                }
            }
        }
    }
    let made = websites(&cases);
    assert_eq!(made.len(), expected.len(), "one answer a case");
    let mut wrong = Vec::new();
    for ((case, (id, harlo)), site) in cases.iter().zip(&expected).zip(&made) {
        for (name, color) in harlo {
            let theirs = site.get(name).map_or("nothing", String::as_str);
            if theirs != color {
                wrong.push(format!(
                    "{id} {}: {name} is {color} in Harlo, {theirs} on the website",
                    case["options"]
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} colours differ, such as:\n{}",
        wrong.len(),
        expected.len() * Tokens::names().len(),
        wrong
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
