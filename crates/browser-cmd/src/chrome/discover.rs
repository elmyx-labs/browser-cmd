//! Finding a stable Google Chrome on this machine, and where a running one listens.
//!
//! Chromium and the "for Testing" builds are what automation tools ship, and a
//! site that has seen a thousand of them recognises the next one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncWriteExt;

use crate::settings::remote::{Headers, shown};
use crate::{Error, Result};

/// Where a macOS install keeps the executable inside its bundle, and what
/// Spotlight is asked to find that bundle by.
const BUNDLE: &str = "Google Chrome.app/Contents/MacOS/Google Chrome";
const BUNDLE_QUERY: &str = "kMDItemCFBundleIdentifier == 'com.google.Chrome'";

/// How much of a `/json/version` answer is read, head and body each.
const VERSION_BYTES: usize = 64 * 1024;

/// The usual place first, because it costs no subprocess and does not depend
/// on Spotlight, which a server may have switched off and which answers
/// nothing under load; then anything named chrome on `PATH`; then, on macOS,
/// wherever Spotlight says a bundle is, for an install somewhere unusual.
fn preferred_stable_chrome() -> Option<PathBuf> {
    candidates("chrome").find(is_stable_chrome)
}

/// Every browser that may be Chrome, in the order they are tried; `named` is
/// what one on `PATH` is called.
fn candidates(named: &str) -> impl Iterator<Item = PathBuf> {
    standard_locations().into_iter().chain(on_path(named)).chain(spotlight_bundles())
}

/// The Chrome a launch uses: the one `named`, else the stable one found here,
/// else an error naming what was found and passed over.
pub(crate) fn chrome_to_launch(named: Option<&Path>) -> Result<PathBuf> {
    named.map(Path::to_owned).or_else(preferred_stable_chrome).ok_or_else(|| {
        let others: Vec<String> = passed_over().iter().map(|path| path.display().to_string()).collect();
        let others = match others.is_empty() {
            true => String::new(),
            false => format!(" (found, and passed over as not that: {})", others.join(", ")),
        };
        Error::NoChrome(format!(
            "cannot find a stable Google Chrome{others}; install it, or name another browser in \
             BROWSER_CMD_EXECUTABLE"
        ))
    })
}

/// The browsers found here that are not a stable Google Chrome — Chromium, a
/// Beta, a "for Testing" build.
fn passed_over() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> =
        candidates("chrom").filter(|candidate| candidate.is_file() && !is_stable_chrome(candidate)).collect();
    found.sort();
    found.dedup();
    found
}

fn standard_locations() -> Vec<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        [Some(PathBuf::from("/Applications")), home().map(|home| home.join("Applications"))]
            .into_iter()
            .flatten()
            .map(|directory| directory.join(BUNDLE))
            .collect()
    } else if cfg!(target_os = "windows") {
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|root| PathBuf::from(root).join("Google/Chrome/Application/chrome.exe"))
            .collect()
    } else {
        ["/usr/bin/google-chrome", "/usr/bin/google-chrome-stable", "/opt/google/chrome/chrome"]
            .iter()
            .map(PathBuf::from)
            .collect()
    }
}

fn on_path(named: &str) -> Vec<PathBuf> {
    let Some(path) = std::env::var_os("PATH") else { return Vec::new() };
    std::env::split_paths(&path)
        .filter_map(|directory| std::fs::read_dir(directory).ok())
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
            (name.contains(named) && !name.contains("driver")).then_some(path)
        })
        .collect()
}

/// The Chrome bundles Spotlight knows about, for an install in neither the
/// standard place nor on `PATH`. Empty wherever Spotlight is not the index.
fn spotlight_bundles() -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let Some(found) = output(std::process::Command::new("mdfind").arg(BUNDLE_QUERY)) else {
        return Vec::new();
    };
    found
        .lines()
        .filter(|bundle| !bundle.is_empty())
        .filter_map(|bundle| {
            let plist = Path::new(bundle).join("Contents/Info.plist");
            let executable = output(
                std::process::Command::new("plutil")
                    .args(["-extract", "CFBundleExecutable", "raw", "-o", "-"])
                    .arg(&plist),
            )?;
            let executable = executable.trim();
            (!executable.is_empty()).then(|| Path::new(bundle).join("Contents/MacOS").join(executable))
        })
        .collect()
}

