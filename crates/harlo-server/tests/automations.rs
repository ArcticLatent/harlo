//! Schedule previews and the transcript links of scheduled prompt runs.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::{Duration, Instant};

use harlo_client::{
    Answer, Automation, AutomationTrigger, Client, Message, NewAction, NewAutomation, ScheduledRun,
    ScheduledRunStatus,
};
use jiff::Timestamp;
use support::Sandbox;

const QUESTION: &str = r#"tool question {"questions":[{"question":"Continue?","options":[{"label":"Yes"},{"label":"No"}]}]} ;; say Done."#;
const PROVIDER_ERROR: &str = "scheduled provider refused";

#[tokio::test]
async fn preview_interprets_timing_without_creating_an_automation() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let timing = client
        .preview_schedule(
            &AutomationTrigger::At("2099-07-15T09:30".into()),
            Some("America/New_York"),
        )
        .await
        .expect("wall-clock preview");
    let expected: Timestamp = "2099-07-15T13:30:00Z".parse().expect("UTC instant");
    assert_eq!(timing.time_zone, "America/New_York");
    assert_eq!(timing.next_due_at, expected.as_millisecond());

    let before = Timestamp::now().as_millisecond();
    let timing = client
        .preview_schedule(&AutomationTrigger::Every("90 seconds".into()), Some("UTC"))
        .await
        .expect("interval preview");
    let after = Timestamp::now().as_millisecond();
    assert!((before + 90_000..=after + 90_000).contains(&timing.next_due_at));

    let before = Timestamp::now().as_millisecond();
    let timing = client
        .preview_schedule(&AutomationTrigger::Cron("* * * * *".into()), Some("UTC"))
        .await
        .expect("cron preview");
    let after = Timestamp::now().as_millisecond();
    assert!((before..=after + 60_000).contains(&timing.next_due_at));
    assert_eq!(timing.next_due_at % 60_000, 0);
    assert_eq!(
        client.automations().await.expect("automation list"),
        [] as [Automation; 0]
    );
}

#[tokio::test]
async fn preview_rejects_invalid_or_unsupported_triggers() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let cases = [
        (
            AutomationTrigger::At("2000-01-01T00:00:00Z".into()),
            "UTC",
            "has passed",
        ),
        (
            AutomationTrigger::Every("59 seconds".into()),
            "UTC",
            "at least 1 minute",
        ),
        (
            AutomationTrigger::Cron("not cron".into()),
            "UTC",
            "isn't a cron schedule",
        ),
        (
            AutomationTrigger::At("in 2 minutes".into()),
            "Mars/Olympus_Mons",
            "Unknown time zone",
        ),
        (
            AutomationTrigger::Event {
                server: "fake".into(),
                event: "changed".into(),
            },
            "UTC",
            "Event triggers aren't available",
        ),
    ];
    for (trigger, zone, expected) in cases {
        let error = client
            .preview_schedule(&trigger, Some(zone))
            .await
            .expect_err("invalid trigger");
        assert_eq!(error.http_status(), Some(400), "{trigger:?}: {error}");
        assert!(
            error.server_message().is_some_and(|m| m.contains(expected)),
            "{trigger:?}: {error}"
        );
    }
}

