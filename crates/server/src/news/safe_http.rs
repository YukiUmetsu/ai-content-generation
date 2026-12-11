//! The one outbound HTTP client of the news desk.
//!
//! It is the SSRF boundary: it only reaches public addresses over `https`,
//! never fetches YouTube hosts, caps redirects and body size, and never lets
//! the request URL (which can carry a bot token) into an error value.

use std::error::Error as StdError;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{StatusCode, header, redirect};
use url::{Host, Url};

const USER_AGENT: &str = "ContentGenNews/1.0 (+local)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REDIRECTS: usize = 3;
const BLOCKED_HOSTS: [&str; 3] = ["youtube.com", "youtu.be", "googlevideo.com"];

/// Which rules apply. `Testing` only additionally lets `http` and loopback through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Public,
    Testing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    BlockedAddress,
    BlockedScheme,
    BlockedHost,
    TooLarge,
    Timeout,
    TooManyRedirects,
    Status(u16),
    Network,
}

impl FetchError {
    /// Stable short name for storage.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::BlockedAddress => "blocked-address",
            Self::BlockedScheme => "blocked-scheme",
            Self::BlockedHost => "blocked-host",
            Self::TooLarge => "too-large",
            Self::Timeout => "timeout",
            Self::TooManyRedirects => "too-many-redirects",
            Self::Status(_) => "status",
            Self::Network => "network",
        }
    }
}

// Display is fixed text (plus a status code): it never carries a URL.
impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status(code) => write!(f, "http status {code}"),
            other => f.write_str(other.kind()),
        }
    }
}

impl StdError for FetchError {}

/// Whether `ip` is a globally routable address. IPv4-mapped IPv6 is judged as IPv4.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..=127).contains(&b)) // CGNAT 100.64/10
        || (a == 198 && (18..=19).contains(&b)) // benchmarking 198.18/15
        || a >= 240) // reserved 240/4
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (first & 0xfe00) == 0xfc00 // ULA fc00::/7
        || (first & 0xffc0) == 0xfe80 // link-local fe80::/10
        || (first == 0x2001 && ip.segments()[1] == 0x0db8)) // documentation
}

fn address_allowed(ip: IpAddr, mode: Mode) -> bool {
    is_public_ip(ip) || (mode == Mode::Testing && ip.to_canonical().is_loopback())
}

/// The single place the scheme, host, IP-literal and hop rules live.
pub fn redirect_allowed(next: &Url, hops: usize, mode: Mode) -> Result<(), FetchError> {
    if hops > MAX_REDIRECTS {
        return Err(FetchError::TooManyRedirects);
    }
    // An IP-literal host is judged before the scheme so a private target is
    // always stored as `blocked-address`, whatever its scheme.
    match next.host() {
        Some(Host::Ipv4(ip)) => literal_ok(IpAddr::V4(ip), mode)?,
        Some(Host::Ipv6(ip)) => literal_ok(IpAddr::V6(ip), mode)?,
        _ => {}
    }
    match next.scheme() {
        "https" => {}
        "http" if mode == Mode::Testing => {}
        _ => return Err(FetchError::BlockedScheme),
    }
    match next.host() {
        None => Err(FetchError::BlockedHost),
        Some(Host::Domain(domain)) => {
            if domain_is_blocked(domain) {
                Err(FetchError::BlockedHost)
            } else {
                Ok(())
            }
        }
        Some(_) => Ok(()),
    }
}

fn domain_is_blocked(domain: &str) -> bool {
    let d = domain.trim_end_matches('.').to_ascii_lowercase();
    BLOCKED_HOSTS
        .iter()
        .any(|b| d == *b || d.ends_with(&format!(".{b}")))
}

/// Whether `url` names a host that is never fetched (YouTube and its media hosts),
/// so callers can mark it without a request. Uses the same list as every fetch.
pub fn is_blocked_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain_is_blocked(domain),
        _ => false,
    }
}

fn literal_ok(ip: IpAddr, mode: Mode) -> Result<(), FetchError> {
    if address_allowed(ip, mode) {
        Ok(())
    } else {
        Err(FetchError::BlockedAddress)
    }
}

