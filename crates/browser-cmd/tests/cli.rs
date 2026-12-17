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

/// One CLI process that starts nothing, at an address nothing listens at:
/// whether it succeeded, the one object on its stdout, and its stderr.
fn object(args: &[&str], env: &[(&str, &str)], stdin: &str) -> (bool, serde_json::Value, String) {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
        .args(args)
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env("BROWSER_CMD_ADDR", daemon_address())
        .env("BROWSER_CMD_NO_SPAWN", "1")
        .envs(env.iter().copied())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the CLI runs");
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "{args:?} printed something other than one object: {stdout}");
    let object = serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{args:?}: {error}: {stdout}"));
    (output.status.success(), object, String::from_utf8_lossy(&output.stderr).into_owned())
}

#[test]
fn json_before_the_command_or_from_the_environment_prints_one_object() {
    let version = env!("CARGO_PKG_VERSION");
    for (args, env) in
        [(vec!["--json", "--version"], vec![]), (vec!["--version"], vec![("BROWSER_CMD_JSON", "1")])]
    {
        let (ok, said, _) = object(&args, &env, "");
        assert!(ok && said["ok"] == true && said["command"] == "version", "{args:?}: {said}");
        assert!(said["version"].as_str().unwrap().starts_with(version), "{said}");
        assert_eq!(said["output"], format!("browser-cmd {}", said["version"].as_str().unwrap()));
    }
    let text = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
        .arg("--version")
        .env("BROWSER_CMD_JSON", "0")
        .output()
        .unwrap();
    assert!(text.stdout.starts_with(b"browser-cmd "), "a no is the text: {text:?}");
    let unparsed = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
        .arg("--version")
        .env("BROWSER_CMD_JSON", "maybe")
        .output()
        .unwrap();
    assert!(!unparsed.status.success() && unparsed.stdout.is_empty(), "{unparsed:?}");
    assert!(String::from_utf8_lossy(&unparsed.stderr).contains("BROWSER_CMD_JSON"), "{unparsed:?}");
}

#[test]
fn json_help_lists_the_catalogue_and_one_command_gives_its_usage() {
    let text = Command::new(env!("CARGO_BIN_EXE_browser-cmd")).arg("--help").output().unwrap().stdout;
    for args in [vec!["--json", "--help"], vec!["--json"]] {
        let (ok, said, _) = object(&args, &[], "");
        assert!(ok && said["ok"] == true && said["command"] == "help", "{said}");
        assert_eq!(format!("{}\n", said["output"].as_str().unwrap()), String::from_utf8_lossy(&text));
        let commands = said["commands"].as_array().unwrap();
        let click = commands.iter().find(|command| command["name"] == "click").expect("click is listed");
        assert!(
            click["usage"].as_str().unwrap().starts_with("@ref") && click["about"].is_string(),
            "{click}"
        );
    }
    let (ok, said, _) = object(&["--json", "text", "--help"], &[], "");
    assert!(ok && said["ok"] == true && said["command"] == "text", "{said}");
    assert!(said["usage"].as_str().unwrap().contains("max_bytes=N"), "{said}");
    let about = said["about"].as_str().unwrap();
    assert_eq!(said["output"], format!("text {}\n\n{about}", said["usage"].as_str().unwrap()));
}

#[test]
fn json_status_doctor_and_stop_are_objects_that_start_nothing() {
    let (ok, said, _) = object(&["--json", "status"], &[], "");
    assert!(ok && said["ok"] == true && said["command"] == "status", "{said}");
    assert!(said["output"].as_str().unwrap().starts_with("daemon: down (nothing at 127.0.0.1:"), "{said}");
    let (ok, said, _) = object(&["--json", "stop"], &[], "");
    assert!(ok && said["output"].as_str().unwrap().starts_with("daemon: none at 127.0.0.1:"), "{said}");
    // Whether doctor finds a Chrome is the machine's; that it answers with an object is not.
    let (ok, said, _) = object(&["--json", "doctor"], &[], "");
    assert_eq!(said["ok"], ok, "{said}");
    assert_eq!(said["command"], "doctor");
    let checks = said["output"].as_str().unwrap();
    assert!(checks.starts_with("build:   ") && checks.contains("\ndaemon:  down"), "{said}");
    assert_eq!(said["error"].is_object(), !ok, "{said}");
}