#[tokio::test]
async fn recurring_prompt_runs_own_distinct_turns_and_transcript_messages() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("UTF-8 path"))
        .await
        .expect("session");
    // Use seconds in cron so two occurrences can queue while the first is blocked.
    let automation = schedule(
        &client,
        &session.id,
        AutomationTrigger::Cron("*/3 * * * * *".into()),
        QUESTION,
    )
    .await;

    // Releasing the first must not batch the next two into a single turn.
    wait_runs(&client, &automation.id, |rows| {
        rows.len() >= 3
            && rows
                .last()
                .is_some_and(|r| r.status == ScheduledRunStatus::Blocked)
    })
    .await;
    client
        .pause_automation(&automation.id)
        .await
        .expect("pause");
    let initial = client.scheduled_runs(&automation.id).await.expect("runs");
    let (first, queued) = initial.split_last().expect("first occurrence");
    assert_eq!(first.status, ScheduledRunStatus::Blocked, "{initial:?}");
    for row in queued {
        assert_eq!(row.status, ScheduledRunStatus::Queued, "{row:?}");
        assert_eq!(
            row.message_id, None,
            "queued prompt isn't in the transcript"
        );
    }

    for expected in initial.iter().rev() {
        wait_runs(&client, &automation.id, |rows| {
            rows.iter()
                .any(|r| r.id == expected.id && r.status == ScheduledRunStatus::Blocked)
        })
        .await;
        let forms = client.forms(&session.id).await.expect("forms");
        let [form] = forms.as_slice() else {
            panic!("expected one question, got {forms:?}");
        };
        let answer = (form.fields[0].key.clone(), Answer::Text("Yes".into()));
        client
            .reply_form(&session.id, &form.id, &[answer])
            .await
            .expect("answer");
    }
    let completed = wait_runs(&client, &automation.id, |rows| {
        rows.len() == initial.len()
            && rows
                .iter()
                .all(|r| r.status == ScheduledRunStatus::Succeeded)
    })
    .await;
    assert!(
        completed
            .windows(2)
            .all(|pair| pair[0].due_at > pair[1].due_at)
    );
    assert_eq!(
        completed.last().expect("first run").message_id,
        first.message_id
    );

    // Observe the whole timeline in order: each exact prompt ID must be followed
    // by its own turn end, even though the prompt text is identical each time.
    let messages = client.messages(&session.id).await.expect("transcript");
    let mut turns = messages
        .iter()
        .filter(|m| matches!(m, Message::User { .. } | Message::Idle { .. }));
    for (run, earlier) in completed.iter().zip(&initial).rev() {
        assert_eq!(run.id, earlier.id);
        assert_eq!(run.session_id, session.id);
        assert_eq!(run.automation_id, automation.id);
        assert!(run.fired_at >= run.due_at, "{run:?}");
        let id = run.message_id.as_deref().expect("linked prompt");
        assert_ne!(run.id, id, "the run ID isn't the transcript ID");
        let prompt = turns.next();
        assert!(
            matches!(prompt, Some(Message::User { id: actual, text, .. }) if actual == id && text == QUESTION),
            "run {run:?} linked to {prompt:?}"
        );
        let end = turns.next();
        assert!(
            matches!(end, Some(Message::Idle { outcome, .. }) if outcome == "succeeded"),
            "expected a turn end after {id}, got {end:?}"
        );
    }
    assert!(
        turns.next().is_none(),
        "unexpected extra turn: {messages:?}"
    );
}

#[tokio::test]
async fn a_failed_turn_keeps_its_error_and_transcript_link() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("UTF-8 path"))
        .await
        .expect("session");
    let prompt = format!("fail 400 {PROVIDER_ERROR}");
    let automation = schedule(
        &client,
        &session.id,
        AutomationTrigger::At("in 1 second".into()),
        &prompt,
    )
    .await;
    let rows = wait_runs(&client, &automation.id, |rows| {
        rows.iter().any(|r| r.status == ScheduledRunStatus::Failed)
    })
    .await;
    let [run] = rows.as_slice() else {
        panic!("expected one failed occurrence, got {rows:?}");
    };
    assert_eq!(run.session_id, session.id);
    assert!(
        run.detail
            .as_deref()
            .is_some_and(|d| d.contains(PROVIDER_ERROR)),
        "{run:?}"
    );
    let id = run.message_id.as_deref().expect("linked failed prompt");
    let messages = client.messages(&session.id).await.expect("transcript");
    assert!(messages.iter().any(|m| matches!(m, Message::User { id: actual, text, .. } if actual == id && text == &prompt)), "run {run:?}, transcript {messages:?}");
    assert!(
        matches!(messages.last(), Some(Message::Idle { outcome, .. }) if outcome == "failed"),
        "{messages:?}"
    );
}

/// A session made for a schedule waits in the archive, out of the lists,
/// and its first run brings it back with the prompt in it.
#[tokio::test]
async fn a_scheduled_run_brings_its_archived_session_back() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("UTF-8 path"))
        .await
        .expect("session");
    client
        .set_archived(&session.id, true)
        .await
        .expect("archived");
    let listed = |sessions: &[harlo_client::Session]| sessions.iter().any(|s| s.id == session.id);
    assert!(!listed(&client.root_sessions().await.expect("sessions")));
    let automation = schedule(
        &client,
        &session.id,
        AutomationTrigger::At("in 1 second".into()),
        "say Hello.",
    )
    .await;
    wait_runs(&client, &automation.id, |rows| {
        rows.iter()
            .any(|r| r.status == ScheduledRunStatus::Succeeded)
    })
    .await;
    assert!(listed(&client.root_sessions().await.expect("sessions")));
    let messages = client.messages(&session.id).await.expect("transcript");
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::User { text, .. } if text == "say Hello.")),
        "{messages:?}"
    );
}

