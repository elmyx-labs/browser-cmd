//! The crate's own error, so nothing outside it has to be linked to use it.

use std::{error::Error as StdError, fmt};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What can go wrong driving a browser: a misconfiguration the operator can
/// fix, an I/O or protocol failure, or a tool that could not do what was asked.
#[derive(Debug)]
pub enum Error {
    Config(String),
    /// No Chrome to launch was found on this machine.
    NoChrome(String),
    Io(std::io::Error),
    Json(serde_json::Error),
    Tool(String),
    /// The browser refused a command, saying why.
    Cdp(String),
    /// The connection to the browser is gone.
    Closed,
    Protocol(String),
    DocumentChanged,
    Timeout(&'static str),
    Limit {
        part: &'static str,
        limit: usize,
    },
    /// The browser was told, and never answered. Not a failure: the thing may
    /// have happened. A caller that treats this as "nothing happened" and
    /// tries again is how one order becomes two.
    Unacknowledged(String),
}

impl Error {
    /// The kind of failure, as one word a caller can branch on. The message is
    /// for a reader; this is for the code that must know whether the browser
    /// may have done the thing anyway.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Config(_) | Self::NoChrome(_) => "config",
            Self::Io(_) => "io",
            Self::Json(_) => "json",
            Self::Tool(_) | Self::Cdp(_) | Self::Closed => "tool",
            Self::Protocol(_) => "protocol",
            Self::DocumentChanged => "document-changed",
            Self::Timeout(_) => "timeout",
            Self::Limit { .. } => "limit",
            Self::Unacknowledged(_) => "unacknowledged",
        }
    }

    /// The kind, told apart further where a program wrapping the CLI must
    /// branch: the `code` of a `--json` failure.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoChrome(_) => "no-browser",
            other => other.kind(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(value) | Self::NoChrome(value) => write!(f, "configuration error: {value}"),
            Self::Io(value) => write!(f, "io error: {value}"),
            Self::Json(value) => write!(f, "json error: {value}"),
            Self::Tool(value) => write!(f, "tool error: {value}"),
            Self::Cdp(message) => write!(f, "tool error: browser CDP: {message}"),
            Self::Closed => write!(f, "tool error: the browser connection is closed"),
            Self::DocumentChanged => write!(f, "document changed during capture; take a fresh observation"),
            Self::Protocol(value) => write!(f, "protocol error: {value}"),
            Self::Timeout(operation) => write!(f, "{operation} timed out"),
            Self::Limit { part, limit } => write!(f, "{part} exceeds the {limit}-byte limit"),
            Self::Unacknowledged(method) => write!(
                f,
                "outcome unknown: {method} was sent to the browser and never answered. If this was an \
                 action it may have taken effect — look at the page before repeating it"
            ),
        }
    }
}

impl StdError for Error {}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unanswered_command_is_named_as_such_and_never_as_a_refusal() {
        assert_eq!(Error::Unacknowledged("Input.dispatchMouseEvent".into()).kind(), "unacknowledged");
        assert_eq!(Error::Tool("no".into()).kind(), "tool");
        let refused = Error::Cdp("No node".into());
        assert_eq!(
            (refused.kind(), refused.to_string().as_str()),
            ("tool", "tool error: browser CDP: No node")
        );
        assert_eq!(Error::Closed.to_string(), "tool error: the browser connection is closed");
        assert_eq!(Error::Timeout("x").kind(), "timeout");
    }

    #[test]
    fn a_code_is_the_kind_but_for_a_missing_chrome_which_reads_as_the_configuration_error_it_was() {
        let io = std::io::Error::other("gone");
        let json = serde_json::from_str::<u8>("x").unwrap_err();
        for (error, code) in [
            (Error::Config("x".into()), "config"),
            (Error::Io(io), "io"),
            (Error::Json(json), "json"),
            (Error::Tool("x".into()), "tool"),
            (Error::Cdp("x".into()), "tool"),
            (Error::Closed, "tool"),
            (Error::Protocol("x".into()), "protocol"),
            (Error::DocumentChanged, "document-changed"),
            (Error::Timeout("x"), "timeout"),
            (Error::Limit { part: "x", limit: 1 }, "limit"),
            (Error::Unacknowledged("x".into()), "unacknowledged"),
        ] {
            assert_eq!((error.code(), error.kind()), (code, code), "{error}");
        }
        let missing = Error::NoChrome("cannot find a stable Google Chrome".into());
        assert_eq!((missing.code(), missing.kind()), ("no-browser", "config"));
        assert_eq!(missing.to_string(), "configuration error: cannot find a stable Google Chrome");
    }
}
