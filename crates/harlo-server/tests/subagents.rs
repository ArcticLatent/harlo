//! Subagents: a `subagent` call starts a child session in the background;
//! when the child finishes, its answer comes back to the parent, which
//! runs on it. A follow-up with the child's ID goes to the same child.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::Duration;

use harlo_client::{Delivery, EventKind, Message, Prompt};
use support::{Sandbox, until};

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_works_in_a_child_and_reports_back() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let mut events = client.events().await.expect("events");
    let session = client.create_session(&folder).await.expect("session");
    let call = r#"{"agent":"explore","description":"Find the file","prompt":"say Found a.txt."}"#;
    client
        .prompt(
            &session.id,
            &Prompt::new(
                format!("tool subagent {call} ;; say Parent done."),
                Delivery::Queue,
            ),
        )
        .await
        .expect("prompt");

    let child = until(&mut events, |kind| match kind {
        EventKind::JobUpdated(job) => match job.kind {
            harlo_client::JobKind::Subagent { child, .. } => Some(child),
            _ => None,
        },
        _ => None,
    })
    .await;

    // The parent gets the child's answer and answers it in turn.
    let mut report = None;
    for _ in 0..100 {
        let messages = client.messages(&session.id).await.expect("messages");
        report = messages.iter().find_map(|m| match m {
            Message::Report { report, .. } => Some(report.clone()),
            _ => None,
        });
        let answered = messages
            .iter()
            .rev()
            .take_while(|m| !matches!(m, Message::Report { .. }))
            .any(|m| matches!(m, Message::Assistant { .. }));
        if report.is_some() && answered {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let report = report.expect("the child's answer reached the parent");
    assert_eq!(report.child, child);
    assert_eq!(report.state, "completed");
    assert_eq!(report.agent, "Explore");
    assert_eq!(report.task, "Find the file");
    assert!(report.text.contains("Found a.txt."), "{}", report.text);

    let made = client.session(&child).await.expect("the child");
    assert_eq!(made.parent_id.as_deref(), Some(session.id.as_str()));
    assert_eq!(made.title.as_deref(), Some("Find the file"));

    // The child ran as Explore, which may not start subagents of its own.
    let requests = support::turn_requests(sandbox.dir.path());
    let child_request = requests
        .iter()
        .find(|r| {
            r["messages"]
                .to_string()
                .contains("another session handed you")
        })
        .expect("the child's request");
    let tools = child_request["tools"].to_string();
    assert!(!tools.contains("\"subagent\""), "{tools}");
    assert!(
        child_request["messages"][0]["content"]
            .as_str()
            .is_some_and(|s| s.contains("You search and explain code"))
    );

    // A follow-up goes to the same child.
    let follow = format!(
        r#"{{"agent":"explore","description":"Again","prompt":"say Still here.","sessionID":"{child}"}}"#
    );
    client
        .prompt(
            &session.id,
            &Prompt::new(format!("tool subagent {follow}"), Delivery::Queue),
        )
        .await
        .expect("prompt");
    for _ in 0..100 {
        let messages = client.messages(&child).await.expect("child messages");
        if messages
            .iter()
            .any(|m| matches!(m, Message::User { text, .. } if text == "say Still here."))
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the follow-up never reached the child");
}

/// Every `subagent` call in session `id`'s steps: whether it started a
/// child, and what it said.
async fn subagent_calls(sandbox: &Sandbox, id: &str) -> Vec<(bool, String)> {
    let listed: serde_json::Value = reqwest::Client::new()
        .get(format!("{}/api/session/{id}/message", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password))
        .send()
        .await
        .expect("messages")
        .json()
        .await
        .expect("JSON");
    listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .filter(|part| part["type"] == "tool" && part["name"] == "subagent")
        .filter(|part| part["state"]["status"] != "running")
        .map(|part| {
            (
                part["state"]["status"] == "completed",
                part["state"].to_string(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_runs_so_many_subagents_at_once_and_no_more() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let session = client.create_session(&folder).await.expect("session");
    // Nine at once. Each asks to run a command and waits for leave, so
    // all are still running when the last is asked for.
    let call = serde_json::json!({
        "agent": "general", "description": "Look",
        "prompt": r#"tool shell {"command":"true"}"#,
    });
    let step = vec![format!("tool subagent {call}"); 9].join(" | ");
    client
        .prompt(
            &session.id,
            &Prompt::new(format!("{step} ;; say Parent done."), Delivery::Queue),
        )
        .await
        .expect("prompt");
    let mut calls = Vec::new();
    for _ in 0..200 {
        calls = subagent_calls(&sandbox, &session.id).await;
        if calls.len() == 9 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let started = calls.iter().filter(|(started, _)| *started).count();
    assert_eq!((calls.len(), started), (9, 8), "{calls:?}");
    let (_, refused) = calls.iter().find(|(started, _)| !started).expect("refused");
    assert!(refused.contains("the most at once"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagents_subagent_starts_none_of_its_own() {
    let sandbox = Sandbox::start().await;
    // An agent from the configuration, which nothing stops from handing
    // tasks on.
    let agents = sandbox.project().join(".harlo/agents");
    std::fs::create_dir_all(&agents).expect("agents");
    std::fs::write(
        agents.join("nester.md"),
        "---\ndescription: Hands tasks on\nmode: subagent\n---\nHand the task on.\n",
    )
    .expect("agent");
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let mut events = client.events().await.expect("events");
    let session = client.create_session(&folder).await.expect("session");
    // Each hands the same task on: the session, its subagent, and that
    // one's subagent, which is refused.
    let hand_on = |prompt: &str| {
        let call = serde_json::json!({ "agent": "nester", "description": "On", "prompt": prompt });
        format!("tool subagent {call}")
    };
    let script = hand_on(&hand_on(&hand_on("say Never reached.")));
    client
        .prompt(&session.id, &Prompt::new(script, Delivery::Queue))
        .await
        .expect("prompt");

    let mut children = Vec::new();
    while children.len() < 2 {
        let child = until(&mut events, |kind| match kind {
            EventKind::JobUpdated(job) => match job.kind {
                harlo_client::JobKind::Subagent { child, .. } => Some(child),
                _ => None,
            },
            _ => None,
        })
        .await;
        if !children.contains(&child) {
            children.push(child);
        }
    }
    let mut calls = Vec::new();
    for _ in 0..200 {
        calls = subagent_calls(&sandbox, &children[1]).await;
        if !calls.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let [(started, said)] = calls.as_slice() else {
        panic!("one call by the subagent's subagent: {calls:?}");
    };
    assert!(!started, "{said}");
    assert!(said.contains("start none of their own"), "{said}");
}

/// Changes the sandbox's own config as `change` says.
fn configure(sandbox: &Sandbox, change: impl FnOnce(&mut serde_json::Value)) {
    let path = sandbox.dir.path().join("config/harlo/harlo.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("config")).expect("JSON");
    change(&mut config);
    std::fs::write(&path, config.to_string()).expect("config");
}

/// The model each child of a session ran on, by the words its task ended
/// with, once all of `tasks` have been asked of a model.
async fn models_of(sandbox: &Sandbox, tasks: &[&str]) -> Vec<String> {
    for _ in 0..200 {
        let requests = support::turn_requests(sandbox.dir.path());
        let models: Vec<String> = tasks
            .iter()
            .filter_map(|task| {
                requests
                    .iter()
                    .find(|r| {
                        let said = r["messages"].to_string();
                        said.contains("another session handed you") && said.contains(task)
                    })
                    .and_then(|r| r["model"].as_str().map(str::to_owned))
            })
            .collect();
        if models.len() == tasks.len() {
            return models;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the children never asked a model");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_is_handed_to_the_small_model_when_there_is_one() {
    let sandbox = Sandbox::start().await;
    configure(&sandbox, |config| {
        config["small_model"] = "fake/fake-small".into();
        config["providers"]["fake"]["models"]["fake-small"] =
            serde_json::json!({ "name": "Fake Small" });
    });
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let session = client.create_session(&folder).await.expect("session");
    // A search, a task of several steps, and a search the call names a
    // model for.
    let hand = |agent: &str, prompt: &str, model: Option<&str>| {
        let mut call =
            serde_json::json!({ "agent": agent, "description": "Look", "prompt": prompt });
        if let Some(model) = model {
            call["model"] = model.into();
        }
        format!("tool subagent {call}")
    };
    let script = [
        hand("explore", "say Searched.", None),
        hand("general", "say Worked.", None),
        hand("explore", "say Named.", Some("fake/fake-coder")),
    ]
    .join(" | ");
    client
        .prompt(
            &session.id,
            &Prompt::new(format!("{script} ;; say Parent done."), Delivery::Queue),
        )
        .await
        .expect("prompt");
    let models = models_of(&sandbox, &["say Searched.", "say Worked.", "say Named."]).await;
    assert_eq!(models, ["fake-small", "fake-coder", "fake-coder"]);
}

/// The models subagents of a new session ran on, each handed the task of
/// that name: a search, a task of several steps, and one whose call names
/// a model.
async fn models_handed(sandbox: &Sandbox) -> Vec<String> {
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let session = client.create_session(&folder).await.expect("session");
    let hand = |agent: &str, prompt: &str, model: Option<&str>| {
        let mut call =
            serde_json::json!({ "agent": agent, "description": "Look", "prompt": prompt });
        if let Some(model) = model {
            call["model"] = model.into();
        }
        format!("tool subagent {call}")
    };
    let script = [
        hand("explore", "say Searched.", None),
        hand("general", "say Worked.", None),
        hand("general", "say Named.", Some("fake/fake-coder")),
    ]
    .join(" | ");
    client
        .prompt(
            &session.id,
            &Prompt::new(format!("{script} ;; say Parent done."), Delivery::Queue),
        )
        .await
        .expect("prompt");
    models_of(sandbox, &["say Searched.", "say Worked.", "say Named."]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_runs_on_the_model_for_subagents_when_nothing_names_another() {
    let sandbox = Sandbox::start().await;
    configure(&sandbox, |config| {
        config["subagent_model"] = "fake/fake-helper".into();
        config["small_model"] = "fake/fake-small".into();
        config["providers"]["fake"]["models"]["fake-helper"] =
            serde_json::json!({ "name": "Fake Helper" });
        config["providers"]["fake"]["models"]["fake-small"] =
            serde_json::json!({ "name": "Fake Small" });
    });
    // A search still goes to the small model, and a call's own model wins.
    assert_eq!(
        models_handed(&sandbox).await,
        ["fake-small", "fake-helper", "fake-coder"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_for_subagents_dearer_than_the_sessions_is_left_aside() {
    let sandbox = Sandbox::start().await;
    configure(&sandbox, |config| {
        config["subagent_model"] = "fake/fake-helper".into();
        config["providers"]["fake"]["models"]["fake-helper"] =
            serde_json::json!({ "name": "Fake Helper", "cost": { "input": 5, "output": 25 } });
        config["providers"]["fake"]["models"]["fake-coder"]["cost"] =
            serde_json::json!({ "input": 1, "output": 5 });
    });
    assert_eq!(
        models_handed(&sandbox).await,
        ["fake-coder", "fake-coder", "fake-coder"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_runs_on_the_sessions_model_without_a_small_one() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let session = client.create_session(&folder).await.expect("session");
    let call = r#"{"agent":"explore","description":"Look","prompt":"say Searched."}"#;
    client
        .prompt(
            &session.id,
            &Prompt::new(
                format!("tool subagent {call} ;; say Parent done."),
                Delivery::Queue,
            ),
        )
        .await
        .expect("prompt");
    assert_eq!(
        models_of(&sandbox, &["say Searched."]).await,
        ["fake-coder"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_inherits_unattended_and_loses_it_on_the_next_turn_after_revocation() {
    use harlo_client::{Effect, Rule};

    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project();
    let session = client
        .create_session(folder.to_str().expect("utf-8"))
        .await
        .expect("session");
    let call = serde_json::json!({
        "agent":"explore", "description":"Check the scratch project",
        "prompt": r#"tool shell {"command":"printf inherited"}"#,
    });
    client
        .set_permissions(&session.id, &[Rule::any("unattended", Effect::Allow)])
        .await
        .expect("unattended");
    let mut events = client.events().await.expect("events");
    client
        .prompt(
            &session.id,
            &Prompt::new(
                format!("tool subagent {call} ;; say Parent done."),
                Delivery::Queue,
            ),
        )
        .await
        .expect("prompt");
    let child = until(&mut events, |kind| {
        assert!(
            !matches!(kind, EventKind::PermissionAsked(_)),
            "unexpected approval"
        );
        match kind {
            EventKind::Done {
                session_id,
                outcome,
            } if session_id != session.id => {
                assert_eq!(outcome, "succeeded");
                Some(session_id)
            }
            _ => None,
        }
    })
    .await;
    assert_eq!(client.session(&child).await.expect("child").permissions, []);
    let messages = client.messages(&child).await.expect("messages");
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::Assistant { parts, .. }
        if parts.iter().any(|part| matches!(part, harlo_client::Part::Tool(tool)
            if tool.name == "shell" && tool.status == harlo_client::ToolStatus::Completed)))),
        "{messages:?}"
    );

    client
        .set_permissions(&session.id, &[])
        .await
        .expect("revoke unattended");
    client
        .prompt(
            &child,
            &Prompt::new(
                r#"tool shell {"command":"printf ordinary"}"#,
                Delivery::Queue,
            ),
        )
        .await
        .expect("child follow-up");
    let asked = until(&mut events, |kind| match kind {
        EventKind::PermissionAsked(p) => Some(*p),
        _ => None,
    })
    .await;
    assert_eq!(asked.session_id, child);
    assert_eq!(asked.action, "shell");
    client
        .reply_permission(&child, &asked.id, harlo_client::PermissionReply::Once, None)
        .await
        .expect("settle the scratch run");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_asks_and_is_refused_where_its_parent_is() {
    use harlo_client::{Effect, Rule};

    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let folder = sandbox.project();
    let write = r#"tool write {"path":"made.txt","content":"x"}"#;
    let call = serde_json::json!({ "agent": "general", "description": "Write", "prompt": write });
    let script = format!("tool subagent {call} ;; say Parent done.");
    let deny = Rule::any("edit", Effect::Deny);
    let modes: [(&[Rule], bool, bool); 3] = [
        // (Its rules, whether the subagent's edit asks, whether it's made.)
        (&[], false, true),
        (
            &[
                Rule::any("edit", Effect::Ask),
                Rule::any("shell", Effect::Ask),
            ],
            true,
            false,
        ),
        // What lets the parent through isn't passed on.
        (&[Rule::any("shell", Effect::Allow), deny], false, false),
    ];
    // The parents so far: each goes on once its subagent has reported.
    let mut parents = Vec::new();
    for (rules, asks, made) in modes {
        let session = client
            .create_session(folder.to_str().expect("utf-8"))
            .await
            .expect("session");
        client
            .set_permissions(&session.id, rules)
            .await
            .expect("rules");
        parents.push(session.id.clone());
        let mut events = client.events().await.expect("events");
        client
            .prompt(&session.id, &Prompt::new(script.clone(), Delivery::Queue))
            .await
            .expect("prompt");
        let (child, asked) = until(&mut events, |kind| match kind {
            EventKind::PermissionAsked(p) => Some((p.session_id.clone(), Some(p.id.clone()))),
            EventKind::Done { session_id, .. } if !parents.contains(&session_id) => {
                Some((session_id, None))
            }
            _ => None,
        })
        .await;
        assert_ne!(child, session.id);
        assert_eq!(asked.is_some(), asks, "{rules:?}");
        if let Some(ask) = asked {
            let no = harlo_client::PermissionReply::Reject;
            client
                .reply_permission(&child, &ask, no, None)
                .await
                .expect("reply");
            until(&mut events, |kind| match kind {
                EventKind::Done { session_id, .. } if session_id == child => Some(()),
                _ => None,
            })
            .await;
        }
        assert_eq!(folder.join("made.txt").exists(), made, "{rules:?}");
        let _ = std::fs::remove_file(folder.join("made.txt"));
    }
}
