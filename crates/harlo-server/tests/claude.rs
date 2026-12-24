//! Claude Agent on a stand-in Claude Code: once connected, its models are
//! offered; a session on one runs its turn through Claude Code, whose
//! request to run a command waits for the person, and the next turn
//! continues Claude Code's session. A question Claude Code asks is a card
//! the person answers. What steers its turn reaches it as it works, a
//! message that waited is the next turn's, and what it wrote is undone
//! with its prompt. It's offered Harlo's own tools where it has none of its
//! own for the same thing, and a call of one runs as Harlo's. The context
//! window it reports at the end of a turn goes into its model's entry.
//!
//! The stand-in sits in the scratch folder and is named by
//! `HARLO_CLAUDE_PATH`; the real Claude Code is never run.

// Rust guideline compliant 2026-10-09

mod support;

use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use harlo_client::{
    Delivery, Effect, EventKind, Failure, Message, ModelRef, Part, PermissionReply, Prompt, Rule,
    ToolCall,
};
use support::{Sandbox, until};

/// A stand-in Claude Code: it lists Opus and Sonnet, and for a message
/// asks to run `ls`, then answers, with Opus's context window and a
/// side call's on a smaller model. Each run's arguments go to `args.log`,
/// and the auto-compact window it was given to `window.log`.
const STAND_IN: &str = r#"#!/usr/bin/env python3
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
open(os.path.join(here, "args.log"), "a").write(json.dumps(sys.argv[1:]) + "\n")
open(os.path.join(here, "window.log"), "a").write(
    os.environ.get("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "-") + "\n")
def say(v):
    print(json.dumps(v), flush=True)
if "--permission-prompt-tool" not in sys.argv and "--no-session-persistence" in sys.argv:
    # Asked for one answer and nothing kept: a summary of its own session, or a session's name.
    sys.stdin.read()
    answer = "Goal: greet the stand-in" if "--resume" in sys.argv else "Greeting The Stand-In"
    say({"type": "result", "subtype": "success", "is_error": False, "result": answer})
    sys.exit(0)
efforts = ["low", "medium", "high"]
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("type") == "control_request":
        say({"type": "control_response", "response": {"subtype": "success",
             "request_id": msg["request_id"], "response": {"models": [
                 {"value": "opus", "displayName": "Opus", "supportedEffortLevels": efforts},
                 {"value": "sonnet", "displayName": "Sonnet", "supportedEffortLevels": efforts}]}}})
        continue
    if msg.get("type") != "user":
        continue
    text = msg["message"]["content"][0]["text"]
    say({"type": "system", "subtype": "init", "session_id": "cc-1"})
    say({"type": "assistant", "message": {"id": "m1", "content": [
        {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}}],
        "usage": {"input_tokens": 5, "output_tokens": 2}}})
    say({"type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"},
        "tool_use_id": "t1"}})
    answer = json.loads(sys.stdin.readline())["response"]["response"]
    allowed = answer["behavior"] == "allow"
    say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1",
        "content": "a.txt" if allowed else answer.get("message", ""), "is_error": not allowed}]}})
    say({"type": "assistant", "message": {"id": "m2", "content": [
        {"type": "text", "text": "You said: " + text}]}})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-1",
         "result": "done", "modelUsage": {
             "claude-haiku": {"inputTokens": 300, "contextWindow": 200000},
             "claude-opus": {"inputTokens": 5, "cacheReadInputTokens": 9000,
                             "contextWindow": 1000000}}})
    break
"#;

