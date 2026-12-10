pub mod config;
pub mod safe_http;
pub mod sources;
pub mod urls;

/// Errors shared by the news desk modules. Later tasks add variants.
#[derive(Debug, thiserror::Error)]
pub enum NewsError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("invalid news desk data: {0}")]
    Invalid(String),
}
