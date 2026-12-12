pub mod api;
pub mod capture;
pub mod cluster;
pub mod config;
pub mod feeds;
pub mod html_text;
pub mod rank;
pub mod robots;
pub mod safe_http;
pub mod schedule;
pub mod shows;
pub mod signals;
pub mod sources;
pub mod telegram;
pub mod urls;
pub mod worker;

/// The loopback-only news desk API, nested at `/api/news`.
pub fn router() -> axum::Router<crate::state::AppState> {
    api::router()
}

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

    /// The Bot API said no. Holds Telegram's description, capped and with
    /// the bot token removed, or fixed text. Never a URL.
    #[error("Telegram refused the request: {0}")]
    Telegram(String),

    /// HTTP 401: Telegram does not accept the bot token.
    #[error("Telegram does not accept the bot token")]
    TelegramUnauthorized,

    /// HTTP 409: another client is long-polling this bot, or it has a webhook.
    #[error("another client is reading this bot's updates")]
    TelegramConflict,

    /// The config file exists but cannot be read or is not valid.
    #[error("news desk config: {0}")]
    Config(String),
}

impl NewsError {
    /// Fixed text naming the kind of failure, safe for logs: never a URL,
    /// a token or retrieved text.
    pub fn kind(&self) -> &'static str {
        match self {
            NewsError::Db(_) => "database",
            NewsError::Fetch(fetch) => fetch.kind(),
            NewsError::ParseFailed => "parse-failed",
            NewsError::Invalid(_) => "invalid",
            NewsError::Telegram(_) => "telegram-refused",
            NewsError::TelegramUnauthorized => "unauthorized",
            NewsError::TelegramConflict => "conflict",
            NewsError::Config(_) => "config",
        }
    }
}

/// Which angle a source covers. One variant for each value the
/// `news_sources.lens` CHECK constraint allows.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Lens {
    Official,
    UsPress,
    UsPractitioners,
    CriticsRegulators,
    JpPress,
    JpPractitioners,
    JpContext,
    Other,
}

impl Lens {
    pub fn as_str(self) -> &'static str {
        match self {
            Lens::Official => "official",
            Lens::UsPress => "us_press",
            Lens::UsPractitioners => "us_practitioners",
            Lens::CriticsRegulators => "critics_regulators",
            Lens::JpPress => "jp_press",
            Lens::JpPractitioners => "jp_practitioners",
            Lens::JpContext => "jp_context",
            Lens::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Lens> {
        Some(match value {
            "official" => Lens::Official,
            "us_press" => Lens::UsPress,
            "us_practitioners" => Lens::UsPractitioners,
            "critics_regulators" => Lens::CriticsRegulators,
            "jp_press" => Lens::JpPress,
            "jp_practitioners" => Lens::JpPractitioners,
            "jp_context" => Lens::JpContext,
            "other" => Lens::Other,
            _ => return None,
        })
    }
}

/// Network handles shared by the cutoff run, the Telegram client and the
/// worker. Bases are overridable so tests reach loopback stubs only.
#[derive(Clone)]
pub struct NewsDeps {
    pub http: safe_http::SafeHttp,
    pub hn_base: url::Url,
    pub telegram_base: url::Url,
}

const DEFAULT_TELEGRAM_BASE: &str = "https://api.telegram.org";

impl NewsDeps {
    pub fn public() -> Result<Self, safe_http::FetchError> {
        Ok(Self {
            http: safe_http::SafeHttp::public()?,
            hn_base: url::Url::parse(signals::DEFAULT_HN_BASE)
                .map_err(|_| safe_http::FetchError::Network)?,
            telegram_base: url::Url::parse(DEFAULT_TELEGRAM_BASE)
                .map_err(|_| safe_http::FetchError::Network)?,
        })
    }

    /// Allows `http` and loopback addresses; for stub servers in tests.
    pub fn for_testing(
        hn_base: url::Url,
        telegram_base: url::Url,
    ) -> Result<Self, safe_http::FetchError> {
        Ok(Self {
            http: safe_http::SafeHttp::for_testing()?,
            hn_base,
            telegram_base,
        })
    }
}