/// Resolves through the system resolver and drops every non-public answer.
struct PublicOnlyResolver {
    mode: Mode,
}

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let mode = self.mode;
        Box::pin(async move {
            let host = name.as_str().to_string();
            let found = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|_| Box::new(FetchError::Network) as Box<dyn StdError + Send + Sync>)?;
            let kept: Vec<SocketAddr> = found.filter(|a| address_allowed(a.ip(), mode)).collect();
            if kept.is_empty() {
                return Err(Box::new(FetchError::BlockedAddress) as Box<dyn StdError + Send + Sync>);
            }
            Ok(Box::new(kept.into_iter()) as Addrs)
        })
    }
}

/// Finds a `FetchError` we raised inside reqwest's error chain, else classifies it.
fn classify(err: &reqwest::Error) -> FetchError {
    let mut source: Option<&(dyn StdError + 'static)> = Some(err);
    while let Some(e) = source {
        if let Some(fe) = e.downcast_ref::<FetchError>() {
            return fe.clone();
        }
        source = e.source();
    }
    if err.is_timeout() {
        FetchError::Timeout
    } else {
        FetchError::Network
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FetchRequest<'a> {
    pub url: &'a Url,
    pub max_bytes: usize,
    pub etag: Option<&'a str>,
    pub last_modified: Option<&'a str>,
    pub accept: &'a str,
}

#[derive(Debug)]
pub enum Fetched {
    NotModified,
    Body {
        final_url: Url,
        status: u16,
        content_type: Option<String>,
        etag: Option<String>,
        last_modified: Option<String>,
        bytes: Vec<u8>,
    },
}

#[derive(Clone)]
pub struct SafeHttp {
    client: reqwest::Client,
    /// For `post_json`: follows no redirect, since a Bot API URL holds the token.
    post_client: reqwest::Client,
    mode: Mode,
}

impl SafeHttp {
    pub fn public() -> Result<Self, FetchError> {
        Self::build(Mode::Public)
    }

    /// Differs from `public()` only in allowing `http` and loopback addresses.
    pub fn for_testing() -> Result<Self, FetchError> {
        Self::build(Mode::Testing)
    }

    fn build(mode: Mode) -> Result<Self, FetchError> {
        let policy = redirect::Policy::custom(move |attempt| {
            match redirect_allowed(attempt.url(), attempt.previous().len(), mode) {
                Ok(()) => attempt.follow(),
                Err(e) => attempt.error(e),
            }
        });
        let client = Self::client(mode, policy)?;
        let post_client = Self::client(mode, redirect::Policy::none())?;
        Ok(Self {
            client,
            post_client,
            mode,
        })
    }

    fn client(mode: Mode, policy: redirect::Policy) -> Result<reqwest::Client, FetchError> {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .redirect(policy)
            // A redirect would otherwise carry the previous URL, which may
            // hold a token, to the next host.
            .referer(false)
            // A proxy (ALL_PROXY/HTTPS_PROXY, or the macOS system settings)
            // would resolve the target itself, bypassing PublicOnlyResolver.
            .no_proxy()
            .dns_resolver(Arc::new(PublicOnlyResolver { mode }))
            .build()
            .map_err(|_| FetchError::Network)
    }

    pub async fn get(&self, req: FetchRequest<'_>) -> Result<Fetched, FetchError> {
        redirect_allowed(req.url, 0, self.mode)?;
        let mut builder = self
            .client
            .get(req.url.clone())
            .header(header::ACCEPT, req.accept);
        if let Some(etag) = req.etag {
            builder = builder.header(header::IF_NONE_MATCH, etag);
        }
        if let Some(lm) = req.last_modified {
            builder = builder.header(header::IF_MODIFIED_SINCE, lm);
        }
        let mut resp = builder.send().await.map_err(|e| classify(&e))?;
        let status = resp.status();
        if status == StatusCode::NOT_MODIFIED {
            return Ok(Fetched::NotModified);
        }
        if !status.is_success() {
            return Err(FetchError::Status(status.as_u16()));
        }
        let text_header = |name: header::HeaderName| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let content_type = text_header(header::CONTENT_TYPE);
        let etag = text_header(header::ETAG);
        let last_modified = text_header(header::LAST_MODIFIED);
        let final_url = resp.url().clone();
        let bytes = read_capped(&mut resp, req.max_bytes).await?;
        Ok(Fetched::Body {
            final_url,
            status: status.as_u16(),
            content_type,
            etag,
            last_modified,
            bytes,
        })
    }

    /// POSTs JSON and returns the status and capped body whatever the status is
    /// (the Bot API explains failures in the body). Used for the Bot API. A
    /// redirect is not followed: its status comes back as it is.
    pub async fn post_json(
        &self,
        url: &Url,
        body: &serde_json::Value,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<(u16, Vec<u8>), FetchError> {
        redirect_allowed(url, 0, self.mode)?;
        let mut resp = self
            .post_client
            .post(url.clone())
            .timeout(timeout)
            .json(body)
            .send()
            .await
            .map_err(|e| classify(&e))?;
        let status = resp.status().as_u16();
        let bytes = read_capped(&mut resp, max_bytes).await?;
        Ok((status, bytes))
    }
}

async fn read_capped(
    resp: &mut reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, FetchError> {
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| classify(&e))? {
        if out.len() + chunk.len() > max_bytes {
            return Err(FetchError::TooLarge);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn req(u: &Url, max_bytes: usize) -> FetchRequest<'_> {
        FetchRequest {
            url: u,
            max_bytes,
            etag: None,
            last_modified: None,
            accept: "*/*",
        }
    }

    /// Serves `handler(request_head) -> raw response bytes` on loopback.
    async fn stub<F>(handler: F) -> String
    where
        F: Fn(&str) -> Vec<u8> + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = std::sync::Arc::new(handler);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let mut head = String::new();
                    while !head.contains("\r\n\r\n") {
                        let Ok(n) = sock.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        head.push_str(&String::from_utf8_lossy(&buf[..n]));
                    }
                    let out = handler(&head);
                    let _ = sock.write_all(&out).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        format!("http://{addr}")
    }

    fn ok(body: &[u8]) -> Vec<u8> {
        let mut v = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\ncontent-type: text/plain\r\netag: \"v1\"\r\nconnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn is_public_ip_table() {
        let public = [
            "8.8.8.8",
            "1.1.1.1",
            "2606:4700::1111",
            "100.63.255.255",
            "198.20.0.1",
        ];
        let non_public = [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "198.18.0.1",
            "198.19.255.255",
            "::1",
            "::",
            "ff02::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "2001:db8::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.5",
            "::ffff:169.254.169.254",
            "::ffff:100.64.0.1",
        ];
        for s in public {
            assert!(is_public_ip(s.parse().unwrap()), "{s} should be public");
        }
        for s in non_public {
            assert!(!is_public_ip(s.parse().unwrap()), "{s} should be refused");
        }
    }

    #[tokio::test]
    async fn public_client_refuses_ip_literal_loopback() {
        let http = SafeHttp::public().unwrap();
        let u = url("https://127.0.0.1/");
        let err = http.get(req(&u, 1000)).await.unwrap_err();
        assert!(matches!(err, FetchError::BlockedAddress), "{err:?}");
        assert_eq!(err.kind(), "blocked-address");
    }

    #[tokio::test]
    async fn public_client_refuses_http() {
        let http = SafeHttp::public().unwrap();
        let u = url("http://example.com/");
        let err = http.get(req(&u, 1000)).await.unwrap_err();
        assert!(matches!(err, FetchError::BlockedScheme), "{err:?}");
    }

    #[tokio::test]
    async fn public_client_refuses_name_resolving_to_loopback() {
        let http = SafeHttp::public().unwrap();
        let u = url("https://localhost/");
        let err = http.get(req(&u, 1000)).await.unwrap_err();
        assert!(matches!(err, FetchError::BlockedAddress), "{err:?}");
    }

    #[tokio::test]
    async fn blocks_youtube_hosts() {
        let http = SafeHttp::public().unwrap();
        for s in [
            "https://www.youtube.com/watch?v=x",
            "https://rr1---sn.googlevideo.com/x",
            "https://youtu.be/x",
            "https://youtube.com/",
        ] {
            let u = url(s);
            let err = http.get(req(&u, 1000)).await.unwrap_err();
            assert!(matches!(err, FetchError::BlockedHost), "{s}: {err:?}");
        }
        // Not a subdomain of a blocked host.
        let u = url("https://notyoutube.com/");
        assert!(redirect_allowed(&u, 0, Mode::Public).is_ok());
    }

    #[tokio::test]
    async fn size_cap_stops_reading() {
        let base = stub(|_| ok(&vec![b'a'; 3_000_000])).await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/big"));
        let err = http.get(req(&u, 2_000_000)).await.unwrap_err();
        assert!(matches!(err, FetchError::TooLarge), "{err:?}");
    }

    #[tokio::test]
    async fn body_and_validators_come_back() {
        let base = stub(|_| ok(b"hello")).await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/x"));
        match http.get(req(&u, 1000)).await.unwrap() {
            Fetched::Body {
                status,
                bytes,
                etag,
                content_type,
                final_url,
                ..
            } => {
                assert_eq!(status, 200);
                assert_eq!(bytes, b"hello");
                assert_eq!(etag.as_deref(), Some("\"v1\""));
                assert_eq!(content_type.as_deref(), Some("text/plain"));
                assert_eq!(final_url, u);
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn not_modified_passes_through() {
        let base = stub(|head| {
            if head.to_ascii_lowercase().contains("if-none-match: \"v1\"") {
                b"HTTP/1.1 304 Not Modified\r\nconnection: close\r\n\r\n".to_vec()
            } else {
                ok(b"fresh")
            }
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/feed"));
        let mut r = req(&u, 1000);
        r.etag = Some("\"v1\"");
        assert!(matches!(http.get(r).await.unwrap(), Fetched::NotModified));
    }

    #[tokio::test]
    async fn sends_user_agent_and_status_errors() {
        let base = stub(|head| {
            assert!(head.contains("ContentGenNews/1.0 (+local)"), "{head}");
            b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                .to_vec()
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/x"));
        let err = http.get(req(&u, 1000)).await.unwrap_err();
        assert!(matches!(err, FetchError::Status(503)), "{err:?}");
        assert_eq!(err.kind(), "status");
    }

    #[test]
    fn redirect_to_private_is_refused() {
        for s in [
            "http://10.0.0.5/",
            "https://10.0.0.5/",
            "https://169.254.169.254/latest/meta-data",
            "https://[::ffff:10.0.0.5]/",
            "https://[fd00::1]/",
        ] {
            let e = redirect_allowed(&url(s), 1, Mode::Public).unwrap_err();
            assert!(matches!(e, FetchError::BlockedAddress), "{s}: {e:?}");
        }
        let e = redirect_allowed(&url("https://10.0.0.5/"), 1, Mode::Public).unwrap_err();
        assert!(matches!(e, FetchError::BlockedAddress));
        let e = redirect_allowed(&url("https://www.youtube.com/"), 1, Mode::Public).unwrap_err();
        assert!(matches!(e, FetchError::BlockedHost));
        assert!(redirect_allowed(&url("https://8.8.8.8/"), 3, Mode::Public).is_ok());
        let e = redirect_allowed(&url("https://8.8.8.8/"), 4, Mode::Public).unwrap_err();
        assert!(matches!(e, FetchError::TooManyRedirects));
        // Testing mode lets loopback and http through, nothing else.
        assert!(redirect_allowed(&url("http://127.0.0.1/"), 1, Mode::Testing).is_ok());
        assert!(redirect_allowed(&url("http://10.0.0.5/"), 1, Mode::Testing).is_err());
    }

    #[tokio::test]
    async fn redirect_to_private_is_refused_end_to_end() {
        let base = stub(|_| {
            b"HTTP/1.1 302 Found\r\nlocation: http://10.0.0.5/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                .to_vec()
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/x"));
        let err = http.get(req(&u, 1000)).await.unwrap_err();
        assert!(matches!(err, FetchError::BlockedAddress), "{err:?}");
    }

    #[tokio::test]
    async fn one_redirect_is_followed() {
        let base = stub(|head| {
            if head.starts_with("GET /a ") {
                b"HTTP/1.1 302 Found\r\nlocation: /b\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    .to_vec()
            } else {
                ok(b"done")
            }
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/a"));
        match http.get(req(&u, 1000)).await.unwrap() {
            Fetched::Body {
                final_url, bytes, ..
            } => {
                assert_eq!(final_url.path(), "/b");
                assert_eq!(bytes, b"done");
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn four_redirects_fail() {
        let base = stub(|head| {
            // /0 -> /1 -> /2 -> /3 -> /4 -> /5 ...
            let n: u32 = head
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.trim_start_matches('/').parse().ok())
                .unwrap_or(0);
            format!(
                "HTTP/1.1 302 Found\r\nlocation: /{}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                n + 1
            )
            .into_bytes()
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/0"));
        let err = http.get(req(&u, 1000)).await.unwrap_err();
        assert!(matches!(err, FetchError::TooManyRedirects), "{err:?}");
    }

    #[tokio::test]
    async fn three_redirects_are_allowed() {
        let base = stub(|head| {
            let n: u32 = head
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.trim_start_matches('/').parse().ok())
                .unwrap_or(0);
            if n >= 3 {
                ok(b"end")
            } else {
                format!(
                    "HTTP/1.1 302 Found\r\nlocation: /{}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                    n + 1
                )
                .into_bytes()
            }
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/0"));
        assert!(matches!(
            http.get(req(&u, 1000)).await.unwrap(),
            Fetched::Body { .. }
        ));
    }

    #[tokio::test]
    async fn error_text_never_contains_url_path() {
        let base = stub(|_| {
            b"HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                .to_vec()
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/bot123:SECRET/x"));
        let err = http.get(req(&u, 1000)).await.unwrap_err();
        assert!(!format!("{err}").contains("SECRET"));
        assert!(!format!("{err:?}").contains("SECRET"));
        // Connection failure path too.
        let dead = url("http://127.0.0.1:1/bot123:SECRET/x");
        let err = http
            .post_json(&dead, &serde_json::json!({}), 1000, Duration::from_secs(2))
            .await
            .unwrap_err();
        assert!(!format!("{err}").contains("SECRET"));
        assert!(!format!("{err:?}").contains("SECRET"));
    }

    #[tokio::test]
    async fn post_json_sends_body_and_returns_status() {
        let base = stub(|head| {
            assert!(head.starts_with("POST /bot/send "), "{head}");
            assert!(head.to_ascii_lowercase().contains("application/json"));
            ok(b"{\"ok\":true}")
        })
        .await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/bot/send"));
        let (status, body) = http
            .post_json(
                &u,
                &serde_json::json!({"a": 1}),
                1000,
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, b"{\"ok\":true}");
    }

    /// A stub that records each request head and redirects `/a` to `/b`.
    async fn redirecting_stub(
        status: &'static str,
    ) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let base = stub(move |head| {
            log.lock().unwrap().push(head.to_ascii_lowercase());
            if head.contains(" /a ") {
                format!(
                    "HTTP/1.1 {status}\r\nlocation: /b\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                )
                .into_bytes()
            } else {
                ok(b"{\"ok\":true}")
            }
        })
        .await;
        (base, seen)
    }

    #[tokio::test]
    async fn a_redirect_does_not_send_the_previous_url_as_referer() {
        let (base, seen) = redirecting_stub("302 Found").await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/a"));
        assert!(matches!(
            http.get(req(&u, 1000)).await.unwrap(),
            Fetched::Body { .. }
        ));
        let heads = seen.lock().unwrap().clone();
        assert_eq!(heads.len(), 2, "the redirect is followed");
        assert!(!heads[1].contains("referer:"), "{}", heads[1]);
    }

    #[tokio::test]
    async fn post_json_does_not_follow_redirects() {
        let (base, seen) = redirecting_stub("307 Temporary Redirect").await;
        let http = SafeHttp::for_testing().unwrap();
        let u = url(&format!("{base}/a"));
        let (status, _) = http
            .post_json(
                &u,
                &serde_json::json!({"a": 1}),
                1000,
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(status, 307);
        assert_eq!(
            seen.lock().unwrap().len(),
            1,
            "the redirect is not followed"
        );
    }

    #[tokio::test]
    async fn public_post_json_refuses_private_literal() {
        let http = SafeHttp::public().unwrap();
        let err = http
            .post_json(
                &url("https://192.168.0.1/x"),
                &serde_json::json!({}),
                10,
                Duration::from_secs(1),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, FetchError::BlockedAddress));
    }
}
