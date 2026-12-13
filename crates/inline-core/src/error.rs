use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    /// A profile or item that doesn't exist (or is locked to other folders). Exit code 2.
    NotFound(String),
    /// A write refused because it looks like it holds a secret. Names the kind, never the value. Exit code 5.
    Secret(&'static str),
    /// A write or undo refused because the file changed since it was read or recorded.
    Conflict(String),
    /// Another writer held the vault lock past the wait limit.
    Busy(String),
    /// Bad input from the caller.
    Invalid(String),
    Io(String),
}

impl Error {
    pub fn exit_code(&self) -> i32 {
        match self {
            Error::NotFound(_) => 2,
            Error::Secret(_) => 5,
            Error::Conflict(_) | Error::Busy(_) | Error::Invalid(_) | Error::Io(_) => 1,
        }
    }

    pub(crate) fn io(context: impl fmt::Display, e: std::io::Error) -> Error {
        Error::Io(format!("{context}: {e}"))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound(s) => write!(f, "{s}"),
            Error::Secret(kind) => write!(
                f,
                "This looks like {kind}. Inline won't store secrets. Remove it and try again."
            ),
            Error::Conflict(s) => write!(f, "{s}"),
            Error::Busy(s) => write!(f, "{s}"),
            Error::Invalid(s) => write!(f, "{s}"),
            Error::Io(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for Error {}
