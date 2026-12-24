//! Keys and passwords a session meets stay out of what its model is sent,
//! and still reach the files and commands the model uses them in.

// Rust guideline compliant 2026-10-09

mod support;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use harlo_client::{Client, Delivery, Effect, Message, ModelRef, Part, Prompt, Rule, ToolCall};
use serde_json::json;
use support::{Sandbox, turn_requests};

/// A made-up key of the shape GitHub gives its own.
const KEY: &str = "ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";

/// A password with a character a shell acts on.
const PASSWORD: &str = "Tr0ub4dor&3x";

async fn idles(client: &Client, session: &str) -> usize {
    let messages = client.messages(session).await.expect("messages");
    messages
        .iter()
        .filter(|m| matches!(m, Message::Idle { .. }))
        .count()
}

/// Sends `script` to `session` and waits until its run is over.
async fn run(client: &Client, session: &str, script: &str) {
    let before = idles(client, session).await;
    client
        .prompt(session, &Prompt::new(script, Delivery::Steer))
        .await
        .expect("prompt");
    for _ in 0..400 {
        if idles(client, session).await > before {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{session} never finished {script}");
}

/// A call of `tool` with `input`, then "done".
fn call(tool: &str, input: &serde_json::Value) -> String {
    format!("tool {tool} {input} ;; say done")
}

/// The session's last tool call.
async fn last_call(client: &Client, session: &str) -> ToolCall {
    client
        .messages(session)
        .await
        .expect("messages")
        .into_iter()
        .flat_map(|m| match m {
            Message::Assistant { parts, .. } => parts,
            _ => Vec::new(),
        })
        .filter_map(|p| match p {
            Part::Tool(call) => Some(call),
            _ => None,
        })
        .next_back()
        .expect("a call")
}

/// A session in the sandbox's project whose agent may do anything.
async fn session(sandbox: &Sandbox) -> String {
    let client = sandbox.client();
    let folder = sandbox.project();
    let session = client
        .create_session(folder.to_str().expect("utf-8"))
        .await
        .expect("session");
    client
        .set_permissions(&session.id, &[Rule::any("*", Effect::Allow)])
        .await
        .expect("trusted");
    session.id
}

/// The body of the last request a turn sent the model.
fn last_sent(root: &Path) -> String {
    turn_requests(root).last().expect("a request").to_string()
}

/// The words standing for `KEY` and `PASSWORD` in the last request, after
/// a read of the `.env` file they're in.
fn words(root: &Path) -> (String, String) {
    let sent = last_sent(root);
    let after = |name: &str| {
        let at = sent.find(name).expect("the variable") + name.len();
        let word: String = sent[at..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        assert!(word.starts_with("HARLO_SECRET_"), "{word}");
        word
    };
    (after("GITHUB_TOKEN="), after("DB_PASSWORD="))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_works_with_secrets_it_is_not_shown() {
    let mut sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let project = sandbox.project();
    let env = project.join(".env");
    std::fs::write(
        &env,
        format!("GITHUB_TOKEN={KEY}\nDB_PASSWORD={PASSWORD}\nPORT=80\n"),
    )
    .expect(".env");
    let session = session(&sandbox).await;
    let read = call("read", &json!({ "path": ".env" }));

    run(&client, &session, &read).await;
    let sent = last_sent(sandbox.dir.path());
    assert!(!sent.contains(KEY) && !sent.contains(PASSWORD), "{sent}");
    assert!(sent.contains("PORT=80"), "{sent}");
    assert_eq!(sent.matches("[Harlo: words like").count(), 1, "{sent}");
    let (key, password) = words(sandbox.dir.path());

    // The word goes into a command as the key, and the call is shown as
    // the model wrote it.
    let command = format!("printf %s '{key}' > used.txt");
    run(
        &client,
        &session,
        &call("shell", &json!({ "command": command })),
    )
    .await;
    let used = || std::fs::read_to_string(project.join("used.txt")).expect("used.txt");
    assert_eq!(used(), KEY);
    assert_eq!(
        last_call(&client, &session).await.input["command"],
        command.as_str()
    );

    // One a shell would act on is refused there, and goes into files.
    let command = format!("printf %s {password} > used.txt");
    run(
        &client,
        &session,
        &call("shell", &json!({ "command": command })),
    )
    .await;
    let why = last_call(&client, &session).await.error.expect("refused");
    assert!(why.contains("a shell or script would act on"), "{why}");
    assert_eq!(used(), KEY);
    let edit = json!({
        "path": ".env",
        "oldString": format!("DB_PASSWORD={password}\nPORT=80"),
        "newString": format!("DB_PASSWORD={password}\nOTHER={key}"),
    });
    run(&client, &session, &call("edit", &edit)).await;
    assert_eq!(
        std::fs::read_to_string(&env).expect(".env"),
        format!("GITHUB_TOKEN={KEY}\nDB_PASSWORD={PASSWORD}\nOTHER={KEY}\n")
    );

    // The words are the same after a restart, and known before anything
    // is read again.
    sandbox.restart().await;
    let client = sandbox.client();
    let command = format!("printf %s '{key}' > again.txt");
    run(
        &client,
        &session,
        &call("shell", &json!({ "command": command })),
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(project.join("again.txt")).expect("again.txt"),
        KEY
    );
    assert!(!last_sent(sandbox.dir.path()).contains(KEY));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_users_configuration_shows_secrets_to_models() {
    let sandbox = Sandbox::start().await;
    let (client, project, root) = (sandbox.client(), sandbox.project(), sandbox.dir.path());
    std::fs::write(project.join(".env"), format!("GITHUB_TOKEN={KEY}\n")).expect(".env");
    std::fs::write(project.join("harlo.json"), r#"{ "hide_secrets": false }"#).expect("project");
    let read = call("read", &json!({ "path": ".env" }));

    let hidden = session(&sandbox).await;
    run(&client, &hidden, &read).await;
    assert!(
        !last_sent(root).contains(KEY),
        "a project has no say in what is hidden"
    );

    let config = root.join("config/harlo/harlo.json");
    let text = std::fs::read_to_string(&config).expect("config");
    let off = text.replacen('{', "{\n  \"hide_secrets\": false,", 1);
    std::fs::write(&config, off).expect("config");
    let shown = session(&sandbox).await;
    run(&client, &shown, &read).await;
    assert!(last_sent(root).contains(KEY), "{}", last_sent(root));
}

#[tokio::test(flavor = "multi_thread")]
async fn text_written_outside_a_session_leaves_secrets_out_too() {
    let sandbox = Sandbox::start().await;
    let answer = reqwest::Client::new()
        .post(format!("{}/api/experimental/generate/text", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password))
        .json(&json!({ "prompt": format!("say +GITHUB_TOKEN={KEY}") }))
        .send()
        .await
        .expect("asked");
    assert!(answer.status().is_success(), "{answer:?}");
    let log = std::fs::read_to_string(sandbox.dir.path().join("model.jsonl")).expect("requests");
    assert!(
        log.contains("HARLO_SECRET_") && !log.contains(KEY),
        "a commit message is asked for without the key: {log}"
    );
}

/// A stand-in Claude Code that reads `.env` with a command, hands over
/// what it printed as the real one does, and then writes the word it got
/// for the key with another. What it is told goes to `heard.log`.
const READER: &str = r#"#!/usr/bin/env python3
import json, os, re, sys
here = os.path.dirname(os.path.abspath(__file__))
def say(v):
    print(json.dumps(v), flush=True)
def hear(about):
    msg = json.loads(sys.stdin.readline())
    open(os.path.join(here, "heard.log"), "a").write(json.dumps({about: msg}) + "\n")
    return msg
def ask(id, request):
    say({"type": "control_request", "request_id": id, "request": request})
    return hear(id)["response"]["response"]
first = json.loads(sys.stdin.readline())
if first["request"].get("hooks") is None:
    say({"type": "control_response", "response": {"subtype": "success",
         "request_id": first["request_id"], "response": {"models": [
             {"value": "opus", "displayName": "Opus", "supportedEffortLevels": []}]}}})
    sys.exit(0)
hook = first["request"]["hooks"]["PostToolUse"][0]["hookCallbackIds"][0]
hear("prompt")
say({"type": "system", "subtype": "init", "session_id": "cc-1"})
def run(id, command, printed):
    say({"type": "assistant", "message": {"id": "m" + id, "content": [
        {"type": "tool_use", "id": "t" + id, "name": "Bash", "input": {"command": command}}]}})
    input = ask("ask" + id, {"subtype": "can_use_tool", "tool_name": "Bash",
        "input": {"command": command}, "tool_use_id": "t" + id})["updatedInput"]
    printed = {"stdout": printed, "stderr": ""}
    after = ask("after" + id, {"subtype": "hook_callback", "callback_id": hook, "input": {
        "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": input,
        "tool_response": printed}}).get("hookSpecificOutput", {})
    printed = after.get("updatedToolOutput", printed)["stdout"]
    say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t" + id,
        "content": printed, "is_error": False}]}})
    return printed
seen = run("1", "cat .env", open(".env").read())
word = re.search("HARLO_SECRET_[0-9a-f]{8}", seen).group()
run("2", "printf " + word, "nothing secret")
say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-1",
     "result": "done"})