/// Opus's context window in `folder`'s model list, once it has one.
async fn opus_window(client: &harlo_client::Client, folder: &str) -> Option<u64> {
    for _ in 0..200 {
        let window = client
            .models(folder)
            .await
            .expect("models")
            .into_iter()
            .find(|m| m.provider_id == "claude-agent" && m.id == "opus")
            .and_then(|m| m.context);
        if window.is_some() {
            return window;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

/// Allows what session `id` asks until its messages hold `wanted`.
async fn allow_until(sandbox: &Sandbox, id: &str, wanted: &str) {
    let client = sandbox.client();
    for _ in 0..200 {
        if let Some(p) = client
            .permissions(id)
            .await
            .expect("permissions")
            .into_iter()
            .next()
        {
            client
                .reply_permission(id, &p.id, PermissionReply::Once, None)
                .await
                .expect("allowed");
        }
        if said(sandbox, id).await.contains(wanted) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never said {wanted:?}: {}", said(sandbox, id).await);
}

/// The tool calls of session `id` so far.
async fn calls(sandbox: &Sandbox, id: &str) -> Vec<ToolCall> {
    let messages = sandbox.client().messages(id).await.expect("messages");
    messages
        .into_iter()
        .filter_map(|m| match m {
            Message::Assistant { parts, .. } => Some(parts),
            _ => None,
        })
        .flatten()
        .filter_map(|part| match part {
            Part::Tool(call) => Some(call),
            _ => None,
        })
        .collect()
}

/// The assistant text of session `id` so far.
async fn said(sandbox: &Sandbox, id: &str) -> String {
    let messages = sandbox.client().messages(id).await.expect("messages");
    format!("{messages:?}")
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_runs_a_turn_that_asks_first_and_resumes() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, STAND_IN).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();

    assert!(
        !client
            .models(&folder)
            .await
            .expect("models")
            .iter()
            .any(|m| m.provider_id == "claude-agent"),
        "not before it's connected"
    );
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    let mut opus = None;
    for _ in 0..200 {
        let models = client.models(&folder).await.expect("models");
        opus = models
            .into_iter()
            .find(|m| m.provider_id == "claude-agent" && m.id == "opus");
        if opus.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let opus = opus.expect("Claude Code's models are offered");
    assert_eq!(opus.variants, ["low", "medium", "high"]);
    assert_eq!(opus.context, None, "its list doesn't say");

    let session = client.create_session(&folder).await.expect("session");
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: Some("high".into()),
    };
    client.set_model(&session.id, &model).await.expect("model");
    client
        .prompt(&session.id, &Prompt::new("hello", Delivery::Queue))
        .await
        .expect("prompt");

    // Claude Code's request to run `ls` waits for the person.
    let mut asked = None;
    for _ in 0..200 {
        asked = client
            .permissions(&session.id)
            .await
            .expect("permissions")
            .into_iter()
            .next();
        if asked.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let asked = asked.expect("it asks");
    assert_eq!(
        (asked.action.as_str(), asked.resources.as_slice()),
        ("shell", ["ls".to_owned()].as_slice())
    );
    allow_until(&sandbox, &session.id, "You said: hello").await;
    let all = said(&sandbox, &session.id).await;
    assert!(all.contains("You said: hello"), "{all}");
    assert!(all.contains("status: Completed"), "the command ran: {all}");
    // The window its turn reported is the conversation model's, not the
    // side call's.
    assert_eq!(opus_window(&client, &folder).await, Some(1_000_000));
    let messages = client.messages(&session.id).await.expect("messages");
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Assistant { .. })),
        "{messages:?}"
    );

    // The next turn continues Claude Code's session, at the chosen effort.
    let args = || std::fs::read_to_string(scratch.path().join("args.log")).unwrap_or_default();
    client
        .prompt(&session.id, &Prompt::new("again", Delivery::Queue))
        .await
        .expect("prompt");
    allow_until(&sandbox, &session.id, "You said: again").await;
    let log = args();
    let turns: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("--permission-prompt-tool"))
        .collect();
    assert_eq!(turns.len(), 2, "{log}");
    // The session is named by Claude Code, on its quickest model.
    let named = client.session(&session.id).await.expect("session");
    assert_eq!(
        named.title.as_deref(),
        Some("Greeting The Stand-In"),
        "{log}"
    );
    assert!(turns[0].contains(r#""--effort", "high""#), "{log}");
    assert!(!turns[0].contains("--resume"));
    assert!(turns[1].contains(r#""--resume", "cc-1""#), "{log}");
    summarized(&sandbox, &session.id, &args).await;
}

/// A model's auto-compact window, chosen through the API, is kept and
/// listed, and Claude Code is handed it; given its default back, Claude
/// Code's own setting stands. One too small is turned down.
#[tokio::test(flavor = "multi_thread")]
async fn claude_code_compacts_at_the_window_chosen_for_its_model() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, STAND_IN).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    assert!(
        client
            .set_compaction_window("claude-agent", "opus", Some(50_000))
            .await
            .is_err(),
        "too small"
    );
    client
        .set_compaction_window("claude-agent", "opus", Some(300_000))
        .await
        .expect("kept");
    let kept = client.compaction_windows().await.expect("listed");
    assert_eq!(
        kept,
        [harlo_client::CompactionWindow {
            provider_id: "claude-agent".into(),
            model_id: "opus".into(),
            window: 300_000,
        }]
    );
    opus_window(&client, &folder).await;

    let session = client.create_session(&folder).await.expect("session");
    let opus = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &opus).await.expect("model");
    let windows = || {
        std::fs::read_to_string(scratch.path().join("window.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    client
        .prompt(&session.id, &Prompt::new("hello", Delivery::Queue))
        .await
        .expect("prompt");
    allow_until(&sandbox, &session.id, "You said: hello").await;
    assert_eq!(windows().last().map(String::as_str), Some("300000"));

    client
        .set_compaction_window("claude-agent", "opus", None)
        .await
        .expect("default back");
    assert_eq!(
        client.compaction_windows().await.expect("listed"),
        [] as [harlo_client::CompactionWindow; 0]
    );
    client
        .prompt(&session.id, &Prompt::new("again", Delivery::Queue))
        .await
        .expect("prompt");
    allow_until(&sandbox, &session.id, "You said: again").await;
    assert_eq!(windows().last().map(String::as_str), Some("-"));
}

/// Claude Code says only that a call failed. The session still records
/// that the person declined it, and what they said.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_the_person_declined_is_recorded_as_declined() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, STAND_IN).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    let mut offered = false;
    for _ in 0..200 {
        let models = client.models(&folder).await.expect("models");
        offered = models.iter().any(|m| m.provider_id == "claude-agent");
        if offered {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(offered, "Claude Code's models are offered");
    let session = client.create_session(&folder).await.expect("session");
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &model).await.expect("model");
    client
        .prompt(&session.id, &Prompt::new("hello", Delivery::Queue))
        .await
        .expect("prompt");

    let mut asked = None;
    for _ in 0..200 {
        asked = client
            .permissions(&session.id)
            .await
            .expect("permissions")
            .into_iter()
            .next();
        if asked.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let asked = asked.expect("it asks");
    client
        .reply_permission(
            &session.id,
            &asked.id,
            PermissionReply::Reject,
            Some("Not in this folder"),
        )
        .await
        .expect("declined");
    for _ in 0..200 {
        if said(&sandbox, &session.id)
            .await
            .contains("You said: hello")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let calls = calls(&sandbox, &session.id).await;
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].failure, Some(Failure::Declined), "{calls:?}");
    let why = calls[0].error.as_deref().unwrap_or_default();
    assert!(why.ends_with("said: Not in this folder"), "{why}");
}

/// Summarizes session `id`, which has run two turns on the stand-in, and
/// checks its next turn: `args` reads the stand-in's logged arguments.
async fn summarized(sandbox: &Sandbox, id: &str, args: &dyn Fn() -> String) {
    let client = sandbox.client();
    // Summarized, the conversation is Claude Code's own session, which it
    // summarizes itself; its next turn begins a new one from the summary.
    client.compact(id).await.expect("compact");
    let mut all = String::new();
    for _ in 0..200 {
        all = said(sandbox, id).await;
        if all.contains("greet the stand-in") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(all.contains("greet the stand-in"), "the summary: {all}");
    client
        .prompt(id, &Prompt::new("carry on", Delivery::Queue))
        .await
        .expect("prompt");
    allow_until(sandbox, id, "Now: carry on").await;
    let all = said(sandbox, id).await;
    assert!(
        all.contains("You said: The conversation so far")
            && all.contains("Summary of the conversation before this: Goal"),
        "{all}"
    );
    let log = args();
    let turns: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("--permission-prompt-tool"))
        .collect();
    assert_eq!(turns.len(), 3, "{log}");
    assert!(!turns[2].contains("--resume"), "a new session: {log}");
    let summary = log
        .lines()
        .find(|l| l.contains("--no-session-persistence") && l.contains("--resume"))
        .expect("a summary run");
    assert!(summary.contains(r#""--resume", "cc-1""#), "{summary}");
}

/// A stand-in Claude Code that asks which colour, as the real one asks
/// leave for its question tool, and says what came back in `answers`.
const ASKER: &str = r#"#!/usr/bin/env python3
import json, sys
def say(v):
    print(json.dumps(v), flush=True)
asked = {"questions": [{"question": "Which colour?", "header": "Colour", "multiSelect": False,
         "options": [{"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]}]}
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("type") == "control_request":
        say({"type": "control_response", "response": {"subtype": "success",
             "request_id": msg["request_id"], "response": {"models": [
                 {"value": "opus", "displayName": "Opus", "supportedEffortLevels": []}]}}})
        continue
    if msg.get("type") != "user":
        continue
    say({"type": "system", "subtype": "init", "session_id": "cc-q"})
    say({"type": "assistant", "message": {"id": "m1", "content": [
        {"type": "tool_use", "id": "t1", "name": "AskUserQuestion", "input": asked}],
        "usage": {"input_tokens": 5, "output_tokens": 2}}})
    say({"type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": asked,
        "tool_use_id": "t1"}})
    answer = json.loads(sys.stdin.readline())["response"]["response"]
    if answer["behavior"] == "allow":
        chosen = answer["updatedInput"].get("answers", {}).get("Which colour?", "nothing")
        kept = answer["updatedInput"]["questions"] == asked["questions"]
    else:
        chosen, kept = "refused: " + answer.get("message", ""), False
    say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1",
        "content": "answered", "is_error": False}]}})
    say({"type": "assistant", "message": {"id": "m2", "content": [
        {"type": "text", "text": "Chosen: " + chosen + (", questions kept" if kept else "")}]}})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-q",
         "result": "done"})
    break
"#;

/// A stand-in Claude Code that repeats what it takes in, as the real one
/// does: for a message beginning `first` it starts work, waits for one
/// more message and takes that into the same turn; any other it answers.
const LISTENING: &str = r#"#!/usr/bin/env python3
import json, sys
def say(v):
    print(json.dumps(v), flush=True)
def heard(text):
    say({"type": "user", "isReplay": True,
         "message": {"role": "user", "content": [{"type": "text", "text": text}]}})
def models(msg):
    say({"type": "control_response", "response": {"subtype": "success",
         "request_id": msg["request_id"], "response": {"models": [
             {"value": "opus", "displayName": "Opus", "supportedEffortLevels": []}]}}})
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("type") == "control_request":
        models(msg)
        continue
    if msg.get("type") != "user":
        continue
    text = msg["message"]["content"][0]["text"]
    say({"type": "system", "subtype": "init", "session_id": "cc-1"})
    heard(text)
    if text.startswith("first"):
        say({"type": "assistant", "message": {"id": "m1", "content": [
            {"type": "text", "text": "Working on: " + text}]}})
        more = json.loads(sys.stdin.readline())["message"]["content"][0]["text"]
        heard(more)
        say({"type": "assistant", "message": {"id": "m2", "content": [
            {"type": "text", "text": "Heard: " + more}]}})
    else:
        say({"type": "assistant", "message": {"id": "m3", "content": [
            {"type": "text", "text": "Got: [" + text + "]"}]}})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-1",
         "result": "done"})
    break
"#;

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_hears_what_steers_its_turn_and_what_waited_in_the_queue() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, LISTENING).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    // (Its models are asked for once it's connected.)
    for _ in 0..200 {
        let models = client.models(&folder).await.expect("models");
        if models.iter().any(|m| m.provider_id == "claude-agent") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let session = client.create_session(&folder).await.expect("session");
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &model).await.expect("model");
    let send = |text: &'static str, delivery| {
        let (client, id) = (sandbox.client(), session.id.clone());
        async move {
            client
                .prompt(&id, &Prompt::new(text, delivery))
                .await
                .expect("prompt");
        }
    };

    send("first thing", Delivery::Queue).await;
    // (Its run has begun once the message is in the conversation.)
    allow_until(&sandbox, &session.id, "first thing").await;
    // While it works: one message to wait for the run's end, then one to
    // steer the run.
    send("third thing", Delivery::Queue).await;
    send("second thing", Delivery::Steer).await;

    // The steering message reaches the turn that's running.
    allow_until(&sandbox, &session.id, "Heard: second thing").await;
    // The one that waited is the next turn's message: all of it, and
    // nothing else, though it was written before the first turn's answers.
    allow_until(&sandbox, &session.id, "Got: [third thing]").await;
}

