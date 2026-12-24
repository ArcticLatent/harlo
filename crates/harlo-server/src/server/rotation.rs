//! Exercise a single turn across sign-in rotations against a loopback Responses server.

// Rust guideline compliant 2026-10-09

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use harlo_engine::{Access as _, Config, ModelRef, catalog::Catalog, now};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Server, lock};
use crate::oauth::{CHATGPT, SignIn};
use crate::{PhoneHost, Store};

fn account(token: &str) -> Value {
    json!({"methodID": CHATGPT, "type":"oauth", "access":token, "expires":now()+3_600_000})
}

fn scratch_server(root: &std::path::Path) -> Arc<Server> {
    // This unit-test executable has no server subcommand for launching
    // the shell helper. The loopback fixture runs only the fixed marker.
    let mut config = Config::load(root).expect("no configuration");
    config.sandbox.enabled = false;
    Arc::new(Server::new(
        Store::in_memory().expect("scratch store"),
        config,
        root,
        None,
        PhoneHost::new(None, root.join("phone.json")),
        root.join("snapshot"),
        Vec::new(),
    ))
}

#[tokio::test]
async fn an_old_refresh_cannot_restore_a_sign_out_or_replace_a_new_account() {
    let dir = tempfile::tempdir().expect("directory");
    let server = scratch_server(dir.path());
    let id = server
        .store
        .put_credential("openai", "first", &account("initial"))
        .expect("sign in");
    let old = SignIn {
        server: Arc::clone(&server),
        id: id.clone(),
    };
    assert!(server.store.delete_credential(&id).expect("sign out"));
    assert!(
        !server
            .store
            .rotate_credential(&id, &account("late"))
            .expect("late refresh")
    );
    assert_eq!(old.token().await, None);
    let next = server
        .store
        .put_credential("openai", "second", &account("new"))
        .expect("sign in again");
    assert!(
        !server
            .store
            .rotate_credential(&id, &account("late"))
            .expect("late refresh")
    );
    assert_eq!(old.token().await, None);
    assert_eq!(
        server.store.sign_in(&next).expect("new sign-in")["access"],
        "new"
    );
}

fn events(parts: &[Value]) -> axum::response::Response {
    use std::fmt::Write as _;
    let mut data = String::new();
    for part in parts {
        writeln!(data, "data: {part}\n").expect("write to string");
    }
    ([("content-type", "text/event-stream")], data).into_response()
}

/// What happens at the request carrying the tool's result.
#[derive(Clone, Copy)]
enum Rejection {
    Rotate,
    Once,
    Persistent,
    Invalid,
    Unauthorized,
    Partial,
}

fn reject(case: Rejection, server: &Server, id: &str) -> axum::response::Response {
    let (status, reason) = match case {
        Rejection::Rotate => {
            assert!(
                server
                    .store
                    .rotate_credential(id, &account("third"))
                    .expect("rotate")
            );
            (StatusCode::UNAUTHORIZED, "Token expired")
        }
        Rejection::Unauthorized => (StatusCode::UNAUTHORIZED, "Token expired"),
        Rejection::Once | Rejection::Persistent => (StatusCode::BAD_REQUEST, "Bad Request"),
        Rejection::Invalid => (
            StatusCode::BAD_REQUEST,
            r#"{"error":{"message":"Bad Request","param":"input"}}"#,
        ),
        Rejection::Partial => {
            return events(&[
                json!({"type":"response.output_text.delta","delta":"Already started"}),
                json!({"type":"response.failed","response":{"error":{"code":"server_error","message":"interrupted"}}}),
            ]);
        }
    };
    (
        status,
        [
            ("retry-after", "0"),
            ("x-request-id", "req_0123456789abcdef0123456789abcdef"),
        ],
        reason,
    )
        .into_response()
}

fn tool_call() -> axum::response::Response {
    let call = json!({"type":"function_call","call_id":"call_1","name":"shell"});
    events(&[
        json!({"type":"response.output_item.added","item":call}),
        json!({"type":"response.function_call_arguments.delta","delta":r#"{"command":"echo once >> marker; echo tool-output"}"#}),
        json!({"type":"response.output_item.done","item":call}),
        json!({"type":"response.completed","response":{"output":[call]}}),
    ])
}

type Requests = Arc<Mutex<Vec<(axum::http::HeaderValue, Value)>>>;

async fn start_model(
    case: Rejection,
    server: &Arc<Server>,
    id: String,
    seen: Requests,
) -> tokio::task::JoinHandle<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let catalog =
        json!({"openai":{"api":base,"npm":"@ai-sdk/openai","models":{"test":{"name":"Test"}}}});
    *lock(&server.catalog) =
        Arc::new(Catalog::parse(&catalog.to_string()).expect("private catalog"));

    let owner = Arc::clone(server);
    let model = axum::routing::post(
        move |headers: HeaderMap, axum::Json(body): axum::Json<Value>| {
            let mut sent = lock(&seen);
            sent.push((headers["authorization"].clone(), body));
            let response = match sent.len() {
                1 => {
                    assert!(
                        owner
                            .store
                            .rotate_credential(&id, &account("second"))
                            .expect("rotate")
                    );
                    tool_call()
                }
                2 => reject(case, &owner, &id),
                _ if matches!(case, Rejection::Persistent) => reject(case, &owner, &id),
                _ => events(&[
                    json!({"type":"response.output_text.delta","delta":"Recovered"}),
                    json!({"type":"response.completed","response":{"output":[]}}),
                ]),
            };
            std::future::ready(response)
        },
    );
    let app = axum::Router::new().route("/responses", model);
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("loopback server");
    })
}

