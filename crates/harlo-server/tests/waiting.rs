//! Messages that wait for a run: where they go in the transcript once
//! they're delivered, and that they're there after a restart.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::Duration;

use harlo_client::{Client, Delivery, Message, Prompt};
use support::Sandbox;

/// A turn of two steps that takes about a second and a half.
const SLOW: &str = r#"pace 300 | tool write {"path":"a.txt","content":"made\n"} ;; pace 300 | say one two three four five six seven eight nine ten eleven twelve"#;

async fn session(client: &Client, sandbox: &Sandbox) -> String {
    client
        .create_session(sandbox.project().to_str().expect("UTF-8 path"))
        .await
        .expect("session")
        .id
}

/// Waits until `ready` holds for `session`'s messages; returns them.
async fn wait(client: &Client, session: &str, ready: impl Fn(&[Message]) -> bool) -> Vec<Message> {
    for _ in 0..400 {
        let messages = client.messages(session).await.expect("messages");
        if ready(&messages) {
            return messages;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!(
        "it never came to that: {:#?}",
        client.messages(session).await
    );
}

/// The transcript in short: prompts by their text, answers and turn ends.
fn outline(messages: &[Message]) -> Vec<&str> {
    messages
        .iter()
        .filter_map(|m| match m {
            Message::User { text, .. } => Some(text.as_str()),
            Message::Assistant { .. } => Some("answer"),
            Message::Idle { .. } => Some("end"),
            _ => None,
        })
        .collect()
}

fn ends(messages: &[Message]) -> usize {
    outline(messages).iter().filter(|o| **o == "end").count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_prompt_follows_the_turn_it_waited_for() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let id = session(&client, &sandbox).await;
    client
        .prompt(&id, &Prompt::new(SLOW, Delivery::Queue))
        .await
        .expect("prompt");
    wait(&client, &id, |m| !m.is_empty()).await;
    let next = Prompt::new("say Next.", Delivery::Queue);
    client.prompt(&id, &next).await.expect("queued");
    let messages = wait(&client, &id, |m| ends(m) == 2).await;
    assert_eq!(
        outline(&messages),
        [
            SLOW,
            "answer",
            "answer",
            "end",
            "say Next.",
            "answer",
            "end"
        ]
    );

    // Sent again under the ID it was sent with, it isn't a new prompt.
    client.prompt(&id, &next).await.expect("sent again");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let again = client.messages(&id).await.expect("messages");
    assert_eq!(outline(&again), outline(&messages));

    // Undoing it leaves the turn before it alone.
    let queued = messages
        .iter()
        .filter_map(|m| match m {
            Message::User { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .next_back()
        .expect("the queued prompt");
    client
        .stage_revert(&id, queued, true)
        .await
        .expect("undo staged");
    client.commit_revert(&id).await.expect("undone");
    assert!(sandbox.project().join("a.txt").exists());
    let left = client.messages(&id).await.expect("messages");
    assert_eq!(outline(&left), [SLOW, "answer", "answer", "end"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_from_a_clock_that_is_ahead_comes_before_its_answer() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let id = session(&client, &sandbox).await;
    let mut early = Prompt::new("say First.", Delivery::Queue);
    // The ID of a client whose clock is far ahead.
    early.id = "msg_ffff00000001AAAAAAAAAAAAAA".to_owned();
    client.prompt(&id, &early).await.expect("prompt");
    wait(&client, &id, |m| ends(m) == 1).await;
    client
        .prompt(&id, &Prompt::new("say Second.", Delivery::Queue))
        .await
        .expect("prompt");
    let messages = wait(&client, &id, |m| ends(m) == 2).await;
    assert_eq!(
        outline(&messages),
        [
            "say First.",
            "answer",
            "end",
            "say Second.",
            "answer",
            "end"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_waits_is_there_after_a_restart() {
    let mut sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let id = session(&client, &sandbox).await;
    client
        .prompt(&id, &Prompt::new(SLOW, Delivery::Queue))
        .await
        .expect("prompt");
    wait(&client, &id, |m| !m.is_empty()).await;
    for text in ["say Kept.", "say Withdrawn.", "say Also kept."] {
        client
            .prompt(&id, &Prompt::new(text, Delivery::Queue))
            .await
            .expect("queued");
    }
    let withdrawn = client.inbox(&id).await.expect("inbox")[1].id.clone();
    client
        .cancel_inbox(&id, &withdrawn)
        .await
        .expect("withdrawn");
    sandbox.restart().await;

    let client = sandbox.client();
    let waiting = client.inbox(&id).await.expect("inbox");
    let texts: Vec<_> = waiting.iter().filter_map(|i| i.text.as_deref()).collect();
    assert_eq!(texts, ["say Kept.", "say Also kept."]);

    // They go with the next prompt, in the order they were sent.
    client
        .prompt(&id, &Prompt::new("say Go on.", Delivery::Queue))
        .await
        .expect("prompt");
    let messages = wait(&client, &id, |m| {
        outline(m).ends_with(&["say Go on.", "answer", "end"])
    })
    .await;
    let prompts: Vec<_> = outline(&messages)
        .into_iter()
        .filter(|o| !matches!(*o, "answer" | "end"))
        .collect();
    assert_eq!(prompts, [SLOW, "say Kept.", "say Also kept.", "say Go on."]);
    assert_eq!(client.inbox(&id).await.expect("inbox"), []);

    sandbox.restart().await;
    let client = sandbox.client();
    assert_eq!(client.inbox(&id).await.expect("inbox"), []);
}
