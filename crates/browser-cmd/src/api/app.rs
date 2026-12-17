//! Entry point: help, the version, one command against the warm daemon, or the daemon under `--serve [ADDR]`.

use crate::api::report::{self, Report};
use crate::api::{cli, command, help, http, server};
use crate::{Error, Host, Result, Settings};
use tokio::net::TcpListener;

#[tokio::main(flavor = "current_thread")]
pub async fn run() -> i32 {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    let session = take_session(&mut argv);
    let json = report::asked(&mut argv);
    let mut report = Report::new(*json.as_ref().unwrap_or(&false));
    // An output flag before the command is as good as one after it.
    let flags = argv.iter().take_while(|arg| matches!(arg.as_str(), "--brief" | "--raw")).count();
    argv.rotate_left(flags);
    let done = match (json, session) {
        (Err(error), _) => Err(error),
        (_, Err(error)) => {
            report.fail("bad-arguments", &error);
            Err(error)
        }
        (_, Ok(session)) => {
            tokio::task::LocalSet::new().run_until(answer(&argv, &mut report, session.as_deref())).await
        }
    };
    let named = argv.first().map_or("help", |name| name.trim_start_matches('-'));
    if let Some(object) = report.finish(named, &done) {
        println!("{object}");
    }
    match done {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("browser-cmd: {error}");
            1
        }
    }
}

/// Only a prefix selects a session. A word after the command may be literal
/// input or a label, including the word `--session` itself.
fn take_session(argv: &mut Vec<String>) -> Result<Option<String>> {
    let output = |s: &&String| matches!(s.as_str(), "--json" | "--brief" | "--raw");
    let at = argv.iter().take_while(output).count();
    if argv.get(at).is_none_or(|word| word != "--session") {
        return Ok(None);
    }
    let Some(name) = argv.get(at + 1).filter(|name| {
        !name.starts_with('-') && !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic())
    }) else {
        return Err(Error::Config("--session needs a name in visible ASCII before the command".into()));
    };
    let name = name.clone();
    argv.drain(at..at + 2);
    let command = argv.iter().find(|word| !output(word)).map(String::as_str);
    if matches!(command, None | Some("--session" | "stop" | "restart" | "--serve")) {
        return Err(Error::Config("use --session NAME before a browser command or batch".into()));
    }
    Ok(Some(name))
}

async fn answer(argv: &[String], report: &mut Report, session: Option<&str>) -> Result<()> {
    if argv == ["--version"] {
        report.set("version", http::BUILD);
        report.say(&format!("browser-cmd {}", http::BUILD));
        return Ok(());
    }
    // Nothing asked: print help rather than start a browser.
    if argv.is_empty()
        || (command::find(&argv[0]).is_none() && argv.iter().any(|arg| arg == "--help" || arg == "-h"))
    {
        report.set("command", "help");
        report.set("commands", command::CATALOGUE.iter().map(described).collect::<Vec<_>>());
        report.say(&help::help());
        return Ok(());
    }
    match argv.first().is_some_and(|arg| command::is_command(arg)) {
        true => cli::run(argv, report, session).await,
        false => daemon(argv, report).await,
    }
}

/// A command as `--json --help` lists it.
fn described(command: &command::Command) -> serde_json::Value {
    serde_json::json!({ "name": command.name, "usage": command.usage, "about": command.about })
}

/// Where browser-cmd keeps what outlives a command: `~/.browser-cmd`.
pub(crate) fn home() -> std::path::PathBuf {
    std::env::var_os("HOME").map_or_else(|| ".".into(), std::path::PathBuf::from).join(".browser-cmd")
}

/// The daemon's settings: its home under `$HOME`, its workspace the one its
/// spawner is in, not the directory within it.
pub(crate) fn settings() -> Result<Settings> {
    refusing_commands(Settings::from_env(&home(), &crate::workspace::root(&std::env::current_dir()?))?)
}

/// The settings, once every command they have the daemon refuse is one it runs:
/// a misspelt name would otherwise refuse nothing and say nothing.
fn refusing_commands(settings: Settings) -> Result<Settings> {
    match settings.deny.iter().find(|name| command::find(name).is_none()) {
        Some(unknown) => Err(Error::Config(format!(
            "BROWSER_CMD_DENY names {unknown:?}, which is not a command the daemon runs; see --help"
        ))),
        None => Ok(settings),
    }
}

/// What the daemon says outside any command — that it started, a panic, the
/// error it ended on — is kept here: it has no terminal. One that
/// `BROWSER_CMD_ADDR` names has a log for its address, the default one its own.
pub(crate) fn log() -> std::path::PathBuf {
    match crate::env::var("ADDR") {
        Some(address) => kept(&address, "log"),
        None => default_daemon(&home(), "log"),
    }
}