async fn check_turn(case: Rejection) {
    let dir = tempfile::tempdir().expect("directory");
    let server = scratch_server(dir.path());
    let id = server
        .store
        .put_credential("openai", "original", &account("first"))
        .expect("sign in");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let task = start_model(case, &server, id, Arc::clone(&requests)).await;
    let mut session = server
        .create_session(dir.path().to_str().expect("path"))
        .await
        .expect("session");
    session.permissions.push(harlo_engine::Rule::any(
        "shell",
        harlo_engine::Effect::Allow,
    ));
    session.model = Some(ModelRef {
        provider: "openai".into(),
        model: "test".into(),
        variant: None,
    });
    server
        .store
        .put_message(
            &session.id,
            &harlo_engine::generate::user("Run the command"),
        )
        .expect("prompt");
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        server.run_once(&session, &[], &CancellationToken::new()),
    )
    .await
    .expect("turn finished");
    task.abort();
    let sent = lock(&requests);
    assert!(
        sent[1].1["input"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| {
                item["type"] == "function_call_output"
                    && item["output"]
                        .as_str()
                        .is_some_and(|out| out.contains("tool-output"))
            })
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("marker")).expect("shell marker"),
        "once\n"
    );
    assert_eq!(sent[0].0, "Bearer first");
    assert_eq!(sent[1].0, "Bearer second");
    if matches!(
        case,
        Rejection::Rotate | Rejection::Once | Rejection::Partial
    ) {
        assert_eq!(result, ("succeeded", None));
    } else {
        assert_eq!(result.0, "failed");
        assert!(
            result
                .1
                .expect("reason")
                .contains("req_0123456789abcdef0123456789abcdef")
        );
    }
    check_requests(case, &server, &session.id, &sent);
}

/// Checks how often the model was asked, and with what, once the turn of
/// `session` is over.
fn check_requests(
    case: Rejection,
    server: &Server,
    session: &str,
    sent: &[(axum::http::HeaderValue, Value)],
) {
    let retries: Vec<_> = server
        .store
        .events_after(0)
        .expect("events")
        .into_iter()
        .filter(|event| event.body["type"] == "session.retry.scheduled")
        .collect();
    match case {
        Rejection::Invalid | Rejection::Unauthorized => {
            assert_eq!(sent.len(), 2);
            assert_eq!(retries.len(), 0);
        }
        Rejection::Partial => {
            assert_eq!(sent.len(), 3);
            assert_eq!(retries.len(), 1);
            assert_eq!(sent[1].1, sent[2].1, "the same request");
            // Nothing of the reply that failed is left beside the whole one.
            let last = server.store.last_message(session).expect("messages");
            let said = serde_json::to_string(&last).expect("json");
            assert!(said.contains("Recovered"), "{said}");
            assert!(!said.contains("Already started"), "{said}");
        }
        Rejection::Rotate | Rejection::Once | Rejection::Persistent => {
            assert_eq!(sent.len(), 3);
            assert_eq!(retries.len(), 1);
            let reason = retries[0].body["data"]["error"]["message"]
                .as_str()
                .expect("reason");
            assert!(reason.contains("req_0123456789abcdef0123456789abcdef"));
            assert!(!reason.contains("Bearer") && !reason.contains("tool-output"));
            assert_eq!(
                sent[2].0,
                if matches!(case, Rejection::Rotate) {
                    "Bearer third"
                } else {
                    "Bearer second"
                }
            );
            assert_eq!(sent[1].1, sent[2].1);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_turn_follows_rotation_between_steps_and_during_a_request() {
    check_turn(Rejection::Rotate).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_opaque_bad_request_after_a_tool_gets_one_retry_not_a_second_command() {
    check_turn(Rejection::Once).await;
    check_turn(Rejection::Persistent).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn validation_errors_and_an_unchanged_unauthorized_are_not_retried() {
    check_turn(Rejection::Invalid).await;
    check_turn(Rejection::Unauthorized).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_fails_midway_is_asked_for_again_without_its_command() {
    check_turn(Rejection::Partial).await;
}
