//! End-to-end storage tests with private, temporary workspace roots.

// Rust guideline compliant 2026-10-09

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;

use harlo_engine::memory::{Note, Scope, Source};
use serde_json::{Value, json};
use tempfile::tempdir;

use super::{MEMORY, USER, Workspaces};

const DAY: &str = "memory/2024-02-29.md";

fn note(id: &str, text: &str, project: Option<&str>) -> Note {
    Note {
        id: id.to_owned(),
        scope: if project.is_some() {
            Scope::Project
        } else {
            Scope::User
        },
        project: project.map(str::to_owned),
        text: text.to_owned(),
        source: Source {
            session: "s".into(),
            message: "m".into(),
            title: Some("A --> B".into()),
        },
        created: 123,
        superseded_by: None,
        standing: true,
    }
}

#[test]
fn import_preserves_metadata_and_never_replays_deletions() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let main = root.path().join("main");
    fs::create_dir(&main).expect("main");
    let preface = "Existing prose.\n<!-- leave me -->\n";
    fs::write(main.join(MEMORY), preface).expect("preface");
    let mut old = note("old", "first", Some("p"));
    old.superseded_by = Some("new".into());
    let new = note(
        "new",
        "first\r\n- second <ok> &amp;\n<!-- harlo:{} -->",
        Some("p"),
    );
    let legacy = [old, new];
    let backup = json!({"notes":legacy,"proposals":["pending"]});
    let store = Workspaces::open(root.path(), &legacy, &backup)?;
    assert!(store.read("main", MEMORY)?.starts_with(preface));
    let notes: Vec<_> = store
        .entries("main")?
        .into_iter()
        .skip(1)
        .map(|e| e.note)
        .collect();
    assert_eq!(notes, legacy);
    assert_eq!(
        store.delete("main", MEMORY, &["old".into(), "new".into()])?,
        2
    );
    drop(store);
    let reopened = Workspaces::open(root.path(), &legacy, &Value::Null)?;
    assert_eq!(reopened.entries("main")?.len(), 1);
    fs::remove_file(main.join(MEMORY)).expect("remove file");
    let reopened = Workspaces::open(root.path(), &legacy, &Value::Null)?;
    assert_eq!(reopened.entries("main")?, []);
    let saved = root.path().join(".legacy-v1/backup.json");
    let bytes = fs::read(&saved).expect("read backup");
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).expect("backup JSON"),
        backup
    );
    #[cfg(unix)]
    assert_eq!(
        saved.metadata().expect("backup").permissions().mode() & 0o077,
        0
    );
    Ok(())
}

#[test]
fn interrupted_import_resumes_without_overwriting_external_changes() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let main = root.path().join("main");
    fs::create_dir(&main).expect("main");
    let file = main.join(MEMORY);
    fs::write(&file, "Original").expect("original");
    let permissions = file.metadata().expect("memory").permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&file, readonly).expect("make read-only");
    let legacy = [note("first", "migrated", None)];
    let backup = json!({"notes":legacy});
    let failed = Workspaces::open(root.path(), &legacy, &backup).unwrap_err();
    assert!(failed.contains("changed"));
    fs::set_permissions(&file, permissions).expect("make writable");
    fs::write(&file, "External").expect("edit");
    Workspaces::open(root.path(), &legacy, &backup).expect_err("conflict");
    assert_eq!(fs::read_to_string(&file).expect("read"), "External");
    fs::write(&file, "Original").expect("resolve conflict");
    let store = Workspaces::open(root.path(), &legacy, &backup)?;
    assert_eq!(store.search("main", "", "migrated", 1)?[0].note, legacy[0]);
    Ok(())
}

#[test]
fn edits_preserve_prose_comments_and_unrelated_bullets() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    let before = "# Profile\r\nFirst\r\nsecond\r\n<!--\r\n- hidden\r\n-->\r\n* blue <!-- personal -->\r\n## Later\r\n+ green\r\n```\r\n- example\r\n```";
    store.write("main", USER, "", before)?;
    let entries = store.file_entries("main", USER)?;
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].note.text, "First\nsecond");
    assert_eq!(entries[1].line, 7);
    assert_eq!(entries[1].section, "Profile");
    let mut blue = entries[1].note.clone();
    blue.text = "azure".to_owned();
    store.save("main", USER, "Profile", &blue)?;
    let extra = note("extra", "likes coffee", None);
    store.save("main", USER, "Profile", &extra)?;
    let edited = store.read("main", USER)?;
    assert!(edited.contains("<!-- personal -->\r\n"));
    assert!(edited.starts_with("# Profile\r\nFirst\r\nsecond\r\n<!--\r\n- hidden\r\n-->\r\n"));
    let changed = store.file_entries("main", USER)?;
    assert_eq!(changed[1].note, blue);
    assert_eq!(changed[2].section, "Profile");
    assert_eq!(changed[3].note.id, entries[2].note.id);
    store
        .write("main", USER, before, "stale")
        .expect_err("conflict");
    assert_eq!(store.read("main", USER)?, edited);
    assert_eq!(store.delete("main", USER, &[blue.id, extra.id])?, 2);
    let remaining = store.read("main", USER)?;
    assert!(remaining.contains("<!-- personal -->"));
    assert!(remaining.ends_with("+ green\r\n```\r\n- example\r\n```"));
    Ok(())
}

