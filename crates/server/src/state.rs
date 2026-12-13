use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

use rusqlite::Connection;

use crate::credentials::ProviderCredentials;
use crate::db::{self, DbError};
use crate::news::config;
use crate::news::worker::NewsRuntime;
use crate::settings::SettingsSessions;

/// Shared application state. Lanes receive this via `Router<AppState>` and must
/// open database connections through `connect()` so safety pragmas always run.
#[derive(Clone, Debug)]
pub struct AppState {
    db_path: Arc<PathBuf>,
    market_semaphore: Arc<Semaphore>,
    discovery_market_semaphore: Arc<Semaphore>,
    credentials: ProviderCredentials,
    settings_sessions: Arc<SettingsSessions>,
    news: Arc<NewsRuntime>,
}

impl AppState {
    /// Production constructor: credentials come from the OS Keychain and the
    /// news desk config from `CONTENTGEN_NEWS_CONFIG` or beside the database.
    pub fn with_system_keychain(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let news_config = config::config_path(&path);
        Self::build(path, ProviderCredentials::system(), news_config)
    }

    /// Test constructor: in-memory credentials, no Keychain, no env fallback.
    pub fn isolated(path: impl Into<PathBuf>) -> Self {
        Self::with_credentials(path, ProviderCredentials::isolated())
    }

    /// The news desk config is read from beside the database, never from the
    /// environment.
    pub fn with_credentials(path: impl Into<PathBuf>, credentials: ProviderCredentials) -> Self {
        let path = path.into();
        let news_config = config::default_config_path(&path);
        Self::build(path, credentials, news_config)
    }

    fn build(path: PathBuf, credentials: ProviderCredentials, news_config: PathBuf) -> Self {
        Self {
            db_path: Arc::new(path),
            market_semaphore: Arc::new(Semaphore::new(1)),
            discovery_market_semaphore: Arc::new(Semaphore::new(1)),
            credentials,
            settings_sessions: Arc::new(SettingsSessions::default()),
            news: Arc::new(NewsRuntime::new(news_config)),
        }
    }

    pub fn db_path(&self) -> &Path {
        self.db_path.as_path()
    }

    pub fn connect(&self) -> Result<Connection, DbError> {
        db::open(self.db_path())
    }

    pub fn market_semaphore(&self) -> Arc<Semaphore> {
        self.market_semaphore.clone()
    }

    pub fn discovery_market_semaphore(&self) -> Arc<Semaphore> {
        self.discovery_market_semaphore.clone()
    }

    pub fn credentials(&self) -> &ProviderCredentials {
        &self.credentials
    }

    pub fn settings_sessions(&self) -> &SettingsSessions {
        &self.settings_sessions
    }

    pub fn news(&self) -> &NewsRuntime {
        &self.news
    }
}