/// The default daemon's slot name: `own`, `mine`, and each `cdp` target get
/// separate slots so an attached/broken `cdp` config never hijacks the default
/// browser daemon used by other workspaces.
fn daemon_slot(mine: bool, cdp: Option<&str>) -> String {
    if mine {
        "daemon-mine".into()
    } else if let Some(endpoint) = cdp {
        format!("daemon-cdp-{:016x}", crate::workspace::digest(endpoint))
    } else {
        "daemon".into()
    }
}

/// The daemon no `BROWSER_CMD_ADDR` names writes its address to `<slot>.addr`,
/// holds `<slot>.lock` for as long as it serves, and keeps its token in `<slot>.token`.
fn default_daemon(home: &std::path::Path, what: &str) -> std::path::PathBuf {
    home.join(format!("{}.{what}", current_slot()))
}

fn current_slot() -> String {
    daemon_slot(http::mine(), crate::env::var("CDP").as_deref())
}

/// Where the default daemon said it listens, while the daemon that said so
/// still holds its lock: the system lets go of a lock when its holder dies, so
/// an address left by a daemon that crashed is no address at all.
pub(crate) fn recorded() -> Option<String> {
    recorded_in(&home())
}

fn recorded_in(home: &std::path::Path) -> Option<String> {
    serving(home, &current_slot())
}

fn serving(home: &std::path::Path, slot: &str) -> Option<String> {
    let lock = std::fs::File::open(home.join(format!("{slot}.lock"))).ok()?;
    if lock.try_lock().is_ok() {
        return None;
    }
    let address = std::fs::read_to_string(home.join(format!("{slot}.addr"))).ok()?;
    Some(address.trim().to_owned()).filter(|address| !address.is_empty())
}

/// A `cdp` daemon this workspace started for an address it no longer uses.
pub(crate) struct Left {
    slot: String,
    /// Where it still serves, with the token it asks for.
    pub(crate) serving: Option<(String, Option<String>)>,
}

impl Left {
    /// Its files go once it is gone, or each address ever used would leave a set.
    pub(crate) fn forget(&self) {
        for what in ["addr", "lock", "log", "token", "workspace"] {
            let _ = std::fs::remove_file(home().join(format!("{}.{what}", self.slot)));
        }
    }
}

/// What a changed `cdp` leaves behind: the daemon of each other address this
/// workspace started one for. A command for a person's own Chrome leaves them be.
pub(crate) fn left_behind() -> Result<Vec<Left>> {
    if http::mine() {
        return Ok(Vec::new());
    }
    Ok(left_behind_in(&home(), &workspace()?, &current_slot()))
}

fn workspace() -> Result<String> {
    Ok(crate::workspace::root(&std::env::current_dir()?).display().to_string())
}

fn left_behind_in(home: &std::path::Path, workspace: &str, current: &str) -> Vec<Left> {
    let names = std::fs::read_dir(home).into_iter().flatten().flatten();
    names
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let slot = name.strip_suffix(".workspace")?;
            let theirs = std::fs::read_to_string(entry.path()).ok()?;
            (slot != current && theirs == workspace).then(|| Left {
                slot: slot.to_owned(),
                serving: serving(home, slot).map(|address| {
                    (address, std::fs::read_to_string(home.join(format!("{slot}.token"))).ok())
                }),
            })
        })
        .collect()
}

/// The default daemon's listener: its usual port, or one the system hands out
/// when another program has that (or when no usual port is fixed), its address
/// written for clients to find, and the lock it holds while it serves. A second
/// default daemon finds the lock taken and leaves, as one that lost a port would.
async fn listen_default(home: &std::path::Path, usual: Option<&str>) -> Result<(TcpListener, std::fs::File)> {
    std::fs::create_dir_all(home)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(default_daemon(home, "lock"))?;
    if lock.try_lock().is_err() {
        return Err(Error::Config(format!(
            "another browser-cmd daemon is this user's default one, at {}",
            recorded_in(home).unwrap_or_else(|| "an address it has not written yet".into())
        )));
    }
    let listener = match usual {
        Some(usual) => match TcpListener::bind(usual).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind("127.0.0.1:0").await?,
        },
        None => TcpListener::bind("127.0.0.1:0").await?,
    };
    let written = default_daemon(home, "addr.new");
    std::fs::write(&written, listener.local_addr()?.to_string())?;
    std::fs::rename(&written, default_daemon(home, "addr"))?;
    // A cdp daemon says whose it is: `restart` and `stop` in that workspace
    // find it by this once the workspace's address has changed.
    if usual.is_none() {
        std::fs::write(default_daemon(home, "workspace"), workspace()?)?;
    }
    Ok((listener, lock))
}

