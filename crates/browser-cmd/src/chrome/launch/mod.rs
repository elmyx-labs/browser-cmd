//! Starting Chrome the way a person does, so it presents as an ordinary user's browser.
//!
//! Every anti-bot vendor's first questions are answered before a page loads:
//! is this Chrome or Chromium, is the command line an automation bundle, is
//! the window headless, is `navigator.webdriver` set, is the viewport an
//! emulator's default. Real stable Chrome, a normal command line, a real
//! window when the machine has a display, `navigator.webdriver` left unset and
//! no viewport emulation answer all of them at once. What remains — the CDP
//! `Runtime.enable` leak — is avoided by never enabling it.
//!
//! Better still is a Chrome nobody automated at all: one a person keeps open,
//! with a debugging port. Attaching to it launches nothing and overrides
//! nothing, which is what keeps the strictest walls calm.

pub(crate) mod arguments;

use std::{net::SocketAddr, path::Path, process::Stdio, time::Duration};

use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::chrome::cdp::Cdp;
use crate::chrome::discover::{active_endpoint, chrome_to_launch, debugger_url};
use crate::{Error, Result, Settings};
use arguments::arguments;

/// A browser to drive: attached to, or launched. The child is returned so
/// that dropping it ends what was started here and nothing else.
pub(crate) async fn open(
    settings: &Settings,
    proxy: Option<SocketAddr>,
) -> Result<(Cdp, Option<tokio::process::Child>)> {
    let request = settings.waits.request;
    let dialogs = settings.dialogs;
    match &settings.attach {
        // A person's own Chrome lets a connection in only once they click Allow,
        // and serves nothing but the path it noted. It asks once for each
        // connection, so this is one connection held open while they get to it,
        // never one tried again. Re-read DevToolsActivePort on connect so that
        // restarting Chrome picks up its new port without restarting the daemon.
        Some(endpoint) if settings.mine => {
            let allow = settings.waits.allow;
            let current = match &settings.mine_profile {
                Some(profile) => Some(crate::settings::mine::noted_in(profile)?),
                None => None,
            };
            let endpoint = current.as_deref().unwrap_or(endpoint);
            let cdp = Cdp::connect_within(endpoint, &Default::default(), allow, request, dialogs)
                .await
                .map_err(|error| {
                    Error::Tool(format!(
                        "your Chrome did not let browser-cmd in within {} s ({error}): in it, turn on Remote \
                     Debugging at chrome://inspect/#remote-debugging and click Allow when it asks",
                        allow.as_secs()
                    ))
                })?;
            Ok((cdp, None))
        }
        // A ws:// address names one run of Chrome; nothing answers there once it restarts.
        Some(endpoint) if endpoint.starts_with("ws") => {
            let headers = &settings.cdp_headers;
            let from = crate::env::origin("CDP");
            let cdp = Cdp::connect_within(endpoint, headers, request, request, dialogs).await.map_err(|error| {
                Error::Tool(match settings.remote() {
                    true => format!(
                        "the browser at the address in {from} does not answer ({error}); if its \
                         session ended, start one, update cdp/BROWSER_CMD_CDP and run browser-cmd \
                         restart"
                    ),
                    false => format!(
                        "the Chrome at the ws:// address in {from} does not answer ({error}); that \
                         address cannot be reconnected after Chrome restarts, so set cdp/BROWSER_CMD_CDP to its \
                         http://HOST:PORT endpoint instead (or remove it to use browser-cmd's own Chrome)"
                    ),
                })
            })?;
            Ok((cdp, None))
        }
        Some(endpoint) => {
            let headers = &settings.cdp_headers;
            let from = crate::env::origin("CDP");
            let url = debugger_url(endpoint, headers, request).await.map_err(|error| match error {
                Error::Tool(message) => Error::Tool(format!("{message} (from {from})")),
                other => other,
            })?;
            Ok((Cdp::connect_within(&url, headers, request, request, dialogs).await?, None))
        }
        None => {
            // A Chrome of ours already on this profile — left by a daemon that
            // was killed — holds the profile, so a second one would only exit.
            // It is reused only when it was started exactly as this one would
            // be: one launched without this proxy, or behind a forwarder that
            // died with its daemon, would send every page the wrong way.
            if let Some(url) = active_endpoint(&settings.profile, request).await
                && let Ok(cdp) = Cdp::connect(&url, request, dialogs).await
            {
                let launched = std::fs::read_to_string(settings.profile.join(LAUNCH_RECORD)).ok();
                if proxy.is_none() && launched.as_deref() == Some(launch_record(settings).as_str()) {
                    return Ok((cdp, None));
                }
                retire(&cdp, &settings.profile, settings.waits.close).await?;
            }
            let (child, url) = spawn(settings, proxy).await?;
            Ok((Cdp::connect(&url, request, dialogs).await?, Some(child)))
        }
    }
}

