//! Setting the model new sessions use, whether undo keeps snapshots,
//! whether automations are allowed and which experimental features are on,
//! in the server's global config file, each test in its own scratch folder.

// Rust guideline compliant 2026-10-09

use std::fs;

use harlo_core::config::{self, SessionConfig};

#[test]
fn a_missing_file_is_created_with_the_model() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path().join("harlo");
    assert_eq!(config::model(&folder).expect("no file yet"), None);

    config::set_model(&folder, Some("anthropic/opus")).expect("set");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("written");
    let json: serde_json::Value = serde_json::from_str(&text).expect("plain JSON");
    assert_eq!(json["model"], "anthropic/opus");
    assert!(json.get("$schema").is_none(), "{text}");
    assert_eq!(
        config::model(&folder).expect("read").as_deref(),
        Some("anthropic/opus")
    );
}

#[test]
fn a_change_keeps_comments_and_the_other_settings() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    let before =
        "{\n  // my default\n  \"model\": \"a/one\",\n  \"theme\": \"dracula\", // dark\n}\n";
    fs::write(folder.join("harlo.json"), before).expect("a file");

    config::set_model(folder, Some("b/two")).expect("set");
    let after = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert_eq!(after, before.replace("a/one", "b/two"));

    // Taking it away leaves the rest.
    config::set_model(folder, None).expect("removed");
    let after = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(!after.contains("model"), "{after}");
    assert!(after.contains("// dark") && after.contains("\"theme\": \"dracula\""));
    assert_eq!(config::model(folder).expect("read"), None);
    assert!(
        !folder.join(".harlo.json.pending").exists(),
        "nothing left beside it"
    );
}

#[test]
fn the_jsonc_file_is_used_when_there_is_one() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    fs::write(folder.join("harlo.json"), "{\"model\": \"a/json\"}").expect("json");
    fs::write(
        folder.join("harlo.jsonc"),
        "{\n  // wins\n  \"model\": \"a/jsonc\"\n}",
    )
    .expect("jsonc");
    assert_eq!(
        config::model(folder).expect("read").as_deref(),
        Some("a/jsonc")
    );

    config::set_model(folder, Some("b/new")).expect("set");
    let jsonc = fs::read_to_string(folder.join("harlo.jsonc")).expect("read");
    assert!(
        jsonc.contains("// wins") && jsonc.contains("b/new"),
        "{jsonc}"
    );
    let json = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(json.contains("a/json"), "the other file stays");
}

#[test]
fn an_empty_file_gets_the_model_added() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    fs::write(folder.join("harlo.json"), "{}").expect("empty");
    config::set_model(folder, Some("a/b")).expect("set");
    assert_eq!(config::model(folder).expect("read").as_deref(), Some("a/b"));
}

#[test]
fn a_broken_file_is_left_alone() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    let broken = "{ \"model\": ";
    fs::write(folder.join("harlo.json"), broken).expect("broken");
    let error = config::set_model(folder, Some("a/b")).expect_err("can't edit it");
    assert!(error.to_string().contains("isn't valid JSON"), "{error}");
    assert_eq!(
        fs::read_to_string(folder.join("harlo.json")).expect("read"),
        broken
    );

    fs::write(folder.join("harlo.json"), "[1, 2]").expect("a list");
    let error = config::set_model(folder, Some("a/b")).expect_err("not an object");
    assert!(error.to_string().contains("settings object"), "{error}");
}

#[test]
fn snapshots_are_on_unless_turned_off() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    assert!(config::snapshots(folder).expect("no file yet"));
    let before = "{\n  // mine\n  \"model\": \"a/one\"\n}\n";
    fs::write(folder.join("harlo.json"), before).expect("a file");
    assert!(config::snapshots(folder).expect("not set"));

    config::set_snapshots(folder, false).expect("off");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(
        text.contains("\"snapshots\": false") && text.contains("// mine"),
        "{text}"
    );
    assert!(!config::snapshots(folder).expect("read"));

    // On again takes the setting away: on is the server's default.
    config::set_snapshots(folder, true).expect("on");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(!text.contains("snapshots"), "{text}");
    assert!(text.contains("\"model\": \"a/one\""));
    assert!(config::snapshots(folder).expect("read"));
}

#[test]
fn automations_are_on_until_turned_off_at_the_top() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    assert!(config::automations(folder).expect("no file yet"));
    let before = "{\n  // mine\n  \"model\": \"a/one\"\n}\n";
    fs::write(folder.join("harlo.json"), before).expect("a file");
    assert!(config::automations(folder).expect("not set"));

    config::set_automations(folder, false).expect("off");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("// mine"), "{text}");
    let json: serde_json::Value = serde_json::from_str(&text.replace("// mine", "")).expect("JSON");
    assert_eq!(json["automations"], false);
    assert!(!config::automations(folder).expect("read"));

    // On takes the setting away again.
    config::set_automations(folder, true).expect("on");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(!text.contains("automations"), "{text}");
    assert!(text.contains("\"model\": \"a/one\""), "{text}");
    assert!(config::automations(folder).expect("read"));

    // The old experimental switch goes; other experimental switches stay.
    let other = "{\n  \"experimental\": { \"todo\": true, \"automations\": true }\n}\n";
    fs::write(folder.join("harlo.json"), other).expect("a file");
    config::set_automations(folder, true).expect("on");
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(folder.join("harlo.json")).expect("read"))
            .expect("JSON");
    assert_eq!(json["experimental"], serde_json::json!({ "todo": true }));
    assert!(json.get("automations").is_none());
}

