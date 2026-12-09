//! The sites the agent's tabs may load a document from (`BROWSER_CMD_SITES_ONLY`).
//! A tab held to them has its document requests paused before they leave the
//! browser, redirects included: one for its top-level document goes on only to
//! a site allowed, and is otherwise stopped with the tab left where it was. A
//! page sees a navigation that did not happen and nothing else; a window opened
//! for an address outside is closed, having nothing to show. Frames inside a
//! page, and what a page fetches, are not looked at.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::Result;
use crate::chrome::tab::Tab;
use crate::web::within;

#[derive(Default)]
pub(crate) struct Boundary {
    /// Hosts, with their subdomains, a held tab may load; none is no boundary.
    pub(crate) sites: Vec<String>,
    /// The tabs held, by session.
    tabs: HashMap<String, Held>,
}

struct Held {
    /// The tab's target, whose id its main frame bears.
    target: String,
    /// The tab that opened this one as a window, until it has a document.
    opener: Option<String>,
}

/// A navigation stopped on its way to `host`.
#[derive(Debug, PartialEq)]
pub(crate) struct Stopped {
    pub(crate) host: String,
    /// The tab whose page asked for it, which is told.
    pub(crate) asked: String,
    /// The window opened for it, which is closed.
    pub(crate) window: Option<String>,
}

/// Hold `tab` to the sites allowed from here on, when the browser has a boundary.
pub(crate) async fn hold(tab: &Tab) -> Result<()> {
    if !tab.cdp.events().boundary.holds(&tab.session, &tab.target) {
        return Ok(());
    }
    for (method, params) in holding() {
        tab.call(method, params).await?;
    }
    Ok(())
}

