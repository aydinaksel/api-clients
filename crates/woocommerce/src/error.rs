use std::backtrace::{Backtrace, BacktraceStatus};
use std::fmt::{self, Display, Formatter};

#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    backtrace: Backtrace,
}

#[derive(Debug)]
pub(crate) enum ErrorKind {
    InvalidStoreUrl {
        url: String,
        reason: String,
    },
    Transport(reqwest::Error),
    Status {
        status: u16,
        code: Option<String>,
        message: String,
    },
    Decode(serde_json::Error),
    InvalidTotalPages {
        value: String,
        reason: String,
    },
}

impl Error {
    pub(crate) fn new(kind: ErrorKind) -> Self {
        Self {
            kind,
            backtrace: Backtrace::capture(),
        }
    }

    pub fn status(&self) -> Option<u16> {
        match &self.kind {
            ErrorKind::Status { status, .. } => Some(*status),
            ErrorKind::Transport(error) => error.status().map(|status| status.as_u16()),
            _ => None,
        }
    }

    pub fn code(&self) -> Option<&str> {
        match &self.kind {
            ErrorKind::Status { code, .. } => code.as_deref(),
            _ => None,
        }
    }

    pub fn is_unauthorized(&self) -> bool {
        matches!(self.status(), Some(401 | 403))
    }

    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }

    pub fn is_timeout(&self) -> bool {
        matches!(&self.kind, ErrorKind::Transport(error) if error.is_timeout())
    }

    pub fn is_transport(&self) -> bool {
        matches!(self.kind, ErrorKind::Transport(_))
    }

    pub fn is_decode(&self) -> bool {
        matches!(self.kind, ErrorKind::Decode(_))
    }
}

impl Display for Error {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ErrorKind::InvalidStoreUrl { url, reason } => {
                write!(formatter, "invalid store URL {url:?}: {reason}")?;
            }
            ErrorKind::Transport(error) => {
                write!(formatter, "WooCommerce request failed: {error}")?
            }
            ErrorKind::Status {
                status,
                code,
                message,
            } => match code {
                Some(code) => write!(formatter, "WooCommerce returned {status} {code}: {message}")?,
                None => write!(formatter, "WooCommerce returned {status}: {message}")?,
            },
            ErrorKind::Decode(error) => {
                write!(
                    formatter,
                    "WooCommerce response did not match its schema: {error}"
                )?;
            }
            ErrorKind::InvalidTotalPages { value, reason } => {
                write!(
                    formatter,
                    "WooCommerce sent an invalid page count {value:?}: {reason}"
                )?;
            }
        }
        if self.backtrace.status() == BacktraceStatus::Captured {
            write!(formatter, "\n{}", self.backtrace)?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ErrorKind::Transport(error) => Some(error),
            ErrorKind::Decode(error) => Some(error),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::new(ErrorKind::Transport(error))
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::new(ErrorKind::Decode(error))
    }
}
