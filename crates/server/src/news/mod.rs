pub mod capture;
pub mod config;
pub mod feeds;
pub mod html_text;
pub mod robots;
pub mod safe_http;
pub mod sources;
pub mod urls;

/// Errors shared by the news desk modules. Later tasks add variants.
#[derive(Debug, thiserror::Error)]
pub enum NewsError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("fetch failed: {0}")]
    Fetch(safe_http::FetchError),

    #[error("feed parse failed")]
    ParseFailed,

    #[error("invalid news desk data: {0}")]
    Invalid(String),
}