/// A stand-in Claude Code that writes `notes.md` in its folder once it's
/// let, asking first as the real one does.
const WRITING: &str = r#"#!/usr/bin/env python3
import json, os, sys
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
    target = os.path.join(os.getcwd(), "notes.md")
    write = {"file_path": target, "content": "made by the turn\n"}
    say({"type": "system", "subtype": "init", "session_id": "cc-1"})
    say({"type": "assistant", "message": {"id": "m1", "content": [
        {"type": "tool_use", "id": "t1", "name": "Write", "input": write}]}})
    say({"type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Write", "input": write, "tool_use_id": "t1"}})
    answer = json.loads(sys.stdin.readline())["response"]["response"]
    if answer["behavior"] == "allow":
        open(target, "w").write(write["content"])
    say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1",
        "content": "written", "is_error": False}]}})
    say({"type": "assistant", "message": {"id": "m2", "content": [
        {"type": "text", "text": "Wrote the notes."}]}})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-1",
         "result": "done"})
    break
"#;

#[tokio::test(flavor = "multi_thread")]
async fn what_claude_code_wrote_is_undone_with_its_prompt() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, WRITING).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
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
    let session = client.create_session(&folder).await.expect("session");
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &model).await.expect("model");
    client
        .prompt(
            &session.id,
            &Prompt::new("write the notes", Delivery::Queue),
        )
        .await
        .expect("prompt");
    allow_until(&sandbox, &session.id, "Wrote the notes.").await;
    let notes = sandbox.project().join("notes.md");
    assert!(notes.exists(), "the turn wrote it");

    let messages = client.messages(&session.id).await.expect("messages");
    let prompt = messages
        .iter()
        .find_map(|m| match m {
            Message::User { id, .. } => Some(id.clone()),
            _ => None,
        })
        .expect("the prompt");
    // (An undo waits for the run to be over.)
    let mut staged = None;
    for _ in 0..200 {
        if let Ok(revert) = client.stage_revert(&session.id, &prompt, true).await {
            staged = Some(revert);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(staged.is_some(), "the undo is staged");
    assert!(!notes.exists(), "the file the turn made is gone again");

    // Cancelled, it's back.
    client.cancel_revert(&session.id).await.expect("cancelled");
    assert!(notes.exists(), "the file is back");
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_codes_question_waits_for_the_person_and_gets_their_answer() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, ASKER).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    let mut offered = false;
    for _ in 0..200 {
        let models = client.models(&folder).await.expect("models");
        offered = models.iter().any(|m| m.provider_id == "claude-agent");
        if offered {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(offered, "Claude Code's models are offered");
    let session = client.create_session(&folder).await.expect("session");
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &model).await.expect("model");
    client
        .prompt(&session.id, &Prompt::new("ask me", Delivery::Queue))
        .await
        .expect("prompt");

    // The question is a card to answer, not a call to allow.
    let mut form = None;
    for _ in 0..200 {
        form = client
            .forms(&session.id)
            .await
            .expect("forms")
            .into_iter()
            .next();
        if form.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let form = form.expect("the question reaches the person");
    assert!(
        client
            .permissions(&session.id)
            .await
            .expect("permissions")
            .is_empty(),
        "no leave is asked for a question"
    );
    let shown = format!("{form:?}");
    assert!(
        shown.contains("Which colour?") && shown.contains("Blue"),
        "{shown}"
    );
    client
        .reply_form(
            &session.id,
            &form.id,
            &[(
                form.fields[0].key.clone(),
                harlo_client::Answer::Text("Blue".into()),
            )],
        )
        .await
        .expect("answered");

    let mut all = String::new();
    for _ in 0..200 {
        all = said(&sandbox, &session.id).await;
        if all.contains("Chosen:") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(all.contains("Chosen: Blue, questions kept"), "{all}");
    // What the person chose stays with the call, for the transcript.
    let calls = calls(&sandbox, &session.id).await;
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].answers, ["Blue"], "{calls:?}");
    assert_eq!(calls[0].failure, None, "{calls:?}");
}

/// A stand-in Claude Code for web searches: it connects, and for a search
/// sends back `WebSearch`'s links and notes as Claude Code reports them.
const SEARCHER: &str = r#"#!/usr/bin/env python3
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
open(os.path.join(here, "args.log"), "a").write(json.dumps(sys.argv[1:]) + "\n")
def say(v):
    print(json.dumps(v), flush=True)
if "--tools" not in sys.argv:
    for line in sys.stdin:
        msg = json.loads(line)
        if msg.get("type") == "control_request":
            say({"type": "control_response", "response": {"subtype": "success",
                 "request_id": msg["request_id"], "response": {"models": []}}})
    sys.exit(0)
query = sys.stdin.read()
say({"type": "system", "subtype": "init", "session_id": "cc-s"})
say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "w1",
     "content": "..."}]}, "tool_use_result": {"query": query, "results": [
     {"tool_use_id": "w1", "content": [{"title": "Rust 9 notes", "url": "https://example.com/r9"}]},
     "Rust 9 is out, for " + query]}})
