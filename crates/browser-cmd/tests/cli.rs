//! The shell CLI drives a warm daemon, and a ref taken by one command process
//! resolves in the next.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;

mod support;
use support::stop_owned_daemon;

#[test]
fn command_help_does_not_connect_to_or_start_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    // An output flag may come before the command as well as after it.
    for args in [vec!["text", "--help"], vec!["--brief", "text", "--help"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(&args)
            .current_dir(dir.path())
            .env("BROWSER_CMD_ADDR", "invalid-endpoint")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.starts_with("text ") && !text.contains("Commands."),
            "expected command-specific help: {text}"
        );
        assert!(text.contains("max_bytes=N") && text.contains("context=false"), "{text}");
    }
    assert!(!dir.path().join(".browser-cmd").exists());
}

#[test]
fn version_prints_the_crate_version_and_the_commit_it_was_built_from() {
    let output = Command::new(env!("CARGO_BIN_EXE_browser-cmd")).arg("--version").output().unwrap();
    assert!(output.status.success());
    let said = String::from_utf8(output.stdout).unwrap();
    let build = said.trim_end().strip_prefix(concat!("browser-cmd ", env!("CARGO_PKG_VERSION"))).unwrap();
    // In a checkout the commit follows; a source archive has none to name.
    assert!(build.is_empty() || build.starts_with('+'), "{said}");
    let checkout =
        Command::new("git").args(["rev-parse", "HEAD"]).output().is_ok_and(|git| git.status.success());
    assert_eq!(checkout, !build.is_empty(), "{said}");
}

/// docs/commands.md carries every command's syntax as its own --help gives it.
#[test]
fn the_command_reference_matches_the_help() {
    let reference =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/commands.md")).unwrap();
    let catalogue = Command::new(env!("CARGO_BIN_EXE_browser-cmd")).arg("--help").output().unwrap().stdout;
    for line in String::from_utf8(catalogue)
        .unwrap()
        .lines()
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
    {
        let name = line.split_whitespace().next().unwrap();
        if name == "browser-cmd" {
            continue;
        }
        let help =
            Command::new(env!("CARGO_BIN_EXE_browser-cmd")).args([name, "--help"]).output().unwrap().stdout;
        let usage = String::from_utf8(help).unwrap().lines().next().unwrap().trim_end().to_owned();
        assert!(reference.contains(&format!("browser-cmd {usage}\n")), "docs/commands.md lacks: {usage}");
    }
}

/// A session whose browser belongs to someone else neither starts a daemon on
/// its own when that browser is unreachable nor serves one when asked.
#[test]
fn no_spawn_refuses_to_start_a_daemon_or_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let addr = format!("127.0.0.1:{port}");
    for args in [vec!["navigate", "about:blank"], vec!["--serve", addr.as_str()]] {
        let output = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(&args)
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .env("BROWSER_CMD_ADDR", &addr)
            .env("BROWSER_CMD_NO_SPAWN", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && stderr.contains("BROWSER_CMD_NO_SPAWN"), "{args:?}: {stderr}");
    }
    assert!(TcpListener::bind(&addr).is_ok(), "nothing was left serving");
}

/// A restricted first caller must leave the user's default daemon available to the next caller.
#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires macOS sandbox-exec outside a nested sandbox"]
async fn offline_client_cannot_publish_a_default_daemon() {
    let home = tempfile::tempdir().unwrap();
    let peer = TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = r#"(version 1) (allow default) (deny network-outbound)
        (deny network-bind (local ip "localhost:7788"))"#;
    for (args, expected) in [
        ("--serve", "requires a local TCP connection to Chrome DevTools"),
        ("snapshot", "the OS denied this client"),
    ] {
        let mut cmd = tokio::process::Command::new("/usr/bin/sandbox-exec");
        cmd.args(["-p", profile, env!("CARGO_BIN_EXE_browser-cmd"), args])
            .env_clear()
            .env("HOME", home.path())
            .current_dir(home.path())
            .kill_on_drop(true);
        if args == "snapshot" {
            // Even a listening endpoint must appear forbidden, not absent and eligible for auto-spawn.
            cmd.env("BROWSER_CMD_ADDR", peer.local_addr().unwrap().to_string());
        }
        let output = tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output())
            .await
            .expect("a denied command must exit promptly")
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && stderr.contains(expected), "{args}: {stderr}");
        assert!(!home.path().join(".browser-cmd/daemon.addr").exists());
    }
}

