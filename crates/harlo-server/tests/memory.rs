//! Notes between sessions, the plan's acceptance test: a decision kept in
//! worktree A reaches a fresh session in worktree B, under its ID; the
//! decision is reversed in B; a later session gets only the replacement,
//! and searching still finds the old conversation and says what replaced
//! the old note. People can correct and forget notes; off, there are none.
//!
//! Earlier sessions are searched whether notes are on or off: by title
//! and by what was said, one read from its start; another project's only
//! when asked to look everywhere, which asks the person.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::Duration;

use harlo_client::{Client, Delivery, Message, PermissionReply, Prompt};
use serde_json::{Value, json};
use support::Sandbox;

/// Sends `script` and waits until the session is idle again.
async fn turn(client: &Client, session: &str, script: &str) {
    let before = idles(client, session).await;
    client
        .prompt(session, &Prompt::new(script, Delivery::Queue))
        .await
        .expect("prompt");
    for _ in 0..400 {
        if idles(client, session).await > before {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the turn never ended");
}

/// Sends `script`, allows once the one thing it asks about (which must be
/// `action`), and waits until the session is idle again.
async fn turn_allowing(client: &Client, session: &str, script: &str, action: &str) {
    let before = idles(client, session).await;
    client
        .prompt(session, &Prompt::new(script, Delivery::Queue))
        .await
        .expect("prompt");
    let mut allowed = false;
    for _ in 0..400 {
        if idles(client, session).await > before {
            assert!(allowed, "the turn ended without asking");
            return;
        }
        for asked in client.permissions(session).await.expect("permissions") {
            assert_eq!(asked.action, action, "{asked:?}");
            client
                .reply_permission(session, &asked.id, PermissionReply::Once, None)
                .await
                .expect("allow");
            allowed = true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the turn never ended");
}

async fn idles(client: &Client, session: &str) -> usize {
    client
        .messages(session)
        .await
        .expect("messages")
        .iter()
        .filter(|m| matches!(m, Message::Idle { .. }))
        .count()
}

/// Calls the sandbox's server; the JSON answer, if any.
async fn call(
    sandbox: &Sandbox,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Value {
    let mut request = reqwest::Client::new()
        .request(method, format!("{}{path}", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("request");
    assert!(
        response.status().is_success(),
        "{path}: {}",
        response.status()
    );
    response.json::<Value>().await.unwrap_or(Value::Null)
}

/// The system prompt of the model request that answered `prompt`.
fn system_prompt_for(sandbox: &Sandbox, prompt: &str) -> String {
    support::turn_requests(sandbox.dir.path())
        .into_iter()
        .find(|r| r["messages"].to_string().contains(prompt))
        .and_then(|r| r["messages"][0]["content"].as_str().map(str::to_owned))
        .unwrap_or_else(|| panic!("no request answered {prompt:?}"))
}

/// What the session's tool calls returned, in order.
async fn tool_outputs(sandbox: &Sandbox, session: &str) -> Vec<String> {
    let messages = call(
        sandbox,
        reqwest::Method::GET,
        &format!("/api/session/{session}/message"),
        None,
    )
    .await;
    messages["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .filter(|p| p["type"] == "tool")
        .map(|p| {
            p["state"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

async fn notes(sandbox: &Sandbox, project: &str) -> Vec<Value> {
    call(
        sandbox,
        reqwest::Method::GET,
        &format!("/harlo/notes?projectID={project}"),
        None,
    )
    .await["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decision_crosses_worktrees_and_its_reversal_is_followed() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let a_dir = sandbox.project();
    let b_dir = sandbox.dir.path().join("worktree-b");
    support::run(
        &a_dir,
        &[
            "worktree",
            "add",
            "-q",
            b_dir.to_str().expect("utf-8"),
            "-b",
            "b",
        ],
    );
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;

    // Worktree A: the decision is kept.
    let a = client
        .create_session(a_dir.to_str().expect("utf-8"))
        .await
        .expect("A");
    turn(
        &client,
        &a.id,
        r#"tool remember {"text":"Cache in SQLite: one file, no server to run."} ;; say Kept."#,
    )
    .await;
    let project = a.project_id.clone();
    let kept = notes(&sandbox, &project).await;
    assert_eq!(kept.len(), 1, "{kept:?}");
    let old = kept[0]["id"].as_str().expect("id").to_owned();
    assert_eq!(kept[0]["source"]["session"], a.id.as_str());

    // Worktree B, a fresh session: the note is in its prompt, citable by ID.
    let b = client
        .create_session(b_dir.to_str().expect("utf-8"))
        .await
        .expect("B");
    assert_eq!(b.project_id, project, "worktrees share the project");
    turn(&client, &b.id, "say Hello from B.").await;
    let system = system_prompt_for(&sandbox, "say Hello from B.");
    assert!(
        system.contains(&format!("[{old}] (project note")) && system.contains("Cache in SQLite"),
        "{system}"
    );

    // B reverses it.
    let reverse = format!(
        r#"tool remember {{"text":"Cache in Postgres: several servers must share it.","replaces":"{old}"}} ;; say Changed."#
    );
    turn(&client, &b.id, &reverse).await;
    let both = notes(&sandbox, &project).await;
    let new = both
        .iter()
        .find(|n| n["id"] != old.as_str())
        .and_then(|n| n["id"].as_str())
        .expect("the replacement")
        .to_owned();
    let replaced = both
        .iter()
        .find(|n| n["id"] == old.as_str())
        .expect("the old note");
    assert_eq!(replaced["supersededBy"], new.as_str());

    // Another session follows the replacement only…
    let c = client
        .create_session(a_dir.to_str().expect("utf-8"))
        .await
        .expect("C");
    turn(&client, &c.id, "say Hello from C.").await;
    let system = system_prompt_for(&sandbox, "say Hello from C.");
    assert!(
        system.contains(&format!("[{new}]")) && system.contains("Cache in Postgres"),
        "{system}"
    );
    assert!(!system.contains("Cache in SQLite"), "{system}");

    // …and searching still explains the history.
    turn(
        &client,
        &c.id,
        r#"tool search_sessions {"query":"SQLite cache"} ;; say Found."#,
    )
    .await;
    let found = tool_outputs(&sandbox, &c.id).await.join("\n");
    assert!(
        found.contains(&format!("[{old}] (replaced by {new}) Cache in SQLite")),
        "{found}"
    );
    assert!(
        found.contains(&format!("({})", a.id)),
        "A's conversation: {found}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_a_search_lists_is_read_with_those_around_it() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;
    let a = client.create_session(&folder).await.expect("A");
    turn(&client, &a.id, "say The cache goes in SQLite.").await;
    turn(&client, &a.id, "say And the queue in Postgres.").await;

    let b = client.create_session(&folder).await.expect("B");
    turn(
        &client,
        &b.id,
        r#"tool search_sessions {"query":"cache SQLite"} ;; say Found."#,
    )
    .await;
    let found = tool_outputs(&sandbox, &b.id).await.join("\n");
    let listed = found
        .lines()
        .find_map(|l| l.trim().strip_prefix("msg_")?.split(':').next())
        .map_or_else(
            || panic!("a message listed: {found}"),
            |rest| format!("msg_{rest}"),
        );
    turn(
        &client,
        &b.id,
        &format!(r#"tool search_sessions {{"message":"{listed}"}} ;; say Read."#),
    )
    .await;
    let read = tool_outputs(&sandbox, &b.id).await.join("\n");
    // The message whole, and what came after it in its session.
    assert!(read.contains(&format!("({listed}):")), "{read}");
    assert!(read.contains("The cache goes in SQLite."), "{read}");
    assert!(read.contains("And the queue in Postgres."), "{read}");
    assert!(read.contains(&format!("({})", a.id)), "{read}");

    // A message this project doesn't have isn't read.
    turn(
        &client,
        &b.id,
        r#"tool search_sessions {"message":"msg_nowhere"} ;; say No."#,
    )
    .await;
    let all = call(
        &sandbox,
        reqwest::Method::GET,
        &format!("/api/session/{}/message", b.id),
        None,
    )
    .await
    .to_string();
    assert!(all.contains("There is no message msg_nowhere."), "{all}");
}

/// Everything session `id`'s messages hold, tool errors included.
async fn everything(sandbox: &Sandbox, id: &str) -> String {
    call(
        sandbox,
        reqwest::Method::GET,
        &format!("/api/session/{id}/message"),
        None,
    )
    .await
    .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn earlier_sessions_are_found_and_read_with_notes_off() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let a = client.create_session(&folder).await.expect("A");
    turn(&client, &a.id, "say The cache goes in SQLite.").await;
    turn(&client, &a.id, "say And the queue in Postgres.").await;
    client
        .set_title(&a.id, "Storage layout")
        .await
        .expect("titled");

    // By what was said, and by its title; no notes are looked through.
    let b = client.create_session(&folder).await.expect("B");
    turn(
        &client,
        &b.id,
        r#"tool search_sessions {"query":"cache SQLite"} ;; say Found."#,
    )
    .await;
    let found = tool_outputs(&sandbox, &b.id).await.join("\n");
    assert!(found.contains("Conversations:"), "{found}");
    assert!(found.contains(&format!("({})", a.id)), "{found}");
    assert!(!found.contains("Notes:"), "{found}");
    turn(
        &client,
        &b.id,
        r#"tool search_sessions {"query":"storage"} ;; say Found."#,
    )
    .await;
    let found = tool_outputs(&sandbox, &b.id).await.join("\n");
    assert!(
        found.contains(&format!(
            "Sessions by title:\n- \"Storage layout\" ({})",
            a.id
        )),
        "{found}"
    );

    // The session read from its start.
    turn(
        &client,
        &b.id,
        &format!(
            r#"tool search_sessions {{"session":"{}"}} ;; say Read."#,
            a.id
        ),
    )
    .await;
    let read = tool_outputs(&sandbox, &b.id).await.join("\n");
    assert!(
        read.contains(&format!("Session \"Storage layout\" ({}), folder", a.id)),
        "{read}"
    );
    let (first, second) = (
        read.find("The cache goes in SQLite.").expect("the start"),
        read.find("And the queue in Postgres.").expect("the end"),
    );
    assert!(first < second, "{read}");
    assert!(!read.contains("left out"), "{read}");

    // With notes off there's still no `remember`.
    turn(
        &client,
        &b.id,
        r#"tool remember {"text":"Cache in SQLite."} ;; say No."#,
    )
    .await;
    let all = everything(&sandbox, &b.id).await;
    assert!(all.contains("Notes are off."), "{all}");
    let offered = support::turn_requests(sandbox.dir.path())
        .last()
        .map(|r| r["tools"].to_string())
        .expect("a request");
    assert!(offered.contains("search_sessions"), "{offered}");
    assert!(!offered.contains("\"remember\""), "{offered}");
}

/// A session in `folder` that said something and is titled `title`.
async fn earlier(client: &Client, folder: &str, title: &str) -> harlo_client::Session {
    let session = client.create_session(folder).await.expect("session");
    turn(client, &session.id, &format!("say About {title}.")).await;
    client.set_title(&session.id, title).await.expect("titled");
    session
}

/// How many requests the scripted model has had, of every kind.
fn requests(sandbox: &Sandbox) -> usize {
    std::fs::read_to_string(sandbox.dir.path().join("model.jsonl"))
        .unwrap_or_default()
        .lines()
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_is_told_the_projects_recent_sessions_when_asked_to() {
    const LIST: &str = "This project's recent sessions";
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let here = sandbox.project().to_str().expect("utf-8").to_owned();
    let other = sandbox.dir.path().join("other-project");
    std::fs::create_dir_all(&other).expect("the other project");
    let storage = earlier(&client, &here, "Storage layout").await;
    let login = earlier(&client, &here, "Login page").await;
    let gone = earlier(&client, &here, "Thrown away").await;
    client.set_archived(&gone.id, true).await.expect("archived");
    let elsewhere = earlier(&client, other.to_str().expect("utf-8"), "Elsewhere").await;

    // Off unless turned on.
    let plain = earlier(&client, &here, "Plain").await;
    assert!(!system_prompt_for(&sandbox, "say About Plain.").contains(LIST));

    turn_on(&sandbox, &["recentSessions"]);

    // Turned on: this project's titled sessions, newest first, each with
    // the ID it is read by; not its own, an archived one or another
    // project's.
    let before = requests(&sandbox);
    let b = client.create_session(&here).await.expect("B");
    turn(&client, &b.id, "say First here.").await;
    let began = system_prompt_for(&sandbox, "say First here.");
    let at = |id: &str| began.find(&format!("({id})"));
    let places = [at(&plain.id), at(&login.id), at(&storage.id)];
    assert!(began.contains(LIST), "{began}");
    assert!(places.iter().all(Option::is_some), "{began}");
    assert!(places.is_sorted(), "newest first: {began}");
    assert!(began.contains("\"Login page\""), "{began}");
    for left_out in [&gone.id, &elsewhere.id, &b.id] {
        assert!(!began.contains(left_out.as_str()), "{began}");
    }

    // A session made since doesn't reach it: it goes on with the prompt it
    // began with, to the letter, as a provider's cache needs.
    let c = earlier(&client, &here, "Made since").await;
    turn(&client, &b.id, "say Second here.").await;
    assert_eq!(system_prompt_for(&sandbox, "say Second here."), began);
    // And no model was asked for the list: B's two steps and its title,
    // C's step and its title.
    let asked = requests(&sandbox) - before;
    assert!((3..=5).contains(&asked), "{asked} requests");

    // The session made since is told of B; a subagent is told of none.
    let call = r#"{"agent":"explore","description":"Find the file","prompt":"say Found a.txt."}"#;
    turn(
        &client,
        &c.id,
        &format!("tool subagent {call} ;; say Parent done."),
    )
    .await;
    let parents = system_prompt_for(&sandbox, "tool subagent");
    assert!(parents.contains(&format!("({})", b.id)), "{parents}");
    // A subagent works in the background: its parent's turn can end before
    // it has asked its model.
    let mut subagents: Vec<String> = Vec::new();
    for _ in 0..400 {
        subagents = support::turn_requests(sandbox.dir.path())
            .into_iter()
            .filter(|r| {
                r["messages"]
                    .to_string()
                    .contains(harlo_engine::subagent::PREAMBLE)
            })
            .filter_map(|r| r["messages"][0]["content"].as_str().map(str::to_owned))
            .collect();
        if !subagents.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!subagents.is_empty(), "the subagent asked its model");
    assert!(subagents.iter().all(|system| !system.contains(LIST)));
}

/// Turns `experiments` on in the sandbox's configuration.
fn turn_on(sandbox: &Sandbox, experiments: &[&str]) {
    set_experiments(sandbox, experiments, true);
}

/// Turns `experiments` off in the sandbox's configuration.
fn turn_off(sandbox: &Sandbox, experiments: &[&str]) {
    set_experiments(sandbox, experiments, false);
}

/// Sets `experiments` to `on` in the sandbox's configuration.
fn set_experiments(sandbox: &Sandbox, experiments: &[&str], on: bool) {
    let path = sandbox.dir.path().join("config/harlo/harlo.json");
    let mut config: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("config")).expect("JSON");
    for experiment in experiments {
        config["experimental"][experiment] = on.into();
    }
    std::fs::write(&path, config.to_string()).expect("config");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_lists_what_has_some_of_the_words_after_what_has_them_all() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let here = sandbox.project().to_str().expect("utf-8").to_owned();
    let other = sandbox.dir.path().join("other-project");
    std::fs::create_dir_all(&other).expect("the other project");
    let a = client.create_session(&here).await.expect("A");
    turn(&client, &a.id, "say The cache goes in SQLite.").await;
    turn(&client, &a.id, "say And the queue goes in Postgres.").await;
    client
        .set_title(&a.id, "Storage layout")
        .await
        .expect("titled");
    let login = earlier(&client, &here, "Login page").await;
    let elsewhere = client
        .create_session(other.to_str().expect("utf-8"))
        .await
        .expect("elsewhere");
    turn(&client, &elsewhere.id, "say Their cache is Redis.").await;
    client
        .set_title(&elsewhere.id, "Storage elsewhere")
        .await
        .expect("titled");

    let b = client.create_session(&here).await.expect("B");
    let found = |query: &'static str| {
        let (client, sandbox, b) = (&client, &sandbox, &b);
        async move {
            let script = format!(r#"tool search_sessions {{"query":"{query}"}} ;; say Found."#);
            turn(client, &b.id, &script).await;
            tool_outputs(sandbox, &b.id).await.pop().expect("an output")
        }
    };

    // No message has all three words: the ones with some of them are
    // listed, and said to be that. Never another project's.
    let some = found("cache postgres redis").await;
    assert!(!some.contains("Conversations:\n"), "{some}");
    let (_, partly) = some
        .split_once("Conversations with some of the words:\n")
        .unwrap_or_else(|| panic!("{some}"));
    assert!(partly.contains("[cache]") && partly.contains("[Postgres]"));
    assert!(partly.contains(&format!("({})", a.id)), "{some}");
    assert!(!some.contains(&elsewhere.id) && !some.contains("Redis"));

    // A message with every word comes first, under its own heading; one
    // with some of them follows.
    let both = found("queue Postgres cache").await;
    assert!(!both.contains("Conversations:\n"), "{both}");
    let whole = found("the cache goes in").await;
    let (first, rest) = whole
        .split_once("Conversations with some of the words:\n")
        .unwrap_or_else(|| panic!("{whole}"));
    assert!(first.contains("Conversations:\n") && first.contains("SQLite"));
    // (Of the words that say something, which "the" and "in" don't.)
    assert!(
        rest.contains("queue") && !first.contains("queue"),
        "{whole}"
    );

    // Titles too: by every word, then by a word one of them begins.
    let titled = found("storage plans").await;
    assert!(
        titled.contains(&format!(
            "Sessions with some of the words in their title:\n- \"Storage layout\" ({})",
            a.id
        )),
        "{titled}"
    );
    assert!(!titled.contains("Sessions by title:"), "{titled}");
    assert!(!titled.contains(&login.id) && !titled.contains(&elsewhere.id));
    let exact = found("login").await;
    assert!(
        exact.contains(&format!(
            "Sessions by title:\n- \"Login page\" ({})",
            login.id
        )),
        "{exact}"
    );
    assert_eq!(found("zebra").await, "Nothing found.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_lists_the_notes_that_match_best_by_whole_words() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;
    let a = client.create_session(&folder).await.expect("A");
    let texts = [
        "Deploys go through the staging box first.",
        "Concatenate the logs nightly.",
        "Money is counted in whole cents.",
        "The staging box is rebuilt on Mondays.",
        "Tests are unittest classes.",
        "The box for builds is the big one.",
        "A box of spare disks is in the rack.",
        "Every box is patched weekly.",
        "The old box was retired.",
    ];
    for text in texts {
        let script = format!(r#"tool remember {{"text":"{text}"}} ;; say Kept."#);
        turn(&client, &a.id, &script).await;
    }
    let kept = notes(&sandbox, &a.project_id).await;
    let id = |text: &str| {
        kept.iter()
            .find(|n| n["text"] == text)
            .and_then(|n| n["id"].as_str())
            .unwrap_or_else(|| panic!("no note {text}"))
            .to_owned()
    };
    // One of them is replaced.
    let replace = format!(
        r#"tool remember {{"text":"Deploys go straight to production.","replaces":"{}"}} ;; say Changed."#,
        id(texts[0])
    );
    turn(&client, &a.id, &replace).await;
    let kept = notes(&sandbox, &a.project_id).await;
    let id = |text: &str| {
        kept.iter()
            .find(|n| n["text"] == text)
            .and_then(|n| n["id"].as_str())
            .unwrap_or_else(|| panic!("no note {text}"))
            .to_owned()
    };

    let b = client.create_session(&folder).await.expect("B");
    let found = |query: &'static str| {
        let (client, sandbox, b) = (&client, &sandbox, &b);
        async move {
            let script = format!(r#"tool search_sessions {{"query":"{query}"}} ;; say Found."#);
            turn(client, &b.id, &script).await;
            let all = tool_outputs(sandbox, &b.id).await.pop().expect("an output");
            // (The notes section alone.)
            all.split("\n\n").next().unwrap_or_default().to_owned()
        }
    };

    // The note with both words is first; one with either follows; the
    // replaced one is listed last and says what replaced it.
    let staging = found("staging rebuilt").await;
    let lines: Vec<&str> = staging.lines().collect();
    assert_eq!(lines[0], "Notes:", "{staging}");
    assert!(lines[1].contains("rebuilt on Mondays"), "{staging}");
    assert!(
        lines.last().expect("a line").contains(&format!(
            "[{}] (replaced by {}) Deploys go through the staging box first.",
            id(texts[0]),
            id("Deploys go straight to production.")
        )),
        "{staging}"
    );
    assert_eq!(lines.len(), 3, "{staging}");

    // Whole words: "cat" isn't in "Concatenate", nor "test" in "Tests".
    assert!(!found("cat").await.contains("Notes:"));
    assert!(!found("test").await.contains("Notes:"));
    assert!(found("TESTS").await.contains("unittest classes"));

    // Many match: the best few, and word that there are more.
    let boxes = found("box").await;
    assert_eq!(boxes.matches("\n- [not_").count(), 5, "{boxes}");
    assert!(
        boxes.ends_with("(More notes match less well. Other words find them.)"),
        "{boxes}"
    );

    // A corrected note is found by its new words and no longer its old;
    // a forgotten one not at all.
    call(
        &sandbox,
        reqwest::Method::PATCH,
        &format!("/harlo/notes/{}", id(texts[2])),
        Some(json!({ "text": "Money is counted in pennies." })),
    )
    .await;
    assert!(found("pennies").await.contains("counted in pennies"));
    assert!(!found("cents").await.contains("Notes:"));
    call(
        &sandbox,
        reqwest::Method::DELETE,
        &format!("/harlo/notes/{}", id(texts[4])),
        None,
    )
    .await;
    assert!(!found("unittest").await.contains("Notes:"));
}

#[tokio::test(flavor = "multi_thread")]
async fn notes_past_the_prompts_room_are_chosen_for_the_task() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;

    // Three old notes: one the task's words will match, one marked as a
    // standing convention, one neither.
    let a = client.create_session(&folder).await.expect("A");
    for kept in [
        r#"{"text":"Money amounts are whole cents, never floats."}"#,
        r#"{"text":"Failures are raised as AppError.","standing":true}"#,
        r#"{"text":"The staging box is in Frankfurt."}"#,
    ] {
        turn(
            &client,
            &a.id,
            &format!("tool remember {kept} ;; say Kept."),
        )
        .await;
    }
    // The tool says how to mark one.
    let offered = support::turn_requests(sandbox.dir.path())
        .last()
        .map(|r| r["tools"].to_string())
        .expect("a request");
    assert!(offered.contains("\"standing\""), "{offered}");
    // Then newer ones, more than the prompt has room for.
    let b = client.create_session(&folder).await.expect("B");
    for n in 0..10 {
        let filler = format!("Filler decision {n}: {}", "padding ".repeat(115));
        turn(
            &client,
            &b.id,
            &format!(r#"tool remember {{"text":"{filler}"}} ;; say Kept {n}."#),
        )
        .await;
    }

    // A new session's prompt: the convention, the newest, and the one
    // its request shares words with; not the rest.
    let before = requests(&sandbox);
    let c = client.create_session(&folder).await.expect("C");
    turn(&client, &c.id, "say Add up the amounts in cents.").await;
    let began = system_prompt_for(&sandbox, "say Add up the amounts in cents.");
    // (After a note's source, which is a session's title: here its
    // first prompt, whose words must not be taken for a note's.)
    for shown in [
        ") Money amounts are whole cents",
        ") Failures are raised as AppError.",
        ") Filler decision 9",
    ] {
        assert!(began.contains(shown), "{shown}: {began}");
    }
    assert!(!began.contains("Frankfurt"), "{began}");
    assert!(
        began.contains("other notes aren't shown here; search_sessions finds them."),
        "{began}"
    );
    // It stays as it is for the session, whatever is asked next, and no
    // model was asked to choose: C's two steps, its title, and the look
    // for notes to propose that notes bring.
    turn(&client, &c.id, "say Where is the staging box?").await;
    assert_eq!(
        system_prompt_for(&sandbox, "say Where is the staging box?"),
        began
    );
    let asked = requests(&sandbox) - before;
    assert!((2..=4).contains(&asked), "{asked} requests");

    // The person marks another as standing: later sessions get it too.
    let kept = notes(&sandbox, &a.project_id).await;
    let frankfurt = kept
        .iter()
        .find(|n| n["text"] == "The staging box is in Frankfurt.")
        .expect("the note");
    assert!(frankfurt.get("standing").is_none(), "{frankfurt}");
    let marked = call(
        &sandbox,
        reqwest::Method::PATCH,
        &format!("/harlo/notes/{}", frankfurt["id"].as_str().expect("id")),
        Some(json!({ "standing": true })),
    )
    .await;
    assert_eq!(marked["data"]["standing"], true, "{marked}");
    assert_eq!(marked["data"]["text"], "The staging box is in Frankfurt.");
    let d = client.create_session(&folder).await.expect("D");
    turn(&client, &d.id, "say Rename the README.").await;
    let later = system_prompt_for(&sandbox, "say Rename the README.");
    assert!(later.contains("Frankfurt") && later.contains("AppError"));
    // (Nothing of its request matches: the newest fill the room.)
    assert!(
        !later.contains(") Money amounts are whole cents"),
        "{later}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_standing_mark_is_made_only_while_the_marked_notes_fit_their_share() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;
    // A short convention the agent marks, and four long notes.
    let first = client.create_session(&folder).await.expect("a session");
    turn(
        &client,
        &first.id,
        r#"tool remember {"text":"Failures are raised as AppError.","standing":true} ;; say Kept."#,
    )
    .await;
    for n in 0..4 {
        let filler = format!("Filler decision {n}: {}", "padding ".repeat(115));
        turn(
            &client,
            &first.id,
            &format!(r#"tool remember {{"text":"{filler}"}} ;; say Kept {n}."#),
        )
        .await;
    }
    let kept = notes(&sandbox, &first.project_id).await;
    let long: Vec<&Value> = kept
        .iter()
        .filter(|n| n["text"].as_str().is_some_and(|t| t.starts_with("Filler")))
        .collect();

    // Two of the long ones fit the conventions' share beside the short
    // one; a third is refused, and says why.
    let mark = |note: &Value| {
        reqwest::Client::new()
            .patch(format!(
                "{}/harlo/notes/{}",
                sandbox.url(),
                note["id"].as_str().expect("id")
            ))
            .basic_auth("harlo", Some(&sandbox.password))
            .json(&json!({ "standing": true }))
            .send()
    };
    for note in &long[..2] {
        assert!(mark(note).await.expect("sent").status().is_success());
    }
    let refused = mark(long[2]).await.expect("sent");
    assert_eq!(refused.status(), reqwest::StatusCode::BAD_REQUEST);
    let why = refused.text().await.expect("text");
    assert!(why.contains("Unmark one first"), "{why}");

    // The agent's mark is kept back the same way, and it is told: the
    // note is kept as an ordinary one.
    let rule = format!(
        "Every change gets a changelog line. {}",
        "padding ".repeat(115)
    );
    turn(
        &client,
        &first.id,
        &format!(r#"tool remember {{"text":"{rule}","standing":true}} ;; say Kept."#),
    )
    .await;
    let told = tool_outputs(&sandbox, &first.id).await;
    assert!(
        told.last()
            .is_some_and(|t| t.contains("as an ordinary note")),
        "{told:?}"
    );
    let kept = notes(&sandbox, &first.project_id).await;
    let line = kept
        .iter()
        .find(|n| n["text"] == rule.trim())
        .expect("the note");
    assert!(line.get("standing").is_none(), "{line}");

    // Every marked note is in a new session's prompt, whatever it asks.
    let later = client.create_session(&folder).await.expect("a session");
    turn(&client, &later.id, "say Bump the version.").await;
    let all = system_prompt_for(&sandbox, "say Bump the version.");
    assert_eq!(all.matches("(project convention, from").count(), 3, "{all}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_the_person_marks_as_standing_stays_in_a_crowded_prompt() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    // (With notes chosen for the task turned off, a person's mark still counts.)
    turn_off(&sandbox, &["rankedNotes"]);
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;

    // Two old notes, then more new ones than the prompt has room for.
    let a = client.create_session(&folder).await.expect("A");
    for kept in [
        r#"{"text":"Failures are raised as AppError."}"#,
        r#"{"text":"The staging box is in Frankfurt."}"#,
    ] {
        turn(
            &client,
            &a.id,
            &format!("tool remember {kept} ;; say Kept."),
        )
        .await;
    }
    // (Agents mark none themselves once notes aren't chosen for the task.)
    let offered = support::turn_requests(sandbox.dir.path())
        .last()
        .map(|r| r["tools"].to_string())
        .expect("a request");
    assert!(!offered.contains("\"standing\""), "{offered}");
    let b = client.create_session(&folder).await.expect("B");
    for n in 0..10 {
        let filler = format!("Filler decision {n}: {}", "padding ".repeat(115));
        turn(
            &client,
            &b.id,
            &format!(r#"tool remember {{"text":"{filler}"}} ;; say Kept {n}."#),
        )
        .await;
    }
    let c = client.create_session(&folder).await.expect("C");
    turn(&client, &c.id, "say Rename the README.").await;
    let crowded = system_prompt_for(&sandbox, "say Rename the README.");
    assert!(!crowded.contains("AppError") && !crowded.contains("Frankfurt"));

    // Marked by the person, one of them reaches the next session, and
    // says what it is; the other stays out.
    let id_of = |kept: &[Value], text: &str| {
        let note = kept.iter().find(|n| n["text"] == text).expect("the note");
        note["id"].as_str().expect("id").to_owned()
    };
    let kept = notes(&sandbox, &a.project_id).await;
    let rule = id_of(&kept, "Failures are raised as AppError.");
    let marked = call(
        &sandbox,
        reqwest::Method::PATCH,
        &format!("/harlo/notes/{rule}"),
        Some(json!({ "standing": true })),
    )
    .await;
    assert_eq!(marked["data"]["standing"], true, "{marked}");
    let d = client.create_session(&folder).await.expect("D");
    turn(&client, &d.id, "say Sort the imports.").await;
    let marked = system_prompt_for(&sandbox, "say Sort the imports.");
    assert!(
        marked.contains("(project convention, from") && marked.contains(") Failures are raised"),
        "{marked}"
    );
    assert!(!marked.contains("Frankfurt"), "{marked}");
    assert!(marked.contains(") Filler decision 9"), "{marked}");

    // A convention that changes is still one: the note that replaces it
    // is marked as it was.
    turn(
        &client,
        &d.id,
        &format!(
            r#"tool remember {{"text":"Failures are raised as ServiceError.","replaces":"{rule}"}} ;; say Kept."#
        ),
    )
    .await;
    let kept = notes(&sandbox, &a.project_id).await;
    let newer = kept
        .iter()
        .find(|n| n["text"] == "Failures are raised as ServiceError.")
        .expect("the newer note");
    assert_eq!(newer["standing"], true, "{newer}");

    // Unmarked, it is a note like the others again.
    let newer = newer["id"].as_str().expect("id").to_owned();
    let unmarked = call(
        &sandbox,
        reqwest::Method::PATCH,
        &format!("/harlo/notes/{newer}"),
        Some(json!({ "standing": false })),
    )
    .await;
    assert!(unmarked["data"].get("standing").is_none(), "{unmarked}");

    // What looking for notes to propose used is counted: the sessions
    // above were looked at as they went idle.
    let mut looks = json!(null);
    for _ in 0..100 {
        looks = call(&sandbox, reqwest::Method::GET, "/harlo/memory", None).await["looks"].clone();
        if looks["count"].as_u64().unwrap_or(0) > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(looks["count"].as_u64().unwrap_or(0) > 0, "{looks}");
    assert!(looks["input"].as_u64().unwrap_or(0) + looks["cached"].as_u64().unwrap_or(0) > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_recalls_what_earlier_ones_said_of_its_task_when_asked_to() {
    const RECALL: &str = "What the person said in this project's earlier sessions";
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let here = sandbox.project().to_str().expect("utf-8").to_owned();
    let other = sandbox.dir.path().join("other-project");
    std::fs::create_dir_all(&other).expect("the other project");
    let money = client.create_session(&here).await.expect("money");
    turn(&client, &money.id, "say Add a total to the invoice prices.").await;
    turn(&client, &money.id, "say No floats: money is whole cents.").await;
    turn(&client, &money.id, "say And a line in the changelog.").await;
    turn(&client, &money.id, "say Thanks.").await;
    client
        .set_title(&money.id, "Money in invoices")
        .await
        .expect("titled");
    earlier(&client, &here, "Login page").await;
    // (What makes a word common: sessions that all speak of the same.)
    for n in 0..10 {
        earlier(&client, &here, &format!("Screen layout {n}")).await;
    }
    let elsewhere = client
        .create_session(other.to_str().expect("utf-8"))
        .await
        .expect("elsewhere");
    turn(
        &client,
        &elsewhere.id,
        "say Invoice prices are stored as decimals over there.",
    )
    .await;

    // Off unless turned on.
    let plain = client.create_session(&here).await.expect("plain");
    turn(&client, &plain.id, "say Total the invoice prices.").await;
    assert!(!system_prompt_for(&sandbox, "say Total the invoice prices.").contains(RECALL));
    client.delete_session(&plain.id).await.expect("deleted");

    // On: the session of this project that shares the request's words,
    // and what the person said in it from there on, a few things at most;
    // nothing of another project's.
    turn_on(&sandbox, &["recall"]);
    let before = requests(&sandbox);
    let b = client.create_session(&here).await.expect("B");
    turn(&client, &b.id, "say Add the invoice prices up.").await;
    let began = system_prompt_for(&sandbox, "say Add the invoice prices up.");
    let (_, recalled) = began
        .split_once(RECALL)
        .unwrap_or_else(|| panic!("{began}"));
    assert!(
        recalled.contains(&format!(
            "Session \"Money in invoices\" ({}):\n\
             - say Add a total to the invoice prices.\n\
             - say No floats: money is whole cents.\n\
             - say And a line in the changelog.\n",
            money.id
        )),
        "{began}"
    );
    assert!(!began.contains("decimals") && !began.contains("Login page"));
    assert!(!recalled.contains("Thanks"), "{began}");

    // It stays as it is for the session, and no model was asked for it:
    // B's two steps and its title.
    turn(&client, &b.id, "say And the login page?").await;
    assert_eq!(
        system_prompt_for(&sandbox, "say And the login page?"),
        began
    );
    let asked = requests(&sandbox) - before;
    assert!((2..=3).contains(&asked), "{asked} requests");

    // A request that shares only common words with what was said
    // recalls nothing, however many sessions have them; neither does a
    // subagent.
    let c = client.create_session(&here).await.expect("C");
    turn(&client, &c.id, "say Rename the screen layout README.").await;
    assert!(!system_prompt_for(&sandbox, "say Rename the screen layout README.").contains(RECALL));
    let call = r#"{"agent":"explore","description":"Find the prices","prompt":"say Invoice prices are in a.txt."}"#;
    turn(
        &client,
        &c.id,
        &format!("tool subagent {call} ;; say Parent done."),
    )
    .await;
    let subagents: Vec<String> = support::turn_requests(sandbox.dir.path())
        .into_iter()
        .filter(|r| {
            r["messages"]
                .to_string()
                .contains(harlo_engine::subagent::PREAMBLE)
        })
        .filter_map(|r| r["messages"][0]["content"].as_str().map(str::to_owned))
        .collect();
    assert!(!subagents.is_empty(), "the subagent asked its model");
    assert!(subagents.iter().all(|system| !system.contains(RECALL)));
}

#[tokio::test(flavor = "multi_thread")]
async fn another_projects_sessions_are_read_only_when_the_person_allows() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let here = sandbox.project().to_str().expect("utf-8").to_owned();
    let other = sandbox.dir.path().join("other");
    std::fs::create_dir_all(&other).expect("the other project");
    let elsewhere = client
        .create_session(other.to_str().expect("utf-8"))
        .await
        .expect("elsewhere");
    turn(&client, &elsewhere.id, "say The cache goes in SQLite.").await;

    let b = client.create_session(&here).await.expect("B");
    assert_ne!(b.project_id, elsewhere.project_id);
    // This project's search doesn't reach it, nor does a read by its ID.
    turn(
        &client,
        &b.id,
        &format!(
            r#"tool search_sessions {{"query":"cache SQLite"}} ;; tool search_sessions {{"session":"{}"}} ;; say No."#,
            elsewhere.id
        ),
    )
    .await;
    let all = everything(&sandbox, &b.id).await;
    assert!(all.contains("Nothing found."), "{all}");
    assert!(all.contains("is another project's"), "{all}");
    assert!(!all.contains("The cache goes in SQLite."), "{all}");

    // Looking everywhere asks first, then finds and reads it.
    turn_allowing(
        &client,
        &b.id,
        r#"tool search_sessions {"query":"cache SQLite","everywhere":true} ;; say Found."#,
        "search_all_sessions",
    )
    .await;
    let found = tool_outputs(&sandbox, &b.id).await.join("\n");
    assert!(
        found.contains(&format!(
            "({}), folder {}",
            elsewhere.id,
            other.to_str().expect("utf-8")
        )),
        "{found}"
    );
    turn_allowing(
        &client,
        &b.id,
        &format!(
            r#"tool search_sessions {{"session":"{}","everywhere":true}} ;; say Read."#,
            elsewhere.id
        ),
        "search_all_sessions",
    )
    .await;
    let read = tool_outputs(&sandbox, &b.id).await.join("\n");
    assert!(read.contains("The cache goes in SQLite."), "{read}");
}

#[tokio::test(flavor = "multi_thread")]
async fn people_correct_and_forget_notes_and_off_means_none() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let a_dir = sandbox.project();
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;
    let a = client
        .create_session(a_dir.to_str().expect("utf-8"))
        .await
        .expect("A");
    // A note for the project is kept unasked; one for every project asks.
    turn_allowing(
        &client,
        &a.id,
        r#"tool remember {"text":"Cache in SQLite."} | tool remember {"text":"Cache in Postgres.","scope":"user"} ;; say Kept."#,
        "remember_user",
    )
    .await;
    let kept = notes(&sandbox, &a.project_id).await;
    assert_eq!(kept.len(), 2, "{kept:?}");
    // The session that kept them goes on with the prompt it began with,
    // to the letter: a provider reads its conversation from its cache.
    turn(&client, &a.id, "say Still here.").await;
    let began = system_prompt_for(&sandbox, "tool remember");
    assert_eq!(system_prompt_for(&sandbox, "say Still here."), began);
    assert!(
        !began.contains("Notes kept from earlier sessions"),
        "{began}"
    );
    let id = |text: &str| {
        kept.iter()
            .find(|n| n["text"] == text)
            .and_then(|n| n["id"].as_str())
            .expect("note")
            .to_owned()
    };
    let (old, new) = (id("Cache in SQLite."), id("Cache in Postgres."));

    // People correct and forget notes.
    call(
        &sandbox,
        reqwest::Method::PATCH,
        &format!("/harlo/notes/{new}"),
        Some(json!({ "text": "Cache in Postgres, shared by every server." })),
    )
    .await;
    call(
        &sandbox,
        reqwest::Method::DELETE,
        &format!("/harlo/notes/{old}"),
        None,
    )
    .await;
    let left = notes(&sandbox, &a.project_id).await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(
        left[0]["text"],
        "Cache in Postgres, shared by every server."
    );
    // What a person changes reaches the sessions going, too.
    turn(&client, &a.id, "say After the correction.").await;
    let corrected = system_prompt_for(&sandbox, "say After the correction.");
    assert!(
        corrected.contains("shared by every server") && !corrected.contains(&format!("[{old}]")),
        "{corrected}"
    );

    // Off, sessions get no notes and no memory tools.
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": false })),
    )
    .await;
    let d = client
        .create_session(a_dir.to_str().expect("utf-8"))
        .await
        .expect("D");
    turn(&client, &d.id, "say Hello from D.").await;
    let system = system_prompt_for(&sandbox, "say Hello from D.");
    assert!(!system.contains("Cache in Postgres"), "{system}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_past_the_prompts_room_is_still_found_with_its_source_and_what_it_replaced() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let a_dir = sandbox.project();
    let folder = a_dir.to_str().expect("utf-8");
    // (Turned off, the newest notes alone are in the prompt; chosen for
    // the task, the one searched for below would be there already.)
    turn_off(&sandbox, &["rankedNotes"]);
    call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/memory",
        Some(json!({ "enabled": true })),
    )
    .await;

    // A decision, then its reversal, kept in one session.
    let a = client.create_session(folder).await.expect("A");
    turn(
        &client,
        &a.id,
        r#"tool remember {"text":"Deploys go through the staging box first."} ;; say Kept."#,
    )
    .await;
    let old = notes(&sandbox, &a.project_id).await[0]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let reverse = format!(
        r#"tool remember {{"text":"Deploys go straight to production: the staging box was retired.","replaces":"{old}"}} ;; say Changed."#
    );
    turn(&client, &a.id, &reverse).await;
    let kept = notes(&sandbox, &a.project_id).await;
    let new = kept[1].clone();
    let new_id = new["id"].as_str().expect("id").to_owned();

    // Newer notes, more than the prompt has room for.
    let b = client.create_session(folder).await.expect("B");
    for n in 0..10 {
        let filler = format!("Filler decision {n}: {}", "padding ".repeat(115));
        turn(
            &client,
            &b.id,
            &format!(r#"tool remember {{"text":"{filler}"}} ;; say Kept {n}."#),
        )
        .await;
    }

    // A new session's prompt has the newest notes and says some are left
    // out; the reversal is one of them.
    let c = client.create_session(folder).await.expect("C");
    turn(
        &client,
        &c.id,
        r#"tool search_sessions {"query":"deploys staging"} ;; say Found."#,
    )
    .await;
    let system = system_prompt_for(&sandbox, "tool search_sessions");
    assert!(system.contains("Filler decision 9"), "{system}");
    assert!(
        system.contains("other notes aren't shown here; search_sessions finds them."),
        "{system}"
    );
    assert!(
        !system.contains("straight to production") && !system.contains(&new_id),
        "{system}"
    );

    // Searching finds it, with the session and message it came from, and
    // the note it replaced, marked as replaced by it.
    let found = tool_outputs(&sandbox, &c.id).await.join("\n");
    let source = &new["source"];
    assert_eq!(source["session"], a.id.as_str());
    let (session, message) = (
        source["session"].as_str().expect("session"),
        source["message"].as_str().expect("message"),
    );
    assert!(
        found.contains(&format!(
            "- [{new_id}] Deploys go straight to production: the staging box was retired."
        )),
        "{found}"
    );
    assert!(
        found.contains(&format!("({session}, message {message})")),
        "{found}"
    );
    assert!(
        found.contains(&format!(
            "- [{old}] (replaced by {new_id}) Deploys go through the staging box first."
        )),
        "{found}"
    );

    // The message it names is the step that kept it, read with the
    // person's words before it.
    turn(
        &client,
        &c.id,
        &format!(r#"tool search_sessions {{"message":"{message}"}} ;; say Read."#),
    )
    .await;
    let read = tool_outputs(&sandbox, &c.id).await.join("\n");
    assert!(read.contains("the staging box was retired"), "{read}");
}
