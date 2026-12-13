//! The loopback stub the news desk tests share: feeds, article pages,
//! robots.txt, Hacker News search and a fake Bot API. Nothing leaves the machine.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use http_body_util::BodyExt;
use serde_json::{Value, json};

pub const TOKEN: &str = "123456:E2E-token_value-0123456789abcdefABCDEF";

#[derive(Default)]
pub struct Stub {
    pub requests: usize,
    pub by_path: HashMap<String, usize>,
    pub feeds: HashMap<String, String>,
    pub pages: HashMap<String, String>,
    pub down: HashSet<String>,
    /// The robots.txt text; absent means everything is allowed.
    pub robots: Option<String>,
    /// An ETag per page path; a matching If-None-Match gets a 304.
    pub etags: HashMap<String, String>,
    /// The If-None-Match header of each page request, in order.
    pub sent_validators: Vec<Option<String>>,
    /// Hacker News search replies by the queried URL.
    pub hn: HashMap<String, String>,
    pub sent: Vec<Value>,
    pub answered: Vec<Value>,
    /// `editMessageText` bodies, in order.
    pub edited: Vec<Value>,
    /// When set, `editMessageText` is refused with a Bot API error.
    pub edit_fails: bool,
    pub updates: VecDeque<Value>,
}

pub type Shared = Arc<Mutex<Stub>>;

pub fn reply(content_type: &'static str, body: String) -> Response {
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

pub async fn serve(State(stub): State<Shared>, request: axum::extract::Request) -> Response {
    let path = request.uri().path().to_string();
    let query = request.uri().query().unwrap_or_default().to_string();
    let if_none_match = request
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = request
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let mut stub = stub.lock().unwrap();
    stub.requests += 1;
    *stub.by_path.entry(path.clone()).or_default() += 1;
    if let Some(method) = path.strip_prefix(&format!("/bot{TOKEN}/")) {
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        let result = match method {
            "sendMessage" => {
                stub.sent.push(body);
                json!({"message_id": stub.sent.len()})
            }
            "getUpdates" => stub.updates.pop_front().unwrap_or_else(|| json!([])),
            "answerCallbackQuery" => {
                stub.answered.push(body);
                json!(true)
            }
            "editMessageText" => {
                stub.edited.push(body.clone());
                if stub.edit_fails {
                    return (
                        StatusCode::BAD_REQUEST,
                        [(header::CONTENT_TYPE, "application/json")],
                        json!({"ok": false, "error_code": 400,
                               "description": "Bad Request: message can't be edited"})
                        .to_string(),
                    )
                        .into_response();
                }
                json!({"message_id": body["message_id"], "text": body["text"]})
            }
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        return reply(
            "application/json",
            json!({"ok": true, "result": result}).to_string(),
        );
    }
    if path == "/robots.txt" && stub.down.contains(&path) {
        return (StatusCode::SERVICE_UNAVAILABLE, "down").into_response();
    }
    if path == "/robots.txt" {
        let text = stub
            .robots
            .clone()
            .unwrap_or_else(|| "User-agent: *\nAllow: /\n".into());
        return reply("text/plain", text);
    }
    if path == "/api/v1/search" {
        let wanted = url::form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == "query")
            .map(|(_, value)| value.into_owned())
            .unwrap_or_default();
        let hits = stub.hn.get(&wanted).cloned();
        return reply(
            "application/json",
            hits.unwrap_or_else(|| r#"{"hits":[]}"#.into()),
        );
    }
    if stub.down.contains(&path) {
        return (StatusCode::SERVICE_UNAVAILABLE, "down").into_response();
    }
    if let Some(feed) = stub.feeds.get(&path) {
        return reply("application/rss+xml", feed.clone());
    }
    if let Some(page) = stub.pages.get(&path).cloned() {
        stub.sent_validators.push(if_none_match.clone());
        if let Some(etag) = stub.etags.get(&path) {
            if if_none_match.as_deref() == Some(etag.as_str()) {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            return (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                    (header::ETAG, etag.as_str()),
                ],
                page,
            )
                .into_response();
        }
        return reply("text/html; charset=utf-8", page);
    }
    (StatusCode::NOT_FOUND, "missing").into_response()
}

pub fn rss(items: &[(&str, &str)]) -> String {
    let items: String = items
        .iter()
        .map(|(title, link)| format!("<item><title>{title}</title><link>{link}</link></item>"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><title>Feed</title><link>https://example.com/</link><description>fixture</description>{items}</channel></rss>"#
    )
}

pub fn page(paragraph: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><title>Article</title></head><body><article><p>{paragraph}</p></article></body></html>"
    )
}

/// Starts the stub on a free loopback port and returns its base URL.
pub async fn spawn(stub: Shared) -> url::Url {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let app = axum::Router::new().fallback(serve).with_state(stub);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}
