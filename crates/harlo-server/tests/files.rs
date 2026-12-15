//! Saving project files through the HTTP client.

// Rust guideline compliant 2026-10-09

mod support;

use std::fs;

use harlo_core::files::MAX_OPEN;
use harlo_core::server::FileRead;
use support::Sandbox;

#[tokio::test]
async fn the_largest_editable_file_round_trips_and_still_checks_for_conflicts() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let project = sandbox.project();
    let folder = project.to_str().expect("UTF-8 path");
    let path = "large.txt";
    let before = "é".repeat(MAX_OPEN / 'é'.len_utf8());
    client
        .write_file(folder, path, before.as_bytes().to_vec())
        .await
        .expect("ordinary save at the editor limit");
    // These two characters differ only in the final byte of their UTF-8 encoding.
    let mut after = before.clone();
    after.pop();
    after.push('è');
    assert!(
        client
            .write_file_checked(folder, path, after.as_bytes().to_vec(), Some(&before))
            .await
            .expect("checked save at the editor limit")
    );
    assert!(
        !client
            .write_file_checked(folder, path, b"stale".to_vec(), Some(&before))
            .await
            .expect("conflict at the last byte")
    );
    let saved = client
        .read_file(folder, path, MAX_OPEN)
        .await
        .expect("read back");
    assert!(
        matches!(&saved, FileRead::Whole(bytes) if bytes == after.as_bytes()),
        "the entire revision was preserved"
    );
    let size = u64::try_from(after.len()).expect("a file's size");
    let cut = client
        .read_file(folder, path, MAX_OPEN - 1)
        .await
        .expect("read back");
    assert!(
        matches!(cut, FileRead::TooLarge(Some(n)) if n == size),
        "a byte less allowed isn't read at all"
    );
}

#[tokio::test]
async fn oversized_saves_leave_the_original_intact_and_other_routes_keep_their_limit() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let project = sandbox.project();
    let folder = project.to_str().expect("UTF-8 path");
    let path = "keep.txt";
    fs::write(project.join(path), "original").expect("original file");
    let error = client
        .write_file_checked(folder, path, vec![b'x'; MAX_OPEN + 1], Some("original"))
        .await
        .expect_err("checked save above the editor limit");
    assert_eq!(error.http_status(), Some(413));
    assert!(error.to_string().contains("8 MiB"), "{error}");
    let error = client
        .write_file(folder, path, vec![b'x'; MAX_OPEN + 1])
        .await
        .expect_err("ordinary save above the editor limit");
    assert_eq!(error.http_status(), Some(413));
    assert_eq!(
        fs::read(project.join(path)).expect("unchanged"),
        b"original"
    );

    // The adjacent JSON route should still reject bodies over 2 MiB.
    let error = client
        .watch_file(folder, &"x".repeat(2 * 1024 * 1024))
        .await
        .expect_err("oversized watch request");
    assert_eq!(error.http_status(), Some(413));
}

#[tokio::test]
async fn checked_saves_distinguish_missing_empty_changed_and_deleted_files() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let project = sandbox.project();
    let folder = project.to_str().expect("UTF-8 path");
    let path = "new/notes ü.txt";
    let file = project.join(path);
    let save = |expected| client.write_file_checked(folder, path, b"mine".to_vec(), expected);

    assert!(!save(Some("")).await.expect("missing"));
    assert!(!file.exists());
    assert!(save(None).await.expect("create"));
    fs::write(&file, "").expect("empty the file");
    assert!(!save(None).await.expect("already exists"));
    assert!(save(Some("")).await.expect("replace an empty file"));
    fs::write(&file, "théirs\r\n").expect("external edit");
    assert!(!save(Some("mine")).await.expect("stale edit"));
    assert!(
        !save(Some("théirs\n"))
            .await
            .expect("different line endings")
    );
    assert_eq!(fs::read_to_string(&file).expect("preserved"), "théirs\r\n");
    assert!(save(Some("théirs\r\n")).await.expect("current text"));
    assert_eq!(fs::read(&file).expect("saved"), b"mine");
    fs::remove_file(&file).expect("external deletion");
    assert!(!save(Some("mine")).await.expect("deleted"));
    assert_eq!(
        fs::read_dir(project.join("new")).expect("folder").count(),
        0
    );
}

#[tokio::test]
async fn only_one_save_can_replace_the_same_revision() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let project = sandbox.project();
    let folder = project.to_str().expect("UTF-8 path");
    fs::write(project.join("notes"), "before").expect("original");
    let (first, second) = tokio::try_join!(
        client.write_file_checked(folder, "notes", b"first".to_vec(), Some("before")),
        client.write_file_checked(folder, "./notes", b"second".to_vec(), Some("before")),
    )
    .expect("two attempts");
    assert_ne!(first, second);
    assert_eq!(
        fs::read_to_string(project.join("notes")).expect("winner"),
        if first { "first" } else { "second" }
    );
}

#[cfg(unix)]
#[tokio::test]
async fn ordinary_saves_replace_the_file_keep_its_mode_and_refuse_links() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let project = sandbox.project();
    let folder = project.to_str().expect("UTF-8 path");
    let file = project.join("script");
    fs::write(&file, "old").expect("original");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).expect("executable");
    let old = project.join("original");
    fs::hard_link(&file, &old).expect("another name for the old inode");
    client
        .write_file(folder, "script", b"new".to_vec())
        .await
        .expect("save");
    assert_eq!(fs::read(old).expect("not truncated"), b"old");
    assert_eq!(
        fs::metadata(&file).expect("saved").permissions().mode() & 0o777,
        0o750
    );

    symlink(&file, project.join("link")).expect("file link");
    symlink(sandbox.dir.path(), project.join("out")).expect("directory link");
    for path in ["link", "out/new/file", "../escape"] {
        client
            .write_file(folder, path, b"bad".to_vec())
            .await
            .expect_err("unsafe path");
    }
    assert!(project.join("link").is_symlink());
    assert_eq!(fs::read(file).expect("link target"), b"new");
    assert!(!sandbox.dir.path().join("new").exists());
}

#[tokio::test]
async fn checked_save_never_falls_back_to_an_unchecked_post() {
    use harlo_client::{Client, Endpoint};

    // An older server accepts POST regardless of the query parameters.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let older = axum::Router::new().route(
        "/api/experimental/fs/write",
        axum::routing::post(|| async {}),
    );
    let server = tokio::spawn(async move {
        axum::serve(listener, older).await.expect("serve");
    });
    let client = Client::new(Endpoint::new(url, None));
    let error = client
        .write_file_checked("project", "notes", b"draft".to_vec(), Some("old"))
        .await
        .expect_err("unsupported");
    server.abort();
    assert!(
        error.to_string().contains("Update Harlo's server"),
        "{error}"
    );
}