/// Each failure a wrapper is to branch on that needs no browser to produce.
#[test]
fn a_json_failure_exits_as_before_and_carries_a_code_and_the_message_stderr_has() {
    for (args, env, code, message) in [
        (vec!["--json", "state", "forget", "state.json"], vec![], "bad-arguments", "save or load"),
        (vec!["--json", "state", "save", "state.json", "site="], vec![], "bad-arguments", "host after site="),
        (vec!["--json", "frobnicate"], vec![], "unknown-command", "unknown command frobnicate"),
        (vec!["--json", "--frobnicate"], vec![], "bad-arguments", "unexpected arguments: --frobnicate"),
        (vec!["--json", "press"], vec![], "bad-arguments", "usage: browser-cmd press KEY"),
        (vec!["--json", "click", "{"], vec![], "bad-arguments", "arguments are not JSON"),
        (vec!["--json", "snapshot"], vec![], "daemon-unreachable", "BROWSER_CMD_NO_SPAWN"),
        (vec!["--json", "snapshot"], vec![("BROWSER_CMD_ADDR", "invalid-endpoint")], "config", ""),
        (vec!["--json", "snapshot"], vec![("BROWSER_CMD_BRIEF", "maybe")], "config", "not a yes or a no"),
    ] {
        let (ok, said, stderr) = object(&args, &env, "");
        assert!(!ok && said["ok"] == false, "{args:?}: {said}");
        assert_eq!(said["command"], args[1].trim_start_matches('-'), "{said}");
        assert_eq!(said["error"]["code"], code, "{args:?}: {said}");
        let told = said["error"]["message"].as_str().unwrap();
        assert!(told.contains(message), "{args:?}: {said}");
        assert!(stderr.contains(&format!("browser-cmd: {told}")), "{args:?}: {stderr}");
        assert!(said.get("output").is_none() && said.get("tab").is_none(), "{said}");
    }
}

