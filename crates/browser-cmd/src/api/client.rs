//! The CLI's daemon client: one session named for the workspace, so a ref
//! taken by one command process names the same element in the next.

use std::path::Path;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::Outcome;
use crate::api::http::{self, ENDPOINT, Limits, SESSION_HEADER};
use crate::api::wire::Request;
use crate::{Error, Result};

pub(crate) struct Daemon {
    address: String,
    session: String,
    /// `BROWSER_CMD_ISOLATED`: the session's tabs share no cookies with the profile or another session.
    isolated: bool,
    limits: Limits,
    token: Option<String>,
}

/// What answers at `address`: nothing, or the build a daemon says it is in
/// its `Server` header (empty for something else altogether on the port).
pub(crate) async fn daemon_at(address: &str, limits: &Limits) -> Result<Option<String>> {
    http::endpoint(address)?;
    let probe = async {
        let mut stream = match tokio::net::TcpStream::connect(address).await {
            Ok(stream) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(Error::Tool(format!(
                    "the OS denied this client's connection to the browser daemon at {address}: {error}"
                )));
            }
            Err(_) => return Ok(None),
        };
        let head = format!("OPTIONS {ENDPOINT} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
        if stream.write_all(head.as_bytes()).await.is_err() {
            return Ok(None);
        }
        let answered = crate::http::read_head(&mut stream, limits.header_bytes, limits.response_bytes).await;
        Ok(Some(
            answered
                .ok()
                .and_then(|answer| {
                    answer
                        .headers
                        .into_iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case("server"))
                        .map(|(_, build)| build)
                })
                .unwrap_or_default(),
        ))
    };
    tokio::time::timeout(limits.io, probe).await.unwrap_or(Ok(None))
}

/// On Windows a child is handed every handle of ours that can be inherited,
/// and the pipes our caller reads us through are such: the daemon would hold
/// them, and the caller would wait for the daemon to end, not for us. Each is
/// swapped for a copy no child inherits, and the one we were given is closed.
#[cfg(windows)]
fn keep_stdio_from_children() {
    use filedescriptor::{FileDescriptor, StdioDescriptor};
    let _ = FileDescriptor::redirect_stdio(&std::io::stdin(), StdioDescriptor::Stdin);
    let _ = FileDescriptor::redirect_stdio(&std::io::stdout(), StdioDescriptor::Stdout);
    let _ = FileDescriptor::redirect_stdio(&std::io::stderr(), StdioDescriptor::Stderr);
}

/// The daemon's log, opened for it to write to: what the last daemon said is
/// kept until the file is large, and nowhere at all if it cannot be opened.
fn log() -> std::process::Stdio {
    const KEPT: u64 = 1 << 20;
    let path = crate::api::app::log();
    let _ = path.parent().map(std::fs::create_dir_all);
    let large = std::fs::metadata(&path).is_ok_and(|log| log.len() > KEPT);
    let opened =
        std::fs::OpenOptions::new().create(true).append(!large).write(true).truncate(large).open(&path);
    opened.map_or_else(|_| std::process::Stdio::null(), std::process::Stdio::from)
}

/// Stop the daemon at `address` and wait for it to go; it closes its Chrome
/// gracefully on the way out.
pub(crate) async fn stop(address: &str, limits: &Limits) -> Result<()> {
    stop_as(address, None, limits).await
}

