//! Memory tools as seen by the scripted model, from save through retrieval.

// Rust guideline compliant 2026-10-09

mod support;

use harlo_client::{
    Client, Delivery, EventKind, Message, NoteScope, Part, PermissionReply, Prompt, ToolStatus,
};
use serde_json::Value;
use support::{Sandbox, until};

/// Runs one tool and returns the model request carrying its result.
async fn call(sandbox: &Sandbox, session: &str, tool: &str) -> Value {
    let client = sandbox.client();
    let mut events = client.events().await.expect("events");
    let script = format!("tool {tool} ;; say Done.");
    client
        .prompt(session, &Prompt::new(script, Delivery::Queue))
        .await
        .expect("prompt");
    while let Some(permission) = until(&mut events, |event| match event {
        EventKind::Done {
            session_id,
            outcome,
        } if session_id == session => {
            assert_eq!(outcome, "succeeded");
            Some(None)
        }
        EventKind::PermissionAsked(p) if p.session_id == session => Some(Some(p)),
        _ => None,
    })
    .await
    {
        assert_eq!(permission.action, "remember_user");
        client
            .reply_permission(session, &permission.id, PermissionReply::Once, None)
            .await
            .expect("allow global save");
    }
    support::turn_requests(sandbox.dir.path())
        .pop()
        .expect("model request")
}

