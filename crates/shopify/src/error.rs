use std::backtrace::{Backtrace, BacktraceStatus};
use std::fmt::{self, Display, Formatter};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UserError {
    pub code: Option<String>,
    pub field: Vec<String>,
    pub message: String,
}

impl Display for UserError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let field = self.field.join(".");
        match &self.code {
            Some(code) => write!(formatter, "{code} on {field}: {}", self.message),
            None => write!(formatter, "{field}: {}", self.message),
        }
    }
}

#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    backtrace: Backtrace,
}

#[derive(Debug)]
pub(crate) enum ErrorKind {
    InvalidShopUrl {
        url: String,
        reason: String,
    },
    Transport(reqwest::Error),
    Status {
        status: u16,
        message: String,
    },
    Decode(serde_json::Error),
    GraphQl {
        code: Option<String>,
        messages: Vec<String>,
    },
    MissingData,
    UserErrors(Vec<UserError>),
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

    pub fn is_unauthorized(&self) -> bool {
        matches!(self.status(), Some(401 | 403))
    }

    pub fn is_timeout(&self) -> bool {
        matches!(&self.kind, ErrorKind::Transport(error) if error.is_timeout())
    }

    pub fn is_transport(&self) -> bool {
        matches!(self.kind, ErrorKind::Transport(_))
    }

    pub fn is_throttled(&self) -> bool {
        self.graphql_code() == Some(THROTTLED_CODE)
    }

    pub fn graphql_code(&self) -> Option<&str> {
        match &self.kind {
            ErrorKind::GraphQl { code, .. } => code.as_deref(),
            _ => None,
        }
    }

    pub fn user_errors(&self) -> &[UserError] {
        match &self.kind {
            ErrorKind::UserErrors(errors) => errors,
            _ => &[],
        }
    }
}

pub(crate) const THROTTLED_CODE: &str = "THROTTLED";

impl Display for Error {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ErrorKind::InvalidShopUrl { url, reason } => {
                write!(formatter, "invalid shop URL {url:?}: {reason}")?
            }
            ErrorKind::Transport(error) => write!(formatter, "Shopify request failed: {error}")?,
            ErrorKind::Status { status, message } => {
                write!(formatter, "Shopify returned {status}: {message}")?
            }
            ErrorKind::Decode(error) => write!(
                formatter,
                "Shopify response did not match its schema: {error}"
            )?,
            ErrorKind::GraphQl { code, messages } => {
                let joined = messages.join("; ");
                match code {
                    Some(code) => write!(formatter, "Shopify GraphQL error {code}: {joined}")?,
                    None => write!(formatter, "Shopify GraphQL error: {joined}")?,
                }
            }
            ErrorKind::MissingData => {
                write!(formatter, "Shopify returned neither data nor errors")?
            }
            ErrorKind::UserErrors(errors) => {
                let joined = errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                write!(formatter, "Shopify rejected the mutation: {joined}")?;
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

pub(crate) fn reject_user_errors(user_errors: Vec<UserError>) -> Result<(), Error> {
    if user_errors.is_empty() {
        return Ok(());
    }
    Err(Error::new(ErrorKind::UserErrors(user_errors)))
}

pub(crate) fn enum_name(value: &impl serde::Serialize) -> Option<String> {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
}
