//! Moving a tab: to an address, through its history, or reloading it.

use std::time::Duration;

use serde_json::json;

use crate::Result;
use crate::chrome::tab::Tab;

/// What came of asking a tab to go to an address.
pub(crate) enum Landing {
    Committed,
    /// The browser's reason, such as `net::ERR_NAME_NOT_RESOLVED`.
    Failed(String),
    /// Nothing answered within the wait, and the load was stopped.
    NoAnswer,
}

/// How long a navigation is left alone before a worker that stopped under it
/// and did not start again is taken as why it has no answer.
const STRANDED: Duration = Duration::from_secs(1);

pub(crate) async fn navigate(tab: &Tab, url: &str, wait: Duration) -> Result<Landing> {
    let deadline = tokio::time::Instant::now() + wait;
    for again in [true, false] {
        let asked = std::time::Instant::now();
        let navigating = tab.call("Page.navigate", json!({ "url": url }));
        tokio::pin!(navigating);
        let answer = loop {
            tokio::select! {
                answer = &mut navigating => break Some(answer),
                () = tokio::time::sleep_until(deadline) => break None,
                // A site's service worker retired while the request was on its
                // way to it never answers that request; the same address asked
                // again goes to the worker that took its place.
                () = tokio::time::sleep(STRANDED), if again => {
                    if tab.cdp.events().stopped.is_some_and(|at| at >= asked) {
                        break None;
                    }
                }
            }
        };
        match answer {
            Some(answer) => {
                return Ok(match answer?["errorText"].as_str() {
                    Some(reason) => Landing::Failed(reason.to_owned()),
                    None => Landing::Committed,
                });
            }
            // A site that never starts answering holds the tab until the
            // network gives up, minutes later: the load is stopped, so the
            // tab stays usable.
            None => drop(tab.send("Page.stopLoading", json!({}))),
        }
        if tokio::time::Instant::now() >= deadline {
            break;
        }
    }
    Ok(Landing::NoAnswer)
}

/// Go `step` entries back or forward; false when there is no entry there.
pub(crate) async fn history(tab: &Tab, step: i64) -> Result<bool> {
    let history = tab.call("Page.getNavigationHistory", json!({})).await?;
    let current = history["currentIndex"].as_i64().unwrap_or(0);
    let entries = history["entries"].as_array();
    let Some(entry) = entries.and_then(|entries| entries.get(usize::try_from(current + step).ok()?)) else {
        return Ok(false);
    };
    tab.call("Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] })).await?;
    Ok(true)
}

pub(crate) async fn reload(tab: &Tab) -> Result<()> {
    tab.call("Page.reload", json!({})).await.map(drop)
}