say({"type": "result", "subtype": "success", "is_error": False, "result": "done"})
"#;

#[tokio::test(flavor = "multi_thread")]
async fn claude_agent_searches_the_web_when_chosen() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, SEARCHER).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let offered = |list: Vec<harlo_client::WebSearch>| list.iter().any(|s| s.id == "claude-agent");
    assert!(!offered(
        client.web_search(&folder).await.expect("services")
    ));
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    assert!(offered(client.web_search(&folder).await.expect("services")));

    let session = client.create_session(&folder).await.expect("session");
    client
        .prompt(
            &session.id,
            &Prompt::new(
                r#"tool websearch {"query":"rust 9"} ;; say found"#,
                Delivery::Queue,
            ),
        )
        .await
        .expect("prompt");
    for (field, value) in [("choice", "choose"), ("provider", "claude-agent")] {
        let mut form = None;
        for _ in 0..200 {
            form = client
                .forms(&session.id)
                .await
                .expect("forms")
                .into_iter()
                .next();
            if form.as_ref().is_some_and(|f| f.fields[0].key == field) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let form = form.expect("asked");
        client
            .reply_form(
                &session.id,
                &form.id,
                &[(field.to_owned(), harlo_client::Answer::Text(value.into()))],
            )
            .await
            .expect("answered");
    }
    // What the model was given back.
    let results = || {
        support::turn_requests(sandbox.dir.path())
            .iter()
            .flat_map(|r| r["messages"].as_array().cloned().unwrap_or_default())
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].to_string())
            .collect::<String>()
    };
    for _ in 0..200 {
        if results().contains("Rust 9 notes") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let all = results();
    assert!(
        all.contains("[Rust 9 notes](https://example.com/r9)"),
        "{all}"
    );
    assert!(all.contains("Rust 9 is out, for rust 9"), "{all}");
    let log = std::fs::read_to_string(scratch.path().join("args.log")).expect("args");
    let search = log
        .lines()
        .find(|l| l.contains(r#""WebSearch""#))
        .expect("a search run");
    assert!(
        search.contains(r#""--tools", "WebSearch""#) && search.contains(r#""haiku""#),
        "{search}"
    );
}

/// A stand-in Claude Code that works with the tools Harlo offers it: it
/// asks Harlo's server of them what there is, keeps a todo list, and
/// hands a task to a subagent. Started for that subagent, it answers the
/// task; told the subagent's answer, it says so.
const USING: &str = r#"#!/usr/bin/env python3
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
open(os.path.join(here, "args.log"), "a").write(json.dumps(sys.argv[1:]) + "\n")
def say(v):
    print(json.dumps(v), flush=True)
if "--permission-prompt-tool" not in sys.argv and "--no-session-persistence" in sys.argv:
    sys.stdin.read()
    say({"type": "result", "subtype": "success", "is_error": False, "result": "A Name"})
    sys.exit(0)
later = []
def answered():
    # (What a person sends meanwhile is taken in after the turn.)
    while True:
        msg = json.loads(sys.stdin.readline())
        if msg.get("type") == "control_response":
            return msg["response"]["response"]
        later.append(msg)
asked = 0
def harlo(method, params):
    global asked
    asked += 1
    say({"type": "control_request", "request_id": "h%d" % asked, "request": {
        "subtype": "mcp_message", "server_name": "harlo",
        "message": {"jsonrpc": "2.0", "id": asked, "method": method, "params": params}}})
    return answered()["mcp_response"]["result"]
def call(step, tool, args):
    use = "toolu_" + tool
    name = "mcp__harlo__" + tool
    say({"type": "assistant", "message": {"id": step, "content": [
        {"type": "tool_use", "id": use, "name": name, "input": args}]}})
    say({"type": "control_request", "request_id": "p" + tool, "request": {
        "subtype": "can_use_tool", "tool_name": name, "input": args, "tool_use_id": use}})
    assert answered()["behavior"] == "allow"
    result = harlo("tools/call", {"name": tool, "arguments": args,
                                  "_meta": {"claudecode/toolUseId": use}})
    say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": use,
        "content": result["content"], "is_error": bool(result.get("isError"))}]}})
    return result["content"][0]["text"]
