//! The shell CLI: each subcommand is one browser action printing compact text.
//! Ref state lives in the daemon, so a ref from one process resolves in the next.

use crate::api::client::Daemon;
use crate::api::command;
use crate::api::report::Report;
use crate::api::trace::trace;
use crate::api::wire::{ALLOW, AWAITS_PERSON};
use crate::text::fence::{STATE, unfenced};
use crate::{Error, Result};
use serde_json::Value;

/// How much of a failure's reason is repeated on stderr, which survives an
/// agent sending the output to `/dev/null`.
const REASON_BYTES: usize = 600;

/// The date and IANA zone the browser runs in — `BROWSER_CMD_TIMEZONE`, else
/// `TZ`, else the zone `/etc/localtime` links to — read without a browser.
fn local_time() -> Option<String> {
    let zone = crate::env::var("TIMEZONE")
        .or_else(|| std::env::var("TZ").ok().filter(|zone| !zone.is_empty()))
        .or_else(|| {
            let link = std::fs::read_link("/etc/localtime").ok()?;
            Some(link.to_str()?.split_once("zoneinfo/")?.1.to_owned())
        })?;
    let date = std::process::Command::new("date").arg("+%Y-%m-%d %H:%M").env("TZ", &zone).output().ok()?;
    Some(format!("{} ({zone})", String::from_utf8(date.stdout).ok()?.trim()))
}

pub async fn run(argv: &[String], report: &mut Report, session: Option<&str>) -> Result<()> {
    crate::env::check()?;
    let (name, rest) = argv.split_first().ok_or_else(|| Error::Config("no command".into()))?;
    match name.as_str() {
        "batch" => return batch(report, session).await,
        "stop" | "restart" if session.is_some() => {
            return Err(Error::Config("daemon commands apply to all sessions".into()));
        }
        "restart" => return restart(report).await,
        "stop" => return stop(report).await,
        "doctor" => return crate::api::doctor::run(report).await,
        "back" | "forward" => {
            let argv: Vec<String> =
                ["navigate".into(), name.clone()].into_iter().chain(rest.to_vec()).collect();
            return Box::pin(run(&argv, report, session)).await;
        }
        _ => {}
    }
    // A passive check of the daemon transport.
    if name == "status" {
        let found = crate::api::doctor::daemon(crate::api::http::address().as_deref()).await?;
        report.say(&format!("daemon: {found}"));
        if let Some(clock) = local_time() {
            report.say(&format!("Local time: {clock}"));
        }
        return Ok(());
    }
    let command = command::find(name).ok_or_else(|| Error::Config(format!("no such command: {name}")))?;
    // Output flags lead or trail the arguments, so text in between stays as typed.
    let mut rest = rest.to_vec();
    let mut flags = Vec::new();
    while rest.last().is_some_and(|word| is_flag(word)) {
        flags.extend(rest.pop());
    }
    while rest.first().is_some_and(|word| is_flag(word)) {
        flags.push(rest.remove(0));
    }
    let brief = flags.iter().any(|word| word == "--brief") || crate::env::flag("BRIEF")?.unwrap_or(false);
    let raw = flags.iter().any(|word| word == "--raw");
    if rest.len() == 1 && matches!(rest[0].as_str(), "--help" | "-h") {
        report.set("usage", command.usage);
        report.set("about", command.about);
        report.say(&format!("{} {}\n\n{}", command.name, command.usage, command.about));
        return Ok(());
    }
    let arguments = command.arguments(&rest).inspect_err(|error| report.fail("bad-arguments", error))?;
    mark_used();
    // But for a setting that does not parse, no daemon answering is why it failed.
    let mut daemon = Daemon::connect(&std::env::current_exe()?).await.inspect_err(|error| {
        if error.kind() != "config" {
            report.fail("daemon-unreachable", error);
        }
    })?;
    if let Some(name) = session {
        daemon.name_session(name);
    }
    // Said at once, before the wait, of every command that opens the browser:
    // the person may not be looking at Chrome.
    if crate::api::http::mine()
        && !matches!(command.name, "console" | "close")
        && daemon.call(AWAITS_PERSON, Value::Null).await.is_ok_and(|asked| asked.ok)
    {
        eprintln!("browser-cmd: {ALLOW}");
    }
    let mut reply = match daemon.ask(command.name, arguments, report.detailed()).await {
        Ok(reply) => reply,
        Err(error) => {
            report.files(trace(&daemon, argv, &error.to_string(), false).await);
            return Err(error);
        }
    };
    if reply.ok && brief {
        report.say(&briefly(command.name, &reply.output));
    } else if raw && matches!(command.name, "eval" | "text") {
        report.say(&unwrapped(command.name, &reply.output));
    } else {
        report.say(&reply.output);
    }
    report.page(reply.page.take());
    if !reply.ok {
        let reason = reason(&reply.output);
        eprintln!("browser-cmd: {reason}");
        let kind = reply.error.as_deref().unwrap_or("tool");
        eprintln!(
            "browser-cmd: command={} status={} kind={kind}",
            command.name,
            if reply.unacknowledged() { "unknown" } else { "error" },
        );
        report.fail(reply.code.as_deref().unwrap_or(kind), reason);
        report.files(trace(&daemon, argv, &reply.output, !reply.unacknowledged()).await);
        return Err(if reply.unacknowledged() {
            Error::Unacknowledged(command.name.into())
        } else {
            Error::Tool(format!("{} failed; use the error and current page state above", command.name))
        });
    }
    Ok(())
}

