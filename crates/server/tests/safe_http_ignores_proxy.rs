//! Own test binary: it changes process environment, so it must not share a
//! process with other tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use contentgen_server::news::safe_http::{FetchRequest, Fetched, SafeHttp};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

async fn serve(listener: TcpListener, hits: Arc<AtomicUsize>) {
    loop {
        let Ok((mut sock, _)) = listener.accept().await else {
            return;
        };
        hits.fetch_add(1, Ordering::SeqCst);
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                .await;
        });
    }
}

#[tokio::test]
async fn system_proxy_variables_are_ignored() {
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy.local_addr().unwrap();
    let proxy_hits = Arc::new(AtomicUsize::new(0));
    tokio::spawn(serve(proxy, proxy_hits.clone()));

    let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target_addr = target.local_addr().unwrap();
    let target_hits = Arc::new(AtomicUsize::new(0));
    tokio::spawn(serve(target, target_hits.clone()));

    // Single test in this binary, so nothing else reads the environment concurrently.
    for var in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        unsafe { std::env::set_var(var, format!("http://{proxy_addr}")) };
    }
    unsafe { std::env::remove_var("NO_PROXY") };

    let http = SafeHttp::for_testing().unwrap();
    let url = Url::parse(&format!("http://{target_addr}/x")).unwrap();
    let fetched = http
        .get(FetchRequest {
            url: &url,
            max_bytes: 100,
            etag: None,
            last_modified: None,
            accept: "*/*",
        })
        .await
        .unwrap();
    assert!(matches!(fetched, Fetched::Body { .. }));
    assert_eq!(
        proxy_hits.load(Ordering::SeqCst),
        0,
        "request went via proxy"
    );
    assert_eq!(target_hits.load(Ordering::SeqCst), 1);
}