#[test]
fn experimental_features_follow_the_servers_defaults_until_set() {
    use harlo_core::config::Experiment;

    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    // Outlines, cached instructions and agent-marked conventions are on
    // when nothing says otherwise.
    assert_eq!(
        config::experiments(folder).expect("no file yet"),
        [
            Experiment::Outline,
            Experiment::CachedInstructions,
            Experiment::RankedNotes
        ]
    );
    let before = "{\n  // mine\n  \"model\": \"a/one\"\n}\n";
    fs::write(folder.join("harlo.json"), before).expect("a file");

    config::set_experiment(folder, Experiment::Todo, true).expect("on");
    config::set_experiment(folder, Experiment::Outline, false).expect("off");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("// mine"), "{text}");
    let json: serde_json::Value = serde_json::from_str(&text.replace("// mine", "")).expect("JSON");
    assert_eq!(
        json["experimental"],
        serde_json::json!({ "todo": true, "outline": false })
    );
    assert_eq!(
        config::experiments(folder).expect("read"),
        [
            Experiment::Todo,
            Experiment::CachedInstructions,
            Experiment::RankedNotes
        ]
    );

    // A default takes its setting away, and the empty object with the last.
    config::set_experiment(folder, Experiment::Todo, false).expect("off");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(!text.contains("todo"), "{text}");
    assert!(text.contains("\"outline\": false"), "{text}");
    config::set_experiment(folder, Experiment::Outline, true).expect("on");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(!text.contains("experimental"), "{text}");
    assert!(text.contains("\"model\": \"a/one\""), "{text}");

    // What the file names in the server's own spelling is read as it is.
    let named = "{ \"experimental\": { \"scriptTools\": true, \"cachedInstructions\": true, \"recentSessions\": true, \"recall\": true, \"rankedNotes\": false } }";
    fs::write(folder.join("harlo.json"), named).expect("a file");
    assert_eq!(
        config::experiments(folder).expect("read"),
        [
            Experiment::Outline,
            Experiment::ScriptTools,
            Experiment::CachedInstructions,
            Experiment::RecentSessions,
            Experiment::Recall
        ]
    );
}

#[test]
fn mcp_servers_are_added_turned_off_and_removed_under_mcp_servers() {
    use harlo_core::config::{McpEntry, McpRun};
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    let before = "{\n  // mine\n  \"theme\": \"dracula\"\n}\n";
    fs::write(folder.join("harlo.json"), before).expect("a file");
    assert_eq!(
        config::mcp_servers(folder).expect("read"),
        [] as [harlo_core::config::McpEntry; 0]
    );

    let remote = McpEntry {
        name: "docs".into(),
        run: McpRun::Remote {
            url: "https://mcp.example.invalid/mcp".into(),
            headers: vec![("Authorization".into(), "Bearer x".into())],
        },
        disabled: false,
        codemode: true,
    };
    let local = McpEntry {
        name: "browser".into(),
        run: McpRun::Local {
            command: vec!["npx".into(), "-y".into(), "some-mcp@1".into()],
            environment: vec![("TOKEN".into(), "t".into())],
        },
        disabled: false,
        codemode: true,
    };
    config::set_mcp_server(folder, &remote).expect("add");
    config::set_mcp_server(folder, &local).expect("add");
    let text = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(text.contains("// mine"), "comments stay: {text}");
    let json: serde_json::Value = serde_json::from_str(&text.replace("// mine", "")).expect("JSON");
    assert_eq!(json["mcp"]["servers"]["docs"]["type"], "remote");
    assert_eq!(
        json["mcp"]["servers"]["browser"]["command"][2],
        "some-mcp@1"
    );
    assert_eq!(json["theme"], "dracula");
    assert_eq!(
        config::mcp_servers(folder).expect("read"),
        vec![remote.clone(), local.clone()]
    );

    config::set_mcp_disabled(folder, "docs", true).expect("off");
    let read = config::mcp_servers(folder).expect("read");
    assert!(read[0].disabled);
    config::set_mcp_disabled(folder, "docs", false).expect("on");
    assert!(!config::mcp_servers(folder).expect("read")[0].disabled);
    assert!(
        !fs::read_to_string(folder.join("harlo.json"))
            .expect("read")
            .contains("disabled")
    );
    config::set_mcp_disabled(folder, "missing", true).expect("left alone");

    // Code Mode is the server's default; off lists the tools one by one.
    config::set_mcp_codemode(folder, "browser", false).expect("listed");
    let json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(folder.join("harlo.json"))
            .expect("read")
            .replace("// mine", ""),
    )
    .expect("JSON");
    assert_eq!(json["mcp"]["servers"]["browser"]["codemode"], false);
    assert!(!config::mcp_servers(folder).expect("read")[1].codemode);
    config::set_mcp_codemode(folder, "browser", true).expect("scripts");
    assert!(config::mcp_servers(folder).expect("read")[1].codemode);
    assert!(
        !fs::read_to_string(folder.join("harlo.json"))
            .expect("read")
            .contains("codemode")
    );
    assert_eq!(config::mcp_servers(folder).expect("read").len(), 2);

    config::remove_mcp_server(folder, "docs").expect("removed");
    config::remove_mcp_server(folder, "browser").expect("removed");
    let after = fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(!after.contains("mcp"), "nothing left: {after}");
    assert!(after.contains("dracula"));
}

