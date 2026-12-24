//! Recovering from a server that dies mid-answer: what the model had
//! streamed is kept, the step is marked as stopped, the run is over, and
//! the session answers its next prompt. The same for a reply whose
//! stream breaks off, one its reader stops, and one the server's own
//! stop breaks: what had streamed stays.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::Duration;

use harlo_client::EventKind;
use serde_json::Value;
use support::{Sandbox, until};

/// `GET path` on the sandbox's server, as JSON.
async fn get(sandbox: &Sandbox, path: &str) -> Value {
    reqwest::Client::new()
        .get(format!("{}{path}", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password))
        .send()
        .await
        .expect("request")
        .json::<Value>()
        .await
        .expect("json")
}

/// `POST path` with `body` on the sandbox's server.
async fn post(sandbox: &Sandbox, path: &str, body: &Value) {
    let response = reqwest::Client::new()
        .post(format!("{}{path}", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password))
        .json(body)
        .send()
        .await
        .expect("request");
    assert!(response.status().is_success(), "{}", response.status());
}

async fn messages(sandbox: &Sandbox, session: &str) -> Vec<Value> {
    get(sandbox, &format!("/api/session/{session}/message")).await["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The text of an assistant message.
fn text(message: &Value) -> String {
    message["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["text"].as_str())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_cut_short_by_a_crash_keeps_its_text_and_ends() {
    let mut sandbox = Sandbox::start().await;
    let project = sandbox.project();
    let created = sandbox
        .client()
        .create_session(project.to_str().expect("utf-8"))
        .await
        .expect("session");
    let id = created.id;

    // A slow answer streams for a while, then the server is killed.
    post(
        &sandbox,
        &format!("/api/session/{id}/prompt"),
        &serde_json::json!({ "text": "pace 40 | long 6" }),
    )
    .await;
    let mut streamed = String::new();
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if let Some(step) = messages(&sandbox, &id).await.get(1) {
            streamed = text(step);
            if streamed.contains("Section 1") {
                break;
            }
        }
    }
    assert!(
        streamed.contains("Section 0"),
        "saved while streaming: {streamed:?}"
    );
    sandbox.restart().await;

    // What had been saved stays, and the step is over, as stopped.
    let after = messages(&sandbox, &id).await;
    assert_eq!(after.len(), 2, "{after:?}");
    let step = &after[1];
    assert!(text(step).starts_with(&streamed), "{step}");
    assert_eq!(step["error"]["type"], "aborted", "{step}");
    assert!(step["time"]["completed"].is_i64(), "{step}");
    let active = get(&sandbox, "/api/session/active").await;
    assert!(
        active["data"]
            .as_object()
            .is_none_or(serde_json::Map::is_empty),
        "{active}"
    );
    let session = get(&sandbox, &format!("/api/session/{id}")).await;
    let time = &session["data"]["time"];
    assert!(time["idle"].as_i64() >= time["busy"].as_i64(), "{session}");

    // The session answers its next prompt.
    post(
        &sandbox,
        &format!("/api/session/{id}/prompt"),
        &serde_json::json!({ "text": "say Back again." }),
    )
    .await;
    let mut answered = false;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if messages(&sandbox, &id)
            .await
            .iter()
            .any(|m| text(m) == "Back again.")
        {
            answered = true;
            break;
        }
    }
    assert!(answered, "{:?}", messages(&sandbox, &id).await);
}

/// A new session in the sandbox's project.
async fn session(sandbox: &Sandbox) -> String {
    let project = sandbox.project();
    sandbox
        .client()
        .create_session(project.to_str().expect("utf-8"))
        .await
        .expect("session")
        .id
}

/// Sends `script` to session `id` for the scripted model.
async fn prompt(sandbox: &Sandbox, id: &str, script: &str) {
    post(
        sandbox,
        &format!("/api/session/{id}/prompt"),
        &serde_json::json!({ "text": script }),
    )
    .await;
}

/// Session `id`'s reply to its first prompt once `ready` says so.
async fn reply(sandbox: &Sandbox, id: &str, ready: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        if let Some(step) = messages(sandbox, id).await.get(1)
            && ready(step)
        {
            return step.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no such reply: {:?}", messages(sandbox, id).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_breaks_off_keeps_what_it_had_streamed() {
    const SAID: &str = "Kept so far, every word of it, though the line dropped.";
    let sandbox = Sandbox::start().await;
    let id = session(&sandbox).await;
    // It is asked for again, and that is refused: no other reply came.
    let script = format!("pace 20 | say {SAID} | cut 1 400 No more of this");
    prompt(&sandbox, &id, &script).await;

    // The step failed, and says why, under the text its reader saw.
    let step = reply(&sandbox, &id, |step| step["error"].is_object()).await;
    assert_eq!(step["error"]["type"], "provider", "{step}");
    let why = step["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("No more of this"), "{step}");
    assert_eq!(text(&step), SAID, "{step}");

    // The session goes on from there.
    prompt(&sandbox, &id, "say Back again.").await;
    let mut answered = false;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let all = messages(&sandbox, &id).await;
        if all.iter().any(|m| text(m) == "Back again.") {
            answered = true;
            break;
        }
    }
    assert!(answered, "{:?}", messages(&sandbox, &id).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_its_reader_stops_keeps_what_it_had_streamed() {
    let sandbox = Sandbox::start().await;
    let id = session(&sandbox).await;
    let mut events = sandbox.client().events().await.expect("events");
    prompt(&sandbox, &id, "pace 40 | long 6").await;
    // Stopped once a good part of it is out.
    let mut streamed = String::new();
    while !streamed.contains("Section 1") {
        streamed.push_str(
            &until(&mut events, |kind| match kind {
                EventKind::TextDelta { delta, .. } => Some(delta),
                _ => None,
            })
            .await,
        );
    }
    post(
        &sandbox,
        &format!("/api/session/{id}/interrupt"),
        &Value::Null,
    )
    .await;

    let step = reply(&sandbox, &id, |step| step["error"].is_object()).await;
    assert_eq!(step["error"]["type"], "aborted", "{step}");
    assert!(text(&step).starts_with(&streamed), "{step}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_the_servers_own_stop_breaks_is_ended_as_stopped() {
    // About a second of streaming, then the line drops: inside the moment
    // a server that was asked to stop gives its requests.
    let said = "Told to stop while saying this. ".repeat(15);
    let said = said.trim();
    let mut sandbox = Sandbox::start().await;
    let id = session(&sandbox).await;
    // (Following its events also keeps the server from leaving at once.)
    let mut events = sandbox.client().events().await.expect("events");
    prompt(&sandbox, &id, &format!("pace 50 | say {said} | cut")).await;
    until(&mut events, |kind| match kind {
        EventKind::TextDelta { .. } => Some(()),
        _ => None,
    })
    .await;
    sandbox.restart_asked().await;

    // Not a failure of the run's: the step was stopped by the server, and
    // all that streamed before the end is there.
    let after = messages(&sandbox, &id).await;
    assert_eq!(after.len(), 2, "{after:?}");
    let step = &after[1];
    assert_eq!(step["error"]["type"], "aborted", "{step}");
    assert_eq!(
        step["error"]["message"], "The server stopped before this step ended.",
        "{step}"
    );
    assert_eq!(text(step), said, "{step}");
    let outcome = get(&sandbox, &format!("/api/session/{id}")).await;
    assert_eq!(outcome["data"]["outcome"], "interrupted", "{outcome}");
}