/// A word that says how the answer is printed, not what the command is to do.
fn is_flag(word: &str) -> bool {
    matches!(word, "--brief" | "--raw")
}

/// Stop the daemon — its Chrome closes gracefully — and start one again, so
/// that changed settings take effect without finding its process.
async fn restart(report: &mut Report) -> Result<()> {
    let limits = crate::api::http::Limits::from_env()?;
    stop_left_behind(report, &limits).await?;
    // Only a browser-cmd daemon is stopped: another program on the port is not asked, nor sent a token.
    if let Some(address) = crate::api::http::address()
        && crate::api::client::daemon_at(&address, &limits)
            .await?
            .is_some_and(|build| crate::api::http::ours(&build))
    {
        crate::api::client::stop(&address, &limits).await?;
    }
    let daemon = Daemon::connect(&std::env::current_exe()?).await?;
    report.say(&format!("daemon: restarted at {}", daemon.address()));
    Ok(())
}

async fn stop(report: &mut Report) -> Result<()> {
    let limits = crate::api::http::Limits::from_env()?;
    stop_left_behind(report, &limits).await?;
    let Some(address) = crate::api::http::address() else {
        report.say("daemon: none running");
        return Ok(());
    };
    match crate::api::client::daemon_at(&address, &limits).await? {
        Some(build) if crate::api::http::ours(&build) => {
            crate::api::client::stop(&address, &limits).await?;
            report.say(&format!("daemon: stopped at {address}, its Chrome closed"));
        }
        _ => report.say(&format!("daemon: none at {address}")),
    }
    Ok(())
}

/// A workspace whose `cdp` address changed still has the daemon of the old
/// one, which no command reaches any more: it goes with this one.
async fn stop_left_behind(report: &mut Report, limits: &crate::api::http::Limits) -> Result<()> {
    for left in crate::api::app::left_behind()? {
        if let Some((address, token)) = &left.serving {
            crate::api::client::stop_as(address, token.clone(), limits).await?;
            report.say(&format!("daemon: stopped at {address}, left from another cdp address"));
        }
        left.forget();
    }
    Ok(())
}

/// Several commands, one per line of stdin, in one call: each but the last
/// says one line, the last says all it would alone, and the first to fail
/// stops the rest with its whole answer — the page as it stood at the failure —
/// and a ledger of the lines done and the lines not run.
async fn batch(report: &mut Report, session: Option<&str>) -> Result<()> {
    let script = std::io::read_to_string(std::io::stdin())?;
    let lines: Vec<&str> =
        script.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).collect();
    if lines.is_empty() {
        return Err(Error::Config("batch reads commands, one per line, from stdin".into()));
    }
    let steps: Vec<Vec<String>> = lines
        .iter()
        .map(|line| step(line.strip_prefix("browser-cmd ").unwrap_or(line)))
        .collect::<Result<_>>()?;
    for (index, mut argv) in steps.into_iter().enumerate() {
        if index + 1 < lines.len() {
            argv.push("--brief".into());
        }
        let mut step = report.step();
        let ran = match argv.first().is_some_and(|name| name == "batch") {
            true => Err(Error::Config("a batch cannot hold another batch".into())),
            false => Box::pin(run(&argv, &mut step, session)).await,
        };
        report.result(step.finish(&argv[0], &ran));
        if let Err(error) = ran {
            report.say(&format!("\n{}", ledger(&lines, index)));
            return Err(error);
        }
    }
    Ok(())
}