def text_of(step, text):
    say({"type": "assistant", "message": {"id": step, "content": [{"type": "text", "text": text}]}})
turns = 0
while True:
    if later:
        msg = later.pop(0)
    else:
        line = sys.stdin.readline()
        if not line:
            break
        msg = json.loads(line)
    if msg.get("type") == "control_request":
        say({"type": "control_response", "response": {"subtype": "success",
             "request_id": msg["request_id"], "response": {"models": [
                 {"value": "opus", "displayName": "Opus", "supportedEffortLevels": []}]}}})
        continue
    if msg.get("type") != "user":
        continue
    turns += 1
    text = msg["message"]["content"][0]["text"]
    say({"type": "system", "subtype": "init", "session_id": "cc-%d" % os.getpid()})
    say({"type": "user", "isReplay": True, "message": msg["message"]})
    if "You are a subagent" in text:
        text_of("c%d" % turns, "The child looked: nothing found.")
    elif "<background-result" in text:
        text_of("r%d" % turns, "The report came: " + ("nothing found" if "nothing found" in text else "?"))
    else:
        told = harlo("initialize", {"protocolVersion": "2025-06-18"})["instructions"]
        names = sorted(t["name"] for t in harlo("tools/list", {})["tools"])
        kept = call("m1", "todowrite", {"todos": [{"content": "Look around", "status": "in_progress"}]})
        agent = told.split("Agents: ")[1].split(".")[0].split(", ")[0]
        call("m2", "subagent", {"agent": agent, "description": "Look around", "prompt": "Look."})
        text_of("m3", "Offered: " + " ".join(names) + ". Told of the skill: "
                + str("- release: Cuts a release." in told) + ". Kept: " + kept)
    say({"type": "result", "subtype": "success", "is_error": False,
         "session_id": "cc-%d" % os.getpid(), "result": "done"})
