//! Client tools: a client hosts an MCP server over a WebSocket, and its
//! tools reach agents through Code Mode while the socket stays open, each
//! call saying which session made it.

// Rust guideline compliant 2026-10-09

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use harlo_client::{Answer, Delivery, Person, Prompt, ToolAnswer, ToolHost, ToolRun, ToolSpec};
use support::Sandbox;

/// One tool, `whoami`, which answers with the calling session.
struct Whoami {
    calls: Arc<Mutex<Vec<Option<String>>>>,
}

impl ToolHost for Whoami {
    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "whoami".to_owned(),
            description: "Says which session called.".to_owned(),
            input_schema: serde_json::json!({ "type": "object", "properties": {} }),
        }]
    }

    fn call(
        &self,
        _name: String,
        _input: serde_json::Value,
        session: Option<String>,
        _person: Person,
    ) -> ToolRun {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(session.clone());
        }
        Box::pin(async move { Ok(format!("called from {}", session.unwrap_or_default()).into()) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn client_tools_reach_agents_with_the_calling_session() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let host = Arc::new(Whoami {
        calls: Arc::clone(&calls),
    });
    let hosting = {
        let (client, folder) = (client.clone(), folder.clone());
        tokio::spawn(async move { client.host_tools(&folder, "harlo", host).await })
    };

    let session = client.create_session(&folder).await.expect("session");
    let code = serde_json::json!({ "code": "return await tools.harlo.whoami({})" });
    // The first prompt can come before the tools are listed.
    let mut answered = false;
    for _ in 0..40 {
        client
            .prompt(
                &session.id,
                &Prompt::new(format!("tool execute {code} ;; say done"), Delivery::Queue),
            )
            .await
            .expect("prompt");
        tokio::time::sleep(Duration::from_millis(250)).await;
        if calls.lock().is_ok_and(|c| !c.is_empty()) {
            answered = true;
            break;
        }
    }
    assert!(answered, "the agent reached the client's tool");
    let first = calls.lock().expect("calls")[0].clone();
    assert_eq!(first.as_deref(), Some(session.id.as_str()));

    let info = reqwest::Client::new()
        .get(format!("{}/api/info", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password))
        .send()
        .await
        .expect("info")
        .json::<serde_json::Value>()
        .await
        .expect("json");
    assert_eq!(info["capabilities"]["clientTools"], true);
    hosting.abort();
}

/// One tool, `visit`, which asks the person first and then gives a picture.
struct Visit;

impl ToolHost for Visit {
    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "visit".to_owned(),
            description: "Visits a site.".to_owned(),
            input_schema: serde_json::json!({ "type": "object", "properties": {} }),
        }]
    }

    fn call(
        &self,
        _name: String,
        _input: serde_json::Value,
        _session: Option<String>,
        person: Person,
    ) -> ToolRun {
        Box::pin(async move {
            match person
                .asks("Use the site?", &["Allow", "Don't allow"])
                .await
            {
                Some(said) => Ok(ToolAnswer {
                    text: format!("they said {said}"),
                    picture: Some(PNG.to_owned()),
                }),
                None => Err("nobody answered".to_owned()),
            }
        })
    }
}

/// A picture of one pixel.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[tokio::test(flavor = "multi_thread")]
async fn a_client_tool_asks_the_person_in_the_calling_session() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let hosting = {
        let (client, folder) = (client.clone(), folder.clone());
        tokio::spawn(async move { client.host_tools(&folder, "site", Arc::new(Visit)).await })
    };
    let session = client.create_session(&folder).await.expect("session");
    let code = serde_json::json!({ "code": "return await tools.site.visit({})" });
    let mut form = None;
    for _ in 0..40 {
        // The first prompt can come before the tools are listed.
        client
            .prompt(
                &session.id,
                &Prompt::new(format!("tool execute {code} ;; say done"), Delivery::Queue),
            )
            .await
            .expect("prompt");
        tokio::time::sleep(Duration::from_millis(250)).await;
        form = client
            .forms(&session.id)
            .await
            .expect("forms")
            .into_iter()
            .next();
        if form.is_some() {
            break;
        }
    }
    let form = form.expect("the question");
    assert_eq!(form.session_id, session.id);
    // The window's own question, without the name its tools go by.
    assert_eq!(form.title, "Use the site?");
    client
        .reply_form(
            &session.id,
            &form.id,
            &[("answer".to_owned(), Answer::Text("Allow".to_owned()))],
        )
        .await
        .expect("answered");
    let mut said = String::new();
    for _ in 0..40 {
        let messages = reqwest::Client::new()
            .get(format!(
                "{}/api/session/{}/message",
                sandbox.url(),
                session.id
            ))
            .basic_auth("harlo", Some(&sandbox.password))
            .send()
            .await
            .expect("messages");
        said = messages.text().await.expect("text");
        if said.contains("they said Allow") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(said.contains("they said Allow"), "the answer came back");
    assert!(said.contains("image/png"), "and the picture with it");
    hosting.abort();
}