/// A one-page server on an ephemeral port, returning its address.
fn serve(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0_u8; 4096];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    address
}

fn cli(dir: &std::path::Path, addr: &str, home: &std::path::Path, args: &[&str]) -> String {
    cli_with(dir, addr, home, args, "").0
}

/// One CLI process given `stdin`, answering with its stdout and stderr.
fn cli_with(
    dir: &std::path::Path,
    addr: &str,
    home: &std::path::Path,
    args: &[&str],
    stdin: &str,
) -> (String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
        .args(args)
        .current_dir(dir)
        .env("HOME", home)
        .env("BROWSER_CMD_ADDR", addr)
        .env("BROWSER_CMD_HEADLESS", "1")
        .env("BROWSER_CMD_PACE", "0")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the CLI runs");
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
#[ignore = "requires installed Chrome; run with --ignored"]
fn a_ref_from_one_command_process_clicks_in_the_next() {
    let page = serve(
        "<!doctype html><meta charset=utf-8><title>t</title>\
         <a href=\"/next\">Go onward</a>",
    );
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let dir = temp.path().join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    // Its own port and profile, so the run neither joins nor disturbs a daemon
    // a developer has open.
    let addr = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().to_string()
    };

    // Three separate processes share one session through the daemon the first
    // one starts.
    let navigated = cli(&dir, &addr, &home, &["navigate", &format!("http://{page}")]);
    assert!(navigated.contains("Navigated"), "navigate: {navigated}");

    let snapshot = cli(&dir, &addr, &home, &["snapshot"]);
    assert!(snapshot.contains("Go onward") && snapshot.contains(" @e"), "snapshot: {snapshot}");

    let (value, _) = cli_with(&dir, &addr, &home, &["eval", "-", "--raw"], "({sum: 1 +\n 1})");
    assert_eq!(value.trim(), r#"{"sum":2}"#, "eval - reads stdin and --raw prints one line");
    let text = cli(&dir, &addr, &home, &["text", "--raw"]);
    assert!(text.starts_with("URL: ") && text.contains("Go onward"), "text --raw: {text}");
    let (_, stderr) = cli_with(&dir, &addr, &home, &["click", "No such control"], "");
    assert!(stderr.contains("browser-cmd: Error: ") && stderr.contains("No such control"), "{stderr}");

    let state = cli(&dir, &addr, &home, &["snapshot"]);
    let reference = state
        .lines()
        .find(|line| line.contains("Go onward"))
        .and_then(|line| line.split_whitespace().find(|word| word.starts_with("@e")))
        .unwrap_or_else(|| panic!("no ref for Go onward: {state}"));
    let clicked = cli(&dir, &addr, &home, &["click", reference, "--brief"]);
    assert!(
        clicked.starts_with("click: Clicked")
            && clicked.to_lowercase().contains("| url: http")
            && clicked.contains("/next"),
        "a ref from a prior process did not click: {clicked}"
    );
    assert_eq!(clicked.trim().lines().count(), 1, "--brief is one line: {clicked}");

    // Several steps in one call: one line each, the last one whole.
    let (batched, _) =
        cli_with(&dir, &addr, &home, &["batch"], &format!("navigate http://{page}\nback\nsnapshot\n"));
    assert!(batched.starts_with("navigate: Navigated."), "batch: {batched}");
    assert!(batched.contains("Go onward") && batched.contains(" @e"), "the last step is whole: {batched}");
    let script = format!("navigate http://{page}\nclick \"No such control\"\nsnapshot\ntext\n");
    let (said, failed) = cli_with(&dir, &addr, &home, &["batch"], &script);
    assert!(failed.contains("No such control"), "the first failure stops the batch: {failed}");
    let ledger = format!(
        "\n\nbatch stopped at step 2 of 4: click \"No such control\"\nDone, do not repeat:\n\
         1. navigate http://{page}\nNot run:\nsnapshot\ntext\n"
    );
    assert!(said.ends_with(&ledger), "a stopped batch ends with its ledger: {said}");
    assert!(said.contains("\n\nPage now.\n<browser-state"), "the failed step ends with the page: {said}");
    let (_, refused) = cli_with(&dir, &addr, &home, &["press"], "");
    assert!(refused.contains("usage: browser-cmd press KEY"), "{refused}");

    // Stop this run's daemon by verifying its full command line and PID.
    let _ = cli(&dir, &addr, &home, &["close"]);
    stop_owned_daemon(&addr);
}

/// Where a test's own daemon listens: a free port below those the system
/// hands out, so that no test asking the system for a free one is given it.
fn daemon_address() -> String {
    use std::hash::{BuildHasher, Hasher};
    loop {
        let drawn = std::collections::hash_map::RandomState::new().build_hasher().finish();
        let address = format!("127.0.0.1:{}", 20_000 + drawn % 12_000);
        if TcpListener::bind(&address).is_ok() {
            return address;
        }
    }
}

/// The daemon refuses the commands it was started to refuse, whatever a later
/// command's environment says, and a batch stops at the first of them.
#[test]
fn a_daemon_refuses_the_commands_it_was_told_to_and_a_later_command_cannot_lift_that() {
    let temp = tempfile::tempdir().unwrap();
    let run = |addr: &str, deny: &str, args: &[&str], stdin: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(args)
            .current_dir(temp.path())
            .env("HOME", temp.path())
            .env("BROWSER_CMD_ADDR", addr)
            .env("BROWSER_CMD_DENY", deny)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
    };
    let misspelt = run(&daemon_address(), "eval, evaluate", &["console"], "");
    assert!(misspelt.contains("BROWSER_CMD_DENY names \"evaluate\""), "{misspelt}");

    let addr = daemon_address();
    // `console` reads a log and starts no browser, so none is started here.
    let allowed = run(&addr, "eval, upload", &["console"], "");
    assert!(allowed.contains("No active tab"), "{allowed}");
    for later in ["", "console"] {
        let refused = run(&addr, later, &["eval", "1"], "");
        assert!(refused.contains("this daemon refuses eval: BROWSER_CMD_DENY"), "{later:?}: {refused}");
        assert!(run(&addr, later, &["console"], "").contains("No active tab"));
    }
    let batched = run(&addr, "", &["batch"], "console\neval 1\nconsole\n");
    assert!(batched.contains("this daemon refuses eval"), "{batched}");
    assert!(
        batched.contains(
            "batch stopped at step 2 of 3: eval 1\nDone, do not repeat:\n1. console\nNot run:\nconsole"
        ),
        "{batched}"
    );
    stop_owned_daemon(&addr);
}