/// Where the daemon keeps the token it made for itself: a fixed per-slot file
/// for default daemons (so ephemeral ports never leak stale token files), and
/// per-address when `BROWSER_CMD_ADDR` names the address explicitly.
fn token_file(address: &str, named: bool) -> std::path::PathBuf {
    match named {
        true => kept(address, "token"),
        false => default_daemon(&home(), "token"),
    }
}

/// Read the token written by the daemon at `address`.
pub(crate) fn read_token(address: &str) -> Option<String> {
    let named = crate::env::var("ADDR").is_some();
    std::fs::read_to_string(token_file(address, named))
        // Fall back to the per-port filename so an already-running daemon from an
        // earlier build can still be stopped cleanly during upgrade.
        .or_else(|_| std::fs::read_to_string(kept(address, "token")))
        .ok()
}

fn kept(address: &str, what: &str) -> std::path::PathBuf {
    home().join(format!("daemon-{}.{what}", address.replace([':', '/', '\\'], "-")))
}

/// Removes the token file this daemon created when the daemon exits cleanly.
struct TokenGuard(Option<std::path::PathBuf>);
impl Drop for TokenGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The token this daemon requires: the one set, else one of its own, written
/// where only this user reads it, so that another user of the machine cannot
/// drive this one's browser through the loopback port.
fn own_token(path: std::path::PathBuf) -> Result<(String, TokenGuard)> {
    if let Some(token) = http::token()? {
        return Ok((token, TokenGuard(None)));
    }
    let mut random = [0u8; 24];
    getrandom::fill(&mut random)
        .map_err(|error| Error::Tool(format!("no randomness for a token: {error}")))?;
    let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _ = std::fs::remove_file(&path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&path)?, token.as_bytes())?;
    Ok((token, TokenGuard(Some(path))))
}

/// A locally launched Chrome publishes DevTools on an ephemeral loopback port.
pub(crate) async fn check_browser_network(settings: &Settings, timeout: std::time::Duration) -> Result<()> {
    if settings.mine || settings.attach.is_some() {
        return Ok(());
    }
    let check = async {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        tokio::net::TcpStream::connect(listener.local_addr()?).await?;
        std::io::Result::Ok(())
    };
    tokio::time::timeout(timeout, check).await
        .map_err(|_| Error::Timeout("checking loopback access for Chrome DevTools"))?
        .map_err(|error| Error::Tool(format!("the default browser daemon requires a local TCP connection to Chrome DevTools on a dynamic port: {error}")))
}

async fn daemon(argv: &[String], report: &mut Report) -> Result<()> {
    let named = match argv {
        [serve] if serve == "--serve" => crate::env::var("ADDR"),
        [serve, address] if serve == "--serve" => Some(address.clone()),
        [name, ..] if !name.starts_with('-') => {
            let unknown = Error::Config(format!("unknown command {name}; see --help"));
            report.fail("unknown-command", &unknown);
            return Err(unknown);
        }
        _ => {
            let unexpected = Error::Config(format!("unexpected arguments: {}; see --help", argv.join(" ")));
            report.fail("bad-arguments", &unexpected);
            return Err(unexpected);
        }
    };
    crate::env::check()?;
    crate::api::client::may_start_browser()?;
    let settings = settings()?;
    let mut limits = http::Limits::from_env()?;
    if crate::env::var("STOP_IDLE_SECS").is_none() {
        limits.stop_idle = stop_idle(&settings);
    }
    // Held until the daemon ends: a client trusts the written address only while it is.
    let (listener, _lock) = match &named {
        Some(address) => (TcpListener::bind(address).await?, None),
        None => {
            check_browser_network(&settings, limits.io).await?;
            listen_default(&home(), http::usual()).await.map(|(listener, lock)| (listener, Some(lock)))?
        }
    };
    let is_named = named.is_some();
    let address = match named {
        Some(address) => address,
        None => listener.local_addr()?.to_string(),
    };
    // Made once the address is this daemon's, so one that lost the race for it leaves the winner's alone.
    let (token, _token_guard) = match listener.local_addr()?.ip().is_loopback() {
        true => {
            let (token, guard) = own_token(token_file(&address, is_named))?;
            (Some(token), Some(guard))
        }
        false => (http::token()?, None),
    };
    eprintln!(
        "browser-cmd: build {}, process {}, workspace {}",
        http::BUILD,
        std::process::id(),
        settings.workspace.display()
    );
    server::serve(listener, Host::new(settings), limits, token).await
}

