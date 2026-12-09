//! What the CLI sends the daemon; the outcome it answers with is the session's.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Asked before a command: whether the daemon's browser is a person's own
/// Chrome that has not let it in yet, so the command will wait for them.
pub(crate) const AWAITS_PERSON: &str = "awaits-person";

/// What a caller is told a command is doing while a person's Chrome has not let the daemon in.
pub(crate) const ALLOW: &str = "waiting for the person to click Allow in Chrome, which asks \"Allow remote \
                                debugging?\" before it lets browser-cmd in";

#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    pub(crate) command: String,
    #[serde(default)]
    pub(crate) args: Value,
    /// Whether the answer is to carry the page as data beside its text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) detailed: bool,
    /// Whether the caller's session is to keep its tabs in a browser context
    /// of its own (`BROWSER_CMD_ISOLATED`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) isolated: bool,
}