fn result(request: &Value) -> String {
    request["messages"]
        .as_array()
        .expect("messages")
        .last()
        .filter(|m| m["role"] == "tool")
        .expect("tool result")["content"]
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_saves_default_to_global_and_project_reads_filter_the_same_file() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let a = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("project");
    let other = sandbox.dir.path().join("other");
    std::fs::create_dir(&other).expect("other folder");
    let b = client
        .create_session(other.to_str().expect("folder"))
        .await
        .expect("elsewhere");
    assert_ne!(a.project_id, b.project_id);
    client
        .set_title(&a.id, "Billing rules")
        .await
        .expect("title");
    client.set_notes_on(true).await.expect("on");
    let request = call(
        &sandbox,
        &a.id,
        r#"memory_save {"content":"Format invoices in euros.","section":"Billing"}"#,
    )
    .await;
    let tools = request["tools"].to_string();
    for name in [
        "memory_save",
        "memory_search",
        "memory_get",
        "search_sessions",
    ] {
        assert!(tools.contains(&format!("\"{name}\"")), "{tools}");
    }
    assert!(!tools.contains("\"remember\""), "{tools}");
    let global = client.notes(None).await.expect("global");
    assert_eq!(global.len(), 1);
    assert_eq!(global[0].scope, NoteScope::User);
    assert_eq!(global[0].text, "Format invoices in euros.");
    assert_eq!(global[0].source.session, a.id);
    assert_ne!(global[0].source.message, "");
    call(
        &sandbox,
        &a.id,
        r#"memory_save {"content":"Archive invoices in Oslo.","scope":"project","section":"Billing"}"#,
    ).await;
    let saved = client
        .memory_workspace("main", "MEMORY.md", Some(&a.project_id))
        .await
        .expect("file");
    assert_eq!(saved.entries.len(), 2);
    assert!(saved.entries.iter().all(|e| e.section == "Billing"));
    let local = saved
        .entries
        .iter()
        .find(|e| e.note.scope == NoteScope::Project)
        .expect("local entry");
    assert_eq!(local.project.as_deref(), Some(a.project_id.as_str()));
    assert_eq!(local.note.source.session, a.id);
    assert_ne!(local.note.source.message, global[0].source.message);
    assert_eq!(
        client
            .notes(Some(&b.project_id))
            .await
            .expect("other notes"),
        global
    );

    for query in [
        r#"memory_get {"path":"MEMORY.md"}"#,
        r#"memory_search {"query":"invoices"}"#,
    ] {
        let here = result(&call(&sandbox, &a.id, query).await);
        assert!(here.contains("euros") && here.contains("Oslo"), "{here}");
        let there = result(&call(&sandbox, &b.id, query).await);
        assert!(
            there.contains("euros") && !there.contains("Oslo"),
            "{there}"
        );
    }
    let limited = result(
        &call(
            &sandbox,
            &a.id,
            r#"memory_search {"query":"invoices","limit":1}"#,
        )
        .await,
    );
    assert_ne!(
        limited.contains("euros"),
        limited.contains("Oslo"),
        "{limited}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn daily_entries_are_searchable_and_can_be_read_by_line() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let id = &session.id;
    client.set_notes_on(true).await.expect("on");
    client
        .set_title(id, "Daily migration log")
        .await
        .expect("title");
    for content in [
        "Added the quasar fixture.",
        "Rebuilt the pulsar index.",
        "Removed the comet fixture.",
    ] {
        let save = format!(
            r#"memory_save {{"content":"{content}","scope":"project","target":"daily","date":"2024-02-29","section":"Migration"}}"#
        );
        call(&sandbox, id, &save).await;
    }
    let project = Some(session.project_id.as_str());
    let path = "memory/2024-02-29.md";
    let daily = client
        .memory_workspace("main", path, project)
        .await
        .expect("journal");
    assert_eq!(daily.entries.len(), 3);
    assert_eq!(
        client.notes(project).await.expect("long-term notes"),
        [] as [harlo_client::Note; 0]
    );
    let found = result(&call(&sandbox, id, r#"memory_search {"query":"pulsar"}"#).await);
    assert!(
        found.contains(path) && found.contains("pulsar index"),
        "{found}"
    );
    let source = &daily.entries[1].note.source;
    assert!(
        found.contains(&source.session) && found.contains(&source.message),
        "{found}"
    );
    let line = daily.entries[1].line;
    let get = format!(r#"memory_get {{"path":"{path}","startLine":{line},"endLine":{line}}}"#);
    let read = result(&call(&sandbox, id, &get).await);
    assert!(read.contains("pulsar index"), "{read}");
    assert!(
        !read.contains("quasar") && !read.contains("comet"),
        "{read}"
    );
    let full = result(&call(&sandbox, id, &format!(r#"memory_get {{"path":"{path}"}}"#)).await);
    assert!(full.contains("quasar") && full.contains("comet"), "{full}");
    let context = client
        .context(id)
        .await
        .expect("context")
        .memory
        .expect("on");
    assert!(
        !context.contains("pulsar"),
        "a journal isn't a standing instruction"
    );
}

async fn assert_failed(client: &Client, session: &str, name: &str) {
    let messages = client.messages(session).await.expect("transcript");
    let last = messages
        .iter()
        .rev()
        .find_map(|message| {
            let Message::Assistant { parts, .. } = message else {
                return None;
            };
            parts.iter().find_map(|part| match part {
                Part::Tool(tool) => Some(tool),
                _ => None,
            })
        })
        .expect("tool call");
    assert_eq!(last.name, name);
    assert_eq!(last.status, ToolStatus::Failed, "{last:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_tools_and_invalid_paths_fail_even_if_the_model_calls_them() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let id = &session.id;
    let project = Some(session.project_id.as_str());
    let save = r#"memory_save {"content":"Not allowed.","scope":"project"}"#;
    call(&sandbox, id, save).await;
    assert_failed(&client, id, "memory_save").await;
    call(&sandbox, id, r#"remember {"text":"Also not allowed."}"#).await;
    assert_failed(&client, id, "remember").await;
    client.set_notes_on(true).await.expect("on");
    assert_eq!(
        client.notes(project).await.expect("notes"),
        [] as [harlo_client::Note; 0]
    );
    client
        .add_note(project, "Warehouse in Helsinki.")
        .await
        .expect("seed");
    for path in ["../MEMORY.md", "memory/../MEMORY.md", "a.txt"] {
        let get = format!(r#"memory_get {{"path":"{path}"}}"#);
        call(&sandbox, id, &get).await;
        assert_failed(&client, id, "memory_get").await;
    }
    client
        .set_project_memory(&session.project_id, false)
        .await
        .expect("disabled");
    for tool in [
        save,
        r#"memory_search {"query":"warehouse"}"#,
        r#"memory_get {"path":"MEMORY.md"}"#,
    ] {
        let request = call(&sandbox, id, tool).await;
        assert_failed(&client, id, tool.split_once(' ').expect("tool name").0).await;
        assert!(!result(&request).contains("Helsinki"));
    }
    assert_eq!(client.notes(project).await.expect("notes").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn correcting_and_forgetting_refresh_search_and_the_next_prompt() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let id = &session.id;
    client.set_notes_on(true).await.expect("on");
    client
        .add_note(None, "The depot is in Warsaw.")
        .await
        .expect("add");
    let notes = client.notes(None).await.expect("notes");
    let note = &notes[0];
    let query = r#"memory_search {"query":"depot"}"#;
    let first = call(&sandbox, id, query).await;
    assert!(result(&first).contains("Warsaw"));
    assert!(
        first["messages"][0]["content"]
            .to_string()
            .contains("Warsaw")
    );

    client
        .correct_note(&note.id, "The depot is in Tallinn.")
        .await
        .expect("correct");
    let second = call(&sandbox, id, query).await;
    for text in [
        result(&second),
        second["messages"][0]["content"].to_string(),
    ] {
        assert!(
            text.contains("Tallinn") && !text.contains("Warsaw"),
            "{text}"
        );
    }
    client.forget_note(&note.id).await.expect("forget");
    let last = call(&sandbox, id, query).await;
    for text in [result(&last), last["messages"][0]["content"].to_string()] {
        assert!(
            !text.contains("Tallinn") && !text.contains("Warsaw"),
            "{text}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_finds_a_paraphrase_without_any_common_words() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("project");
    client.set_notes_on(true).await.expect("enabled");
    for content in ["A fast car.", "a   fast car"] {
        let save = format!(r#"memory_save {{"scope":"project","content":"{content}"}}"#);
        call(&sandbox, &session.id, &save).await;
    }
    let notes = client
        .notes(Some(&session.project_id))
        .await
        .expect("notes");
    assert_eq!(notes.len(), 1);
    let found = result(
        &call(
            &sandbox,
            &session.id,
            r#"memory_search {"query":"automobile"}"#,
        )
        .await,
    );
    assert!(found.contains("A fast car."), "{found}");
}
