//! The phone bridge against a private server: pairing, the sealed
//! channel, the session list, a session's rows as they stream, messages,
//! approvals and new sessions, as the phone app sees them.
//!
//! Each test runs its own `harlo-server` with scratch `HOME`/`XDG_*`
//! folders and the scripted model, never the shared service. The phone is a
//! stand-in that speaks the phone app's protocol.

// Rust guideline compliant 2026-10-09

mod claude_stand_in;
#[path = "../../harlo-client/tests/support/mod.rs"]
mod support;
mod test_phone;

use std::time::Duration;

use harlo_client::{Effect, Rule};
use harlo_core::phone::{Identity, Offer, Phone, Settings, key_bytes};
use harlo_core::server::Location;
use serde_json::{Value, json};
use support::Sandbox;
use test_phone::{NONCE, TestPhone, connect};

/// Starts phone access for the sandbox's server, keeping its files in
/// `folder`, with no Claude Code to ask for plan limits.
async fn phone_for(sandbox: &Sandbox, folder: &std::path::Path) -> Phone {
    phone_with(sandbox, folder, None).await
}

/// Starts phone access as [`phone_for`] does, with `claude` as the Claude
/// Code whose plan limits phones are shown.
async fn phone_with(
    sandbox: &Sandbox,
    folder: &std::path::Path,
    claude: Option<std::path::PathBuf>,
) -> Phone {
    Phone::start(Settings {
        claude: claude.map(Into::into),
        theme: serde_json::Value::Null,
        folder: folder.to_owned(),
        name: "Test computer".to_owned(),
        location: Location::Server {
            url: sandbox.url.clone(),
            password: Some(sandbox.password.clone()),
        },
        hidden: Vec::new(),
        listen: "127.0.0.1:0".parse().expect("an address"),
        paused: false,
        push: None,
    })
    .await
    .expect("phone access starts")
}

/// Starts phone access and pairs a stand-in phone with it.
async fn paired(sandbox: &Sandbox, folder: &std::path::Path) -> (Phone, TestPhone) {
    let phone = phone_for(sandbox, folder).await;
    let code = phone.offer().code;
    let p = connect(
        phone.address(),
        &Identity::generate(),
        &phone.public_key(),
        &code,
    )
    .await
    .expect("pairs");
    (phone, p)
}

