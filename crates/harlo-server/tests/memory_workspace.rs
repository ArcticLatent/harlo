//! Editing Markdown memory files through the server's workspace API.

// Rust guideline compliant 2026-10-09

mod support;

use harlo_client::{MemoryChange, NoteScope};
use support::Sandbox;

#[tokio::test(flavor = "multi_thread")]
async fn a_structured_edit_and_the_note_api_change_the_same_markdown() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("folder"))
        .await
        .expect("session");
    let project = Some(session.project_id.as_str());
    client.set_notes_on(true).await.expect("on");
    let file = client
        .memory_workspace("main", "MEMORY.md", project)
        .await
        .expect("open");
    assert_eq!(file.agent, "main");
    assert_eq!(file.path, "MEMORY.md");
    let saved = client
        .change_memory(
            "main",
            &file.path,
            project,
            &file.raw,
            &MemoryChange::Save {
                id: None,
                text: "Round invoices down.".into(),
                scope: NoteScope::Project,
                section: "Billing".into(),
                standing: true,
            },
        )
        .await
        .expect("add");
    assert_eq!(saved.entries.len(), 1);
    let entry = &saved.entries[0];
    assert_eq!(entry.project.as_deref(), project);
    assert_eq!(entry.section, "Billing");
    assert!(entry.note.standing);
    assert!(saved.raw.contains("# Billing"));
    assert!(
        saved
            .raw
            .lines()
            .nth(entry.line - 1)
            .expect("entry line")
            .contains("Round invoices down.")
    );
    let notes = client.notes(project).await.expect("notes");
    assert_eq!(notes, core::slice::from_ref(&entry.note));
    assert_eq!(
        client.notes(None).await.expect("global notes"),
        [] as [harlo_client::Note; 0]
    );

    let updated = client
        .change_memory(
            "main",
            &file.path,
            project,
            &saved.raw,
            &MemoryChange::Save {
                id: Some(entry.note.id.clone()),
                text: "Round invoices up.".into(),
                scope: NoteScope::Project,
                section: "Billing".into(),
                standing: false,
            },
        )
        .await
        .expect("edit");
    assert_eq!(updated.entries.len(), 1);
    let edited = &updated.entries[0];
    assert_eq!(edited.section, "Billing");
    assert!(!edited.note.standing);
    assert_eq!(edited.note.text, "Round invoices up.");
    assert!(!updated.raw.contains("Round invoices down."));

    client
        .correct_note(&edited.note.id, "Keep exact amounts.")
        .await
        .expect("correct");
    let corrected = client
        .memory_workspace("main", &file.path, project)
        .await
        .expect("reopen");
    assert!(corrected.raw.contains("Keep exact amounts."));
    assert_eq!(corrected.entries[0].section, "Billing");
    client
        .forget_note(&corrected.entries[0].note.id)
        .await
        .expect("forget");
    let empty = client
        .memory_workspace("main", &file.path, project)
        .await
        .expect("reopen");
    assert_eq!(empty.entries, [] as [harlo_client::MemoryEntry; 0]);
    assert!(!empty.raw.contains("Keep exact amounts."));
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_delete_and_undo_check_the_exact_file_version() {
    let mut sandbox = Sandbox::start().await;
    let client = sandbox.client();
    client.set_notes_on(true).await.expect("on");
    for text in ["Use cedar.", "Keep spruce.", "Use fir."] {
        client.add_note(None, text).await.expect("save");
    }
    let path = "MEMORY.md";
    let before = client
        .memory_workspace("main", path, None)
        .await
        .expect("open");
    assert_eq!(before.entries.len(), 3);
    // A stale selection must not delete the subset of IDs still present.
    let invalid = MemoryChange::Delete {
        ids: vec![before.entries[0].note.id.clone(), "not_missing".into()],
    };
    client
        .change_memory("main", path, None, &before.raw, &invalid)
        .await
        .expect_err("reject a partially stale selection");
    let ids = before
        .entries
        .iter()
        .filter(|e| e.note.text.starts_with("Use "))
        .map(|e| e.note.id.clone())
        .collect();
    let deleted = client
        .change_memory(
            "main",
            path,
            None,
            &before.raw,
            &MemoryChange::Delete { ids },
        )
        .await
        .expect("batch delete");
    assert_eq!(deleted.entries.len(), 1);
    assert_eq!(deleted.entries[0].note.text, "Keep spruce.");
    assert!(!deleted.raw.contains("cedar") && !deleted.raw.contains("fir."));

    let undo = MemoryChange::Write {
        content: before.raw.clone(),
    };
    let restored = client
        .change_memory("main", path, None, &deleted.raw, &undo)
        .await
        .expect("undo");
    assert_eq!(restored.raw, before.raw);
    assert_eq!(restored.entries, before.entries);

    // Another editor changes only the Markdown. Even though the notes
    // haven't changed, an undo must not erase that edit.
    let content = format!("{}\n## Future plans\n", restored.raw);
    let other = sandbox.client();
    other
        .change_memory(
            "main",
            path,
            None,
            &restored.raw,
            &MemoryChange::Write {
                content: content.clone(),
            },
        )
        .await
        .expect("other edit");
    client
        .change_memory("main", path, None, &restored.raw, &undo)
        .await
        .expect_err("reject undo after another edit");
    sandbox.restart().await;
    let reopened = sandbox
        .client()
        .memory_workspace("main", path, None)
        .await
        .expect("reopen");
    assert_eq!(reopened.raw, content);
    assert_eq!(reopened.entries, restored.entries);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_profile_and_resolved_journal_are_separate_files() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    client.set_notes_on(true).await.expect("on");
    let today = client
        .memory_workspace("main", "today", None)
        .await
        .expect("today");
    let day = today
        .path
        .strip_prefix("memory/")
        .and_then(|name| name.strip_suffix(".md"))
        .expect("journal path");
    day.parse::<jiff::civil::Date>().expect("journal date");
    let profile = client
        .memory_workspace("main", "USER.md", None)
        .await
        .expect("profile");
    for (file, content) in [
        (&today, "# Today\n\n- Rebuilt the index.\n"),
        (&profile, "# Preferences\n\n- Address me as Jo.\n"),
    ] {
        client
            .change_memory(
                "main",
                &file.path,
                None,
                &file.raw,
                &MemoryChange::Write {
                    content: content.into(),
                },
            )
            .await
            .expect("write Markdown");
    }
    let journal = client
        .memory_workspace("main", &today.path, None)
        .await
        .expect("journal");
    assert!(journal.raw.contains("Rebuilt the index."));
    assert!(!journal.raw.contains("Address me"));
    let user = client
        .memory_workspace("main", "USER.md", None)
        .await
        .expect("user");
    assert!(user.raw.contains("Address me as Jo."));
    assert!(!user.raw.contains("Rebuilt"));
    assert!(user.files.contains(&today.path));
    assert_eq!(
        client.notes(None).await.expect("long-term notes"),
        [] as [harlo_client::Note; 0]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_manager_rejects_invalid_paths_and_projectless_local_entries() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let file = client
        .memory_workspace("main", "MEMORY.md", None)
        .await
        .expect("settings");
    assert!(!file.enabled && !client.notes_on().await.expect("switch"));
    let write = MemoryChange::Write {
        content: "- Not saved.\n".into(),
    };
    client.set_notes_on(true).await.expect("on");
    let agent = "main";
    for path in [
        "../USER.md",
        "memory/../MEMORY.md",
        "memory/2025-02-29.md",
        "memory/not-a-date.md",
        "README.md",
    ] {
        client
            .memory_workspace(agent, path, None)
            .await
            .expect_err("reject invalid read path");
        client
            .change_memory(agent, path, None, "", &write)
            .await
            .expect_err("reject invalid write path");
    }
    let opened = client
        .memory_workspace("main", &file.path, None)
        .await
        .expect("open");
    assert_eq!(opened.raw, file.raw);
    client
        .change_memory(
            "main",
            &file.path,
            None,
            &opened.raw,
            &MemoryChange::Save {
                id: None,
                text: "No project selected.".into(),
                scope: NoteScope::Project,
                section: "Notes".into(),
                standing: false,
            },
        )
        .await
        .expect_err("require a project for local entries");
}
