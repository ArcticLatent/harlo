//! A model request that fails in a way that may pass is asked again, and
//! the step goes on; one that can't pass fails at once.

// Rust guideline compliant 2026-10-09

mod support;

use harlo_client::{Delivery, EventKind, Prompt};
use support::{Sandbox, until};

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_model_is_asked_again() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let mut events = client.events().await.expect("events");
    client
        .prompt(
            &session.id,
            &Prompt::new("flaky 1 503 busy | say recovered.", Delivery::Steer),
        )
        .await
        .expect("prompt");
    let (attempt, error) = until(&mut events, |kind| match kind {
        EventKind::RetryScheduled { attempt, error, .. } => Some((attempt, error)),
        _ => None,
    })
    .await;
    assert_eq!(attempt, 2);
    assert!(error.contains("busy"), "{error}");
    let outcome = until(&mut events, |kind| match kind {
        EventKind::Done { outcome, .. } => Some(outcome),
        _ => None,
    })
    .await;
    assert_eq!(outcome, "succeeded");
    let requests = support::turn_requests(sandbox.dir.path());
    assert_eq!(requests.len(), 2, "the first try and the retry");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_request_fails_without_a_retry() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let mut events = client.events().await.expect("events");
    client
        .prompt(
            &session.id,
            &Prompt::new("fail 400 bad request", Delivery::Steer),
        )
        .await
        .expect("prompt");
    let retried = until(&mut events, |kind| match kind {
        EventKind::RetryScheduled { .. } => Some(true),
        EventKind::Done { .. } => Some(false),
        _ => None,
    })
    .await;
    assert!(!retried, "a bad request isn't asked again");
    assert_eq!(support::turn_requests(sandbox.dir.path()).len(), 1);
}

/// A server that answers 200 and then says in its stream that it is
/// overloaded is busy all the same: the model is asked again.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_reports_being_overloaded_in_its_stream_is_asked_again() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let mut events = client.events().await.expect("events");
    let script = "flaky 1 stream overloaded_error Our servers are busy | say recovered.";
    client
        .prompt(&session.id, &Prompt::new(script, Delivery::Steer))
        .await
        .expect("prompt");
    let (attempt, error) = until(&mut events, |kind| match kind {
        EventKind::RetryScheduled { attempt, error, .. } => Some((attempt, error)),
        _ => None,
    })
    .await;
    assert_eq!(attempt, 2);
    assert!(error.contains("Our servers are busy"), "{error}");
    let outcome = until(&mut events, |kind| match kind {
        EventKind::Done { outcome, .. } => Some(outcome),
        _ => None,
    })
    .await;
    assert_eq!(outcome, "succeeded");
    let requests = support::turn_requests(sandbox.dir.path());
    assert_eq!(requests.len(), 2, "the first try and the retry");
}

/// An error in the stream that asking again won't change fails at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_refused_in_its_stream_fails_without_a_retry() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let mut events = client.events().await.expect("events");
    let script = "fail stream invalid_request_error That model takes no pictures";
    client
        .prompt(&session.id, &Prompt::new(script, Delivery::Steer))
        .await
        .expect("prompt");
    let outcome = until(&mut events, |kind| match kind {
        EventKind::Done { outcome, .. } => Some(outcome),
        _ => None,
    })
    .await;
    assert_eq!(outcome, "failed");
    let requests = support::turn_requests(sandbox.dir.path());
    assert_eq!(requests.len(), 1, "asked once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_timeout_keeps_its_diagnostics_and_replies_on_the_same_step() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let mut events = client.events().await.expect("events");
    let script = "flaky 1 504 error code: 504 | say recovered.";
    client
        .prompt(&session.id, &Prompt::new(script, Delivery::Steer))
        .await
        .expect("prompt");
    let step = until(&mut events, |kind| match kind {
        EventKind::RetryScheduled {
            message_id,
            status,
            attempt,
            max_attempts,
            error,
            ..
        } => {
            assert_eq!(status, Some(504));
            assert_eq!((attempt, max_attempts), (2, 8));
            assert!(error.contains("error code: 504"), "{error}");
            Some(message_id)
        }
        _ => None,
    })
    .await;
    let replied = until(&mut events, |kind| match kind {
        EventKind::FirstToken { message_id, .. } => Some(message_id),
        _ => None,
    })
    .await;
    assert_eq!(replied, step);
    let outcome = until(&mut events, |kind| match kind {
        EventKind::Done { outcome, .. } => Some(outcome),
        _ => None,
    })
    .await;
    assert_eq!(outcome, "succeeded");
    assert_eq!(support::turn_requests(sandbox.dir.path()).len(), 2);
}

/// A connection that drops in the middle of an answer costs the reader
/// nothing: the answer is asked for again, and stored once.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_breaks_off_is_asked_for_again_and_stored_once() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let mut events = client.events().await.expect("events");
    let script = "think Looking. | say The whole answer. | cut 1 | say And its end.";
    client
        .prompt(&session.id, &Prompt::new(script, Delivery::Steer))
        .await
        .expect("prompt");
    // Both replies begin on the same step.
    let mut began = Vec::new();
    let outcome = loop {
        let next = until(&mut events, |kind| match kind {
            EventKind::FirstToken { message_id, .. } => Some(Ok(message_id)),
            EventKind::Done { outcome, .. } => Some(Err(outcome)),
            _ => None,
        })
        .await;
        match next {
            Ok(message) => began.push(message),
            Err(outcome) => break outcome,
        }
    };
    assert_eq!(outcome, "succeeded");
    assert_eq!(began.len(), 2, "{began:?}");
    assert_eq!(began[0], began[1]);
    let stored = client.messages(&session.id).await.expect("messages");
    let parts: Vec<_> = stored
        .iter()
        .filter_map(|message| match message {
            harlo_client::Message::Assistant { parts, .. } => Some(parts.as_slice()),
            _ => None,
        })
        .collect();
    let [[_thought, harlo_client::Part::Text(text)]] = parts.as_slice() else {
        panic!("one step with a thought and an answer: {parts:?}")
    };
    assert_eq!(text, "The whole answer.And its end.");
}