/// Where a batch stopped: the line that failed, those before it, which must
/// not be sent again, and those after it as written, to send once it is dealt with.
fn ledger(lines: &[&str], failed: usize) -> String {
    let mut ledger = format!("batch stopped at step {} of {}: {}", failed + 1, lines.len(), lines[failed]);
    if failed > 0 {
        ledger.push_str("\nDone, do not repeat:");
        ledger.extend(lines[..failed].iter().enumerate().map(|(at, line)| format!("\n{}. {line}", at + 1)));
    }
    if failed + 1 < lines.len() {
        ledger.push_str("\nNot run:");
        ledger.extend(lines[failed + 1..].iter().map(|line| format!("\n{line}")));
    }
    ledger
}

/// Preserve the shell syntax for an expression starting with a quote, including
/// expressions split across quoted words. Otherwise JavaScript owns the quotes.
fn step(line: &str) -> Result<Vec<String>> {
    let Some(rest) = line.strip_prefix("eval").filter(|rest| rest.starts_with(char::is_whitespace)) else {
        return words(line);
    };
    let mut expression = rest.trim();
    let mut argv = vec!["eval".to_owned()];
    while let Some((flag, rest)) =
        expression.split_once(char::is_whitespace).filter(|(flag, _)| is_flag(flag))
    {
        argv.push(flag.to_owned());
        expression = rest.trim_start();
    }
    if expression.starts_with(['\'', '"']) {
        return words(line);
    }
    let mut trailing = Vec::new();
    while let Some((rest, flag)) =
        expression.rsplit_once(char::is_whitespace).filter(|(_, flag)| is_flag(flag))
    {
        trailing.push(flag.to_owned());
        expression = rest.trim_end();
    }
    if !expression.is_empty() {
        argv.push(expression.to_owned());
    }
    argv.extend(trailing.into_iter().rev());
    Ok(argv)
}

/// A line split as a shell would split it: on spaces, except inside quotes.
fn words(line: &str) -> Result<Vec<String>> {
    let (mut out, mut word, mut quote, mut chars) = (Vec::new(), None::<String>, None, line.chars());
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => word.get_or_insert_default().extend(chars.next()),
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, '\\') => word.get_or_insert_default().extend(chars.next()),
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err(Error::Config(format!("unclosed quote in batch line: {line}")));
    }
    out.extend(word);
    Ok(out)
}

fn reason(output: &str) -> String {
    let error = output.find("Error:").map_or(output, |at| &output[at..]);
    crate::text::clip(error.split("\n\n").next().unwrap_or_default().trim(), REASON_BYTES)
}

/// An action's answer as one line: the command, what it did, where the tab is
/// now and any notes. Output that carries no page state is left whole.
fn briefly(name: &str, output: &str) -> String {
    let open = format!("<{STATE}");
    let Some((before, state)) = output.split_once(&open).filter(|_| name != "snapshot") else {
        return output.to_owned();
    };
    let (action, notes) = before.split_once('\n').unwrap_or((before, ""));
    let (state, after) = state.split_once(&format!("</{STATE}>")).unwrap_or((state, ""));
    let field = |key: &str| state.lines().find_map(|line| line.strip_prefix(key)).unwrap_or_default();
    let notes = notes.split_whitespace().chain(after.split_whitespace()).collect::<Vec<_>>().join(" ");
    let mut line = format!("{name}: {} | URL: {}", action.trim(), field("URL: "));
    if let Some(title) = state.lines().find_map(|line| line.strip_prefix("Title: ")) {
        line.push_str(&format!(" | Title: {title}"));
    }
    if !notes.is_empty() {
        line.push_str(&format!(" | {notes}"));
    }
    line
}

/// `eval` or `text` output without its quoting block; `eval`'s value as
/// one line of JSON.
fn unwrapped(name: &str, output: &str) -> String {
    let body = unfenced("browser", output).unwrap_or_else(|| output.to_owned());
    match serde_json::from_str::<Value>(&body) {
        Ok(value) if name == "eval" => value.to_string(),
        _ => body,
    }
}