/// What a tab is told to be held: its requests pass by any service worker,
/// which would answer a navigation to its site itself, the address in hand,
/// with no request of the tab's to pause — the browser heeds that only with
/// the Network domain on; and every document request is paused before it is
/// sent, and nothing else.
pub(crate) fn holding() -> [(&'static str, Value); 3] {
    let documents = json!({ "urlPattern": "*", "resourceType": "Document", "requestStage": "Request" });
    [
        ("Network.enable", json!({})),
        ("Network.setBypassServiceWorker", json!({ "bypass": true })),
        ("Fetch.enable", json!({ "patterns": [documents] })),
    ]
}

impl Boundary {
    /// Whether there is a boundary, and so the tab is held from here on: said
    /// before its requests are paused, so that the first one finds it held.
    pub(crate) fn holds(&mut self, session: &str, target: &str) -> bool {
        let bounded = !self.sites.is_empty();
        if bounded {
            self.tabs.insert(session.into(), Held { target: target.into(), opener: None });
        }
        bounded
    }

    /// What a held tab's paused request is answered with, and what was
    /// stopped; none for a tab not held, whose requests are somebody else's to answer.
    pub(crate) fn paused(
        &mut self,
        session: &str,
        params: &Value,
    ) -> Option<(&'static str, Value, Option<Stopped>)> {
        let held = self.tabs.get_mut(session)?;
        let request = &params["requestId"];
        let go_on = ("Fetch.continueRequest", json!({ "requestId": request }), None);
        if params["frameId"] != held.target.as_str() {
            return Some(go_on);
        }
        let host = url::Url::parse(params["request"]["url"].as_str().unwrap_or_default())
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
            .filter(|host| !self.sites.iter().any(|site| within(host, site)));
        let Some(host) = host else { return Some(go_on) };
        let window = held.opener.is_some().then(|| held.target.clone());
        let asked = held.opener.clone().unwrap_or_else(|| held.target.clone());
        // Aborted, as a navigation a person stopped: no error page takes the tab.
        let stop = json!({ "requestId": request, "errorReason": "Aborted" });
        Some(("Fetch.failRequest", stop, Some(Stopped { host, asked, window })))
    }

    /// Whether the page just attached to under `session` was opened by a held
    /// tab, and so is held from its first request too.
    pub(crate) fn opened(&mut self, session: &str, info: &Value) -> bool {
        let opener = info["openerId"]
            .as_str()
            .filter(|opener| info["type"] == "page" && self.tabs.values().any(|tab| tab.target == *opener));
        let Some(opener) = opener else { return false };
        let target = info["targetId"].as_str().unwrap_or_default().into();
        self.tabs.insert(session.into(), Held { target, opener: Some(opener.into()) });
        true
    }

    /// A window that has a document, as the browser tells of its pages, is a
    /// tab like any other from here on.
    pub(crate) fn loaded(&mut self, info: &Value) {
        if matches!(info["url"].as_str(), None | Some("" | "about:blank")) {
            return;
        }
        let windows = self.tabs.values_mut().filter(|tab| info["targetId"] == tab.target.as_str());
        windows.for_each(|window| window.opener = None);
    }

    /// Whether `target` is a window a held tab opened that has no document
    /// yet: it gets one, or is closed for being outside, a moment on.
    pub(crate) fn opening(&self, target: &str) -> bool {
        self.tabs.values().any(|tab| tab.target == target && tab.opener.is_some())
    }

    pub(crate) fn detach(&mut self, session: &str) {
        self.tabs.remove(session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boundary() -> Boundary {
        let mut boundary = Boundary::default();
        assert!(
            !boundary.holds("s", "T") && boundary.paused("s", &paused("T", "https://evil.test/")).is_none()
        );
        boundary.sites = vec!["shop.test".into()];
        assert!(boundary.holds("s", "T"));
        boundary
    }

    fn paused(frame: &str, url: &str) -> Value {
        json!({ "requestId": "r", "frameId": frame, "resourceType": "Document", "request": { "url": url } })
    }

    #[test]
    fn a_held_tabs_top_level_document_goes_on_only_to_a_site_allowed() {
        let mut boundary = boundary();
        let mut answer = |frame: &str, url: &str| boundary.paused("s", &paused(frame, url)).unwrap();
        for inside in ["https://shop.test/a", "http://pay.shop.test:8080/", "https://SHOP.test/"] {
            assert_eq!(answer("T", inside), ("Fetch.continueRequest", json!({ "requestId": "r" }), None));
        }
        for (outside, host) in [
            ("https://evil.test/?stolen=1", "evil.test"),
            ("https://shop.test.evil.test/", "shop.test.evil.test"),
            ("http://notshop.test/", "notshop.test"),
            ("https://user@EVIL.test/", "evil.test"),
        ] {
            let (method, params, stopped) = answer("T", outside);
            assert_eq!(
                (method, &params["errorReason"]),
                ("Fetch.failRequest", &json!("Aborted")),
                "{outside}"
            );
            assert_eq!(stopped, Some(Stopped { host: host.into(), asked: "T".into(), window: None }));
        }
        assert_eq!(answer("child", "https://evil.test/frame").0, "Fetch.continueRequest", "a frame inside");
        assert_eq!(answer("T", "data:text/html,x").0, "Fetch.continueRequest", "nothing leaves for no host");
        assert!(
            boundary.paused("another", &paused("T", "https://evil.test/")).is_none(),
            "not ours to answer"
        );
    }

    #[test]
    fn a_window_a_held_tab_opens_is_held_and_anybody_elses_is_not() {
        let mut boundary = boundary();
        let page = |opener: &str| json!({ "type": "page", "targetId": "P", "openerId": opener });
        assert!(!boundary.opened("p", &page("somebody")));
        assert!(!boundary.opened("p", &json!({ "type": "page", "targetId": "P" })));
        assert!(!boundary.opened("w", &json!({ "type": "worker", "targetId": "W", "openerId": "T" })));
        assert!(boundary.opened("p", &page("T")) && boundary.opening("P") && !boundary.opening("T"));
        let stopped = boundary.paused("p", &paused("P", "https://evil.test/")).unwrap().2.unwrap();
        assert_eq!(
            (stopped.asked.as_str(), stopped.window.as_deref()),
            ("T", Some("P")),
            "opened for it: closed"
        );
        assert_eq!(
            boundary.paused("p", &paused("P", "https://shop.test/")).unwrap().0,
            "Fetch.continueRequest"
        );
        boundary.loaded(&json!({ "targetId": "P", "url": "about:blank" }));
        assert!(boundary.opening("P"), "a redirect from inside may yet lead outside");
        boundary.loaded(&json!({ "targetId": "P", "url": "https://shop.test/" }));
        assert!(!boundary.opening("P"));
        let stopped = boundary.paused("p", &paused("P", "https://evil.test/")).unwrap().2.unwrap();
        assert_eq!((stopped.asked.as_str(), stopped.window), ("P", None), "a window with a page stays");
        boundary.detach("p");
        assert!(boundary.paused("p", &paused("P", "https://evil.test/")).is_none());
    }
}