#[test]
fn a_json_batch_is_one_object_holding_each_lines_own() {
    let (ok, said, _) = object(&["--json", "batch"], &[], "text --help\npress\nsnapshot\n");
    assert!(!ok && said["ok"] == false && said["command"] == "batch", "{said}");
    let results = said["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "the line after the failure did not run: {said}");
    assert!(results[0]["ok"] == true && results[0]["command"] == "text", "{said}");
    assert!(results[1]["ok"] == false && results[1]["command"] == "press", "{said}");
    assert_eq!(said["error"], results[1]["error"]);
    assert_eq!(said["error"]["code"], "bad-arguments");
    assert_eq!(
        said["output"],
        "\nbatch stopped at step 2 of 3: press\nDone, do not repeat:\n1. text --help\nNot run:\nsnapshot"
    );
    let (ok, said, _) = object(&["--json", "batch"], &[], "");
    assert!(!ok && said["error"]["code"] == "config" && said.get("results").is_none(), "{said}");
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
    with_input(
        Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(args)
            .current_dir(dir)
            .env("HOME", home)
            .env("BROWSER_CMD_ADDR", addr)
            .env("BROWSER_CMD_HEADLESS", "1")
            .env("BROWSER_CMD_PACE", "0"),
        stdin,
    )
}

fn with_input(command: &mut Command, stdin: &str) -> (String, String) {
    let mut child = command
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

/// A wrapper's view of one session: every answer is one object, with the page
/// as data beside the text a model would read.
#[test]
#[ignore = "requires installed Chrome; run with --ignored"]
fn json_answers_carry_the_page_as_data_and_a_failure_its_code_through_the_daemon() {
    let page = serve(
        "<!doctype html><meta charset=utf-8><title>Shop</title>\
         <a href=\"/next\">Go onward</a>",
    );
    let temp = tempfile::tempdir().unwrap();
    let (home, dir) = (temp.path().join("home"), temp.path().join("work"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let json = |args: &[&str], stdin: &str| -> serde_json::Value {
        let (stdout, _) = cli_with(&dir, &addr, &home, args, stdin);
        assert_eq!(stdout.lines().count(), 1, "{args:?} printed something other than one object: {stdout}");
        serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{args:?}: {error}: {stdout}"))
    };

    let url = format!("http://{page}/");
    let opened = json(&["--json", "navigate", &url], "");
    assert!(opened["ok"] == true && opened["command"] == "navigate", "{opened}");
    assert_eq!(
        (&opened["tab"], &opened["url"], &opened["title"]),
        (&"t1".into(), &url.as_str().into(), &"Shop".into())
    );
    let output = opened["output"].as_str().unwrap();
    assert!(output.starts_with("Navigated.") && output.contains("<browser-state"), "{opened}");
    let elements = opened["elements"].as_array().unwrap();
    assert_eq!(elements.len(), 1, "{opened}");
    assert!(elements[0]["role"] == "link" && elements[0]["name"] == "Go onward", "{opened}");
    let reference = elements[0]["ref"].as_str().unwrap();
    assert!(output.contains(&format!("link \"Go onward\" {reference}")), "{opened}");
    // The text a model reads is the same with or without the object around it.
    let (text, _) = cli_with(&dir, &addr, &home, &["snapshot"], "");
    assert_eq!(json(&["--json", "snapshot"], "")["output"], text.trim_end_matches('\n'));

    let clicked = json(&["--json", "click", reference, "--brief"], "");
    assert!(
        clicked["output"].as_str().unwrap().starts_with("click: Clicked"),
        "--brief is the output: {clicked}"
    );
    assert_eq!(clicked["url"], format!("http://{page}/next"));
    assert_eq!(json(&["--json", "eval", "1 + 1", "--raw"], "")["output"], "2");

    let saved = json(&["--json", "state", "save", "session.json"], "");
    assert_eq!(saved["files"][0], dir.join("session.json").canonicalize().unwrap().to_str().unwrap());
    let shot = json(&["--json", "screenshot"], "");
    let files = shot["files"].as_array().unwrap();
    assert!(files.len() == 1 && std::path::Path::new(files[0].as_str().unwrap()).is_file(), "{shot}");

    let (stdout, stderr) = cli_with(&dir, &addr, &home, &["--json", "click", "No such control"], "");
    let missed: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(missed["ok"] == false && missed["error"]["code"] == "element-not-found", "{missed}");
    let message = missed["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("Error: ") && stderr.contains(&format!("browser-cmd: {message}")),
        "{stderr}"
    );
    assert!(missed["output"].as_str().unwrap().contains("\n\nPage now.\n<browser-state"), "{missed}");
    assert!(missed["elements"].is_array() && missed["tab"] == "t1", "{missed}");
    let trace = std::path::Path::new(missed["files"][0].as_str().unwrap());
    assert!(
        trace.is_absolute() && trace.starts_with(dir.canonicalize().unwrap().join(".browser-cmd/traces")),
        "{missed}"
    );

    // A trailing --json is literal text, even with another field focused.
    let setup = "document.body.innerHTML='<input aria-label=Search><input id=second>'; document.querySelector('#second').focus()";
    assert!(json(&["--json", "eval", setup], "")["ok"] == true);
    assert!(json(&["--json", "snapshot"], "")["ok"] == true);
    let (typed, error) = cli_with(&dir, &addr, &home, &["type", "Search", "--json"], "");
    assert!(error.is_empty() && !typed.starts_with('{'), "{typed} {error}");
    assert_eq!(
        json(&["--json", "eval", "Array.from(document.querySelectorAll('input'),i=>i.value)", "--raw"], "")["output"],
        r#"["--json",""]"#
    );

    let batched = json(&["--json", "batch"], &format!("navigate {url}\nclick \"No such control\"\ntext\n"));
    let results = batched["results"].as_array().unwrap();
    assert!(batched["ok"] == false && results.len() == 2, "{batched}");
    assert!(results[0]["output"].as_str().unwrap().starts_with("navigate: Navigated."), "{batched}");
    assert_eq!(batched["error"]["code"], "element-not-found");
    assert!(batched["output"].as_str().unwrap().ends_with("Not run:\ntext"), "{batched}");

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
    // Validate before binding. Holding the address also prevents a broken
    // implementation from starting a daemon and leaving this test waiting.
    let reserved = TcpListener::bind("127.0.0.1:0").unwrap();
    let occupied = reserved.local_addr().unwrap().to_string();
    let misspelt = run(&occupied, "eval, evaluate", &["--serve", &occupied], "");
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

/// A server whose socket stays bound from allocation to teardown. A closed
/// probe socket cannot reserve its address for a later CLI subprocess.
struct SessionServer {
    child: std::process::Child,
    address: String,
    token: String,
}

impl SessionServer {
    fn new(home: &std::path::Path) -> Self {
        use std::io::{BufRead, BufReader};
        let mut bytes = [0; 24];
        getrandom::fill(&mut bytes).unwrap();
        let token = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let child = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(["--serve", "127.0.0.1:0"])
            .current_dir(home)
            .env("HOME", home)
            .env("BROWSER_CMD_RPC_TOKEN", &token)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Self { child, token, address: String::new() };
        let log = BufReader::new(server.child.stderr.as_mut().unwrap());
        for line in log.lines() {
            let line = line.unwrap();
            if let Some(address) = line.strip_prefix("browser-cmd: serving at http://") {
                server.address = address.split('/').next().unwrap().to_owned();
                return server;
            }
        }
        panic!("session test daemon exited before announcing its address")
    }

    fn client(&self, home: &std::path::Path) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_browser-cmd"));
        cmd.current_dir(home)
            .env("HOME", home)
            .env("BROWSER_CMD_ADDR", &self.address)
            .env("BROWSER_CMD_RPC_TOKEN", &self.token)
            .env("BROWSER_CMD_NO_SPAWN", "1")
            .env("BROWSER_CMD_NO_TRACE", "1");
        cmd
    }
}

impl Drop for SessionServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The client reads `BROWSER_CMD_ISOLATED`, or `isolated` in a config file,
/// and sends it with each command: a session is isolated or not from its
/// first one, and a later command that says otherwise is refused until `close`.
#[test]
fn a_session_asked_for_cookies_of_its_own_refuses_a_command_that_does_not_ask_until_it_is_closed() {
    let temp = tempfile::tempdir().unwrap();
    let server = SessionServer::new(temp.path());
    let run = |isolated: Option<&str>, args: &[&str]| {
        let mut command = server.client(temp.path());
        command.args(args).env("BROWSER_CMD_SESSION", "own").env_remove("BROWSER_CMD_ISOLATED");
        if let Some(isolated) = isolated {
            command.env("BROWSER_CMD_ISOLATED", isolated);
        }
        let output = command.output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
    };
    let unparsed = run(Some("maybe"), &["console"]);
    assert!(unparsed.contains("BROWSER_CMD_ISOLATED=\"maybe\" is not a yes or a no"), "{unparsed}");
    // `console` starts no browser.
    let first = run(Some("1"), &["console"]);
    assert!(first.contains("No active tab"), "{first}");
    for unasked in [None, Some("no")] {
        let refused = run(unasked, &["--json", "console"]);
        assert!(
            refused.contains(r#""code":"session-mismatch""#)
                && refused.contains("session cli-own has kept cookies of its own since its first command")
                && refused.contains("`close` the session and run the command again"),
            "{refused}"
        );
    }
    std::fs::create_dir_all(temp.path().join(".browser-cmd")).unwrap();
    std::fs::write(temp.path().join(".browser-cmd/config.toml"), "isolated = true\n").unwrap();
    assert!(run(None, &["console"]).contains("No active tab"), "the config file asks for it too");
    std::fs::remove_file(temp.path().join(".browser-cmd/config.toml")).unwrap();
    assert!(run(None, &["close"]).contains("The session ended"));
    assert!(run(None, &["console"]).contains("No active tab"), "opened anew, sharing the profile");
    assert!(run(Some("yes"), &["console"]).contains("has shared the browser profile's cookies"));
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

#[test]
fn session_prefix_overrides_environment_but_never_steals_text_or_stops_the_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let server = SessionServer::new(dir.path());
    let run = |args: &[&str], isolated: &str| {
        let output = server
            .client(dir.path())
            .args(args)
            .env("BROWSER_CMD_SESSION", "first")
            .env("BROWSER_CMD_ISOLATED", isolated)
            .output()
            .unwrap();
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
    };
    let first = run(&["--session", "first", "console"], "1");
    assert!(first.contains("No active tab"), "{first}");
    assert!(run(&["--json", "console"], "0").contains("session-mismatch"));
    assert!(run(&["--json", "--session", "second", "console"], "0").contains("No active tab"));
    assert!(run(&["--session", "second", "--json", "console"], "1").contains("session-mismatch"));
    let batch = with_input(
        server.client(dir.path()).env("BROWSER_CMD_ISOLATED", "0").args([
            "--session",
            "first",
            "--json",
            "batch",
        ]),
        "console\n",
    );
    assert!(batch.0.contains("session-mismatch"), "{}", batch.0);
    for args in [
        vec!["--session"],
        vec!["--session", "\n", "console"],
        vec!["--session", "a\rb", "console"],
        vec!["--session", "first", "stop"],
        vec!["--session", "first", "restart"],
        vec!["--session", "first", "--session", "second", "console"],
    ] {
        let (ok, obj, _) = object(&[&["--json"][..], &args].concat(), &[], "");
        assert!(!ok && obj["error"]["code"] == "bad-arguments", "{obj}");
    }
    let (_, literal, _) = object(&["--json", "type", "--session"], &[], "");
    assert_eq!(literal["error"]["code"], "daemon-unreachable");
}

#[cfg(unix)]
#[test]
fn a_workspace_cdp_config_names_its_file_in_diagnostics_and_never_hijacks_the_default_daemon() {
    let home = tempfile::tempdir().unwrap();
    let ws_cdp = home.path().join("ws-cdp");
    let ws_own = home.path().join("ws-own");
    std::fs::create_dir_all(ws_cdp.join(".browser-cmd")).unwrap();
    std::fs::create_dir_all(&ws_own).unwrap();
    let config = ws_cdp.join(".browser-cmd/config.toml");
    std::fs::write(&config, "cdp = \"ws://127.0.0.1:1/devtools/browser\"\n").unwrap();

    let run = |cwd: &std::path::Path, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(args)
            .current_dir(cwd)
            .env("HOME", home.path())
            .env_remove("BROWSER_CMD_ADDR")
            .env_remove("BROWSER_CMD_CDP")
            .env_remove("BROWSER_CMD_CHROME")
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };

    let (ok, doctor, _) = run(&ws_cdp, &["doctor"]);
    assert!(ok, "{doctor}");
    assert!(
        doctor.contains("config.toml:1 (cdp)") && doctor.contains("ws://127.0.0.1:1/devtools/browser"),
        "{doctor}"
    );

    let (ok, out, err) = run(&ws_cdp, &["snapshot"]);
    assert!(!ok);
    let combined = format!("{out}{err}");
    assert!(combined.contains("config.toml:1 (cdp)"), "error must name the config file: {combined}");

    // The cdp daemon lives in its own daemon-cdp-* slot and never writes daemon.addr.
    assert!(!home.path().join(".browser-cmd/daemon.addr").exists());
    let (ok, own_status, _) = run(&ws_own, &["status"]);
    assert!(ok && own_status.contains("daemon: down"), "default slot stayed untouched: {own_status}");

    let (ok, stopped, _) = run(&ws_cdp, &["stop"]);
    assert!(ok && stopped.contains("daemon: stopped"), "{stopped}");
    let tokens: Vec<_> = std::fs::read_dir(home.path().join(".browser-cmd"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "token"))
        .collect();
    assert!(tokens.is_empty(), "clean stop must leave no token files: {tokens:?}");
}

#[cfg(unix)]
#[test]
fn restart_and_stop_take_the_daemon_a_changed_cdp_address_left_behind() {
    let home = tempfile::tempdir().unwrap();
    let workspace = home.path().join("ws");
    std::fs::create_dir_all(workspace.join(".browser-cmd")).unwrap();
    let config = workspace.join(".browser-cmd/config.toml");
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_browser-cmd"))
            .args(args)
            .current_dir(&workspace)
            .env("HOME", home.path())
            .env_remove("BROWSER_CMD_ADDR")
            .env_remove("BROWSER_CMD_CDP")
            .env_remove("BROWSER_CMD_CHROME")
            .output()
            .unwrap();
        (output.status.success(), String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let kept = |extension: &str| {
        let mut found: Vec<_> = std::fs::read_dir(home.path().join(".browser-cmd"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|found| found == extension))
            .collect();
        found.sort();
        found
    };
    let answers = |address: &str| std::net::TcpStream::connect(address).is_ok();

    std::fs::write(&config, "cdp = \"ws://127.0.0.1:1/devtools/browser/first\"\n").unwrap();
    run(&["snapshot"]);
    let first = std::fs::read_to_string(&kept("addr")[0]).unwrap();
    assert!(answers(&first), "the first address has its daemon");

    std::fs::write(&config, "cdp = \"ws://127.0.0.1:1/devtools/browser/second\"\n").unwrap();
    let (ok, restarted) = run(&["restart"]);
    assert!(
        ok && restarted.contains(&format!("daemon: stopped at {first}, left from another cdp address")),
        "{restarted}"
    );
    assert!(!answers(&first), "the daemon of the first address is gone");
    assert_eq!(kept("addr").len(), 1, "and so are its files: {:?}", kept("addr"));
    let second = std::fs::read_to_string(&kept("addr")[0]).unwrap();
    assert!(answers(&second), "the second address has its daemon");

    // With no cdp at all the workspace is on browser-cmd's own Chrome, and stop still finds the daemon.
    std::fs::write(&config, "").unwrap();
    let (ok, stopped) = run(&["stop"]);
    assert!(
        ok && stopped.contains(&format!("daemon: stopped at {second}, left from another cdp address")),
        "{stopped}"
    );
    assert!(!answers(&second));
    assert!(kept("addr").is_empty() && kept("token").is_empty() && kept("workspace").is_empty());
}

#[test]
#[ignore = "requires installed Chrome; run with --ignored"]
fn named_sessions_keep_their_own_refs_across_batches() {
    let dir = tempfile::tempdir().unwrap();
    let addr = daemon_address();
    let page = serve(
        "<!doctype html><title>Pickup</title><button onclick='this.textContent=\"Done\"'>Start</button><input aria-label='Note'>",
    );
    let run = |args: &[&str], input: &str| cli_with(dir.path(), &addr, dir.path(), args, input).0;
    let url = format!("http://{page}");
    let opened = run(&["--session", "first", "navigate", &url], "");
    let first = opened.split_whitespace().find(|w| w.starts_with("@e")).unwrap();
    assert!(run(&["--session", "second", "navigate", &url], "").contains("Start"));
    let batch = run(
        &["--json", "--session", "first", "batch"],
        &format!("click {first}\ntype Note --session\nsnapshot full\n"),
    );
    let snapshot = run(&["--session", "second", "snapshot", "full"], "");
    run(&["stop"], "");
    let results: serde_json::Value = serde_json::from_str(&batch).unwrap();
    assert_eq!(results["ok"], true, "{batch}");
    let text = results["results"][2]["output"].as_str().unwrap();
    assert!(text.contains("Done") && text.contains("--session"), "{text}");
    assert!(
        snapshot.contains("Start") && !snapshot.contains("Done") && !snapshot.contains("--session"),
        "{snapshot}"
    );
}