/// The same for a daemon whose token is kept elsewhere than this command's own daemon keeps one.
pub(crate) async fn stop_as(address: &str, token: Option<String>, limits: &Limits) -> Result<()> {
    let mut daemon = Daemon::attach(address.to_owned())?;
    daemon.token = daemon.token.or(token);
    // The daemon stops as it answers, so a lost answer is not a failure; one
    // too old to know `restart` answers that it does not, and stays.
    let _ = daemon.call("restart", json!({})).await;
    let deadline = tokio::time::Instant::now() + limits.io;
    while daemon_at(address, limits).await?.is_some() {
        if tokio::time::Instant::now() > deadline {
            return Err(Error::Tool(format!(
                "the daemon at {address} is another build of browser-cmd and did not stop; end its process \
                 and run the command again"
            )));
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Ok(())
}

/// A session id fixed to the workspace the working directory is in, so each
/// project drives its own tab on the shared daemon from any of its
/// directories. `BROWSER_CMD_SESSION` names one instead, for two callers in
/// one workspace that must not share a tab.
fn session_id(name: Option<String>) -> String {
    let id = match name {
        Some(named) => format!("cli-{named}"),
        None => workspace_session(&std::env::current_dir().unwrap_or_default()),
    };
    // The session on a person's own Chrome keeps its tab records apart from the one on ours.
    if http::mine() { format!("mine-{id}") } else { id }
}

fn workspace_session(dir: &Path) -> String {
    let root = crate::workspace::root(dir);
    format!("cli-{:016x}", crate::workspace::digest(&root.to_string_lossy()))
}

/// Under `BROWSER_CMD_NO_SPAWN` the browser is someone else's to run: starting a
/// second one in a sandbox cannot work and elsewhere would split the session.
pub(crate) fn may_start_browser() -> Result<()> {
    match crate::env::flag("NO_SPAWN")? {
        Some(true) => Err(Error::Tool(
            "the browser for this session is not reachable and is not yours to start \
             (BROWSER_CMD_NO_SPAWN); retry once, then report that the browser is unavailable"
                .into(),
        )),
        _ => Ok(()),
    }
}

impl Daemon {
    pub(crate) fn attach(address: String) -> Result<Self> {
        let isolated = crate::env::flag("ISOLATED")?.unwrap_or(false);
        Ok(Self {
            address,
            session: session_id(crate::env::var("SESSION")),
            isolated,
            limits: Limits::from_env()?,
            token: http::token()?,
        })
    }

    pub(crate) fn name_session(&mut self, name: &str) {
        self.session = session_id(Some(name.to_owned()));
    }

    pub(crate) fn address(&self) -> &str {
        &self.address
    }

    /// Reach the daemon, starting `serve_with --serve` in the background if
    /// nothing answers: at the address `BROWSER_CMD_ADDR` names, else as the
    /// default daemon, which says where it listens. The child inherits this
    /// process's directory and environment, so it launches the same Chrome on
    /// the same profile.
    pub(crate) async fn connect(serve_with: &Path) -> Result<Self> {
        let named = crate::env::var("ADDR").is_some();
        let limits = Limits::from_env()?;
        let address = http::address();
        let found = match &address {
            Some(address) => daemon_at(address, &limits).await?,
            None => None,
        };
        if let Some(address) = &address {
            match found.as_deref() {
                Some(build) if build == http::SERVER => return Self::attach(address.clone()),
                // A daemon of another build makes way for one of this one.
                Some(build) if http::ours(build) => {}
                // Anything else is not ours to stop, or to send a token to: a port
                // that was named is refused, the usual one left to its program.
                Some(_) if named => {
                    return Err(Error::Tool(format!(
                        "{address} is taken by something that is not browser-cmd; set BROWSER_CMD_ADDR to a \
                         free HOST:PORT"
                    )));
                }
                Some(_) | None => {}
            }
            if !http::endpoint(address).is_ok_and(|url| http::loopback(&url)) {
                return Err(Error::Tool("remote daemon is unavailable; start it on its host".into()));
            }
        }
        may_start_browser()?;
        // What the daemon would refuse at startup is refused here, where the reason is seen.
        let settings = crate::api::app::settings()?;
        if !named {
            crate::api::app::check_browser_network(&settings, limits.io).await?;
        }
        if let Some(address) = &address
            && found.as_deref().is_some_and(http::ours)
        {
            stop(address, &limits).await?;
        }
        #[cfg(windows)]
        keep_stdio_from_children();
        let mut serve = std::process::Command::new(serve_with);
        serve.arg("--serve");
        if named && let Some(address) = &address {
            serve.arg(address);
        }
        let mut child = serve
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log())
            .spawn()
            .map_err(|error| Error::Tool(format!("cannot start the browser daemon: {error}")))?;
        let ready = async {
            loop {
                let at = if named { address.clone() } else { crate::api::app::recorded() };
                if let Some(at) = at
                    && daemon_at(&at, &limits).await?.as_deref() == Some(http::SERVER)
                {
                    return Ok(at);
                }
                if let Some(status) = child.try_wait()? {
                    return Err(Error::Tool(format!(
                        "browser daemon exited during startup: {status}; what it said is in {}",
                        crate::api::app::log().display()
                    )));
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        };
        let address =
            tokio::time::timeout(limits.io, ready).await.map_err(|_| Error::Timeout("daemon startup"))??;
        Self::attach(address)
    }

    /// A transport failure is an error; a command that ran and failed is an
    /// outcome with `ok: false`.
    pub(crate) async fn call(&self, command: &str, args: Value) -> Result<Outcome> {
        self.ask(command, args, false).await
    }

    /// `call`, the answer carrying the page as data when it is `detailed`.
    pub(crate) async fn ask(&self, command: &str, args: Value, detailed: bool) -> Result<Outcome> {
        let request = Request { command: command.to_owned(), args, detailed, isolated: self.isolated };
        let request = serde_json::to_string(&request)?;
        tokio::time::timeout(self.limits.rpc, self.exchange(request)).await.map_err(|_| {
            Error::Timeout("daemon request; the operation may still be running, verify before retrying")
        })?
    }

    async fn exchange(&self, body: String) -> Result<Outcome> {
        http::endpoint(&self.address)?;
        if body.len() > self.limits.request_bytes {
            return Err(Error::Limit { part: "RPC request", limit: self.limits.request_bytes });
        }
        // The token set, else the one a daemon on this machine made for itself: read now,
        // since the daemon this command started wrote it after the command began.
        let token = self.token.clone().or_else(|| crate::api::app::read_token(&self.address));
        let authorization =
            token.map(|token| format!("Authorization: Bearer {token}\r\n")).unwrap_or_default();
        let head = format!(
            "POST {ENDPOINT} HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\n{SESSION_HEADER}: {}\r\n\
             {authorization}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.session,
            body.len(),
            address = self.address,
        );
        if head.len() > self.limits.header_bytes {
            return Err(Error::Limit { part: "RPC header", limit: self.limits.header_bytes });
        }
        let mut stream = tokio::net::TcpStream::connect(&self.address).await?;
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        let response =
            crate::http::read(&mut stream, self.limits.header_bytes, self.limits.response_bytes).await?;
        let mut status = response.start.split_whitespace();
        if !matches!(status.next(), Some("HTTP/1.1" | "HTTP/1.0")) {
            return Err(Error::Protocol("daemon response is not HTTP".into()));
        }
        match status.next() {
            Some("200") => {}
            Some("401") => {
                return Err(Error::Config(format!(
                    "the daemon at {} wants a token this client does not have: set BROWSER_CMD_RPC_TOKEN to \
                     the one it was started with (a daemon started by another user keeps its own)",
                    self.address
                )));
            }
            Some(code) => {
                return Err(Error::Protocol(format!(
                    "daemon HTTP {code}; operation outcome is not confirmed"
                )));
            }
            None => return Err(Error::Protocol("daemon response has no status".into())),
        }
        serde_json::from_slice(&response.body)
            .map_err(|error| Error::Protocol(format!("daemon response is not an outcome: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn reply(payload: Value) -> Result<Outcome> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let worker = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let asked = crate::http::read(&mut socket, 4096, 4096).await.unwrap();
            let body = payload.to_string();
            socket
                .write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes(),
                )
                .await
                .unwrap();
            asked.body
        });
        let result = Daemon::attach(address).unwrap().call("snapshot", json!({})).await;
        let asked: Value = serde_json::from_slice(&worker.await.unwrap()).unwrap();
        assert_eq!(asked["command"], "snapshot", "the daemon is asked for a command by name");
        result
    }

    #[test]
    fn every_directory_of_a_git_work_tree_is_one_session() {
        let temp = tempfile::tempdir().unwrap();
        let (project, deep) = (temp.path().join("project"), temp.path().join("project/src/deep"));
        std::fs::create_dir_all(&deep).unwrap();
        let apart = workspace_session(&deep);
        std::fs::create_dir(project.join(".git")).unwrap();
        assert_eq!(workspace_session(&deep), workspace_session(&project));
        assert_ne!(workspace_session(&deep), apart, "outside a work tree each directory is its own");
    }

    #[tokio::test]
    async fn a_malformed_answer_is_an_error_rather_than_an_empty_success() {
        for payload in [
            json!({"ok": true}),
            json!({"ok": true, "text": "page"}),
            json!({"text": "page", "images": []}),
            json!({"ok": "yes", "text": "page", "images": []}),
            json!({"ok": true, "text": "page", "images": [{"data": "x"}]}),
            json!([]),
        ] {
            assert!(reply(payload.clone()).await.is_err(), "{payload}");
        }
        let answered =
            reply(json!({"ok": false, "text": "Error: nothing here", "images": []})).await.unwrap();
        assert!(!answered.ok, "a command that ran and failed is an outcome, not a transport error");
        assert_eq!(answered.output, "Error: nothing here");
        assert!(!answered.unacknowledged());
        let unknown = reply(
            json!({"ok": false, "text": "Error: outcome unknown", "images": [], "error": "unacknowledged"}),
        )
        .await
        .unwrap();
        assert!(unknown.unacknowledged(), "the kind is read from the reply, not from its wording");
    }
}
