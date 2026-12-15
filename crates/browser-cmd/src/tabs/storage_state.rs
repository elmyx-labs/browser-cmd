//! Signed-in state as Playwright's `storageState` JSON: a browser context's
//! cookies and the localStorage of origins, taken from this session's browser
//! and tabs and put back into them. Values never appear in diagnostics.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tabs::ledger::Hold;
use crate::tabs::{Holder, cookies, create, page_ids};
use crate::{Error, Result};

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct StorageState {
    #[serde(default)]
    pub(crate) cookies: Vec<Value>,
    #[serde(default)]
    pub(crate) origins: Vec<Origin>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Origin {
    pub(crate) origin: String,
    #[serde(rename = "localStorage", default)]
    pub(crate) local_storage: Vec<Value>,
}

impl StorageState {
    /// A file's text, each origin as a browser spells one. What is wrong with
    /// it is said by place, never by quoting it.
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let mut state: Self = serde_json::from_str(text).map_err(|error| {
            let (line, column) = (error.line(), error.column());
            Error::Tool(format!("not a storageState JSON file (line {line}, column {column})"))
        })?;
        // Validate every record before changing the first browser context.
        // An incomplete entry must not turn into a literal "undefined" value.
        let invalid = || Error::Tool("not a storageState JSON file".into());
        if state.cookies.is_empty() && state.origins.is_empty() {
            let raw: Value = serde_json::from_str(text).map_err(|_| invalid())?;
            if !raw["cookies"].is_array() && !raw["origins"].is_array() {
                return Err(invalid());
            }
        }
        let pair = |v: &Value| v["name"].is_string() && v["value"].is_string();
        for cookie in &state.cookies {
            if !pair(cookie)
                || cookie["domain"].as_str().is_none_or(str::is_empty)
                || !cookie["path"].is_string()
                || cookie.get("expires").is_some_and(|v| !v.is_number())
                || ["httpOnly", "secure"].iter().any(|key| cookie.get(key).is_some_and(|v| !v.is_boolean()))
            {
                return Err(invalid());
            }
        }
        for origin in &mut state.origins {
            if !origin.local_storage.iter().all(pair) {
                return Err(invalid());
            }
            let url = crate::web::web_url(&origin.origin).map_err(|_| invalid())?;
            origin.origin = url.origin().ascii_serialization();
        }
        Ok(state)
    }

    /// Keep only what belongs to these hosts and their subdomains; everything when none is named.
    pub(crate) fn only(&mut self, hosts: &[String]) {
        if hosts.is_empty() {
            return;
        }
        let named = |host: String| hosts.iter().any(|site| crate::web::within(&host, site));
        self.cookies.retain(|cookie| named(cookie_host(cookie)));
        self.origins.retain(|origin| named(origin_host(&origin.origin)));
    }

    /// The hosts it holds anything for.
    pub(crate) fn hosts(&self) -> BTreeSet<String> {
        let origins = self.origins.iter().map(|origin| origin_host(&origin.origin));
        self.cookies.iter().map(cookie_host).chain(origins).collect()
    }
}

fn cookie_host(cookie: &Value) -> String {
    cookie["domain"].as_str().unwrap_or_default().trim_start_matches('.').to_ascii_lowercase()
}

fn origin_host(origin: &str) -> String {
    url::Url::parse(origin).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default()
}

/// A cookie the browser lists, as the file holds one.
fn filed(cookie: &Value) -> Value {
    json!({
        "name": cookie["name"], "value": cookie["value"], "domain": cookie["domain"], "path": cookie["path"],
        "expires": if cookie["session"] == true { json!(-1) } else { cookie["expires"].clone() },
        "httpOnly": cookie["httpOnly"], "secure": cookie["secure"],
        "sameSite": cookie["sameSite"].as_str().unwrap_or("Lax"),
    })
}

/// A cookie the file holds, as the browser would list it; none once it has expired.
fn listed(cookie: &Value, now: f64) -> Option<Value> {
    let expires = cookie["expires"].as_f64().filter(|at| *at >= 0.0);
    if expires.is_some_and(|at| at <= now) {
        return None;
    }
    let mut listed = json!({
        "name": cookie["name"], "value": cookie["value"], "domain": cookie["domain"], "path": cookie["path"],
        "secure": cookie["secure"] == true, "httpOnly": cookie["httpOnly"] == true,
        "session": expires.is_none(),
    });
    for (field, value) in
        [("expires", expires.map(Value::from)), ("sameSite", cookie.get("sameSite").cloned())]
    {
        if let Some(value) = value {
            listed[field] = value;
        }
    }
    Some(listed)
}

/// The cookies of the session's browser context, and the localStorage of the
/// origins its open tabs stand at. A cookie partitioned by the site it was
/// embedded in is left out: the format has no place for where it belongs.
pub(crate) async fn take(holder: &mut impl Holder) -> Result<StorageState> {
    let host = holder.host();
    let shared = host.shared().await?;
    let open = page_ids(&host).await?;
    let book = holder.book();
    book.reconcile(&shared).await?;
    let cookies = cookies::all(&shared.cdp, book.context.as_deref()).await?;
    let whole = cookies.iter().filter(|cookie| cookie.get("partitionKey").is_none());
    let mut state = StorageState { cookies: whole.map(filed).collect(), origins: Vec::new() };
    for entry in book.registry.entries.iter().filter(|entry| open.contains(&entry.target)) {
        let Ok(tab) = book.reach(&shared, host.settings(), &entry.target).await else { continue };
        if let Some((origin, local_storage)) = crate::page::storage::entries(&tab).await
            && origin.starts_with("http")
            && !local_storage.is_empty()
            && !state.origins.iter().any(|known| known.origin == origin)
        {
            state.origins.push(Origin { origin, local_storage });
        }
    }
    Ok(state)
}

