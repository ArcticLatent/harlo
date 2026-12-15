//! Memory in session prompts, across projects, worktrees and settings changes.
//!
//! Session history remains searchable independently of the memory switch.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::Duration;

use harlo_client::{Client, Delivery, MemoryChange, Message, NoteScope, PermissionReply, Prompt};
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

/// The system prompts subagents sent the scripted model, once there is
/// one: a subagent works in the background, so its parent's turn can end
/// before it has asked its model.
async fn subagent_prompts(sandbox: &Sandbox) -> Vec<String> {
    for _ in 0..400 {
        let subagents: Vec<String> = support::turn_requests(sandbox.dir.path())
            .into_iter()
            .filter(|r| {
                r["messages"]
                    .to_string()
                    .contains(harlo_engine::subagent::PREAMBLE)
            })
            .filter_map(|r| r["messages"][0]["content"].as_str().map(str::to_owned))
            .collect();
        if !subagents.is_empty() {
            return subagents;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no subagent asked its model");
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
    let messages = messages(sandbox, session).await;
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

/// The stored transcript, including tool errors.
async fn messages(sandbox: &Sandbox, session: &str) -> Value {
    reqwest::Client::new()
        .get(format!("{}/api/session/{session}/message", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password))
        .send()
        .await
        .expect("messages")
        .error_for_status()
        .expect("status")
        .json()
        .await
        .expect("transcript")
}

fn assert_memory_tools_off(sandbox: &Sandbox) {
    let offered = support::turn_requests(sandbox.dir.path())
        .pop()
        .expect("request")["tools"]
        .to_string();
    assert!(offered.contains("search_sessions"), "{offered}");
    for name in ["remember", "memory_save", "memory_get", "memory_search"] {
        assert!(!offered.contains(&format!("\"{name}\"")), "{offered}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn remember_is_a_project_alias_and_its_source_crosses_worktrees() {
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
    client.set_notes_on(true).await.expect("on");

    // Worktree A: the decision is kept.
    let a = client
        .create_session(a_dir.to_str().expect("utf-8"))
        .await
        .expect("A");
    client
        .set_title(&a.id, "Storage options")
        .await
        .expect("title");
    turn(
        &client,
        &a.id,
        r#"tool remember {"text":"Cache in SQLite: one file, no server to run.","standing":true} ;; say Kept."#,
    )
    .await;
    let project = Some(a.project_id.as_str());
    let kept = client.notes(project).await.expect("notes");
    assert_eq!(kept.len(), 1);
    let note = &kept[0];
    assert_eq!(note.scope, NoteScope::Project);
    assert_eq!(note.source.session, a.id);
    assert_ne!(note.source.message, "");
    assert_eq!(
        client.notes(None).await.expect("global notes"),
        [] as [harlo_client::Note; 0]
    );

    let b = client
        .create_session(b_dir.to_str().expect("utf-8"))
        .await
        .expect("B");
    assert_eq!(b.project_id, a.project_id, "worktrees share the project");
    turn(&client, &b.id, "say Hello from B.").await;
    let system = system_prompt_for(&sandbox, "say Hello from B.");
    assert!(system.contains("Cache in SQLite"), "{system}");

    // The source names a message the model can actually open.
    let message = &note.source.message;
    let script = format!(r#"tool search_sessions {{"message":"{message}"}} ;; say Read."#);
    turn(&client, &b.id, &script).await;
    let found = tool_outputs(&sandbox, &b.id).await.join("\n");
    assert!(
        found.contains(&a.id) && found.contains("Cache in SQLite"),
        "{found}"
    );

    // A reversal in B supersedes the decision in A, keeping its standing mark.
    let reverse = format!(
        r#"tool remember {{"text":"Cache in Postgres.","replaces":"{}"}} ;; say Changed."#,
        note.id
    );
    turn(&client, &b.id, &reverse).await;
    let both = client.notes(project).await.expect("revised notes");
    assert_eq!(both.len(), 2);
    assert_eq!(both[0].superseded_by.as_ref(), Some(&both[1].id));
    assert!(both[1].standing);
    assert_eq!(both[1].source.session, b.id);
    turn(&client, &a.id, "say After reversal.").await;
    let revised = system_prompt_for(&sandbox, "say After reversal.");
    assert!(
        revised.contains("Cache in Postgres") && !revised.contains("Cache in SQLite"),
        "{revised}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_a_search_lists_is_read_with_those_around_it() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    client.set_notes_on(true).await.expect("on");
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
    let all = messages(&sandbox, &b.id).await.to_string();
    assert!(all.contains("There is no message msg_nowhere."), "{all}");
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

    assert_memory_tools_off(&sandbox);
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
    let subagents = subagent_prompts(&sandbox).await;
    assert!(subagents.iter().all(|system| !system.contains(LIST)));
}

/// Turns `experiments` on in the sandbox's configuration.
fn turn_on(sandbox: &Sandbox, experiments: &[&str]) {
    let path = sandbox.dir.path().join("config/harlo/harlo.json");
    let mut config: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("config")).expect("JSON");
    for experiment in experiments {
        config["experimental"][experiment] = true.into();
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
    let subagents = subagent_prompts(&sandbox).await;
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
    let all = messages(&sandbox, &b.id).await.to_string();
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
async fn context_follows_the_sessions_project_even_if_the_checkout_changes() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project();
    let session = client
        .create_session(folder.to_str().expect("folder"))
        .await
        .expect("session");
    let project = session.project_id.as_str();
    let id = session.id.as_str();
    client.set_notes_on(true).await.expect("on");
    client
        .add_note(Some(project), "Use whole cents.")
        .await
        .expect("save");
    // A checkout with no HEAD now has a different project ID.
    support::run(&folder, &["checkout", "--orphan", "fresh"]);
    assert_eq!(
        client.context(id).await.expect("context").memory.as_deref(),
        Some("")
    );
    turn(&client, id, "say Checking the budget.").await;
    let memory = client
        .context(id)
        .await
        .expect("context")
        .memory
        .expect("on");
    assert!(memory.contains("Use whole cents."), "{memory}");
    assert!(system_prompt_for(&sandbox, "say Checking the budget.").contains(&memory));

    client
        .set_project_memory(project, false)
        .await
        .expect("off");
    assert_eq!(client.context(id).await.expect("context").memory, None);
    client.set_project_memory(project, true).await.expect("on");
    assert_eq!(
        client.context(id).await.expect("context").memory.as_deref(),
        Some("")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_notes_require_an_explicit_valid_scope_and_fit_in_the_prompt() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let a = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let project = a.project_id.as_str();
    let status = client
        .memory_workspace("main", "MEMORY.md", Some(project))
        .await
        .expect("settings");
    assert!(status.project_enabled && !status.enabled);
    client
        .add_note(None, "Not yet.")
        .await
        .expect_err("memory is off");
    client.set_notes_on(true).await.expect("on");
    client
        .add_note(Some("unknown"), "No such project.")
        .await
        .expect_err("unknown project");
    client
        .add_note(None, "  \n ")
        .await
        .expect_err("reject a blank note");
    let limit = "文".repeat(harlo_engine::memory::NOTE_CHARS);
    client
        .add_note(None, &format!("{limit}!"))
        .await
        .expect_err("reject an oversized note");
    for invalid in [
        json!({"text":"Missing project", "scope":"project"}),
        json!({"text":"Wrong scope", "scope":"user", "projectID":project}),
        json!({"text":"Misspelled field", "scope":"user", "projectId":project}),
        json!({"text":"Missing scope", "projectID":project}),
    ] {
        let response = reqwest::Client::new()
            .post(format!("{}/harlo/notes", sandbox.url()))
            .basic_auth("harlo", Some(&sandbox.password))
            .json(&invalid)
            .send()
            .await
            .expect("post");
        assert!(response.status().is_client_error(), "{invalid}");
    }
    assert_eq!(
        client.notes(Some(project)).await.expect("notes"),
        [] as [harlo_client::Note; 0]
    );
    client
        .add_note(Some(project), &format!(" {limit}\n"))
        .await
        .expect("save");
    let kept = client.notes(Some(project)).await.expect("notes");
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].text, limit);
    assert_eq!(kept[0].scope, NoteScope::Project);
    assert_eq!(kept[0].source.session, "");
    assert_eq!(kept[0].source.message, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn project_opt_out_removes_both_scopes_from_warm_sessions_without_forgetting() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let a = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let other = sandbox.dir.path().join("other");
    std::fs::create_dir(&other).expect("folder");
    let b = client
        .create_session(other.to_str().expect("other"))
        .await
        .expect("other");
    assert_ne!(a.project_id, b.project_id);
    let project = a.project_id.as_str();
    client.set_notes_on(true).await.expect("on");
    turn(&client, &a.id, "say Warm up.").await;
    client
        .add_note(Some(project), "Project uses spruce.")
        .await
        .expect("project note");
    client
        .add_note(None, "Prefer alder everywhere.")
        .await
        .expect("personal note");
    turn(&client, &a.id, "say After adding.").await;
    let system = system_prompt_for(&sandbox, "say After adding.");
    assert!(
        system.contains("spruce") && system.contains("alder"),
        "{system}"
    );
    client
        .set_project_memory(project, false)
        .await
        .expect("opt out");
    let status = client
        .memory_workspace("main", "MEMORY.md", Some(project))
        .await
        .expect("settings");
    assert!(status.enabled && !status.project_enabled);
    client
        .add_note(Some(project), "Not now.")
        .await
        .expect_err("project opted out");
    turn(
        &client,
        &a.id,
        r#"tool search_sessions {"query":"spruce"} ;; say After opting out."#,
    )
    .await;
    let system = system_prompt_for(&sandbox, "say After opting out.");
    assert!(
        !system.contains("spruce") && !system.contains("alder"),
        "{system}"
    );
    assert_memory_tools_off(&sandbox);
    let outputs = tool_outputs(&sandbox, &a.id).await;
    assert_eq!(outputs.len(), 1);
    assert!(!outputs[0].contains("Project uses spruce."));
    assert_eq!(client.notes(Some(project)).await.expect("notes").len(), 2);
    turn(&client, &b.id, "say Other project.").await;
    let system = system_prompt_for(&sandbox, "say Other project.");
    assert!(
        !system.contains("spruce") && system.contains("alder"),
        "{system}"
    );
    client
        .set_project_memory(project, true)
        .await
        .expect("opt back in");
    let other_prompt = client.context(&b.id).await.expect("other context");
    assert!(
        other_prompt
            .memory
            .as_deref()
            .is_some_and(|m| m.contains("alder"))
    );
    turn(&client, &a.id, "say After enabling.").await;
    let system = system_prompt_for(&sandbox, "say After enabling.");
    assert!(
        system.contains("spruce") && system.contains("alder"),
        "{system}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_agents_changes_the_memory_in_a_warm_session() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let project = Some(session.project_id.as_str());
    client.set_notes_on(true).await.expect("on");
    client
        .add_note(None, "Always show the subtotal.")
        .await
        .expect("shared");
    client
        .add_note(project, "Build with juniper.")
        .await
        .expect("main");
    let plan = client
        .memory_workspace("plan", "MEMORY.md", project)
        .await
        .expect("plan");
    let saved = client
        .change_memory(
            "plan",
            &plan.path,
            project,
            &plan.raw,
            &MemoryChange::Save {
                id: None,
                text: "Plan with cypress.".into(),
                scope: NoteScope::Project,
                section: "Trees".into(),
                standing: false,
            },
        )
        .await
        .expect("plan memory");
    assert_eq!(saved.agent, "plan");
    assert!(saved.agents.iter().any(|a| a == "plan"));
    assert!(!saved.raw.contains("juniper") && !saved.raw.contains("subtotal"));

    let id = session.id.as_str();
    for (agent, prompt, included, excluded) in [
        (None, "say Initially.", "juniper", "cypress"),
        (Some("plan"), "say Planning.", "cypress", "juniper"),
        (Some("build"), "say Building.", "juniper", "cypress"),
    ] {
        if let Some(agent) = agent {
            client.set_agent(id, agent).await.expect("switch");
        }
        turn(&client, id, prompt).await;
        let system = system_prompt_for(&sandbox, prompt);
        let seen = client
            .context(id)
            .await
            .expect("context")
            .memory
            .expect("on");
        assert!(
            seen.contains(included) && seen.contains("subtotal"),
            "{seen}"
        );
        assert!(
            system.contains(&seen) && !system.contains(excluded),
            "{system}"
        );
    }
    client.set_notes_on(false).await.expect("off");
    assert_eq!(client.context(id).await.expect("context").memory, None);
    turn(&client, id, "say Without notes.").await;
    let off = system_prompt_for(&sandbox, "say Without notes.");
    assert!(
        !off.contains("subtotal") && !off.contains("juniper"),
        "{off}"
    );
    assert_memory_tools_off(&sandbox);
}

#[tokio::test(flavor = "multi_thread")]
async fn long_memory_keeps_the_ends_and_standing_notes_and_search_finds_the_middle() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let project = Some(session.project_id.as_str());
    client.set_notes_on(true).await.expect("on");
    // Put a rule and a task match well outside both ends of the prompt.
    for index in 0..22 {
        let text = match index {
            0 => "Use the opening ledger.".to_owned(),
            9 => "Keep a changelog for every release.".to_owned(),
            10 => "The warehouse is in Reykjavík.".to_owned(),
            21 => "Close the ledger on Fridays.".to_owned(),
            _ => format!("Decision {index}: {}", "padding ".repeat(115)),
        };
        client.add_note(project, &text).await.expect("save");
    }
    let notes = client.notes(project).await.expect("notes");
    let rule = &notes
        .iter()
        .find(|n| n.text.contains("changelog"))
        .expect("rule")
        .id;
    client
        .set_note_standing(rule, true)
        .await
        .expect("mark rule");
    let id = &session.id;
    let script = r#"tool memory_search {"query":"warehouse"} ;; say Found."#;
    turn(&client, id, script).await;
    let memory = client
        .context(id)
        .await
        .expect("context")
        .memory
        .expect("on");
    assert!(system_prompt_for(&sandbox, "tool memory_search").contains(&memory));
    assert!(memory.contains("opening ledger") && memory.contains("Fridays"));
    assert!(memory.contains("changelog") && memory.contains(rule));
    assert!(!memory.contains("Reykjavík"));
    let found = tool_outputs(&sandbox, id).await;
    assert!(
        found.last().is_some_and(|t| t.contains("Reykjavík")),
        "{found:?}"
    );

    client.set_note_standing(rule, false).await.expect("unmark");
    turn(&client, id, "say Check the changelog.").await;
    assert!(!system_prompt_for(&sandbox, "say Check the changelog.").contains("Keep a changelog"));
}
