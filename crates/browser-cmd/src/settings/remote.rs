//! A browser reached over the network (`BROWSER_CMD_CDP`): whether it is on
//! this machine, the headers its relay asks for, and its address as it may be
//! printed. The headers, a query string and a password in the address are
//! credentials: none of them reaches a reply, an error, a trace or the log.

use crate::{Error, Result, Settings};

/// The request headers sent when connecting (`BROWSER_CMD_CDP_HEADERS`).
#[derive(Clone, Default)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    /// `Name: value` entries separated by `;`. A malformed entry is named by
    /// its place, never quoted, since it may be most of a secret.
    pub(crate) fn parse(list: &str) -> Result<Self> {
        list.split(';')
            .enumerate()
            .map(|(at, entry)| {
                entry
                    .split_once(':')
                    .map(|(name, value)| (name.trim(), value.trim()))
                    .filter(|(name, value)| {
                        !name.is_empty()
                            && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
                            && !value.is_empty()
                            && value.bytes().all(|byte| byte == b' ' || byte.is_ascii_graphic())
                    })
                    .map(|(name, value)| (name.to_owned(), value.to_owned()))
                    .ok_or_else(|| {
                        Error::Config(format!(
                            "BROWSER_CMD_CDP_HEADERS entry {} is not `Name: value` in visible ASCII; entries \
                             are separated by `;`",
                            at + 1
                        ))
                    })
            })
            .collect::<Result<_>>()
            .map(Self)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }
}

/// The names only.
impl std::fmt::Debug for Headers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.iter().map(|(name, _)| name)).finish()
    }
}

/// An endpoint as it may be printed: unchanged unless it carries a query
/// string or a user and password, which are left out.
pub(crate) fn shown(endpoint: &str) -> String {
    let Ok(mut url) = url::Url::parse(endpoint) else { return "an address that does not parse".into() };
    if url.query().is_none() && url.username().is_empty() && url.password().is_none() {
        return endpoint.into();
    }
    let query = url.query().map(|_| "?…").unwrap_or_default();
    url.set_query(None);
    url.set_fragment(None);
    let _ = url.set_username("");
    let _ = url.set_password(None);
    format!("{url}{query}")
}

impl Settings {
    /// Whether the browser attached to is on another machine, by its address:
    /// it shares no files with this one. One reached through a tunnel on a
    /// loopback address reads as being here.
    pub fn remote(&self) -> bool {
        let here = |host: url::Host<&str>| match host {
            url::Host::Domain(name) => name == "localhost",
            url::Host::Ipv4(address) => address.is_loopback(),
            url::Host::Ipv6(address) => address.is_loopback(),
        };
        !self.mine
            && self
                .attach
                .as_deref()
                .and_then(|endpoint| url::Url::parse(endpoint).ok())
                .is_some_and(|url| !url.host().is_some_and(here))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_are_name_value_entries_and_a_malformed_one_is_named_without_being_quoted() {
        let headers = Headers::parse("Authorization: Bearer s3cret ; x-api-key:k:1").unwrap();
        let expected = [("Authorization", "Bearer s3cret"), ("x-api-key", "k:1")];
        assert_eq!(headers.iter().collect::<Vec<_>>(), expected);
        for malformed in
            ["s3cret", "Authorization: ", ": s3cret", "a b: s3cret", "x: s3cret;", "x: s3\tcret", "x: s3crét"]
        {
            let refused = Headers::parse(malformed).unwrap_err().to_string();
            assert!(refused.contains("BROWSER_CMD_CDP_HEADERS entry"), "{refused}");
            assert!(!refused.contains("s3"), "{refused}");
        }
        assert!(Headers::parse("a: 1;b").unwrap_err().to_string().contains("entry 2"));
    }

    #[test]
    fn headers_are_printed_by_name_only() {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(temp.path(), temp.path());
        settings.cdp_headers = Headers::parse("Authorization: Bearer s3cret").unwrap();
        let printed = format!("{settings:?}");
        assert!(printed.contains("Authorization") && !printed.contains("s3cret"), "{printed}");
    }

    #[test]
    fn an_endpoint_is_shown_without_its_query_or_password_and_otherwise_as_written() {
        for plain in
            ["http://127.0.0.1:9222", "ws://127.0.0.1:9222/devtools/browser/abc", "wss://browser.test"]
        {
            assert_eq!(shown(plain), plain);
        }
        assert_eq!(
            shown("wss://browser.test/session/7?apiKey=s3cret&x=1#s3cret"),
            "wss://browser.test/session/7?…"
        );
        assert_eq!(shown("https://user:s3cret@browser.test:8443"), "https://browser.test:8443/");
        assert!(!shown("s3cret").contains("s3cret"));
    }

    #[test]
    fn a_browser_is_remote_by_the_address_attached_to() {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(temp.path(), temp.path());
        assert!(!settings.remote(), "launched here");
        for here in ["http://127.0.0.1:9222", "ws://localhost:9222/devtools/browser/abc", "http://[::1]:9222"]
        {
            settings.attach = Some(here.into());
            assert!(!settings.remote(), "{here}");
        }
        for elsewhere in ["wss://browser.test/session?apiKey=k", "https://10.0.0.7:9222"] {
            settings.attach = Some(elsewhere.into());
            assert!(settings.remote(), "{elsewhere}");
        }
        settings.mine = true;
        assert!(!settings.remote(), "a person's own Chrome is here");
    }
}
