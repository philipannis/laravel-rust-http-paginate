//! Define pagination errors and retain Laravel HTTP failures.

// Retain Laravel's native error and response types.
use laravel::http::client::{self, Response};

/// The result of configuring pagination or consuming an item.
pub type Result<T> = std::result::Result<T, Error>;

/// Report invalid settings, request failures, and invalid responses.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// A pagination setting or request argument is invalid.
    InvalidArgument(String),
    /// Laravel's original HTTP client error.
    Request(client::Error),
    /// A non-successful status outside the HTTP error ranges.
    UnsuccessfulStatus(Box<Response>),
    /// The response body is invalid JSON.
    InvalidJson(serde_json::Error),
    /// The selected item path does not contain a JSON array.
    InvalidItems(String),
    /// A cursor has an unsupported JSON type.
    InvalidCursor,
    /// A next URL has an unsupported JSON type.
    InvalidNextUrl,
    /// A continuation reference could not be resolved.
    InvalidUrl(url::ParseError),
    /// A cursor has already been used.
    RepeatedCursor,
    /// A next URL has already been requested.
    RepeatedNextUrl,
}

// Provide error construction and response access.
impl Error {
    /// Create an invalid argument error.
    pub(crate) fn argument(message: impl Into<String>) -> Self {
        // Preserve the validation message.
        Self::InvalidArgument(message.into())
    }

    /// Get the original response when an HTTP status caused the error.
    pub fn response(&self) -> Option<&Response> {
        // Expose the response held by Laravel or pagination.
        match self {
            Self::Request(error) => error.response(),
            Self::UnsuccessfulStatus(response) => Some(response),
            _ => None,
        }
    }
}

// Format pagination failures.
impl std::fmt::Display for Error {
    /// Describe the pagination or HTTP failure.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Report the original client error or a pagination-specific message.
        match self {
            Self::InvalidArgument(message) => formatter.write_str(message),
            Self::Request(error) => error.fmt(formatter),
            Self::UnsuccessfulStatus(_) => {
                formatter.write_str("The HTTP paginate response must have a successful status.")
            }
            Self::InvalidJson(_) => {
                formatter.write_str("The HTTP paginate response must contain valid JSON.")
            }
            Self::InvalidItems(path) => write!(
                formatter,
                "The HTTP paginate items at {path} must be a JSON array."
            ),
            Self::InvalidCursor => formatter
                .write_str("The HTTP paginate next cursor must be a string, integer, or null."),
            Self::InvalidNextUrl => {
                formatter.write_str("The HTTP paginate next URL must be a string or null.")
            }
            Self::InvalidUrl(error) => error.fmt(formatter),
            Self::RepeatedCursor => {
                formatter.write_str("HTTP paginate encountered a repeated cursor.")
            }
            Self::RepeatedNextUrl => {
                formatter.write_str("HTTP paginate encountered a repeated next URL.")
            }
        }
    }
}

// Preserve underlying error causes.
impl std::error::Error for Error {
    /// Expose the underlying cause when available.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        // Retain native client, decoder, and URI errors.
        match self {
            Self::Request(error) => Some(error),
            Self::InvalidJson(error) => Some(error),
            Self::InvalidUrl(error) => Some(error),
            _ => None,
        }
    }
}

// Convert native HTTP client errors.
impl From<client::Error> for Error {
    fn from(error: client::Error) -> Self {
        // Keep Laravel's native errors and status responses.
        match error {
            client::Error::Status(response) if !response.failed() => {
                Self::UnsuccessfulStatus(response)
            }
            error => Self::Request(error),
        }
    }
}

// Convert URL parsing errors.
impl From<url::ParseError> for Error {
    fn from(error: url::ParseError) -> Self {
        // Retain the original URI resolution error.
        Self::InvalidUrl(error)
    }
}
