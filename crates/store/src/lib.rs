//! The local database and the place where keys are kept.

mod db;
mod secrets;

pub use db::{Db, Row, now_or, optional};
pub use rusqlite::{self, Connection, OptionalExtension, Transaction, params, params_from_iter};
pub use secrets::{MemorySecrets, SecretStore, forget_system_secrets, system_secrets};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored data could not be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("file: {0}")]
    Io(#[from] std::io::Error),
    #[error("credential manager: {0}")]
    Secret(String),
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
