//! The CLI-daemon HTTP/1.1 policy: where the daemon listens, its limits, and
//! checks that keep a page in the driven Chrome from driving it.

use std::time::Duration;

use crate::{Error, Result};

pub(crate) const ENDPOINT: &str = "/call";
/// The version, and the commit this was built from when there was one (`build.rs`).
pub(crate) const BUILD: &str = env!("BROWSER_CMD_BUILD");
/// What the daemon says it is in every answer, so a client of another build replaces it.
pub(crate) const SERVER: &str = concat!("browser-cmd/", env!("BROWSER_CMD_BUILD"));
pub(crate) const SESSION_HEADER: &str = "browser-session";

/// Whether a `Server` header names a browser-cmd daemon, of this build or another.
pub(crate) fn ours(build: &str) -> bool {
    build.starts_with("browser-cmd/")
}

/// Where the default daemon listens when the port is free; when another
/// program has it, the daemon takes any and writes where (`app::recorded`).
const DEFAULT_ADDRESS: &str = "127.0.0.1:7788";
/// A daemon on a person's own Chrome listens beside the one on its own browser.
const MINE_ADDRESS: &str = "127.0.0.1:7789";

#[derive(Clone, Debug)]
pub(crate) struct Limits {
    /// Reading or writing one message, and a daemon starting up.
    pub(crate) io: Duration,
    /// One command, end to end.
    pub(crate) rpc: Duration,
    pub(crate) header_bytes: usize,
    pub(crate) request_bytes: usize,
    pub(crate) response_bytes: usize,
    pub(crate) connections: usize,
    pub(crate) sessions: usize,
    /// How long a session may sit unused before it is let go.
    pub(crate) idle: Duration,
    /// How long the daemon may go without a request before it stops, closing
    /// its Chrome; `None` never. See `app::stop_idle` for the default.
    pub(crate) stop_idle: Option<Duration>,
}

impl Limits {
    pub(crate) fn from_env() -> Result<Self> {
        Ok(Self {
            io: Duration::from_secs(15),
            rpc: crate::env::seconds("RPC_SECS")?.unwrap_or(Duration::from_secs(600)),
            header_bytes: 32 * 1024,
            request_bytes: 8 * 1024 * 1024,
            response_bytes: 64 * 1024 * 1024,
            connections: 64,
            sessions: 256,
            idle: crate::env::seconds("IDLE_SECS")?.unwrap_or(Duration::from_secs(2 * 60 * 60)),
            stop_idle: match crate::env::var("STOP_IDLE_SECS").as_deref() {
                Some("0") => None,
                _ => crate::env::seconds("STOP_IDLE_SECS")?,
            },
        })
    }
}

/// The daemon's address: the one `BROWSER_CMD_ADDR` names, else where the
/// default daemon said it listens, else its usual port (`None` for a `cdp`
/// daemon that always takes a free port once started).
pub(crate) fn address() -> Option<String> {
    crate::env::var("ADDR").or_else(crate::api::app::recorded).or_else(|| usual().map(str::to_owned))
}

/// The port the default daemon tries first; `None` takes any free loopback port.
pub(crate) fn usual() -> Option<&'static str> {
    if mine() {
        Some(MINE_ADDRESS)
    } else if crate::env::var("CDP").is_some() {
        None
    } else {
        Some(DEFAULT_ADDRESS)
    }
}

/// Whether the browser is the person's own Chrome (`BROWSER_CMD_CHROME=mine`).
pub(crate) fn mine() -> bool {
    crate::env::var("CHROME").as_deref() == Some("mine")
}

/// A daemon off loopback requires it.
pub(crate) fn token() -> Result<Option<String>> {
    match crate::env::var("RPC_TOKEN") {
        None => Ok(None),
        Some(token) if token.bytes().all(|byte| byte.is_ascii_graphic()) => Ok(Some(token)),
        Some(_) => Err(Error::Config("BROWSER_CMD_RPC_TOKEN must be visible ASCII characters".into())),
    }
}

pub(crate) fn endpoint(address: &str) -> Result<url::Url> {
    let bad = || Error::Config("BROWSER_CMD_ADDR must be HOST:PORT with a nonzero port".into());
    let port = address
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .ok_or_else(bad)?;
    let url = url::Url::parse(&format!("http://{address}")).map_err(|_| bad())?;
    if url.host().is_none() || !bare(&url) || url.port_or_known_default() != Some(port) {
        return Err(bad());
    }
    Ok(url)
}

pub(crate) fn loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

pub(crate) fn authorized(header: Option<&str>, expected: Option<&str>) -> bool {
    let Some(expected) = expected else { return true };
    let mut words = header.unwrap_or_default().split_whitespace();
    if !words.next().is_some_and(|word| word.eq_ignore_ascii_case("Bearer")) {
        return false;
    }
    let supplied = words.next().unwrap_or_default();
    if words.next().is_some() || supplied.len() != expected.len() {
        return false;
    }
    supplied.bytes().zip(expected.bytes()).fold(0_u8, |difference, (a, b)| difference | (a ^ b)) == 0
}

pub(crate) fn authority(value: &str, local: std::net::SocketAddr) -> Option<url::Url> {
    let url = url::Url::parse(&format!("http://{value}")).ok()?;
    if !bare(&url) || url.host().is_none() || url.port_or_known_default() != Some(local.port()) {
        return None;
    }
    if local.ip().is_loopback() && !loopback(&url) {
        return None;
    }
    Some(url)
}

pub(crate) fn same_origin(origin: &str, host: &url::Url) -> bool {
    let Ok(url) = url::Url::parse(origin) else { return false };
    url.scheme() == "http"
        && bare(&url)
        && url.port_or_known_default() == host.port_or_known_default()
        && url.host() == host.host()
}

/// An authority and nothing else: no credentials, no path, query or fragment.
fn bare(url: &url::Url) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_require_a_nonzero_explicit_port_and_no_url_credentials_or_path() {
        for invalid in
            ["127.0.0.1:0", "localhost", "localhost:65536", "user:pass@localhost:7788", "localhost:7788/path"]
        {
            assert!(endpoint(invalid).is_err(), "{invalid}");
        }
        for valid in ["127.0.0.1:7788", "localhost:80", "[::1]:7788", "remote.example:7788"] {
            assert!(endpoint(valid).is_ok(), "{valid}");
        }
    }
}

#[cfg(test)]
mod origin_tests {
    use super::*;
    #[test]
    fn another_loopback_address_on_the_same_port_is_not_the_same_origin() {
        let host = url::Url::parse("http://127.0.0.1:7788").unwrap();
        assert!(same_origin("http://127.0.0.1:7788", &host));
        for origin in
            ["http://127.0.0.2:7788", "http://localhost:7788", "http://[::1]:7788", "http://127.0.0.1:3000"]
        {
            assert!(!same_origin(origin, &host), "{origin}");
        }
    }

    #[test]
    fn a_loopback_daemon_answers_only_an_exact_loopback_host() {
        let local: std::net::SocketAddr = "127.0.0.1:7788".parse().unwrap();
        for host in [
            "localhost.evil.example:7788",
            "127.0.0.1.evil.example:7788",
            "evil.example:7788/?x=://localhost",
            "user@localhost:7788",
            "localhost:7789",
        ] {
            assert!(authority(host, local).is_none(), "{host}");
        }
        for host in ["localhost:7788", "127.0.0.1:7788", "[::1]:7788"] {
            assert!(authority(host, local).is_some(), "{host}");
        }
    }
}
