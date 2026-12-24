//! The spending limit: a session at it asks before its next request, goes
//! on or stops as the person says, and only their own configuration sets
//! it.

// Rust guideline compliant 2026-10-09

mod support;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use harlo_client::{
    Answer, Client, Delivery, Effect, EventKind, Events, Form, Message, ModelRef, Prompt, Rule,
};
use support::{Sandbox, turn_requests, until};

/// Has the user's configuration limit a session to `dollars`, and each
/// step of the scripted model, which reads ten tokens, cost a dollar.
fn limit(root: &Path, dollars: f64) {
    let config = root.join("config/harlo/harlo.json");
    let text = std::fs::read_to_string(&config).expect("config");
    let priced = text
        .replacen('{', &format!("{{\n  \"spending_limit\": {dollars},"), 1)
        .replacen(
            r#""name": "Fake Coder","#,
            r#""name": "Fake Coder", "cost": { "input": 100000, "output": 0 },"#,
            1,
        );
    std::fs::write(&config, priced).expect("config");
}

/// A session in the sandbox's project whose agent may do anything.
async fn session(client: &Client, sandbox: &Sandbox) -> String {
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

async fn send(client: &Client, session: &str, script: &str) {
    client
        .prompt(session, &Prompt::new(script, Delivery::Queue))
        .await
        .expect("prompt");
}

/// The question about the limit, or how the run ended without one.
async fn asked(events: &mut Events) -> Result<Form, String> {
    until(events, |kind| match kind {
        EventKind::FormCreated(form) => Some(Ok(form)),
        EventKind::Done { outcome, .. } => Some(Err(outcome)),
        _ => None,
    })
    .await
}

/// Why the session's last run failed.
async fn failure(client: &Client, session: &str) -> String {
    let messages = client.messages(session).await.expect("messages");
    let last = messages.into_iter().rev().find_map(|m| match m {
        Message::Idle { error, .. } => Some(error),
        _ => None,
    });
    last.flatten().expect("a failed run")
}

async fn answer(client: &Client, form: &Form, said: &str) {
    let answers = [("spending".to_owned(), Answer::Text(said.to_owned()))];
    client
        .reply_form(&form.session_id, &form.id, &answers)
        .await
        .expect("answered");
}

fn steps(sandbox: &Sandbox) -> usize {
    turn_requests(sandbox.dir.path()).len()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_at_its_limit_goes_on_only_when_the_person_says_so() {
    let mut sandbox = Sandbox::start().await;
    limit(sandbox.dir.path(), 1.5);
    let client = sandbox.client();
    let mut events = client.events().await.expect("events");
    let id = session(&client, &sandbox).await;
    let read = r#"tool read {"path":"a.txt"}"#;

    // Two steps make two dollars: the third is asked about.
    send(&client, &id, &format!("{read} ;; {read} ;; say Finished.")).await;
    let form = asked(&mut events).await.expect("a question");
    assert_eq!(steps(&sandbox), 2);
    let question = form.fields[0].description.as_deref().unwrap_or_default();
    assert!(
        question.contains("has cost $2.00, and its limit is $1.50"),
        "{question}"
    );
    answer(&client, &form, "go-on").await;
    assert_eq!(asked(&mut events).await, Err("succeeded".to_owned()));
    assert_eq!(steps(&sandbox), 3);

    // It may now cost as much again, also after a restart.
    sandbox.restart().await;
    let client = sandbox.client();
    let mut events = client.events().await.expect("events");
    send(&client, &id, "say Four.").await;
    // (Three dollars of the 3.50.)
    assert_eq!(asked(&mut events).await, Err("succeeded".to_owned()));
    send(&client, &id, "say Five.").await;
    let form = asked(&mut events).await.expect("four is over it");
    answer(&client, &form, "stop").await;
    assert_eq!(asked(&mut events).await, Err("interrupted".to_owned()));
    assert_eq!(steps(&sandbox), 4);

    // Whoever writes again is asked again.
    send(&client, &id, "say Six.").await;
    let form = asked(&mut events).await.expect("asked again");
    client.cancel_form(&id, &form.id).await.expect("dismissed");
    assert_eq!(asked(&mut events).await, Err("failed".to_owned()));
    let why = failure(&client, &id).await;
    assert!(
        why.contains("stopped at its spending limit of $1.50"),
        "{why}"
    );
    assert_eq!(steps(&sandbox), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn subagents_spend_what_their_session_may_and_stop_with_it() {
    let sandbox = Sandbox::start().await;
    limit(sandbox.dir.path(), 2.5);
    let client = sandbox.client();
    let mut events = client.events().await.expect("events");
    let id = session(&client, &sandbox).await;
    let read = r#"tool read {\"path\":\"a.txt\"}"#;
    let task = format!(
        r#"{{"agent":"general","description":"Read on","prompt":"{read} ;; {read} ;; {read} ;; say Read."}}"#
    );
    send(
        &client,
        &id,
        &format!("tool subagent {task} ;; say Waiting."),
    )
    .await;
    // (Whichever makes the request over the limit asks, once for both.)
    let form = loop {
        if let Ok(form) = asked(&mut events).await {
            break form;
        }
    };
    answer(&client, &form, "stop").await;
    let mut quiet = 0;
    while quiet < 20 {
        let running = client.active().await.expect("sessions");
        quiet = if running.is_empty() { quiet + 1 } else { 0 };
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let again = client
        .forms_in(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("forms");
    assert!(
        again.is_empty(),
        "the report of a stop asks nothing: {again:?}"
    );
    assert!(steps(&sandbox) <= 4, "{}", steps(&sandbox));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_sets_no_limit_and_an_unattended_session_ends_at_it() {
    let sandbox = Sandbox::start().await;
    let (client, project) = (sandbox.client(), sandbox.project());
    std::fs::write(
        project.join("harlo.json"),
        r#"{ "spending_limit": 0.000001 }"#,
    )
    .expect("project");
    let mut events = client.events().await.expect("events");
    let id = session(&client, &sandbox).await;
    let read = r#"tool read {"path":"a.txt"} ;; say Finished."#;
    send(&client, &id, read).await;
    let ended = asked(&mut events).await;
    assert_eq!(ended, Err("succeeded".to_owned()), "a project has no say");

    limit(sandbox.dir.path(), 0.5);
    let rules = [Rule::any("unattended", Effect::Allow)];
    client.set_permissions(&id, &rules).await.expect("rules");
    send(&client, &id, read).await;
    assert_eq!(asked(&mut events).await, Err("failed".to_owned()));
    let why = failure(&client, &id).await;
    assert!(why.contains("spending limit of $0.50"), "{why}");
}

/// A stand-in Claude Code: it runs three commands, one a step, each step
/// on a model that costs $5 a million tokens read and reading 100,000.
const SPENDER: &str = r#"#!/usr/bin/env python3
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
def say(v):
    print(json.dumps(v), flush=True)
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("type") == "control_request":
        say({"type": "control_response", "response": {"subtype": "success",
             "request_id": msg["request_id"], "response": {"models": [
                 {"value": "opus", "displayName": "Opus", "supportedEffortLevels": []}]}}})
        continue
    if msg.get("type") != "user":
        continue
    say({"type": "system", "subtype": "init", "session_id": "cc-1"})
    for step in "123":
        say({"type": "assistant", "message": {"id": "m" + step, "model": "claude-opus-4-5", "content": [
            {"type": "tool_use", "id": "t" + step, "name": "Bash", "input": {"command": "ls"}}],
            "usage": {"input_tokens": 100000, "output_tokens": 0}}})
        say({"type": "control_request", "request_id": "r" + step, "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"},
            "tool_use_id": "t" + step}})
        answer = json.loads(sys.stdin.readline())["response"]["response"]
        open(os.path.join(here, "answers.log"), "a").write(answer["behavior"] + "\n")
        if answer.get("interrupt"):
            break
        say({"type": "user", "message": {"content": [{"type": "tool_result",
            "tool_use_id": "t" + step, "content": "a.txt", "is_error": False}]}})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-1",
         "result": "done"})
    break
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_session_is_counted_at_its_models_price_and_held_at_the_limit() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, SPENDER).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    limit(sandbox.dir.path(), 0.8);
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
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
    let id = session(&client, &sandbox).await;
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&id, &model).await.expect("model");
    let mut events = client.events().await.expect("events");
    send(&client, &id, "work").await;
    let form = asked(&mut events).await.expect("a question");
    let question = form.fields[0].description.as_deref().unwrap_or_default();
    assert!(question.contains("has cost $1.00"), "{question}");
    answer(&client, &form, "stop").await;
    assert_eq!(asked(&mut events).await, Err("interrupted".to_owned()));
    let answers = std::fs::read_to_string(scratch.path().join("answers.log")).expect("answers");
    assert_eq!(answers, "allow\nallow\ndeny\n");
    let cost = client.session(&id).await.expect("session").cost;
    assert!((cost - 1.5).abs() < 1e-9, "{cost}");
    let calls = client.messages(&id).await.expect("messages");
    assert!(calls.iter().any(|m| matches!(m, Message::Assistant { .. })));
}
