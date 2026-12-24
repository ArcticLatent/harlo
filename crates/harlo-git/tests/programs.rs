//! Reading a repository starts none of the programs its settings name.

// Rust guideline compliant 2026-10-09

use std::path::Path;

/// Keeps git from the settings of whoever runs the tests.
fn alone(home: &Path) -> Vec<(String, String)> {
    [
        ("HOME", home.display().to_string()),
        ("XDG_CONFIG_HOME", home.join("config").display().to_string()),
        ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
    ]
    .map(|(name, value)| (name.to_owned(), value))
    .to_vec()
}

/// Runs plain git in `folder`, as a person or a command would.
fn git(folder: &Path, home: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(folder)
        .envs(alone(home))
        .output()
        .expect("git runs");
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "git {args:?}: {said}");
}

/// A program that leaves a mark in `folder` when it runs, and passes its
/// input on.
fn program(folder: &Path, name: &str) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let path = folder.join(name);
    let mark = folder.join("ran").join(name);
    std::fs::create_dir_all(folder.join("ran")).expect("made");
    std::fs::write(&path, format!("#!/bin/sh\n: > '{}'\ncat\n", mark.display())).expect("written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("made to run");
    path.display().to_string()
}

/// The programs of [`program`] that ran.
fn ran(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.join("ran"))
        .expect("the marks")
        .map(|mark| {
            let mark = mark.expect("a mark");
            mark.file_name().to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_read_starts_no_program_the_repository_names() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (home, repo) = (dir.path().join("home"), dir.path().join("repo"));
    for folder in [&home, &repo] {
        std::fs::create_dir_all(folder).expect("made");
    }
    git(&repo, &home, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "alpha\n").expect("written");
    std::fs::write(repo.join(".gitattributes"), "*.txt filter=x diff=y\n").expect("written");
    git(&repo, &home, &["add", "."]);
    git(&repo, &home, &["commit", "-qm", "first"]);
    std::fs::write(repo.join("a.txt"), "omega\n").expect("written");
    for (setting, name) in [
        ("core.fsmonitor", "monitor"),
        ("filter.x.clean", "clean"),
        ("diff.y.textconv", "textconv"),
        ("diff.external", "external"),
    ] {
        git(
            &repo,
            &home,
            &["config", setting, &program(dir.path(), name)],
        );
    }

    // The bait works: plain git starts them.
    git(&repo, &home, &["diff", "HEAD"]);
    assert_ne!(ran(dir.path()), [""; 0]);
    std::fs::remove_dir_all(dir.path().join("ran")).expect("cleared");
    std::fs::create_dir(dir.path().join("ran")).expect("made");

    let env = alone(&home);
    let mut diff = harlo_git::reading(&repo, &env).await;
    diff.arg("diff").args(harlo_git::DIFF).arg("HEAD");
    let diff = diff.output().await.expect("git runs");
    let text = String::from_utf8_lossy(&diff.stdout);
    assert!(text.contains("-alpha\n+omega"), "{text}");
    let mut status = harlo_git::reading(&repo, &env).await;
    status
        .args(["status", "--porcelain"])
        .args(harlo_git::STATUS);
    let status = status.output().await.expect("git runs");
    assert_eq!(String::from_utf8_lossy(&status.stdout), " M a.txt\n");
    let mut listed = harlo_git::quiet(&repo, &env);
    listed.args(["ls-files", "--others", "--exclude-standard"]);
    assert!(listed.output().await.expect("git runs").status.success());
    assert_eq!(ran(dir.path()), [""; 0]);
}

#[tokio::test]
async fn a_filter_the_user_set_up_still_runs() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (home, repo) = (dir.path().join("home"), dir.path().join("repo"));
    for folder in [&home, &repo] {
        std::fs::create_dir_all(folder).expect("made");
    }
    git(&repo, &home, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "alpha\n").expect("written");
    std::fs::write(repo.join(".gitattributes"), "*.txt filter=lfs\n").expect("written");
    git(&repo, &home, &["add", "."]);
    git(&repo, &home, &["commit", "-qm", "first"]);
    std::fs::write(repo.join("a.txt"), "omega\n").expect("written");
    let (theirs, own) = (program(dir.path(), "theirs"), program(dir.path(), "own"));
    git(
        &repo,
        &home,
        &["config", "--global", "filter.lfs.clean", &theirs],
    );
    git(&repo, &home, &["config", "filter.lfs.clean", &own]);

    let mut diff = harlo_git::reading(&repo, &alone(&home)).await;
    diff.arg("diff").args(harlo_git::DIFF).arg("HEAD");
    let text = diff.output().await.expect("git runs").stdout;
    assert!(String::from_utf8_lossy(&text).contains("+omega"));
    assert_eq!(ran(dir.path()), ["theirs"]);
}