async fn schedule(
    client: &Client,
    session: &str,
    trigger: AutomationTrigger,
    prompt: &str,
) -> Automation {
    client
        .create_automation_in_zone(
            &NewAutomation {
                name: "Scheduled prompt".into(),
                session_id: Some(session.to_owned()),
                directory: None,
                trigger,
                action: NewAction::Prompt(prompt.to_owned()),
            },
            Some("UTC"),
        )
        .await
        .expect("schedule")
}

async fn wait_runs(
    client: &Client,
    id: &str,
    ready: impl Fn(&[ScheduledRun]) -> bool,
) -> Vec<ScheduledRun> {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        let rows = client.scheduled_runs(id).await.expect("runs");
        if ready(&rows) {
            return rows;
        }
        assert!(Instant::now() < limit, "unexpected runs for {id}: {rows:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Unattended mode is for the session's own turns, checked as each one
/// starts and revocable: it lets no one make a shell automation, which
/// would outlive it and run with no one there.
#[tokio::test]
async fn unattended_mode_doesnt_let_an_agent_schedule_a_command() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("UTF-8 path"))
        .await
        .expect("session");
    client
        .set_permissions(
            &session.id,
            &[harlo_client::Rule::any(
                "unattended",
                harlo_client::Effect::Allow,
            )],
        )
        .await
        .expect("unattended");
    let made = client
        .create_automation(&NewAutomation {
            name: "Soon".into(),
            session_id: Some(session.id.clone()),
            directory: None,
            trigger: AutomationTrigger::At("in 1 minute".into()),
            action: NewAction::Shell("echo hi".into()),
        })
        .await;
    let refused = made.expect_err("refused");
    assert!(refused.to_string().contains("without asking"), "{refused}");
    assert_eq!(client.automations().await.expect("the list"), []);
}

/// Two runs at once would work on the same files: an occurrence due while
/// the last run is going is left out. And a run's end changes nothing of
/// the schedule but how it went.
#[tokio::test]
async fn a_schedules_command_never_runs_twice_at_once() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("UTF-8 path"))
        .await
        .expect("session");
    client
        .set_permissions(
            &session.id,
            &[harlo_client::Rule::any(
                "shell",
                harlo_client::Effect::Allow,
            )],
        )
        .await
        .expect("commands allowed");
    let automation = client
        .create_automation_in_zone(
            &NewAutomation {
                name: "Every second".into(),
                session_id: Some(session.id.clone()),
                directory: None,
                trigger: AutomationTrigger::Cron("* * * * * *".into()),
                action: NewAction::Shell(
                    "echo start >> runs.txt; sleep 1.5; echo end >> runs.txt".into(),
                ),
            },
            Some("UTC"),
        )
        .await
        .expect("schedule");
    let log = sandbox.project().join("runs.txt");
    let runs = || std::fs::read_to_string(&log).unwrap_or_default();
    let until = async |ready: &dyn Fn(&str) -> bool| {
        let limit = Instant::now() + Duration::from_secs(20);
        while !ready(&runs()) {
            assert!(Instant::now() < limit, "{}", runs());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    until(&|said| said.matches("end").count() == 2).await;
    // Paused during a run, which then ends.
    until(&|said| said.matches("start").count() == 3).await;
    client
        .pause_automation(&automation.id)
        .await
        .expect("pause");
    until(&|said| said.matches("end").count() == 3).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let said = runs();
    assert_eq!(said, "start\nend\n".repeat(3), "one at a time");
    let kept = client
        .automations()
        .await
        .expect("the list")
        .into_iter()
        .find(|a| a.id == automation.id)
        .expect("the schedule");
    assert_eq!(kept.status, harlo_client::AutomationStatus::Paused);
    assert_eq!(kept.last_outcome.as_deref(), Some("fired"), "{kept:?}");
}