#[test]
fn search_is_scoped_ranked_and_tracks_external_edits() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    let text = "A searchable needle and 中文";
    let global = note("global", text, None);
    let private = note("private", text, Some("p"));
    store.save("main", MEMORY, "", &global)?;
    store.save("main", MEMORY, "", &private)?;
    let duplicate = note("other", text, Some("p"));
    assert_eq!(store.save("main", MEMORY, "", &duplicate)?, private);
    store.save("main", DAY, "Day", &duplicate)?;
    store.save("bot", USER, "", &global)?;
    assert_eq!(store.search("main", "p", "EEDL", 10)?.len(), 3);
    assert_eq!(store.search("main", "p", "中文", 2)?.len(), 2);
    assert_eq!(store.search("main", "q", "中文", 10)?.len(), 1);
    assert_eq!(store.search("main", "", "needle", 10)?[0].note, global);
    assert_eq!(store.search("bot", "p", "needle", 10)?.len(), 1);
    assert_eq!(store.search("main", "", "\"%_", 10)?, []);
    let file = root.path().join("main").join(DAY);
    let edited = fs::read_to_string(&file)
        .expect("read day")
        .replace("needle", "thread");
    fs::write(&file, edited).expect("edit day");
    let found = store.search("main", "p", "thread", 10)?;
    assert_eq!(found[0].note.id, "other");
    assert_eq!(found[0].path, DAY);
    assert_eq!(store.search("main", "", "thread", 10)?, []);
    fs::remove_file(file).expect("delete day");
    assert_eq!(store.search("main", "p", "thread", 10)?, []);
    Ok(())
}

#[test]
fn agent_ids_and_calendar_dates_cannot_escape_the_workspace() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    let agent = "../main";
    store.write(agent, DAY, "", "- daily")?;
    assert_eq!(store.agents()?, [agent, "main"]);
    assert_eq!(store.files(agent)?, [MEMORY, USER, DAY]);
    assert_eq!(store.entries(agent)?[0].agent, agent);
    assert_eq!(store.read("main", DAY)?, "");
    for path in [
        "../main/USER.md",
        "/USER.md",
        "memory/2023-02-29.md",
        "memory/../../USER.md",
        "memory/20240229.md",
    ] {
        store.read(agent, path).expect_err("invalid path");
        store
            .write(agent, path, "", "bad")
            .expect_err("invalid path");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn links_are_rejected_at_every_level() -> Result<(), String> {
    use std::os::unix::fs::symlink;
    let root = tempdir().expect("workspace");
    let outside = tempdir().expect("outside");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    let target = outside.path().join(USER);
    fs::write(&target, "private").expect("private");
    let main = root.path().join("main");
    fs::remove_dir(main.join("memory")).expect("empty folder");
    fs::remove_file(main.join(USER)).expect("empty file");
    symlink(outside.path(), root.path().join("alias")).expect("agent link");
    symlink(outside.path(), main.join("memory")).expect("daily link");
    symlink(&target, main.join(USER)).expect("user link");
    for (agent, path) in [("alias", USER), ("main", DAY), ("main", USER)] {
        store.read(agent, path).expect_err("read link");
        store
            .write(agent, path, "private", "overwrite")
            .expect_err("write link");
    }
    assert_eq!(fs::read_to_string(target).expect("outside"), "private");
    Ok(())
}

#[test]
fn structured_edits_check_the_displayed_snapshot() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    store.write("main", MEMORY, "", "- dog\n- dog\n")?;
    let (before, entries) = store.document("main", MEMORY)?;
    let mut first = entries[0].note.clone();
    first.text = "cat".to_owned();
    store.save_if("main", MEMORY, &before, "Pets", &first)?;
    let (after, entries) = store.document("main", MEMORY)?;
    assert_eq!(entries[1].section, "Pets");
    assert_ne!(entries[0].note.id, entries[1].note.id);
    store
        .delete_if("main", MEMORY, &before, core::slice::from_ref(&first.id))
        .expect_err("stale delete");
    store
        .save_if("main", MEMORY, &before, "", &first)
        .expect_err("stale save");
    assert_eq!(store.read("main", MEMORY)?, after);
    Ok(())
}

#[test]
fn inconsistent_metadata_is_not_searchable_as_global_or_project() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    let mut missing = note("missing", "wren", None);
    missing.scope = Scope::Project;
    let mut extra = note("extra", "wren", Some("p"));
    extra.scope = Scope::User;
    store.save("main", MEMORY, "", &missing)?;
    store.save("main", MEMORY, "", &extra)?;
    for project in ["", "p"] {
        for query in ["wr", "wren"] {
            assert_eq!(store.search("main", project, query, 5)?, []);
        }
    }
    Ok(())
}