/// On Windows `chrome.exe --version` opens a browser instead of printing, so the
/// channel is read from the install path: Beta, Dev and Canary live in their own
/// `Chrome Beta`, `Chrome Dev` and `Chrome SxS` folders.
fn is_stable_chrome(candidate: &PathBuf) -> bool {
    if cfg!(target_os = "windows") {
        return candidate.is_file() && candidate.ends_with("Google/Chrome/Application/chrome.exe");
    }
    candidate.is_file()
        && output(std::process::Command::new(candidate).arg("--version"))
            .map(|version| version.to_ascii_lowercase())
            .is_some_and(|version| {
                version.contains("google chrome")
                    && !version.contains("beta")
                    && !version.contains("dev")
                    && !version.contains("canary")
            })
}

fn output(command: &mut std::process::Command) -> Option<String> {
    let output = command.output().ok().filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Where a launch notes the WebSocket endpoint Chrome gave it, beside Chrome's
/// own files: Chrome notes its port itself only when it was left to pick one.
pub(crate) const ENDPOINT: &str = "browser-cmd-endpoint";

/// The WebSocket endpoint of the Chrome launched on this profile, if it still
/// runs. The note outlives a Chrome that was killed, and its port may by now
/// be another browser's: the endpoint carries an id no other Chrome has, so
/// only the very one that was launched answers to it.
pub(crate) async fn active_endpoint(profile: &Path, patience: Duration) -> Option<String> {
    let noted = std::fs::read_to_string(profile.join(ENDPOINT)).ok()?;
    let port = url::Url::parse(noted.trim()).ok()?.port()?;
    let answers =
        debugger_url(&format!("http://127.0.0.1:{port}"), &Headers::default(), patience).await.ok()?;
    (answers == noted.trim()).then_some(answers)
}

/// Chrome's WebSocket endpoint, asked of its HTTP one. Chrome answers and
/// keeps the socket open whatever the request says about closing it, so the
/// answer is read to its Content-Length and not to an end that never comes.
/// Behind `https://` the Chrome is told of at an address of its own that the
/// relay in front of it does not serve: the path it names is taken, on the
/// relay's address, with the query string the relay was given.
pub(crate) async fn debugger_url(endpoint: &str, headers: &Headers, patience: Duration) -> Result<String> {
    let url =
        url::Url::parse(endpoint).map_err(|error| Error::Config(format!("BROWSER_CMD_CDP: {error}")))?;
    let endpoint = shown(endpoint);
    let host = url.host_str().unwrap_or("127.0.0.1");
    let port = url.port_or_known_default().unwrap_or(9222);
    let query = url.query().map(|query| format!("?{query}")).unwrap_or_default();
    let headers: String = headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let request = format!(
        "GET /json/version{query} HTTP/1.1\r\nHost: {host}:{port}\r\n{headers}Connection: close\r\n\r\n"
    );
    let stream = tokio::net::TcpStream::connect((host, port))
        .await
        .map_err(|error| Error::Tool(format!("no Chrome is listening at {endpoint}: {error}")))?;
    let secure = url.scheme() == "https";
    let asking = async {
        match secure {
            true => ask(crate::chrome::tls::over(stream, host).await?, &request).await,
            false => ask(stream, &request).await,
        }
    };
    let response = tokio::time::timeout(patience, asking)
        .await
        .map_err(|_| Error::Tool(format!("{endpoint}/json/version did not answer in time")))?;
    let version: Value = match response {
        Err(Error::Io(error)) => return Err(Error::Io(error)),
        Err(Error::Config(error)) => return Err(Error::Config(error)),
        response => response.ok().and_then(|message| serde_json::from_slice(&message.body).ok()),
    }
    .ok_or_else(|| Error::Tool(format!("{endpoint}/json/version did not answer with JSON")))?;
    let named = version["webSocketDebuggerUrl"]
        .as_str()
        .ok_or_else(|| Error::Tool(format!("{endpoint}/json/version names no webSocketDebuggerUrl")))?;
    match url::Url::parse(named) {
        Ok(theirs) if secure && theirs.scheme() == "ws" => {
            Ok(format!("wss://{host}:{port}{}{query}", theirs.path()))
        }
        _ => Ok(named.to_owned()),
    }
}

async fn ask<S>(mut stream: S, request: &str) -> Result<crate::http::Message>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    stream.write_all(request.as_bytes()).await?;
    crate::http::read(&mut stream, VERSION_BYTES, VERSION_BYTES).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_google_chrome_is_preferred_when_it_is_installed() {
        if let Some(chrome) = preferred_stable_chrome() {
            assert!(is_stable_chrome(&chrome));
        }
    }
}