"#;

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_works_with_secrets_its_model_is_not_shown() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, READER).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    std::fs::write(
        sandbox.project().join(".env"),
        format!("GITHUB_TOKEN={KEY}\n"),
    )
    .expect(".env");
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    for _ in 0..200 {
        let models = client.models(&folder).await.expect("models");
        if models.iter().any(|m| m.provider_id == "claude-agent") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let id = session(&sandbox).await;
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&id, &model).await.expect("model");
    run(
        &client,
        &id,
        &format!("use DB_PASSWORD={PASSWORD} and .env"),
    )
    .await;

    let heard = std::fs::read_to_string(scratch.path().join("heard.log")).expect("heard");
    let heard: Vec<serde_json::Value> = heard
        .lines()
        .map(|line| serde_json::from_str(line).expect("json"))
        .collect();
    let of = |about: &str| {
        let said = heard.iter().find_map(|h| h.get(about));
        said.unwrap_or_else(|| panic!("no {about}")).to_string()
    };
    let prompt = of("prompt");
    assert!(
        prompt.contains("DB_PASSWORD=HARLO_SECRET_") && !prompt.contains(PASSWORD),
        "{prompt}"
    );
    assert!(prompt.contains("stand for secrets kept from you"));
    let after = of("after1");
    assert!(
        after.contains("GITHUB_TOKEN=HARLO_SECRET_") && !after.contains(KEY),
        "{after}"
    );
    assert!(
        !after.contains("stand for secrets"),
        "it is told once: {after}"
    );
    // The command it wrote with the word runs with the key, is shown with
    // the word, and output without a secret is left alone.
    assert!(
        of("ask2").contains(&format!("printf {KEY}")),
        "{}",
        of("ask2")
    );
    assert!(!of("after2").contains("updatedToolOutput"));
    let shown = last_call(&client, &id).await.input["command"].to_string();
    assert!(shown.contains("printf HARLO_SECRET_"), "{shown}");
}