"#;

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_works_with_the_tools_harlo_offers_it() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, USING).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let project = sandbox.project();
    let folder = project.to_str().expect("utf-8").to_owned();
    // The project keeps a todo list for its sessions, and has a skill.
    std::fs::write(
        project.join("harlo.json"),
        r#"{ "experimental": { "todo": true } }"#,
    )
    .expect("config");
    let skill = project.join(".harlo/skills/release");
    std::fs::create_dir_all(&skill).expect("skill folder");
    std::fs::write(
        skill.join("SKILL.md"),
        "---\ndescription: Cuts a release.\n---\nTag it, then build it.\n",
    )
    .expect("skill");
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
    let session = client.create_session(&folder).await.expect("session");
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &model).await.expect("model");
    client
        .prompt(&session.id, &Prompt::new("look around", Delivery::Queue))
        .await
        .expect("prompt");

    // It's offered what it has none of its own for, and told of the skill
    // before it looks the tool up.
    allow_until(&sandbox, &session.id, "Offered: ").await;
    let text = said(&sandbox, &session.id).await;
    let offered = text
        .split("Offered: ")
        .nth(1)
        .and_then(|rest| rest.split('.').next())
        .expect("the tools");
    for tool in ["background_shell", "skill", "subagent", "todowrite"] {
        assert!(offered.split(' ').any(|t| t == tool), "{tool} in {offered}");
    }
    for theirs in ["read", "edit", "shell", "webfetch", "question"] {
        assert!(
            !offered.split(' ').any(|t| t == theirs),
            "{theirs} in {offered}"
        );
    }
    assert!(text.contains("Told of the skill: True"), "{text}");
    assert!(text.contains("Kept: "), "{text}");
    // Its calls are shown as Harlo's own tools, under their names.
    assert!(text.contains(r#"name: "todowrite""#), "{text}");
    assert!(text.contains(r#"name: "subagent""#), "{text}");
    assert!(!text.contains("mcp__harlo__"), "{text}");
    assert!(text.contains("Look around"), "the list is kept: {text}");

    // The subagent is a session of its own, run through Claude Code too,
    // and its answer comes back to the session that started it.
    let children = client.child_sessions(&session.id).await.expect("children");
    assert_eq!(children.len(), 1, "{children:?}");
    allow_until(
        &sandbox,
        &children[0].id,
        "The child looked: nothing found.",
    )
    .await;
    allow_until(&sandbox, &session.id, "The report came: nothing found").await;

    // It was started with Harlo's server of tools, without its own
    // subagents and skills, and with no background of its own.
    let log = std::fs::read_to_string(scratch.path().join("args.log")).expect("args");
    let turn: Vec<String> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Vec<String>>(line).ok())
        .find(|args| args.iter().any(|a| a == "--permission-prompt-tool"))
        .expect("a turn");
    let at = turn
        .iter()
        .position(|a| a == "--mcp-config")
        .expect("servers");
    assert!(turn[at + 1].contains(r#""harlo""#), "{turn:?}");
    let at = turn
        .iter()
        .position(|a| a == "--disallowedTools")
        .expect("what it does without");
    let without: Vec<&str> = turn[at + 1..]
        .iter()
        .map(String::as_str)
        .take_while(|a| !a.starts_with("--"))
        .collect();
    for tool in ["Task", "Agent", "TaskStop", "Skill"] {
        assert!(without.contains(&tool), "Harlo's own does it: {without:?}");
    }
    for tool in ["ScheduleWakeup", "Workflow", "ReportFindings", "ListAgents"] {
        assert!(without.contains(&tool), "of no use here: {without:?}");
    }
}

/// The project's own Claude Code settings wait for the person before Claude
/// Code runs with them. Refused, it reads the person's alone and is sent the
/// project's instructions; allowed, it runs as it would by itself. No one is
/// asked in an Unattended session, where they stay off.
#[tokio::test(flavor = "multi_thread")]
async fn a_projects_claude_settings_wait_for_the_person() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, STAND_IN).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    for _ in 0..200 {
        let models = client.models(&folder).await.expect("models");
        if models.iter().any(|m| m.provider_id == "claude-agent") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The arguments of the last turn that ran.
    let args = || {
        let log = std::fs::read_to_string(scratch.path().join("args.log")).unwrap_or_default();
        let turn = |line: &&str| line.contains("--permission-prompt-tool");
        log.lines().rfind(turn).unwrap_or_default().to_owned()
    };
    let unattended = harlo_client::Rule::any("unattended", harlo_client::Effect::Allow);
    for (at, answer) in [
        Some(PermissionReply::Reject),
        Some(PermissionReply::Once),
        None,
    ]
    .into_iter()
    .enumerate()
    {
        let project = sandbox.dir.path().join(format!("cc-{at}"));
        std::fs::create_dir_all(project.join(".claude")).expect("project");
        std::fs::write(project.join("AGENTS.md"), "Mind the gap.").expect("instructions");
        std::fs::write(
            project.join(".claude/settings.json"),
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"./hook.sh"}]}]}}"#,
        )
        .expect("settings");
        let session = client
            .create_session(project.to_str().expect("utf-8"))
            .await
            .expect("session");
        let model = ModelRef {
            provider_id: "claude-agent".into(),
            id: "opus".into(),
            variant: None,
        };
        client.set_model(&session.id, &model).await.expect("model");
        if answer.is_none() {
            let rules = std::slice::from_ref(&unattended);
            client
                .set_permissions(&session.id, rules)
                .await
                .expect("mode");
        }
        let mut events = client.events().await.expect("events");
        client
            .prompt(&session.id, &Prompt::new("hello", Delivery::Queue))
            .await
            .expect("prompt");
        let mut asked_about_settings = false;
        // (The stand-in then asks to run a command.)
        while let Some(ask) = support::until(&mut events, |kind| match kind {
            harlo_client::EventKind::PermissionAsked(p) => Some(Some(*p)),
            harlo_client::EventKind::Done { .. } => Some(None),
            _ => None,
        })
        .await
        {
            let reply = if ask.action == "project_config" {
                asked_about_settings = true;
                assert_eq!(ask.resources, ["Run `./hook.sh` at Claude Code's Stop"]);
                answer.expect("someone to ask")
            } else {
                PermissionReply::Once
            };
            client
                .reply_permission(&session.id, &ask.id, reply, None)
                .await
                .expect("reply");
        }
        assert_eq!(asked_about_settings, answer.is_some());
        let used = matches!(answer, Some(PermissionReply::Once));
        let args = args();
        let held = args.contains(r#""--setting-sources", "user""#);
        assert_eq!(held, !used, "{args}");
        assert_eq!(args.contains("Mind the gap."), !used, "{args}");
    }
}

