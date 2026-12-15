//! A file over the limit is never downloaded whole, whatever length the
//! server declares for it.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use harlo_client::{Client, Endpoint, FileRead};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

const LIMIT: usize = 64 * 1024;

/// Answers one request with `size` bytes in chunks, or with their length
/// declared first, and counts what it could send.
async fn serve(size: usize, declared: bool) -> (Client, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("its address");
    let sent = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&sent);
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("a request");
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).await;
        let head = if declared {
            format!("HTTP/1.1 200 OK\r\ncontent-length: {size}\r\n\r\n")
        } else {
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n".to_owned()
        };
        stream.write_all(head.as_bytes()).await.expect("the head");
        let mut left = size;
        while left > 0 {
            let part = left.min(8 * 1024);
            let mut out = Vec::new();
            if !declared {
                out.extend_from_slice(format!("{part:x}\r\n").as_bytes());
            }
            out.resize(out.len() + part, b'x');
            if !declared {
                out.extend_from_slice(b"\r\n");
            }
            // The client hung up: nothing more is wanted.
            if stream.write_all(&out).await.is_err() {
                return;
            }
            counted.fetch_add(part, Ordering::SeqCst);
            left -= part;
        }
        if !declared {
            let _ = stream.write_all(b"0\r\n\r\n").await;
        }
    });
    let client = Client::new(Endpoint::new(format!("http://{address}"), None));
    (client, sent)
}

#[tokio::test]
async fn a_file_up_to_the_limit_is_read_whole() {
    for declared in [true, false] {
        for size in [0, LIMIT - 1, LIMIT] {
            let (client, _) = serve(size, declared).await;
            let read = client.read_file("/p", "a.txt", LIMIT).await.expect("read");
            assert_eq!(
                read,
                FileRead::Whole(vec![b'x'; size]),
                "declared {declared}"
            );
        }
    }
}

#[tokio::test]
async fn a_larger_file_is_refused_by_its_length_or_cut_off() {
    let (client, _) = serve(LIMIT + 1, true).await;
    let read = client.read_file("/p", "a.txt", LIMIT).await.expect("read");
    let size = u64::try_from(LIMIT + 1).ok();
    assert_eq!(read, FileRead::TooLarge(size));

    let (client, _) = serve(LIMIT + 1, false).await;
    let read = client.read_file("/p", "a.txt", LIMIT).await.expect("read");
    assert_eq!(read, FileRead::TooLarge(None));
}

#[tokio::test]
async fn an_oversized_transfer_stops_early() {
    // More than the sockets' buffers can swallow.
    let size = 64 * 1024 * 1024;
    for declared in [true, false] {
        let (client, sent) = serve(size, declared).await;
        let read = client.read_file("/p", "a.txt", LIMIT).await.expect("read");
        assert!(matches!(read, FileRead::TooLarge(_)));
        drop(client);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let sent = sent.load(Ordering::SeqCst);
        assert!(sent < size / 2, "{sent} bytes left the server");
    }
}