/// Asks for the session list until it has `key` (Harlo may still be loading
/// the server), and returns its row.
async fn listed(p: &mut TestPhone, key: &str) -> Value {
    for _ in 0..100 {
        let list = p.call(json!({ "op": "sessions" })).await;
        if let Some(row) = list["sessions"]
            .as_array()
            .and_then(|l| l.iter().find(|s| s["key"] == key))
        {
            return row.clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the session {key} was never listed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_once_and_is_turned_away_when_removed() {
    let sandbox = Sandbox::start().await;
    let folder = tempfile::tempdir().expect("scratch folder");
    let phone = phone_for(&sandbox, folder.path()).await;
    let harlo = phone.public_key();
    let key = Identity::generate();

    // An unpaired phone without a code is turned away.
    let denied = connect(phone.address(), &key, &harlo, "")
        .await
        .err()
        .expect("denied");
    assert_eq!(denied["type"], "denied");

    // The QR code's link leads to Harlo's own page, with the offer after `#p=`.
    let address = phone.address();
    phone.set_endpoints(vec![format!("ws://{address}/ws")]);
    let offer = phone.offer();
    let link = offer.link();
    assert!(link.starts_with(&format!("http://{address}/#p=")), "{link}");
    assert_eq!(Offer::decode(&link).expect("the link reads"), offer);
    let page = reqwest::get(format!("http://{address}/"))
        .await
        .expect("the page")
        .text()
        .await
        .expect("its text");
    assert!(page.contains("Harlo app"), "{page}");

    // With the offer's code it pairs, and pings through the sealed channel.
    let mut paired = connect(phone.address(), &key, &harlo, &offer.code)
        .await
        .expect("pairs");
    assert_eq!(paired.call(json!({ "op": "ping" })).await["pong"], true);
    let devices = phone.devices();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "Test phone");

    // The code is spent: another phone can't use it.
    let stranger = Identity::generate();
    let reused = connect(phone.address(), &stranger, &harlo, &offer.code).await;
    assert_eq!(reused.err().expect("denied")["type"], "denied");

    // Paired, the phone comes back without a code.
    let mut again = connect(phone.address(), &key, &harlo, "")
        .await
        .expect("back in");
    assert_eq!(again.call(json!({ "op": "ping" })).await["pong"], true);
    assert_eq!(phone.connected().len(), 1, "one phone, connected twice");

    // The key and the phone are kept for next time.
    let reopened = harlo_core::phone::saved_devices(folder.path());
    assert_eq!(reopened.len(), 1);

    // Removed in Harlo: each connection is told and closed.
    assert!(phone.remove(&devices[0].id).expect("removed"));
    assert_eq!(
        paired
            .until("revoked", |_, m| (m["ev"] == "revoked").then_some(()))
            .await,
        ()
    );
    assert!(paired.next().await.is_null(), "Harlo hangs up");
    assert_eq!(
        again
            .until("revoked", |_, m| (m["ev"] == "revoked").then_some(()))
            .await,
        ()
    );
    let gone = connect(phone.address(), &key, &harlo, "").await;
    let denied = gone.err().expect("denied");
    assert_eq!(denied["type"], "denied");
    // Harlo proves that it says so: only then does the app forget it.
    let proof = denied["proof"].as_str().expect("a proof");
    let channel = key.channel(&key_bytes(&harlo).expect("Harlo's key"));
    let said: Value =
        serde_json::from_slice(&channel.open(proof).expect("Harlo's own")).expect("JSON");
    assert_eq!(said, json!({ "denied": NONCE }));
}

/// With no relay to carry a lock-screen activity's updates, Harlo
/// says it can follow none as the phone connects, and refuses one handed
/// to it: the app then starts none, or ends the one it started.
#[tokio::test(flavor = "multi_thread")]
async fn a_lock_screen_activity_is_refused_without_a_relay() {
    let sandbox = Sandbox::start().await;
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    assert_eq!(p.ready["activities"], false, "{}", p.ready);

    // (A phone is answered before Harlo has reached its server, and until
    // then every request is turned away for that reason instead.)
    let mut refused = Value::Null;
    for _ in 0..100 {
        refused = p
            .call(json!({ "op": "activity", "key": "ses_any", "token": "ab12" }))
            .await;
        let why = refused["error"].as_str().unwrap_or_default();
        if !why.contains("isn't connected") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|why| why.contains("relay")),
        "{refused}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_follows_a_session_sends_and_approves() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;

    // The list has the session, under its project.
    let row = listed(&mut p, &session.id).await;
    assert_eq!(row["project"], "project");
    assert_eq!(row["status"], "idle");
    assert_eq!(row["harness"], "harlo");

    // Opening it: the reply, then its (empty) rows and status.
    let opened = p.call(json!({ "op": "open", "key": session.id })).await;
    assert_eq!(opened["key"], session.id.as_str());
    p.until("its rows", |_, m| (m["ev"] == "reset").then_some(()))
        .await;

    // A message from the phone: the agent's answer streams into its rows.
    let sent = p
        .call(json!({ "op": "send", "key": session.id, "text": "say hello from the phone" }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    p.until("the answer", |phone, _| {
        phone
            .text()
            .contains("markdown hello from the phone")
            .then_some(())
    })
    .await;
    assert!(
        p.text().contains("user say hello from the phone"),
        "{}",
        p.text()
    );
    p.until("idle", |_, m| {
        (m["ev"] == "status" && m["status"] == "idle").then_some(())
    })
    .await;

    // An edit that needs approval: the phone is asked, allows it once, and
    // the agent goes on.
    client
        .set_permissions(&session.id, &[Rule::any("edit", Effect::Ask)])
        .await
        .expect("rules");
    std::fs::write(sandbox.project().join("e.txt"), "one\ntwo\n").expect("e.txt");
    let script =
        r#"tool edit {"path":"e.txt","oldString":"two","newString":"three"} ;; say edited"#;
    let sent = p
        .call(json!({ "op": "send", "key": session.id, "text": script }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let request = p
        .until("the approval", |_, m| {
            (m["ev"] == "request").then(|| m["request"].clone())
        })
        .await;
    assert_eq!(request["approval"], true);
    assert!(
        request["title"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Allow tool: edit"),
        "{request}"
    );
    let answered = p
        .call(
            json!({ "op": "answer", "key": session.id, "requestId": request["id"],
                      "answer": { "value": "Allow once" } }),
        )
        .await;
    assert_eq!(answered["ok"], true, "{answered}");
    p.until("cleared", |_, m| {
        (m["ev"] == "cleared" && m["id"] == request["id"]).then_some(())
    })
    .await;
    p.until("edited", |phone, _| {
        phone.text().contains("markdown edited").then_some(())
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(sandbox.project().join("e.txt")).expect("e.txt"),
        "one\nthree\n"
    );
    let tool = p
        .rows
        .iter()
        .find(|r| r["kind"] == "tool")
        .expect("a tool row")
        .clone();
    assert_eq!(tool["state"], "done");
    assert!(
        tool["diff"].as_str().unwrap_or_default().contains("+three"),
        "{tool}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_starts_and_renames_sessions() {
    let sandbox = Sandbox::start().await;
    let session = sandbox
        .client()
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;

    // A new session from the phone, in the first project, with a first message.
    let choices = p.call(json!({ "op": "projects" })).await;
    assert_eq!(choices["projects"][0]["name"], "project", "{choices}");
    // Each model it can start with says whose it is, for the phone's logo.
    let offered: Vec<&Value> = choices["agentModels"]
        .as_object()
        .into_iter()
        .flat_map(|agents| agents.values())
        .filter_map(Value::as_array)
        .flatten()
        .collect();
    assert!(!offered.is_empty(), "{choices}");
    for model in offered {
        let provider = model["id"].as_str().and_then(|id| id.split('/').next());
        let logo = provider.map(|p| harlo_core::makers::logo(p).unwrap_or(p));
        assert_eq!(model["maker"].as_str(), logo, "{model}");
    }
    let started = p
        .call(json!({ "op": "new", "project": 0, "agent": "", "model": "", "text": "say started on the phone" }))
        .await;
    let new_key = started["key"].as_str().expect("a new session").to_owned();
    assert_ne!(new_key, session.id);
    p.until("the new session listed", |_, m| {
        (m["ev"] == "sessions"
            && m["sessions"]
                .as_array()
                .is_some_and(|l| l.iter().any(|s| s["key"] == new_key.as_str())))
        .then_some(())
    })
    .await;

    // Renamed from the phone: the list follows.
    let renamed = p
        .call(json!({ "op": "rename", "key": session.id, "name": "From the phone" }))
        .await;
    assert_eq!(renamed["ok"], true, "{renamed}");
    p.until("the new title", |_, m| {
        (m["ev"] == "sessions"
            && m["sessions"].as_array().is_some_and(|l| {
                l.iter()
                    .any(|s| s["key"] == session.id.as_str() && s["title"] == "From the phone")
            }))
        .then_some(())
    })
    .await;

    // Something Harlo doesn't do from a phone says so.
    let unknown = p.call(json!({ "op": "wiki", "key": session.id })).await;
    assert!(unknown["error"].is_string(), "{unknown}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_a_project_starts_in_the_servers_home_folder() {
    let sandbox = Sandbox::start().await;
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    // The server's home is the sandbox's, not the home of the computer
    // Harlo runs on, which is this test's own.
    let home = sandbox.root().join("home").to_string_lossy().into_owned();
    let own = dirs::home_dir().map(|h| h.to_string_lossy().into_owned());
    assert_ne!(Some(&home), own.as_ref(), "the test's home is another");

    // Asked until Harlo has the server: before that there is nowhere to start.
    let mut started = Value::Null;
    for _ in 0..100 {
        started = p
            .call(json!({ "op": "new", "agent": "", "model": "", "text": "say started at home" }))
            .await;
        if started["key"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let key = started["key"]
        .as_str()
        .unwrap_or_else(|| panic!("a new session: {started}"))
        .to_owned();
    let session = sandbox.client().session(&key).await.expect("the session");
    assert_eq!(session.directory, home);
    // Shown as the home folder there, short.
    let row = listed(&mut p, &key).await;
    assert_eq!(row["where"], "~", "{row}");
    let project = sandbox
        .client()
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    let row = listed(&mut p, &project.id).await;
    assert_eq!(row["where"], sandbox.project_str().as_str(), "{row}");
}

/// The first row of the open session's `jobs` event that `pick` accepts.
async fn job_row(p: &mut TestPhone, what: &str, pick: impl Fn(&Value) -> bool) -> Value {
    p.until(what, |_, m| {
        (m["ev"] == "jobs")
            .then(|| m["items"].as_array()?.iter().find(|row| pick(row)).cloned())
            .flatten()
    })
    .await
}

/// Waits until the open session's `jobs` event has no rows.
async fn no_job_rows(p: &mut TestPhone, what: &str) {
    p.until(what, |_, m| {
        (m["ev"] == "jobs" && m["items"] == json!([])).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_moves_a_command_to_the_background_and_follows_a_goal() {
    let sandbox = Sandbox::start().await;
    // The goal's reviewer finds it blocked, so it pauses with a reason.
    std::fs::write(
        sandbox.root().join("scripts.json"),
        json!({ "<reviewer>": r#"{"verdict":"blocked","reason":"It needs the release date."}"# })
            .to_string(),
    )
    .expect("the reviewer's verdict");
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    client
        .set_permissions(&session.id, &[Rule::any("shell", Effect::Allow)])
        .await
        .expect("rules");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;
    let key = session.id.as_str();

    // Opened: nothing in the background, and what can be typed after "/".
    let opened = p.call(json!({ "op": "open", "key": key })).await;
    assert_eq!(opened["key"], key);
    no_job_rows(&mut p, "nothing in the background").await;
    let commands = p
        .until("the commands", |_, m| {
            (m["ev"] == "commands").then(|| m["commands"].clone())
        })
        .await;
    let names: Vec<&str> = commands
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["name"].as_str())
        .collect();
    assert!(names.contains(&"compact"), "{names:?}");
    assert!(names.contains(&"goal"), "{names:?}");

    // A command the agent waits for: the phone is told its call, sends it
    // to the background, and the turn goes on without it.
    let script = r#"tool shell {"command":"sleep 30"} ;; say moved on"#;
    let sent = p
        .call(json!({ "op": "send", "key": key, "text": script }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let call = p
        .until("a command under way", |_, m| {
            (m["ev"] == "jobs")
                .then(|| {
                    m["background"]
                        .as_str()
                        .filter(|c| !c.is_empty())
                        .map(str::to_owned)
                })
                .flatten()
        })
        .await;
    let moved = p
        .call(json!({ "op": "background", "key": key, "call": call }))
        .await;
    assert_eq!(moved["ok"], true, "{moved}");
    let row = job_row(&mut p, "the command in the background", |row| {
        row["title"] == "Command"
    })
    .await;
    assert_eq!(row["text"], "sleep 30");
    assert_eq!(row["note"], "In the background");
    assert_eq!(row["action"], "Stop");
    p.until("the turn going on", |phone, _| {
        phone.text().contains("markdown moved on").then_some(())
    })
    .await;

    // Stop, from its row.
    let stopped = p
        .call(json!({ "op": "jobAction", "key": key, "row": row["id"] }))
        .await;
    assert_eq!(stopped["ok"], true, "{stopped}");
    no_job_rows(&mut p, "the command stopped").await;
    let refused = p
        .call(json!({ "op": "jobAction", "key": key, "row": "something else" }))
        .await;
    assert!(refused["error"].is_string(), "{refused}");

    // A goal typed as the command it is: its row says where it stands and
    // offers the one thing to do next.
    let sent = p
        .call(json!({ "op": "send", "key": key, "text": "/goal Ship it" }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let paused = job_row(&mut p, "the goal paused", |row| row["note"] == "Paused").await;
    assert_eq!(paused["title"], "Goal");
    assert_eq!(paused["text"], "Ship it");
    assert_eq!(paused["detail"], "It needs the release date.");
    assert_eq!(paused["action"], "Resume");
    std::fs::remove_file(sandbox.root().join("scripts.json")).expect("met from now on");
    let resumed = p
        .call(json!({ "op": "jobAction", "key": key, "row": paused["id"] }))
        .await;
    assert_eq!(resumed["ok"], true, "{resumed}");
    let reached = job_row(&mut p, "the goal reached", |row| row["note"] == "Reached").await;
    assert_eq!(reached["action"], "Dismiss");
    let cleared = p
        .call(json!({ "op": "jobAction", "key": key, "row": reached["id"] }))
        .await;
    assert_eq!(cleared["ok"], true, "{cleared}");
    no_job_rows(&mut p, "the goal dismissed").await;
}

/// A small PNG, as a phone sends a photo: base64.
fn photo() -> String {
    use base64::Engine as _;
    // A 1x1 red pixel.
    const PNG: [u8; 69] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92, 0xef, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    base64::engine::general_purpose::STANDARD.encode(PNG)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_reads_an_edit_before_refusing_it_with_a_reason() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    client
        .set_permissions(&session.id, &[Rule::any("edit", Effect::Ask)])
        .await
        .expect("rules");
    std::fs::write(sandbox.project().join("e.txt"), "one\ntwo\n").expect("e.txt");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;
    let key = session.id.as_str();
    p.call(json!({ "op": "open", "key": key })).await;

    // The approval says what the agent wants, shows the change, and what
    // Allow always would cover.
    let script =
        r#"tool edit {"path":"e.txt","oldString":"two","newString":"three"} ;; say I left it"#;
    let sent = p
        .call(json!({ "op": "send", "key": key, "text": script }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let request = p
        .until("the approval", |_, m| {
            (m["ev"] == "request").then(|| m["request"].clone())
        })
        .await;
    assert_eq!(request["wants"], "edit a file");
    assert_eq!(request["detail"], "e.txt");
    let diff = request["diff"].as_str().unwrap_or_default();
    assert!(
        diff.contains("-two") && diff.contains("+three"),
        "{request}"
    );
    assert!(
        request["always"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Allow always applies to "),
        "{request}"
    );

    // Refused with a reason: the agent is told it and carries on.
    let answered = p
        .call(
            json!({ "op": "answer", "key": key, "requestId": request["id"],
                      "answer": { "value": "Deny", "reason": "Keep it at two." } }),
        )
        .await;
    assert_eq!(answered["ok"], true, "{answered}");
    p.until("the agent's answer", |phone, _| {
        phone.text().contains("markdown I left it").then_some(())
    })
    .await;
    let refused = p
        .rows
        .iter()
        .find(|r| r["kind"] == "tool")
        .expect("the edit's row")
        .clone();
    assert_eq!(refused["state"], "error");
    assert_eq!(refused["result"], "Declined");
    assert!(
        refused["error"]
            .as_str()
            .unwrap_or_default()
            .ends_with("said: Keep it at two."),
        "{refused}"
    );
    assert_eq!(
        std::fs::read_to_string(sandbox.project().join("e.txt")).expect("e.txt"),
        "one\ntwo\n"
    );
}

/// Photos go one at a time, ahead of their message: together they can be
/// more than a relay passes on in one piece.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_sends_photos_ahead_of_their_message() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    let features = p.ready["features"].as_array().expect("features");
    assert!(features.contains(&json!("uploads")), "{features:?}");
    listed(&mut p, &session.id).await;
    let key = session.id.as_str();
    p.call(json!({ "op": "open", "key": key })).await;

    let mut photos = Vec::new();
    for _ in 0..3 {
        let upload = json!({ "op": "upload", "data": photo(), "mimeType": "image/png" });
        let kept = p.call(upload).await;
        photos.push(json!({ "upload": kept["upload"].as_str().expect("an ID") }));
    }
    let refused = p
        .call(json!({ "op": "upload", "data": photo(), "mimeType": "text/html" }))
        .await;
    assert!(refused["error"].is_string(), "{refused}");
    let message = json!({ "op": "send", "key": key, "text": "say Nice.", "images": photos });
    let sent = p.call(message.clone()).await;
    assert_eq!(sent["ok"], true, "{sent}");
    let images = p
        .until("the message with its photos", |phone, _| {
            let row = phone.rows.iter().find(|r| r["kind"] == "user")?;
            Some(row["images"].as_array()?.len())
        })
        .await;
    assert_eq!(images, 3);

    // They're the message's now: sent again, it says what's missing.
    let again = p.call(message).await;
    assert_eq!(
        again["error"],
        "A photo got lost on the way. Send the message again."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_reads_a_script_and_gets_a_sessions_pictures() {
    let sandbox = Sandbox::start().await;
    // Scripts reach the session's own tools only where that's turned on.
    let config = sandbox.root().join("config/harlo/harlo.json");
    let mut settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config).expect("config")).expect("JSON");
    settings["experimental"]["scriptTools"] = true.into();
    std::fs::write(&config, settings.to_string()).expect("config");
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    client
        .set_permissions(
            &session.id,
            &[
                Rule::any("execute", Effect::Allow),
                Rule::any("read", Effect::Allow),
            ],
        )
        .await
        .expect("rules");
    std::fs::write(sandbox.project().join("e.txt"), "one\ntwo\n").expect("e.txt");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;
    let key = session.id.as_str();
    p.call(json!({ "op": "open", "key": key })).await;

    // A script: its row carries the code and the tools it called.
    let script = r#"tool execute {"code":"// Read the file\nconst t = await tools.project.read({path: 'e.txt'});\nreturn t.length;"} ;; say counted"#;
    let sent = p
        .call(json!({ "op": "send", "key": key, "text": script }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    p.until("the script's answer", |phone, _| {
        phone.text().contains("markdown counted").then_some(())
    })
    .await;
    // (The row's last words can reach the phone after the answer does.)
    let ran = p
        .until("the script's row, ended", |phone, _| {
            let row = phone.rows.iter().find(|r| r["tool"] == "execute")?;
            (row["result"] != "").then(|| row.clone())
        })
        .await;
    assert_eq!(ran["subtitle"], "Read the file");
    assert_eq!(ran["result"], "1 call");
    assert_eq!(
        ran["code"]["lines"][0],
        json!({ "f": "Called project.read" })
    );
    assert_eq!(
        ran["code"]["lines"][1],
        json!({ "n": "1", "h": "// Read the file" })
    );

    // A photo sent from the phone shows under its message, and is asked
    // for by the name its row gives it.
    let sent = p
        .call(json!({ "op": "send", "key": key, "text": "say seen",
                      "images": [{ "data": photo(), "mimeType": "image/png" }] }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    p.until("the answer about the photo", |phone, _| {
        phone.text().contains("markdown seen").then_some(())
    })
    .await;
    let named = p
        .rows
        .iter()
        .filter(|r| r["kind"] == "user")
        .find_map(|r| r["images"][0].as_str().map(str::to_owned))
        .expect("a picture under the message");
    for size in ["thumb", "screen"] {
        let picture = p
            .call(json!({ "op": "picture", "key": key, "path": named, "size": size }))
            .await;
        assert_eq!(picture["width"], 1, "{picture}");
        assert_eq!(picture["type"], "image/jpeg");
        assert_ne!(picture["data"].as_str().unwrap_or_default(), "");
    }
    let missing = p
        .call(
            json!({ "op": "picture", "key": key, "path": "00000000000000aa.png", "size": "thumb" }),
        )
        .await;
    assert!(missing["error"].is_string(), "{missing}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_is_shown_the_plans_limits_once_they_are_read() {
    let sandbox = Sandbox::start().await;
    let folder = tempfile::tempdir().expect("scratch folder");
    let claude = claude_stand_in::write(folder.path(), 42);
    let phone = phone_with(&sandbox, folder.path(), Some(claude)).await;
    let code = phone.offer().code;
    let mut p = connect(
        phone.address(),
        &Identity::generate(),
        &phone.public_key(),
        &code,
    )
    .await
    .expect("pairs");

    // Asked, Harlo answers at once with what it has: nothing yet.
    let first = p.call(json!({ "op": "limits" })).await;
    assert_eq!(first["here"]["accounts"], json!([]), "{first}");
    assert_eq!(first["hosts"], json!({}));

    // The reading follows as an event, and is what the next asking gets.
    let read = p
        .until("the limits", |_, message| {
            (message["ev"] == "limits").then(|| message.clone())
        })
        .await;
    let account = &read["here"]["accounts"][0];
    assert_eq!(account["provider"], "Claude");
    assert_eq!(account["plan"], "Max");
    assert_eq!(account["account"], "a@example.com");
    assert_eq!(
        account["windows"],
        json!([{ "label": "Session (5 h)", "usedFraction": 0.42,
                 "resetsAt": claude_stand_in::RESETS_AT_MS, "status": "ok" }])
    );
    let again = p.call(json!({ "op": "limits" })).await;
    assert_eq!(again["here"], read["here"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_claude_code_a_phone_is_shown_no_limits() {
    let sandbox = Sandbox::start().await;
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    let limits = p.call(json!({ "op": "limits" })).await;
    assert_eq!(limits["here"]["accounts"], json!([]), "{limits}");
}

/// The rows beside session `key`'s conversation, once `pick` takes them.
async fn job_rows<T>(
    p: &mut TestPhone,
    what: &str,
    key: &str,
    mut pick: impl FnMut(&[Value]) -> Option<T>,
) -> T {
    p.until(what, |_, m| {
        if m["ev"] != "jobs" || m["key"] != key {
            return None;
        }
        pick(m["items"].as_array().map_or(&[], Vec::as_slice))
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_asks_a_side_question_and_runs_a_command_of_its_own() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;
    let key = session.id.as_str();
    p.call(json!({ "op": "open", "key": key })).await;
    let commands = p
        .until("the commands", |_, m| {
            (m["ev"] == "commands").then(|| m["commands"].clone())
        })
        .await;
    assert!(
        commands
            .as_array()
            .is_some_and(|list| list.iter().any(|c| c["name"] == "btw")),
        "{commands}"
    );

    // A side question is a row beside the conversation: asked, then
    // answered, and gone once dismissed. The conversation gets nothing.
    let none = p
        .call(json!({ "op": "send", "key": key, "text": "/btw " }))
        .await;
    assert_eq!(none["error"], "Add a question after /btw.", "{none}");
    let sent = p
        .call(json!({ "op": "send", "key": key, "text": "/btw say Port **7872**." }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let answered = job_rows(&mut p, "the answer", key, |items| {
        items
            .iter()
            .find(|row| row["title"] == "Side question" && row["working"] == false)
            .cloned()
    })
    .await;
    assert_eq!(answered["text"], "say Port **7872**.");
    assert_eq!(answered["detail"], "Port **7872**.");
    assert_eq!(answered["note"], "Answered");
    assert_eq!(answered["action"], "Dismiss");
    assert!(
        !p.text().contains("7872"),
        "nothing joins the conversation: {}",
        p.text()
    );
    let dismissed = p
        .call(json!({ "op": "jobAction", "key": key, "row": answered["id"] }))
        .await;
    assert_eq!(dismissed["ok"], true, "{dismissed}");
    job_rows(&mut p, "the row gone", key, |items| {
        items.is_empty().then_some(())
    })
    .await;

    // A first message can't be one: there is no conversation to ask about.
    let first = p
        .call(json!({ "op": "new", "project": 0, "text": "/btw why?" }))
        .await;
    assert!(
        first["error"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Open a session first"),
        "{first}"
    );

    // `!` runs the rest as the person's own command, with no model: its
    // output joins the conversation.
    let ran = p
        .call(json!({ "op": "send", "key": key, "text": "!echo from-the-phone > made.txt; cat made.txt" }))
        .await;
    assert_eq!(ran["ok"], true, "{ran}");
    let row = p
        .until("the command, ended", |phone, _| {
            let row = phone.rows.iter().find(|r| r["tool"] == "shell")?;
            (row["state"] == "done").then(|| row.clone())
        })
        .await;
    assert_eq!(row["text"], "from-the-phone\n", "{row}");
    assert_eq!(
        std::fs::read_to_string(sandbox.project().join("made.txt")).expect("made.txt"),
        "from-the-phone\n"
    );
    let asked = std::fs::read_to_string(sandbox.root().join("model.jsonl")).unwrap_or_default();
    assert!(
        !asked.contains("echo from-the-phone"),
        "no model was asked to run it"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_opens_a_subagents_own_session_from_its_card() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;
    let key = session.id.as_str();
    p.call(json!({ "op": "open", "key": key })).await;

    let call = r#"{"agent":"explore","description":"Find the file","prompt":"say Found a.txt."}"#;
    let script = format!("tool subagent {call} ;; say Parent done.");
    let sent = p
        .call(json!({ "op": "send", "key": key, "text": script }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    // (What was typed holds the answers' words too: only a reply counts.)
    let replied = |phone: &TestPhone, words: &str| {
        phone.rows.iter().any(|r| {
            r["kind"] == "markdown" && r["text"].as_str().is_some_and(|t| t.contains(words))
        })
    };
    p.until("the parent's answer", |phone, _| {
        replied(phone, "Parent done.").then_some(())
    })
    .await;

    // The card names the session the subagent worked in.
    let card = p
        .rows
        .iter()
        .find(|r| r["title"] == "Subagent: explore")
        .expect("the subagent's card")
        .clone();
    assert_eq!(card["subtitle"], "Find the file");
    let child = card["child"].as_str().unwrap_or_default().to_owned();
    assert!(!child.is_empty() && child != key, "{card}");

    // Opened by that, it shows what the subagent was asked and said.
    let opened = p.call(json!({ "op": "open", "key": child })).await;
    assert_eq!(opened["key"], child.as_str(), "{opened}");
    p.until("the subagent's answer", |phone, _| {
        replied(phone, "Found a.txt.").then_some(())
    })
    .await;
}

/// Runs git in `dir` with no one's own git settings.
fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("git")
        .success();
    assert!(ok, "git {args:?}");
}

/// The plugin "studio"'s repository: a panel showing a picture and a video
/// from the folder it's drawn for, and an action that answers with a view.
fn studio(sandbox: &Sandbox) -> std::path::PathBuf {
    let repo = sandbox.root().join("repos/studio");
    std::fs::create_dir_all(&repo).expect("folders");
    std::fs::write(
        repo.join("plugin.json"),
        r#"{ "name": "studio",
             "panels": [{ "name": "outputs", "title": "Outputs", "icon": "images" }] }"#,
    )
    .expect("the manifest");
    std::fs::write(
        repo.join("plugin.js"),
        r#"
harlo.panel("outputs", (ctx) => [
  { type: "heading", text: "Latest" },
  { type: "image", src: `${ctx.directory}/red.png`, alt: "Red" },
  { type: "video", src: `${ctx.directory}/clip.mp4`, caption: "A clip", autoplay: true },
  { type: "button", label: "Again", action: "again", args: { seed: 7 } },
]);
harlo.action("again", (args) => ({ type: "text", text: `Queued seed ${args.seed}.`, tone: "good" }));
"#,
    )
    .expect("its code");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

/// The bytes of a `media` reply.
fn media_bytes(reply: &Value) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(reply["data"].as_str().unwrap_or_default())
        .expect("base64")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_draws_a_plugins_panel_with_its_pictures_and_videos() {
    use base64::Engine as _;
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let repo = studio(&sandbox);
    client
        .add_plugin(&repo.to_string_lossy(), None)
        .await
        .expect("added");
    client.approve_plugin("studio").await.expect("allowed");
    let png = base64::engine::general_purpose::STANDARD
        .decode(photo())
        .expect("a PNG");
    std::fs::write(sandbox.project().join("red.png"), png).expect("red.png");
    // More than two of the pieces a phone gets at once.
    let clip: Vec<u8> = (0..1_200_000_u32)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    std::fs::write(sandbox.project().join("clip.mp4"), &clip).expect("clip.mp4");
    let session = client
        .create_session(&sandbox.project_str())
        .await
        .expect("session");
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;
    let key = session.id.as_str();

    let panels = p.call(json!({ "op": "panels", "key": key })).await;
    assert_eq!(
        panels["panels"],
        json!([{ "plugin": "studio", "name": "outputs", "title": "Outputs",
                 "icon": "images", "refresh": null }]),
        "{panels}"
    );

    let drawn = p
        .call(json!({ "op": "panel", "key": key, "plugin": "studio", "panel": "outputs" }))
        .await;
    // (The server gives a list of parts as one stack.)
    let view = &drawn["view"][0]["children"];
    assert_eq!(
        view[0],
        json!({ "type": "heading", "text": "Latest" }),
        "{drawn}"
    );
    assert_eq!(view[1]["type"], "image");
    assert_eq!(view[2]["type"], "video");
    assert_eq!(view[2]["muted"], true);
    assert_eq!(view[3]["action"], "again");

    // Its picture, fitted to a phone.
    let src = view[1]["src"].as_str().expect("a picture's source");
    let picture = p
        .call(json!({ "op": "viewPicture", "key": key, "plugin": "studio", "src": src, "size": "thumb" }))
        .await;
    assert_eq!(picture["width"], 1, "{picture}");
    assert_ne!(picture["data"].as_str().unwrap_or_default(), "");

    // Its video, a piece at a time, as the plugin's or as a folder's file.
    let src = view[2]["src"].as_str().expect("a video's source");
    let first = p
        .call(json!({ "op": "media", "key": key, "plugin": "studio", "src": src, "from": 0 }))
        .await;
    assert_eq!(first["total"], 1_200_000, "{}", first["error"]);
    assert_eq!(first["type"], "video/mp4");
    assert_eq!(media_bytes(&first), clip[..512 * 1024]);
    let last = p
        .call(json!({ "op": "media", "key": key, "path": "clip.mp4", "from": 1_199_990 }))
        .await;
    assert_eq!(media_bytes(&last), clip[1_199_990..], "{}", last["error"]);
    let outside = p
        .call(json!({ "op": "media", "key": key, "plugin": "studio", "src": "/etc/hostname", "from": 0 }))
        .await;
    assert!(outside["error"].is_string(), "{outside}");

    // Its button's action answers with a view.
    let done = p
        .call(json!({ "op": "viewAction", "key": key, "plugin": "studio",
                      "action": "again", "args": { "seed": 7 } }))
        .await;
    assert_eq!(
        done["view"],
        json!([{ "type": "text", "text": "Queued seed 7.", "tone": "good", "mono": false }]),
        "{done}"
    );
}

/// A stand-in Claude Code: it lists Opus, and answers a message at once,
/// saying at the end of the turn how large Opus's context window is.
const CLAUDE_TURN: &str = r#"#!/usr/bin/env python3
import json, sys
def say(v):
    print(json.dumps(v), flush=True)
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
    say({"type": "system", "subtype": "init", "session_id": "cc-1"})
    say({"type": "assistant", "message": {"id": "m1", "content": [
        {"type": "text", "text": "hello"}],
        "usage": {"input_tokens": 40, "cache_read_input_tokens": 900, "output_tokens": 2}}})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "cc-1",
         "result": "done", "modelUsage": {"claude-opus": {"inputTokens": 40,
             "cacheReadInputTokens": 900, "contextWindow": 1000000}}})
    break
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_sessions_context_bar_gets_the_window_its_turn_reports() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = scratch.path().join("claude");
    std::fs::write(&claude, CLAUDE_TURN).expect("stand-in");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let sandbox = Sandbox::start_with_env(vec![(
        "HARLO_CLAUDE_PATH".to_owned(),
        claude.to_string_lossy().into_owned(),
    )])
    .await;
    let client = sandbox.client();
    let project = sandbox.project_str();
    client
        .connect_external("claude-agent", "claude-login")
        .await
        .expect("connected");
    let mut offered = false;
    for _ in 0..200 {
        let models = client.models(&project).await.expect("models");
        offered = models.iter().any(|m| m.provider_id == "claude-agent");
        if offered {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(offered, "Claude Code's models are offered");
    let session = client.create_session(&project).await.expect("session");
    let opus = harlo_client::ModelRef {
        provider_id: "claude-agent".into(),
        id: "opus".into(),
        variant: None,
    };
    client.set_model(&session.id, &opus).await.expect("model");

    // Opened before any turn: Claude Code hasn't said how large Opus's
    // window is, so there's no bar yet.
    let folder = tempfile::tempdir().expect("scratch folder");
    let (_phone, mut p) = paired(&sandbox, folder.path()).await;
    listed(&mut p, &session.id).await;
    p.call(json!({ "op": "open", "key": session.id })).await;
    let first = p
        .until("its numbers", |_, m| (m["ev"] == "meta").then(|| m.clone()))
        .await;
    assert_eq!(first["contextWindow"], 0);

    // Its turn ends saying, and the open session's bar gets it.
    let sent = p
        .call(json!({ "op": "send", "key": session.id, "text": "hi" }))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let filled = p
        .until("the window", |_, m| {
            (m["ev"] == "meta" && m["contextWindow"] == 1_000_000).then(|| m.clone())
        })
        .await;
    assert!(
        filled["contextTokens"].as_u64().unwrap_or(0) > 0,
        "{filled}"
    );
}