/// Set the cookies in the session's browser context and each origin's
/// localStorage through a tab opened for it and closed; how many cookies took.
pub(crate) async fn put(holder: &mut impl Holder, state: &StorageState) -> Result<usize> {
    let host = holder.host();
    let shared = host.shared().await?;
    let book = holder.book();
    book.reconcile(&shared).await?;
    let context = book.context.as_deref();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let cookies: Vec<Value> =
        state.cookies.iter().filter_map(|cookie| listed(cookie, now.as_secs_f64())).collect();
    let taken = cookies::set(&shared.cdp, context, &cookies).await?;
    let origins: Vec<(&str, &[Value])> = state
        .origins
        .iter()
        .filter(|origin| !origin.local_storage.is_empty())
        .map(|origin| (origin.origin.as_str(), origin.local_storage.as_slice()))
        .collect();
    if !origins.is_empty() {
        let tab = create(&shared, host.settings(), book, context, Hold::Transient).await?;
        let seeded = crate::page::storage::seed(&tab, &origins, &host.settings().waits).await;
        let _ = shared.cdp.close_target(&tab.target).await;
        seeded?;
    }
    Ok(taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> StorageState {
        StorageState::parse(
            r#"{"cookies":[
                {"name":"sid","value":"private-value","domain":".example.test","path":"/","expires":4102444800.5,"httpOnly":true,"secure":true,"sameSite":"None"},
                {"name":"s","value":"private-value","domain":"app.example.test","path":"/","expires":-1,"httpOnly":false,"secure":false,"sameSite":"Lax"},
                {"name":"old","value":"private-value","domain":"other.test","path":"/","expires":1,"httpOnly":false,"secure":false,"sameSite":"Lax"}],
              "origins":[{"origin":"https://app.example.test/","localStorage":[{"name":"token","value":"private-value"}]},
                         {"origin":"https://other.test","localStorage":[]}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn a_file_is_held_to_the_hosts_named_and_their_subdomains() {
        let mut state = state();
        assert_eq!(state.origins[0].origin, "https://app.example.test", "an origin as a browser spells it");
        assert_eq!(
            state.hosts().into_iter().collect::<Vec<_>>(),
            ["app.example.test", "example.test", "other.test"]
        );
        state.only(&[]);
        assert_eq!((state.cookies.len(), state.origins.len()), (3, 2), "no host named: everything");
        state.only(&["example.test".into()]);
        assert_eq!((state.cookies.len(), state.origins.len()), (2, 1));
        state.only(&["app.example.test".into()]);
        assert_eq!(state.cookies.len(), 1, "a parent domain's cookie is not the subdomain's");
    }

    #[test]
    fn a_cookie_goes_to_the_file_and_back_with_its_scope_and_lifetime_and_an_expired_one_stays_behind() {
        let state = state();
        let listed: Vec<Value> = state.cookies.iter().filter_map(|cookie| listed(cookie, 1e9)).collect();
        assert_eq!(listed.len(), 2, "the expired cookie is not set");
        assert_eq!((&listed[0]["session"], &listed[0]["expires"]), (&json!(false), &json!(4102444800.5)));
        assert_eq!((&listed[1]["session"], listed[1].get("expires")), (&json!(true), None));
        assert_eq!(filed(&listed[0]), state.cookies[0]);
        assert_eq!(filed(&listed[1]), state.cookies[1]);
        let unspecified = json!({"name":"a","value":"b","domain":"a.test","path":"/","expires":-1.0,
            "session":true,"httpOnly":false,"secure":false});
        assert_eq!(filed(&unspecified)["sameSite"], "Lax", "as Playwright writes a cookie with none");
    }

    #[test]
    fn malformed_records_are_rejected_before_restoring_any_origin() {
        for text in [
            r#"{"cookies":[{"name":"sid","value":"private-value"}]}"#,
            r#"{"origins":[{"origin":"https://example.test","localStorage":[{"name":"private-value"}]}]}"#,
            r#"{"origins":[{"origin":"https://example.test","localStorage":[{"value":"private-value","name":0}]}]}"#,
            r#"{"another":"private-value"}"#,
        ] {
            let refused = StorageState::parse(text).err().expect("invalid state");
            assert!(!refused.to_string().contains("private-value"));
        }
    }

    #[test]
    fn a_file_that_is_not_one_is_refused_without_quoting_it() {
        let refused = StorageState::parse(r#"{"cookies":"private-value"}"#).err().unwrap().to_string();
        assert!(
            refused.contains("not a storageState JSON file") && !refused.contains("private-value"),
            "{refused}"
        );
        assert!(StorageState::parse(r#"{"origins":[{"origin":"file:///etc"}]}"#).is_err());
    }
}
