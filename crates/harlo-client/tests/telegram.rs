//! The Telegram client talks only to Harlo, with no real tokens or bots.

// Rust guideline compliant 2026-10-09

use core::time::Duration;

use harlo_client::{Client, Endpoint, TelegramChat};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const TOKEN: &str = "synthetic-test-secret";

async fn serve(expected: &'static str, reply: String) -> (Client, JoinHandle<Vec<u8>>) {
    serve_at(expected, "/harlo/telegram", reply).await
}

async fn serve_at(
    expected: &'static str,
    path: &'static str,
    reply: String,
) -> (Client, JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("its address");
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("a request");
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.expect("request line");
        assert_eq!(line.trim_end(), format!("{expected} {path} HTTP/1.1"));
        let mut length = 0;
        let mut authorized = false;
        let mut json = false;
        loop {
            line.clear();
            stream.read_line(&mut line).await.expect("a header");
            assert!(!line.is_empty(), "request ended before the blank line");
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').expect("a header with a value");
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().expect("a body length");
            }
            if name.eq_ignore_ascii_case("content-type") {
                json = value.trim() == "application/json";
            }
            if name.eq_ignore_ascii_case("authorization") {
                authorized = value.trim() == "Basic aGFybG86dGVzdA==";
            }
        }
        assert!(authorized, "request uses the server's credentials");
        if expected == "POST" {
            assert!(json, "invite POST uses application/json");
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.expect("request body");
        stream
            .get_mut()
            .write_all(reply.as_bytes())
            .await
            .expect("reply");
        body
    });
    (
        Client::new(Endpoint::new(
            format!("http://{address}"),
            Some("test".into()),
        )),
        task,
    )
}

fn response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn reads_connects_and_disconnects_through_the_server() {
    let (client, get) = serve("GET", response("200 OK", r#"{"connected":false}"#)).await;
    let status = client
        .telegram_status()
        .await
        .expect("status")
        .expect("supported");
    assert!(!status.connected());
    assert_eq!(status.username(), None);
    assert_eq!(get.await.expect("GET request"), Vec::<u8>::new());

    let (client, put) = serve(
        "PUT",
        response(
            "200 OK",
            r#"{"connected":true,"username":"example_bot","token":"not part of status"}"#,
        ),
    )
    .await;
    let status = client.connect_telegram(TOKEN).await.expect("connected");
    assert!(status.connected());
    assert_eq!(status.username(), Some("example_bot"));
    assert!(!format!("{status:?}").contains("not part of status"));
    let body: Value = serde_json::from_slice(&put.await.expect("PUT request")).expect("JSON body");
    assert_eq!(body, json!({"token": TOKEN}));

    let (client, delete) = serve("DELETE", response("200 OK", r#"{"connected":false}"#)).await;
    assert!(
        !client
            .disconnect_telegram()
            .await
            .expect("disconnected")
            .connected()
    );
    assert_eq!(delete.await.expect("DELETE request"), Vec::<u8>::new());
}

#[tokio::test]
async fn distinguishes_unsupported_servers_from_errors() {
    for code in [
        "404 Not Found",
        "405 Method Not Allowed",
        "501 Not Implemented",
    ] {
        let (client, request) = serve("GET", response(code, "not supported")).await;
        assert_eq!(client.telegram_status().await.expect("old server"), None);
        request.await.expect("request");
    }
    let (client, request) = serve("GET", response("401 Unauthorized", "denied")).await;
    assert!(
        client
            .telegram_status()
            .await
            .expect_err("not signed in")
            .is_unauthorized()
    );
    request.await.expect("request");
}

#[tokio::test]
async fn never_follows_a_redirect_or_displays_echoed_secret_data() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = elsewhere.local_addr().expect("its address");
    let redirect = format!(
        "HTTP/1.1 307 Temporary Redirect\r\nlocation: http://{address}/\r\ncontent-length: 0\r\n\r\n"
    );
    let (client, request) = serve("PUT", redirect).await;
    let error = tokio::time::timeout(Duration::from_secs(2), client.connect_telegram(TOKEN))
        .await
        .expect("not waiting for the redirected server")
        .expect_err("not redirected");
    assert_eq!(error.http_status(), Some(307));
    request.await.expect("request");
    tokio::time::timeout(Duration::from_millis(100), elsewhere.accept())
        .await
        .expect_err("no request to the redirected server");

    for (status, body) in [
        ("400 Bad Request", json!({"message": TOKEN})),
        ("200 OK", json!({"connected": TOKEN})),
    ] {
        let (client, request) = serve("PUT", response(status, &body.to_string())).await;
        let error = client
            .connect_telegram(TOKEN)
            .await
            .expect_err("invalid reply");
        assert!(!format!("{error} {error:?}").contains(TOKEN));
        request.await.expect("request");
    }
}

const CHAT: &str = "/harlo/telegram/chat";

#[tokio::test]
async fn private_chat_reads_paired_status_and_revokes_without_a_body() {
    let (client, get) = serve_at(
        "GET",
        CHAT,
        response("200 OK", r#"{"status":"paired","accountId":4321}"#),
    )
    .await;
    assert_eq!(
        client.telegram_chat().await.expect("status"),
        Some(TelegramChat::Paired {
            account_id: Some(4321)
        })
    );
    assert_eq!(get.await.expect("GET request"), Vec::<u8>::new());

    let (client, get) = serve_at("GET", CHAT, response("404 Not Found", "")).await;
    assert_eq!(client.telegram_chat().await.expect("unsupported"), None);
    get.await.expect("GET request");

    let (client, delete) = serve_at("DELETE", CHAT, response("204 No Content", "")).await;
    client.revoke_telegram_chat().await.expect("revoked");
    assert_eq!(delete.await.expect("DELETE request"), Vec::<u8>::new());
}

#[tokio::test]
async fn creating_an_invite_requires_json_and_only_returns_a_telegram_link() {
    const VALID: &str = "https://t.me/example_bot?start=synthetic%2Dinvite";
    let invite_response = |url| {
        response(
            "200 OK",
            &json!({"status":"waiting", "url":url, "expiresAt":12_345_678}).to_string(),
        )
    };
    let (client, post) = serve_at("POST", CHAT, invite_response(VALID)).await;
    let invite = client.invite_telegram_chat().await.expect("valid invite");
    assert_eq!(invite.url(), VALID);
    assert_eq!(
        invite.start_command().as_deref(),
        Some("/start synthetic-invite")
    );
    assert_eq!(invite.expires_at(), 12_345_678);
    assert!(!format!("{invite:?}").contains("synthetic"));
    let body: Value =
        serde_json::from_slice(&post.await.expect("POST request")).expect("JSON body");
    assert_eq!(body, json!({}));

    for invalid in [
        "https://example.invalid/example_bot?start=synthetic-invite",
        "http://t.me/example_bot?start=synthetic-invite",
        "https://t.me/example_bot?start=synthetic-invite&other=1",
    ] {
        let (client, post) = serve_at("POST", CHAT, invite_response(invalid)).await;
        let error = client
            .invite_telegram_chat()
            .await
            .expect_err("untrusted invite link");
        assert!(!format!("{error:?}").contains("synthetic-invite"));
        post.await.expect("POST request");
    }
}