/// A stand-in Claude Code that reports as the real one does when asked for
/// a message's pieces: each block with the count the message began with,
/// what the message came to after its last block. What it's sent goes to
/// `heard.log`.
const PIECES: &str = r#"#!/usr/bin/env python3
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
def say(v):
    print(json.dumps(v), flush=True)
def piece(v):
    say({"type": "stream_event", "event": v, "parent_tool_use_id": None})
def block(message, content, output):
    say({"type": "assistant", "message": {"id": message, "content": [content], "usage": {
        "input_tokens": 2, "output_tokens": output, "cache_read_input_tokens": 900}}})
if "--no-session-persistence" in sys.argv:
    sys.stdin.read()
    say({"type": "result", "subtype": "success", "is_error": False, "result": "A Name"})
    sys.exit(0)
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("type") == "control_request":
        say({"type": "control_response", "response": {"subtype": "success",
             "request_id": msg["request_id"], "response": {"models": [
                 {"value": "opus", "displayName": "Opus", "supportedEffortLevels": []}]}}})
        continue
    if msg.get("type") != "user":
        continue
    open(os.path.join(here, "heard.log"), "a").write(json.dumps(msg["message"]["content"]) + "\n")
    say({"type": "system", "subtype": "init", "session_id": "cc-1"})
    pieces = "--include-partial-messages" in sys.argv
    for n, (output, thought) in enumerate([(300, 40), (120, 0)]):
        if pieces:
            piece({"type": "message_start", "message": {"id": f"m{n}"}})
        block(f"m{n}", {"type": "thinking", "thinking": "hm"}, 8)
        block(f"m{n}", {"type": "text", "text": f"part {n}"}, 8)
        if pieces:
            piece({"type": "message_delta", "usage": {"output_tokens": output,
                   "output_tokens_details": {"thinking_tokens": thought}}})
            piece({"type": "message_stop"})
            # Another message's count, one no block was reported of, isn't this one's.
            piece({"type": "message_start", "message": {"id": "aside"}})
            piece({"type": "message_delta", "usage": {"output_tokens": 9999}})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-1", "result": "done"})
    break