/// Where a launch writes how it started Chrome, beside Chrome's own files.
const LAUNCH_RECORD: &str = "browser-cmd-launch";

/// How Chrome is started, minus the forwarder's port, which no later daemon shares.
fn launch_record(settings: &Settings) -> String {
    let mut record = arguments(settings, None, 0);
    record.push(format!("TZ={}", settings.timezone.as_deref().unwrap_or_default()));
    record.join("\n")
}

/// Close a Chrome left on the profile with other settings, and wait for it to
/// let go of the profile.
async fn retire(cdp: &Cdp, profile: &Path, patience: Duration) -> Result<()> {
    let _ = cdp.call(None, "Browser.close", json!({})).await;
    if released(profile, tokio::time::Instant::now() + patience).await {
        return Ok(());
    }
    Err(Error::Tool(format!(
        "a Chrome started with other settings holds the profile {} and did not close; close it",
        profile.display()
    )))
}

/// Whether the Chrome on a profile let go of it by `deadline`: its lock goes
/// only once the process is gone, after its port closed.
pub(crate) async fn released(profile: &Path, deadline: tokio::time::Instant) -> bool {
    while std::fs::symlink_metadata(profile.join("SingletonLock")).is_ok() {
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    true
}

/// Start Chrome and read where it listens off its stderr, which is the one
/// place it says so.
async fn spawn(settings: &Settings, proxy: Option<SocketAddr>) -> Result<(tokio::process::Child, String)> {
    let executable = chrome_to_launch(settings.executable.as_deref())?;
    std::fs::create_dir_all(&settings.profile)?;
    owner_only(&settings.profile)?;
    std::fs::write(settings.profile.join(LAUNCH_RECORD), launch_record(settings))?;
    // A port of our choosing: one Chrome picks itself marks the browser as driven.
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let mut command = tokio::process::Command::new(&executable);
    command.args(arguments(settings, proxy, port));
    if let Some(zone) = &settings.timezone {
        command.env("TZ", zone);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| Error::Tool(format!("cannot start Chrome: {error}")))?;
    let stderr = child.stderr.take().ok_or_else(|| Error::Tool("Chrome has no stderr".into()))?;
    // What Chrome said on the way out is the only account of why it left:
    // a profile another Chrome holds, a flag it does not know.
    let listening = async {
        let mut lines = BufReader::new(stderr).lines();
        let mut said = std::collections::VecDeque::new();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(url) = line.trim().strip_prefix("DevTools listening on ") {
                return Ok(url.to_owned());
            }
            if said.len() == 5 {
                said.pop_front();
            }
            said.push_back(line);
        }
        Err(said.into_iter().collect::<Vec<_>>().join(" | "))
    };
    match tokio::time::timeout(settings.waits.launch, listening).await {
        Ok(Ok(url)) => {
            std::fs::write(settings.profile.join(crate::chrome::discover::ENDPOINT), &url)?;
            Ok((child, url))
        }
        Ok(Err(said)) => Err(Error::Tool(format!(
            "Chrome exited before opening its DevTools port ({}): {said}",
            why_it_left(&said, settings)
        ))),
        Err(_) => Err(Error::Tool("Chrome did not open its DevTools port in time".into())),
    }
}

