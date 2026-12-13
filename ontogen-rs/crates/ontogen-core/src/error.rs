use thiserror::Error;

#[derive(Debug, Error)]
#[error("{0}")]
pub struct OntogenError(pub String);

impl OntogenError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl From<std::io::Error> for OntogenError {
    fn from(err: std::io::Error) -> Self {
        Self(err.to_string())
    }
}

impl From<rusqlite::Error> for OntogenError {
    fn from(err: rusqlite::Error) -> Self {
        Self(err.to_string())
    }
}

impl From<serde_json::Error> for OntogenError {
    fn from(err: serde_json::Error) -> Self {
        Self(err.to_string())
    }
}

pub type Result<T> = std::result::Result<T, OntogenError>;