/// Lets whatever runs after the agent tell this directory was browsed in, even
/// without a transcript.
fn mark_used() {
    let dir = std::path::Path::new(".browser-cmd");
    if std::fs::create_dir_all(dir).is_ok() {
        let _ = std::fs::write(dir.join("used"), b"");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::fence::{bounded_state, untrusted};

    #[test]
    fn the_reason_for_a_failure_is_its_first_error_paragraph_bounded() {
        assert_eq!(reason("Error: no such ref\n\nYou are repeating yourself."), "Error: no such ref");
        assert_eq!(reason(&format!("Error: {}", "x".repeat(2000))).len(), REASON_BYTES);
        assert_eq!(reason("Timed out\n\nmore"), "Timed out");
    }

    #[test]
    fn a_brief_action_is_one_line_with_its_notes_and_other_output_is_whole() {
        let state = bounded_state("URL: http://a.test/\nTitle: Shop\n\n- button \"Buy\" @e1a.1".into(), 1000);
        let output = format!("Clicked @e1a.1.\nA dialog opened.\n{state}\n\nYou are repeating yourself.");
        assert_eq!(
            briefly("click", &output),
            "click: Clicked @e1a.1. | URL: http://a.test/ | Title: Shop | A dialog opened. You are repeating yourself."
        );
        let untitled = bounded_state("URL: http://a.test/\n\n1 unchanged".into(), 1000);
        assert_eq!(
            briefly("click", &format!("Clicked.\n{untitled}")),
            "click: Clicked. | URL: http://a.test/"
        );
        assert_eq!(briefly("snapshot", &state), state);
        assert_eq!(briefly("eval", "42"), "42");
    }

    #[test]
    fn raw_output_drops_the_quoting_and_eval_prints_one_line_of_json() {
        assert_eq!(unwrapped("eval", &untrusted("{\n  \"a\": [\n    1\n  ]\n}")), r#"{"a":[1]}"#);
        assert_eq!(unwrapped("text", &untrusted("URL: x\n\nwords")), "URL: x\n\nwords");
        assert_eq!(unwrapped("eval", "Error: page script failed"), "Error: page script failed");
    }

    #[test]
    fn a_stopped_batch_says_what_ran_what_failed_and_what_is_left() {
        let lines =
            ["navigate https://a.test/", "type @e1.2 \"New York, NY\"", "click Go", "snapshot", "text"];
        assert_eq!(
            ledger(&lines, 2),
            "batch stopped at step 3 of 5: click Go\nDone, do not repeat:\n1. navigate https://a.test/\n\
             2. type @e1.2 \"New York, NY\"\nNot run:\nsnapshot\ntext"
        );
        assert_eq!(ledger(&lines, 0).lines().nth(1), Some("Not run:"));
        assert_eq!(ledger(&lines[..1], 0), "batch stopped at step 1 of 1: navigate https://a.test/");
        assert!(ledger(&lines, 4).ends_with("4. snapshot"));
    }

    #[test]
    fn a_batch_line_splits_like_a_shell_line() {
        assert_eq!(
            super::words(r#"type @e1.2 "New York, NY" submit"#).unwrap(),
            ["type", "@e1.2", "New York, NY", "submit"]
        );
        assert_eq!(super::words("eval 'document.title' --raw").unwrap(), ["eval", "document.title", "--raw"]);
        assert_eq!(super::words(r#"text "say \"hi\"" "#).unwrap(), ["text", "say \"hi\""]);
        assert_eq!(super::words("click ''").unwrap(), ["click", ""]);
        assert!(super::words("text \"open").is_err());
    }

    /// What `eval` is asked to evaluate and the flags beside it, as `run` reads its words.
    fn asked(argv: Vec<String>) -> (String, Vec<String>) {
        assert_eq!(argv[0], "eval");
        let (flags, expression): (Vec<String>, Vec<String>) =
            argv[1..].iter().cloned().partition(|word| is_flag(word));
        (expression.join(" "), flags)
    }

    #[test]
    fn an_eval_line_that_worked_in_a_batch_reads_as_it_did() {
        for line in [
            "eval 'document.title'",
            "eval 'document.title' --raw",
            "eval --raw 'document.title'",
            "eval --raw --brief \"document.title\"",
            "eval document.title",
            "eval document.title --raw",
            "eval window.scrollTo(0,140)",
            "eval 1 + 1",
            "eval 'document.title' + '1'",
            "eval --brief 'document.title' + '1' --raw",
            "eval -",
            "eval - --raw",
            "eval",
            "eval --raw",
            r#"eval '{"expression":"document.title"}'"#,
            r#"eval "document.querySelector('input[aria-label=\"Max.\"]').focus()""#,
            r#"eval 'document.querySelector("input[aria-label=\"Max.\"]").focus()'"#,
            r#"eval '({width:innerWidth,height:innerHeight,title:document.querySelector("h1").getBoundingClientRect().toJSON(),holidays:[...document.querySelectorAll("h4")].map(e=>({text:e.innerText,rect:e.getBoundingClientRect().toJSON()}))})'"#,
            r#"eval "Array.from(document.querySelectorAll('h3')).filter(e=>e.textContent.includes('2014/15')).map(e=>({text:e.textContent,rect:e.getBoundingClientRect().toJSON()}))""#,
        ] {
            assert_eq!(asked(step(line).unwrap()), asked(words(line).unwrap()), "{line}");
        }
        assert_eq!(step("eval -").unwrap(), ["eval", "-"], "stdin is still asked for by its own word");
        assert_eq!(step(r#"eval '{"a":1}' --raw"#).unwrap(), ["eval", r#"{"a":1}"#, "--raw"]);
        assert_eq!(step("evaluate 'x'").unwrap(), ["evaluate", "x"], "only the command eval");
        assert_eq!(
            step(r#"type @e1.2 "New York, NY" submit"#).unwrap(),
            ["type", "@e1.2", "New York, NY", "submit"]
        );
        assert!(step("eval 'document.title").is_err());
        assert!(step("text \"open").is_err());
    }

    /// Each as a model wrote it in a batch, and the page was handed it with the quotes gone.
    #[test]
    fn an_unquoted_eval_line_in_a_batch_reaches_the_page_as_written() {
        for expression in [
            "({width:innerWidth,height:innerHeight,dpr:devicePixelRatio,title:document.querySelector('h1').getBoundingClientRect().toJSON(),holidays:Array.from(document.querySelectorAll('h4')).map(e=>({text:e.textContent,rect:e.getBoundingClientRect().toJSON()}))})",
            r#"({width:innerWidth,height:innerHeight,dateY:Array.from(document.querySelectorAll("h3")).find(e=>e.innerText==="Tuesday, December 8, 2026")?.getBoundingClientRect().top,carolinaY:document.querySelectorAll("section.Scoreboard")[3].getBoundingClientRect().bottom})"#,
            r#"({viewport:{width:innerWidth,height:innerHeight},elements:Array.from(document.querySelectorAll("h1,h2,table")).filter(e=>e.getBoundingClientRect().height>0).slice(0,3).map(e=>({text:e.innerText.slice(0,70),top:e.getBoundingClientRect().top,height:e.getBoundingClientRect().height}))})"#,
            r"({count:document.querySelectorAll('[data-testid=property-card]').length,candidates:Array.from(document.querySelectorAll('[data-testid=property-card]')).filter(e=>Number(e.querySelector('[data-testid=review-score]')?.textContent?.match(/Scored ([\d.]+)/)?.[1])>=9).map(e=>({name:e.querySelector('[data-testid=title]')?.textContent,score:e.querySelector('[data-testid=review-score]')?.textContent}))})",
            r#"({viewport:[innerWidth,innerHeight],heading:document.querySelector("h1").getBoundingClientRect().toJSON(),row:Array.from(document.querySelectorAll("tr")).find(e=>e.textContent.includes("2020–2021")).getBoundingClientRect().toJSON(),retirement:Array.from(document.querySelectorAll("p")).filter(e=>e.textContent.includes("Smith ended his professional")).map(e=>({text:e.textContent,rect:e.getBoundingClientRect().toJSON()}))})"#,
            "({width:innerWidth,height:innerHeight,title:document.querySelector('h1').getBoundingClientRect().toJSON(),holidays:Array.from(document.querySelectorAll('h4')).map(x=>({text:x.textContent,rect:x.getBoundingClientRect().toJSON()}))})",
            "window.scrollTo(0,140)",
            r#"document.querySelectorAll("a").length"#,
            "[...document.links].map(a => a.href)",
            r#"('a' + "b")"#,
        ] {
            let line = format!("eval {expression}");
            assert_eq!(step(&line).unwrap(), ["eval", expression], "{line}");
            assert_eq!(step(&format!("{line} --raw")).unwrap(), ["eval", expression, "--raw"], "{line}");
        }
    }
}