/// The likeliest reason for what Chrome said as it left.
fn why_it_left(said: &str, settings: &Settings) -> String {
    match said.to_ascii_lowercase().contains("sandbox") {
        true => "a container or root cannot run Chrome's sandbox: set BROWSER_CMD_NO_SANDBOX=1".into(),
        false => format!("is the profile {} open in another Chrome?", settings.profile.display()),
    }
}

#[cfg(unix)]
fn owner_only(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn owner_only(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(temp: &tempfile::TempDir) -> Settings {
        let mut settings = Settings::new(temp.path(), temp.path());
        settings.headless = true;
        settings
    }

    #[test]
    fn a_launch_is_recorded_without_the_forwarder_port_and_with_what_changes_the_browser() {
        let temp = tempfile::tempdir().unwrap();
        let base = settings(&temp);
        let record = launch_record(&base);
        let mut zoned = base.clone();
        zoned.timezone = Some("America/New_York".into());
        let mut headed = base.clone();
        headed.headless = false;
        assert_ne!(launch_record(&zoned), record);
        assert_ne!(launch_record(&headed), record);
        let proxied = arguments(&base, Some("127.0.0.1:9".parse().unwrap()), 0);
        assert!(proxied.iter().any(|arg| arg.starts_with("--proxy-server=")));
        assert!(!record.contains("--proxy"));
    }

    #[tokio::test]
    async fn a_ws_address_that_no_longer_answers_points_to_the_http_endpoint() {
        let temp = tempfile::tempdir().unwrap();
        let mut attached = settings(&temp);
        attached.attach = Some("ws://127.0.0.1:1/devtools/browser/gone".into());
        let error = open(&attached, None).await.err().expect("nothing answers there").to_string();
        assert!(
            error.contains("cannot be reconnected after Chrome restarts") && error.contains("http://"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_persons_chrome_rereads_its_active_port_on_connect() {
        use futures_util::StreamExt;
        let temp = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await
                && let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await
            {
                let _ = socket.next().await;
            }
        });
        std::fs::write(temp.path().join("DevToolsActivePort"), format!("{port}\n/devtools/browser/fresh\n"))
            .unwrap();
        let mut mine = settings(&temp);
        mine.mine = true;
        mine.attach = Some("ws://127.0.0.1:1/devtools/browser/stale".into());
        mine.mine_profile = Some(temp.path().to_owned());
        let (cdp, child) = open(&mine, None).await.unwrap();
        assert!(child.is_none());
        assert_eq!(cdp.endpoint(), format!("ws://127.0.0.1:{port}/devtools/browser/fresh"));
    }

    #[tokio::test]
    #[ignore = "requires installed Chrome; run with --include-ignored"]
    async fn a_leftover_chrome_started_another_way_is_replaced_not_reused() {
        let temp = tempfile::tempdir().unwrap();
        let first = settings(&temp);
        let (mut leftover, _) = spawn(&first, None).await.unwrap();
        // A leftover has long since noted its port; a fresh one notes it a moment after listening.
        while active_endpoint(&first.profile, Duration::from_secs(5)).await.is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let mut second = first.clone();
        second.timezone = Some("America/New_York".into());
        let (cdp, child) = open(&second, None).await.unwrap();
        let mut child = child.expect("a fresh Chrome was launched");
        assert!(
            tokio::time::timeout(Duration::from_secs(10), leftover.wait()).await.is_ok(),
            "the leftover Chrome was closed"
        );
        assert_eq!(
            std::fs::read_to_string(first.profile.join(LAUNCH_RECORD)).unwrap(),
            launch_record(&second)
        );
        drop(cdp);
        child.kill().await.unwrap();
    }
}