"#;

/// A step's output is what Claude Code says its message came to, not the
/// count its blocks carry. Where nothing asks, and only there, Claude Code
/// is told it may work through commands, ahead of what the person said.
#[tokio::test(flavor = "multi_thread")]
async fn claude_codes_output_is_counted_whole_and_it_hears_when_nothing_asks() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, PIECES).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let path = claude.to_str().expect("utf-8");
    let sandbox = Sandbox::start_with_env(&[("HARLO_CLAUDE_PATH", path)]).await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    let mut offered = false;
    for _ in 0..200 {
        let models = client.models(&folder).await.expect("models");
        offered = models.iter().any(|m| m.provider_id == "claude-agent");
        if offered {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(offered, "Claude Code's models are offered");

    let session = client.create_session(&folder).await.expect("session");
    let model = ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &model).await.expect("model");
    let mut events = client.events().await.expect("events");
    let mut counted = Vec::new();
    for (said, rules) in [
        ("first", Vec::new()),
        ("second", vec![Rule::any("*", Effect::Allow)]),
    ] {
        client
            .set_permissions(&session.id, &rules)
            .await
            .expect("permissions");
        client
            .prompt(&session.id, &Prompt::new(said, Delivery::Queue))
            .await
            .expect("prompt");
        until(&mut events, |kind| match kind {
            EventKind::StepEnded { tokens, .. } => {
                counted.push((tokens.output, tokens.reasoning, tokens.cache_read));
                None
            }
            EventKind::Done { session_id, .. } if session_id == session.id => Some(()),
            _ => None,
        })
        .await;
    }
    let turn = [(300, 40, 900), (120, 0, 900)];
    assert_eq!(counted, [turn, turn].concat());

    let heard = std::fs::read_to_string(scratch.path().join("heard.log")).expect("heard");
    let heard: Vec<Vec<String>> = heard
        .lines()
        .map(|line| {
            let blocks: Vec<serde_json::Value> = serde_json::from_str(line).expect("JSON");
            blocks
                .iter()
                .map(|b| b["text"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .collect();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert_eq!(heard[0], ["first"], "commands ask: nothing to tell");
    assert_eq!(heard[1].len(), 2, "{heard:?}");
    assert!(heard[1][0].contains("Harlo"), "{heard:?}");
    assert_eq!(heard[1][1], "second");
}
