use thiserror::Error;

/// Domain errors returned by `mac7zip-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("password required to open or extract this archive")]
    PasswordRequired,

    #[error("incorrect archive password")]
    WrongPassword,

    #[error("corrupt or invalid archive: {0}")]
    Corrupt(String),

    #[error("unsupported archive format: {0}")]
    UnsupportedFormat(String),

    #[error("unsafe archive entry ({reason}): {paths:?}")]
    UnsafeEntry { paths: Vec<String>, reason: String },

    #[error("entry not found in archive: {0}")]
    EntryNotFound(String),

    #[error("entry size exceeds limit of {max_bytes} bytes")]
    EntryTooLarge { max_bytes: usize },

    #[error("operation cancelled")]
    Cancelled,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, CoreError>;
