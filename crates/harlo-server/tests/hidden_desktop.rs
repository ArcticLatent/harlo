//! The hidden desktop's tool: offered only when it is turned on and to an
//! agent that may run commands, opening an app by the rules for commands,
//! and telling what became of it.
//!
//! The desktop here is a stand-in that says what the real helper would;
//! `tools/hidden-desktop.py` tries the real one.

// Rust guideline compliant 2026-10-09

#![cfg(target_os = "linux")]

mod support;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use harlo_client::{Client, Delivery, Effect, EventKind, PermissionReply, Prompt, Rule};
use support::{Sandbox, turn_requests, until};

/// A stand-in for Harlo's app run as the desktop helper. A window is open
/// while the file `window` is in the desktop's folder, which an app here
/// makes; pressing its button closes it.
const HELPER: &str = r#"#!/usr/bin/env python3
import json, os, sys
mode, folder = sys.argv[2:4]
window = f"{folder}/window"
def say(**tell):
    print(json.dumps(tell), flush=True)
def outline():
    say(tell="outline", app="notes", text='[1] button "Close"\n', controls=1, cut=False)
say(tell="opened", set={"XDG_RUNTIME_DIR": folder, "DISPLAY": ":77"}, unset=["WAYLAND_DISPLAY"])
for line in sys.stdin:
    ask = json.loads(line)
    there = os.path.exists(window)
    if ask["ask"] == "apps":
        say(tell="apps", apps=[{"name": "notes", "pid": 7, "kind": "ordinary", "windows": ["Notes"]}] if there else [])
    elif ask["ask"] == "screen":
        say(tell="picture", png="iVBORw0KGgo=", width=1280, height=800)
    elif not there:
        say(tell="refused", refusal="not_running")
    elif ask["ask"] == "click":
        os.remove(window)
        say(tell="refused", refusal="not_running")
    else:
        outline()
"#;

/// A sandbox whose server has the hidden desktop turned on, with the
/// stand-in for its helper, which is kept in the folder returned beside it.
async fn sandbox() -> (Sandbox, tempfile::TempDir) {
    let programs = tempfile::tempdir().expect("scratch");
    let helper = programs.path().join("harlo");
    std::fs::write(&helper, HELPER).expect("stand-in");
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).expect("runnable");
    let mut sandbox =
        Sandbox::start_with_env(&[("HARLO_BIN", helper.to_str().expect("utf-8"))]).await;
    sandbox.restart_after(turn_on).await;
    (sandbox, programs)
}

/// Turns the hidden desktop on in the user's configuration.
fn turn_on(root: &Path) {
    let config = root.join("config/harlo/harlo.json");
    let text = std::fs::read_to_string(&config).expect("config");
    let on = text.replacen('{', "{\n  \"hidden_desktop\": true,", 1);
    std::fs::write(&config, on).expect("config");
}

async fn session(client: &Client, sandbox: &Sandbox, shell: Effect) -> String {
    let folder = sandbox.project();
    let session = client
        .create_session(folder.to_str().expect("utf-8"))
        .await
        .expect("session");
    let rules = [Rule::any("*", Effect::Allow), Rule::any("shell", shell)];
    client
        .set_permissions(&session.id, &rules)
        .await
        .expect("rules");
    session.id
}

async fn send(client: &Client, session: &str, script: &str) {
    client
        .prompt(session, &Prompt::new(script, Delivery::Queue))
        .await
        .expect("prompt");
}

/// The names of the tools the last request offered.
fn offered(sandbox: &Sandbox) -> Vec<String> {
    let requests = turn_requests(sandbox.dir.path());
    let tools = requests.last().expect("a request")["tools"].clone();
    let name = |tool: &serde_json::Value| tool["function"]["name"].as_str().map(str::to_owned);
    tools
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(name)
        .collect()
}

/// What the tools of the last request's turn answered, in order.
fn answers(sandbox: &Sandbox) -> Vec<String> {
    let requests = turn_requests(sandbox.dir.path());
    let last = requests.last().expect("a request");
    last["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .filter(|message| message["role"] == "tool")
        .map(|message| message["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test]
async fn the_tool_is_there_when_turned_on_and_commands_may_run() {
    let mut sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let mut events = client.events().await.expect("events");
    let done = |kind| matches!(kind, EventKind::Done { .. }).then_some(());

    let off = session(&client, &sandbox, Effect::Allow).await;
    send(&client, &off, "say hello").await;
    until(&mut events, done).await;
    assert!(!offered(&sandbox).contains(&"hidden_desktop".to_owned()));

    sandbox.restart_after(turn_on).await;
    let client = sandbox.client();
    let mut events = client.events().await.expect("events");
    for (shell, there) in [(Effect::Allow, true), (Effect::Deny, false)] {
        let on = session(&client, &sandbox, shell).await;
        send(&client, &on, "say hello").await;
        until(&mut events, done).await;
        let tools = offered(&sandbox);
        assert_eq!(
            tools.contains(&"hidden_desktop".to_owned()),
            there,
            "{tools:?}"
        );
    }
}

#[tokio::test]
async fn an_app_opens_by_the_rules_for_commands_and_its_end_is_told() {
    let (sandbox, _programs) = sandbox().await;
    let client = sandbox.client();
    let mut events = client.events().await.expect("events");
    let session = session(&client, &sandbox, Effect::Ask).await;
    let open = r"touch $XDG_RUNTIME_DIR/window; while [ -e $XDG_RUNTIME_DIR/window ]; do sleep 0.1; done; echo saved on $DISPLAY; exit 3";
    let call = |input: serde_json::Value| format!("tool hidden_desktop {input}");
    let script = [
        call(serde_json::json!({ "action": "read" })),
        call(serde_json::json!({ "action": "open", "command": open })),
        call(serde_json::json!({ "action": "picture" })),
        call(serde_json::json!({ "action": "click", "ref": 1 })),
        call(serde_json::json!({ "action": "read" })),
        call(serde_json::json!({ "action": "close" })),
        "say done".to_owned(),
    ]
    .join(" ;; ");
    send(&client, &session, &script).await;
    let asked = until(&mut events, |kind| match kind {
        EventKind::PermissionAsked(asked) => Some(asked),
        _ => None,
    })
    .await;
    assert_eq!(
        (asked.action.as_str(), &asked.resources),
        ("shell", &vec![open.to_owned()])
    );
    client
        .reply_permission(&asked.session_id, &asked.id, PermissionReply::Once, None)
        .await
        .expect("answered");
    until(&mut events, |kind| {
        matches!(kind, EventKind::Done { .. }).then_some(())
    })
    .await;

    let said = answers(&sandbox);
    let [early, opened, picture, clicked, late, closed] = said.as_slice() else {
        panic!("{said:#?}");
    };
    assert!(early.contains("open an app first"), "{early}");
    assert!(opened.contains(r#"[1] button "Close""#), "{opened}");
    assert!(picture.contains("1280 by 800"), "{picture}");
    assert!(clicked.contains("notes closed"), "{clicked}");
    // The command had the desktop's variables, and how it ended is told
    // once, with what it printed.
    let end = format!("{clicked}{late}");
    assert_eq!(end.matches("ended with code 3").count(), 1, "{end}");
    assert!(end.contains("saved on :77"), "{end}");
    assert!(closed.contains("closed"), "{closed}");
}
