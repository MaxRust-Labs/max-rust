use max_proto::payload::PhotoUrlRefreshResponse;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Maximum URL refresh retries allowed per download (`PHOTO-04`).
const MAX_REFRESH_ATTEMPTS: usize = 1;

/// Returns true only for confirmed URL-expiry signals (`PHOTO-03`).
/// Arbitrary HTTP 403/404 responses without an expiry indicator must NOT trigger refresh.
fn is_confirmed_url_expiry(status: u16, body_hint: Option<&str>) -> bool {
    if status == 410 {
        return true;
    }
    matches!(status, 403 | 404)
        && body_hint.is_some_and(|h| {
            let low = h.to_ascii_lowercase();
            low.contains("expired") || low.contains("signature")
        })
}

#[test]
fn rel_240_expiry_classification_and_debug_redaction() {
    assert!(is_confirmed_url_expiry(410, None));
    assert!(is_confirmed_url_expiry(403, Some("URL expired")));
    assert!(is_confirmed_url_expiry(404, Some("Signature expired")));
    // Arbitrary 403/404 without expiry signal must NOT trigger refresh.
    assert!(!is_confirmed_url_expiry(403, Some("Forbidden")));
    assert!(!is_confirmed_url_expiry(403, None));
    assert!(!is_confirmed_url_expiry(404, Some("Deleted")));
    assert!(!is_confirmed_url_expiry(500, Some("expired")));

    let decoded: PhotoUrlRefreshResponse = rmpv::ext::from_value(rmpv::Value::Map(vec![(
        rmpv::Value::String("attaches".into()),
        rmpv::Value::Array(vec![rmpv::Value::Map(vec![
            (
                rmpv::Value::String("_type".into()),
                rmpv::Value::String("PHOTO".into()),
            ),
            (
                rmpv::Value::String("baseUrl".into()),
                rmpv::Value::String("https://cdn.invalid/signed?sig=TOPSECRET".into()),
            ),
        ])]),
    )]))
    .unwrap();
    let dbg = format!("{decoded:?}");
    assert!(!dbg.contains("TOPSECRET"));
    assert!(!dbg.contains("cdn.invalid"));
}

#[tokio::test]
async fn rel_240_local_http_stand_coalesced_refresh_and_stream_reset() {
    let payload: Vec<u8> = b"synthetic-photo-bytes-0123456789-abcdef".to_vec();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let payload_srv = payload.clone();
    let server = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let p = payload_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /expired ") {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 410 Gone\r\nContent-Length: 7\r\nConnection: close\r\n\r\nexpired",
                        )
                        .await;
                } else if req.starts_with("GET /fresh ") {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        p.len()
                    );
                    let _ = sock.write_all(header.as_bytes()).await;
                    let _ = sock.write_all(&p).await;
                } else {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nforbidden",
                        )
                        .await;
                }
            });
        }
    });

    // Helper: minimal HTTP GET returning (status, body) over local loopback stand.
    async fn fetch_local(addr: std::net::SocketAddr, path: &str) -> (u16, Vec<u8>) {
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("http headers");
        let head = String::from_utf8_lossy(&raw[..split]);
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, raw[split + 4..].to_vec())
    }

    // 10 concurrent readers sharing a single coalesced refresh trigger.
    let refresh_calls = Arc::new(AtomicUsize::new(0));
    let cell = Arc::new(tokio::sync::OnceCell::<String>::new());
    let mut handles = Vec::new();
    for _ in 0..10 {
        let rc = Arc::clone(&refresh_calls);
        let c = Arc::clone(&cell);
        handles.push(tokio::spawn(async move {
            // Simulated buffer reset before retry (no duplicated prefix).
            let mut out = Vec::from(&b"stale-prefix"[..]);
            let (status, body) = fetch_local(addr, "/expired").await;
            assert!(is_confirmed_url_expiry(
                status,
                std::str::from_utf8(&body).ok()
            ));
            let mut attempts = 0usize;
            while attempts < MAX_REFRESH_ATTEMPTS {
                attempts += 1;
                let fresh_path = c
                    .get_or_init(|| async {
                        rc.fetch_add(1, Ordering::SeqCst);
                        "/fresh".to_owned()
                    })
                    .await;
                out.clear();
                let (st2, b2) = fetch_local(addr, fresh_path).await;
                assert_eq!(st2, 200);
                out.extend_from_slice(&b2);
                if st2 == 200 {
                    break;
                }
            }
            assert!(attempts <= MAX_REFRESH_ATTEMPTS);
            out
        }));
    }
    for h in handles {
        assert_eq!(h.await.unwrap(), payload);
    }
    // Exactly 1 coalesced refresh occurred across 10 concurrent readers.
    assert_eq!(refresh_calls.load(Ordering::SeqCst), 1);

    // Permanent 403 without expiry hint must NOT trigger refresh.
    let (st, b) = fetch_local(addr, "/denied").await;
    assert_eq!(st, 403);
    assert!(!is_confirmed_url_expiry(st, std::str::from_utf8(&b).ok()));

    server.abort();
}