/// A person's own Chrome is stood in for by a listener under a home of the
/// test's own, which never lets a connection in: the first command says at
/// once what it waits for, and a second one makes Chrome ask no second time.
#[cfg(unix)]
#[test]
fn a_command_on_a_persons_chrome_says_at_once_that_it_waits_for_allow_and_asks_once() {
    let temp = tempfile::tempdir().unwrap();
    let chrome = TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = temp.path().join(match cfg!(target_os = "macos") {
        true => "Library/Application Support/Google/Chrome",
        false => ".config/google-chrome",
    });
    std::fs::create_dir_all(&profile).unwrap();
    let noted = format!("{}\n/devtools/browser/theirs\n", chrome.local_addr().unwrap().port());
    std::fs::write(profile.join("DevToolsActivePort"), noted).unwrap();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let held = asked.clone();
    std::thread::spawn(move || {
        for unanswered in chrome.incoming().flatten() {
            held.lock().unwrap().push(unanswered);
        }
    });
    let addr = daemon_address();
    let run = |args: &[&str], patience: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(args)
            .current_dir(temp.path())
            .env("HOME", temp.path())
            .env("BROWSER_CMD_ADDR", &addr)
            .env("BROWSER_CMD_CHROME", "mine")
            .env("BROWSER_CMD_RPC_SECS", patience)
            .output()
            .unwrap();
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    // A daemon that answers a command still running after a second, for callers that wait longer.
    assert!(run(&["restart"], "1").0.contains("daemon: restarted"));
    assert!(asked.lock().unwrap().is_empty(), "Chrome was asked before any command needed it");
    let waiting = "browser-cmd: waiting for the person to click Allow in Chrome";
    for (command, outcome) in [("snapshot", "outcome unknown"), ("text", "not started")] {
        let (said, stderr) = run(&[command], "30");
        assert!(stderr.starts_with(waiting), "{command} did not say so first: {stderr}");
        assert!(said.contains(outcome) && said.contains("It is still waiting for the person"), "{said}");
    }
    assert_eq!(asked.lock().unwrap().len(), 1, "a second command made Chrome ask again");
    stop_owned_daemon(&addr);
}