/// When an unused daemon stops by default. A headless Chrome of its own is
/// nobody's to read, and left running it holds Chrome's app identity: on macOS
/// opening Chrome activates it, a menu bar with no window, instead of starting
/// the person's. A window, or the person's own Chrome, may be what they are reading.
fn stop_idle(settings: &Settings) -> Option<std::time::Duration> {
    (settings.headless && settings.attach.is_none() && !settings.mine)
        .then_some(std::time::Duration::from_secs(15 * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daemon_told_to_refuse_a_command_it_does_not_run_does_not_start() {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(temp.path(), temp.path());
        settings.deny = vec!["eval".into(), "cdp".into(), "upload".into()];
        assert!(refusing_commands(settings.clone()).is_ok());
        for unknown in ["evaluate", "batch", "Eval"] {
            settings.deny = vec!["eval".into(), unknown.into()];
            let refused = refusing_commands(settings.clone()).unwrap_err().to_string();
            assert!(refused.contains("BROWSER_CMD_DENY") && refused.contains(unknown), "{refused}");
        }
    }

    #[test]
    fn only_an_own_headless_chrome_stops_by_default_once_unused() {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(temp.path(), temp.path());
        settings.headless = true;
        assert_eq!(stop_idle(&settings), Some(std::time::Duration::from_secs(900)));
        let mut headed = settings.clone();
        headed.headless = false;
        let mut attached = settings.clone();
        attached.attach = Some("http://127.0.0.1:9222".into());
        let mut mine = settings.clone();
        mine.mine = true;
        for kept in [headed, attached, mine] {
            assert_eq!(stop_idle(&kept), None);
        }
    }

    #[tokio::test]
    async fn the_default_daemon_takes_a_free_port_when_its_usual_one_is_another_programs() {
        let home = tempfile::tempdir().unwrap();
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let usual = other.local_addr().unwrap().to_string();
        assert_eq!(recorded_in(home.path()), None, "no daemon has written anything");
        let (listener, lock) = listen_default(home.path(), Some(&usual)).await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        assert_ne!(address, usual, "the usual port belongs to another program");
        assert_eq!(recorded_in(home.path()).as_deref(), Some(address.as_str()));
        let second = listen_default(home.path(), Some(&usual)).await;
        assert!(second.is_err_and(|error| error.to_string().contains(&address)), "one default daemon a user");
        drop((listener, lock, other));
        // Released locks are checked in homes of their own: a child another test forks in this process holds
        // what it inherited until it execs, so a lock just let go may still look held for a moment here.
        let left = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("daemon.addr"), &address).unwrap();
        std::fs::write(left.path().join("daemon.lock"), "").unwrap();
        assert_eq!(recorded_in(left.path()), None, "an address whose daemon is gone is no address");
        let free = tempfile::tempdir().unwrap();
        let (listener, _lock) = listen_default(free.path(), Some(&usual)).await.unwrap();
        assert_eq!(listener.local_addr().unwrap().to_string(), usual, "a free usual port is taken");
    }

    #[test]
    fn cdp_endpoints_get_their_own_daemon_slot_and_tokens_clean_up_on_exit() {
        assert_eq!(daemon_slot(false, None), "daemon");
        assert_eq!(daemon_slot(true, None), "daemon-mine");
        assert_eq!(daemon_slot(true, Some("http://127.0.0.1:9222")), "daemon-mine");
        let a = daemon_slot(false, Some("http://127.0.0.1:9222"));
        let b = daemon_slot(false, Some("ws://127.0.0.1:9222/devtools/browser"));
        assert!(a.starts_with("daemon-cdp-") && b.starts_with("daemon-cdp-") && a != b);

        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("daemon.token");
        let (token, guard) = own_token(path.clone()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), token);
        drop(guard);
        assert!(!path.exists(), "a clean shutdown removes its token file");
    }

    #[test]
    fn a_workspaces_cdp_daemons_of_other_addresses_are_what_it_left_behind() {
        let home = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| std::fs::write(home.path().join(name), text).unwrap();
        write("daemon-cdp-a.workspace", "/work/here");
        write("daemon-cdp-a.addr", "127.0.0.1:7001");
        write("daemon-cdp-a.lock", "");
        write("daemon-cdp-a.token", "secret");
        write("daemon-cdp-b.workspace", "/work/here");
        write("daemon-cdp-c.workspace", "/work/elsewhere");
        let held = std::fs::File::open(home.path().join("daemon-cdp-a.lock")).unwrap();
        held.try_lock().unwrap();
        let mut left = left_behind_in(home.path(), "/work/here", "daemon-cdp-b");
        assert_eq!(left.len(), 1, "not the address in use, nor another workspace's");
        let left = left.remove(0);
        assert_eq!(left.slot, "daemon-cdp-a");
        assert_eq!(left.serving, Some(("127.0.0.1:7001".into(), Some("secret".into()))));
        drop(held);
        let gone = left_behind_in(home.path(), "/work/here", "daemon");
        assert_eq!(gone.len(), 2, "with no cdp now, both are left behind");
        assert!(gone.iter().all(|left| left.serving.is_none()), "one whose daemon died serves nowhere");
    }
}