#[test]
fn inherited_search_limits_after_excluding_daily_files() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    store.save(
        "main",
        USER,
        "",
        &note("profile", "Use metric units 中文", None),
    )?;
    store.save("main", DAY, "", &note("daily", "metric 中文", None))?;
    for query in ["metric", "中文"] {
        let found = store.search("main", "", query, 1)?;
        assert_eq!(found[0].note.id, "profile");
        assert_eq!(store.search("main", "p", query, 2)?.len(), 2);
    }
    Ok(())
}

#[test]
fn raw_edits_cannot_commit_damaged_or_duplicated_scope_metadata() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    store.save("main", MEMORY, "", &note("one", "Private", Some("p")))?;
    let original = store.read("main", MEMORY)?;
    for invalid in [
        original.replace("projectID", "wrong"),
        format!("{original}{original}"),
        original.replace("-->", ""),
    ] {
        store
            .edit("main", MEMORY, &original, &invalid)
            .expect_err("damaged metadata");
        assert_eq!(store.read("main", MEMORY)?, original);
    }
    store.edit(
        "main",
        MEMORY,
        &original,
        &original.replace("Private", "Revised"),
    )?;
    assert_eq!(store.search("main", "elsewhere", "Revised", 1)?, []);
    Ok(())
}

#[test]
fn semantic_matches_follow_scope_and_disappear_after_external_edits() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    for (id, project, path) in [
        ("public", None, USER),
        ("private", Some("p"), MEMORY),
        ("today", None, DAY),
    ] {
        store.save("main", path, "", &note(id, "A fast car", project))?;
    }
    let query = "fast vehicle";
    assert_eq!(store.search("main", "p", "automobile", 10)?.len(), 3);
    assert_eq!(store.search("main", "q", "automobile", 10)?.len(), 2);
    assert_eq!(
        store.search("main", "", "automobile", 10)?[0].note.id,
        "public"
    );
    assert_eq!(store.search("main", "", "automobile", 10)?.len(), 1);
    assert_eq!(store.search("writer", "p", query, 10)?, []);
    store.save(
        "main",
        MEMORY,
        "",
        &note("literal", "Automobile", Some("p")),
    )?;
    assert_eq!(
        store.search("main", "p", "automobile", 1)?[0].note.id,
        "literal"
    );
    fs::write(root.path().join("main").join(USER), "- Prefer tea").expect("edit profile");
    assert_eq!(store.search("main", "", "automobile", 10)?, []);
    Ok(())
}

#[test]
fn prose_duplicates_reuse_identity_without_erasing_meaningful_differences() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    let original = note("first", "Use SQLite for storage.", None);
    store.save("main", MEMORY, "Data", &original)?;
    assert_eq!(
        store.save(
            "main",
            MEMORY,
            "",
            &note("other", "use   SQLite for storage", None)
        )?,
        original
    );
    for (id, text) in [
        ("opposite", "Never use SQLite for storage."),
        ("similar", "Use SQLite for data storage."),
        ("upper", "Run `make TEST`"),
        ("lower", "Run `make test`"),
        ("one", "Wait 1 second"),
        ("two", "Wait 2 seconds"),
    ] {
        let distinct = note(id, text, None);
        assert_eq!(store.save("main", MEMORY, "", &distinct)?, distinct);
    }
    assert_eq!(store.file_entries("main", MEMORY)?.len(), 7);
    Ok(())
}

#[test]
fn consolidation_checks_scope_and_version_and_keeps_unrelated_markdown() -> Result<(), String> {
    let root = tempdir().expect("workspace");
    let store = Workspaces::open(root.path(), &[], &Value::Null)?;
    store.edit("main", MEMORY, "", "## Storage\r\n<!-- keep -->\r\n")?;
    for (id, project) in [
        ("first", Some("p")),
        ("next", Some("p")),
        ("other", Some("q")),
        ("global", None),
    ] {
        store.save("main", MEMORY, "Storage", &note(id, id, project))?;
    }
    let before = store.read("main", MEMORY)?;
    let merge = |id: &str| {
        store.merge_if(
            "main",
            MEMORY,
            &before,
            &["first".into(), id.into()],
            "Combined.",
        )
    };
    for id in ["global", "other", "missing", "first"] {
        merge(id).expect_err("incompatible selection");
        assert_eq!(store.read("main", MEMORY)?, before);
    }
    merge("next")?;
    let (after, entries) = store.document("main", MEMORY)?;
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].note, note("first", "Combined.", Some("p")));
    assert_eq!(entries[0].section, "Storage");
    assert!(after.contains("<!-- keep -->\r\n"));
    merge("next").expect_err("stale snapshot");
    assert_eq!(store.read("main", MEMORY)?, after);
    Ok(())
}