#[test]
fn the_catalog_entries_are_valid_servers() {
    for offered in harlo_core::mcp_catalog::OFFERED {
        let entry = offered.entry();
        assert_eq!(entry.name, offered.name);
        assert!(!entry.disabled);
        match entry.run {
            harlo_core::config::McpRun::Remote { url, .. } => {
                assert!(url.starts_with("https://"), "{url}");
            }
            harlo_core::config::McpRun::Local { command, .. } => {
                assert_ne!(command, [] as [String; 0]);
            }
        }
    }
}

#[test]
fn what_the_file_sets_for_every_session_is_read_and_written() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    let read = || fs::read_to_string(folder.join("harlo.json")).expect("read");
    let defaults = SessionConfig {
        hide_secrets: true,
        spending_limit: None,
        hidden_desktop: false,
    };
    assert_eq!(SessionConfig::read(folder).expect("no file yet"), defaults);

    fs::write(folder.join("harlo.json"), "{\n  // mine\n}\n").expect("a file");
    let changed = SessionConfig {
        hide_secrets: false,
        spending_limit: Some(2.5),
        hidden_desktop: true,
    };
    changed.write(folder).expect("written");
    let text = read();
    assert!(
        text.contains("\"hide_secrets\": false")
            && text.contains("\"spending_limit\": 2.5")
            && text.contains("\"hidden_desktop\": true")
            && text.contains("// mine"),
        "{text}"
    );
    assert_eq!(SessionConfig::read(folder).expect("read"), changed);

    defaults.write(folder).expect("written");
    let text = read();
    assert!(
        !text.contains("secrets") && !text.contains("limit") && !text.contains("desktop"),
        "{text}"
    );

    fs::write(folder.join("harlo.json"), r#"{ "spending_limit": 0 }"#).expect("a file");
    assert_eq!(SessionConfig::read(folder).expect("read"), defaults);
}

#[test]
fn the_sandbox_is_on_unless_turned_off_and_keeps_the_folders_it_names() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path();
    let read = || fs::read_to_string(folder.join("harlo.json")).expect("read");
    assert!(config::sandbox(folder).expect("no file yet"));

    // Without folders, the setting is the plain switch.
    fs::write(folder.join("harlo.json"), "{\n  // mine\n}\n").expect("a file");
    config::set_sandbox(folder, false).expect("off");
    assert!(
        read().contains("\"sandbox\": false") && read().contains("// mine"),
        "{}",
        read()
    );
    assert!(!config::sandbox(folder).expect("read"));
    config::set_sandbox(folder, true).expect("on");
    assert!(!read().contains("sandbox"), "{}", read());
    assert!(config::sandbox(folder).expect("read"));

    // With folders, the switch goes beside them.
    let named = "{\n  \"sandbox\": { \"writable\": [\"~/notes\"] }\n}\n";
    fs::write(folder.join("harlo.json"), named).expect("a file");
    assert!(config::sandbox(folder).expect("folders only"));
    config::set_sandbox(folder, false).expect("off");
    assert!(
        read().contains("\"enabled\": false") && read().contains("~/notes"),
        "{}",
        read()
    );
    assert!(!config::sandbox(folder).expect("read"));
    config::set_sandbox(folder, true).expect("on");
    assert!(
        !read().contains("enabled") && read().contains("~/notes"),
        "{}",
        read()
    );
    assert!(config::sandbox(folder).expect("read"));
}

#[cfg(unix)]
#[test]
fn a_linked_config_file_stays_a_link() {
    let scratch = tempfile::tempdir().expect("scratch");
    let (folder, kept) = (
        scratch.path().join("harlo"),
        scratch.path().join("dotfiles"),
    );
    std::fs::create_dir_all(&folder).expect("folder");
    std::fs::create_dir_all(&kept).expect("folder");
    let real = kept.join("harlo.json");
    std::fs::write(&real, "{ \"model\": \"a/b\" }").expect("config");
    let link = folder.join("harlo.json");
    std::os::unix::fs::symlink(&real, &link).expect("link");

    config::set_model(&folder, Some("openai/gpt")).expect("written");
    assert!(link.symlink_metadata().expect("it's there").is_symlink());
    let text = std::fs::read_to_string(&real).expect("the real file");
    assert!(text.contains("openai/gpt"), "{text}");
    assert_eq!(std::fs::read_dir(&kept).expect("folder").count(), 1);
}
