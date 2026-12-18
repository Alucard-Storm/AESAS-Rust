use thiserror::Error;

/// Bad input data; the message is safe to show to the user.
#[derive(Debug, Error)]
pub enum DataError {
    #[error("{0}")]
    Validation(String),
    #[error("File not found: {0}")]
    NotFound(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, DataError>;

pub fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(DataError::Validation(msg.into()))
}
