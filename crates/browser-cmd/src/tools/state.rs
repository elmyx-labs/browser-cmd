//! Signed-in state as a file in the workspace: saved from this session's
//! browser, loaded into it. What is said of it counts and names hosts, never values.

use serde_json::Value;

use crate::session::Session;
use crate::tabs::storage_state::{StorageState, put, take};
use crate::tools::args::args;
use crate::{Error, Result, Settings};

/// How many hosts an answer names before it counts the rest.
const HOSTS_NAMED: usize = 12;

pub(crate) async fn state(session: &mut Session, args: Value) -> Result<String> {
    let args = args!(args, Args, #[serde(deny_unknown_fields)] {
        action: String,
        file: String,
        #[serde(default)]
        site: Vec<String>,
    });
    let host = session.host.clone();
    let settings = host.settings();
    let saving = match args.action.as_str() {
        "save" => true,
        "load" => false,
        other => return Err(Error::Tool(format!("state takes save or load, not {other}"))),
    };
    let hosts = scope(settings, &args.site, saving)?;
    let path = crate::workspace::file(&settings.workspace, &args.file)?;
    if saving {
        let mut state = take(session).await?;
        state.only(&hosts);
        crate::workspace::save_private(&path, serde_json::to_string_pretty(&state)?.as_bytes())?;
        session.output.saved.borrow_mut().push(path.clone());
        return Ok(format!(
            "Saved {} to {}.\nThe file signs in whoever loads it: keep it out of version control.",
            counted(state.cookies.len(), &state),
            session.relative(&path)
        ));
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Error::Tool(format!("cannot read {}: {error}", args.file)))?;
    let mut state = StorageState::parse(&text)?;
    state.only(&hosts);
    let taken = put(session, &state).await?;
    let left = match state.cookies.len() - taken {
        0 => String::new(),
        left => format!(" {left} of the file's cookies had expired or were refused by the browser."),
    };
    Ok(format!(
        "Loaded {} from {}.{left}\nA page already open shows the sign-in once it is loaded again.",
        counted(taken, &state),
        session.relative(&path)
    ))
}

/// The hosts a state file is held to: those named, each within the sites
/// allowed when any are; else the sites allowed; none for every host, which a
/// person's own Chrome is never saved for.
fn scope(settings: &Settings, named: &[String], saving: bool) -> Result<Vec<String>> {
    let named: Vec<String> =
        named.iter().map(|host| host.trim().trim_start_matches('.').to_ascii_lowercase()).collect();
    if let Some(outside) = named.iter().find(|host| !settings.allows(host)) {
        return Err(Error::Tool(format!(
            "site={outside} is outside the sites allowed ({})",
            settings.sites.join(", ")
        )));
    }
    let hosts = if named.is_empty() { settings.sites.clone() } else { named };
    if saving && hosts.is_empty() && settings.attach.is_some() {
        return Err(Error::Tool(
            "state save from a person's own Chrome would write every sign-in they have: name the sites \
             to save with site=HOST, or set BROWSER_CMD_SITES"
                .into(),
        ));
    }
    Ok(hosts)
}

fn counted(cookies: usize, state: &StorageState) -> String {
    let hosts: Vec<String> = state.hosts().into_iter().collect();
    let named = hosts.iter().take(HOSTS_NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    let rest = match hosts.len().saturating_sub(HOSTS_NAMED) {
        0 => String::new(),
        rest => format!(" and {rest} more"),
    };
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    let origins = state.origins.len();
    let what = format!(
        "{cookies} cookie{} and the localStorage of {origins} origin{}",
        plural(cookies),
        plural(origins)
    );
    match hosts.is_empty() {
        true => what,
        false => format!("{what}, for {named}{rest}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_persons_own_chrome_is_saved_only_for_named_sites_within_those_allowed() {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(temp.path(), temp.path());
        let named = ["Shop.Example.test".to_owned()];
        assert!(scope(&settings, &[], true).unwrap().is_empty(), "a browser of its own: every host");
        assert_eq!(scope(&settings, &named, true).unwrap(), ["shop.example.test"]);

        settings.attach = Some("ws://127.0.0.1:9222/devtools/browser/x".into());
        let refused = scope(&settings, &[], true).unwrap_err().to_string();
        assert!(refused.contains("site=HOST") && refused.contains("BROWSER_CMD_SITES"), "{refused}");
        assert!(scope(&settings, &[], false).unwrap().is_empty(), "a file is loaded whole");
        assert_eq!(scope(&settings, &named, true).unwrap(), ["shop.example.test"]);

        settings.sites = vec!["example.test".into()];
        assert_eq!(scope(&settings, &[], true).unwrap(), ["example.test"]);
        assert_eq!(scope(&settings, &named, true).unwrap(), ["shop.example.test"]);
        let outside = scope(&settings, &["bank.test".to_owned()], false).unwrap_err().to_string();
        assert!(outside.contains("site=bank.test is outside the sites allowed (example.test)"), "{outside}");
    }

    #[test]
    fn what_was_saved_is_counted_and_its_hosts_named_without_values() {
        let state = StorageState::parse(
            r#"{"cookies":[{"name":"sid","value":"private-value","domain":".example.test","path":"/"}],
                "origins":[{"origin":"https://app.example.test","localStorage":[{"name":"t","value":"private-value"}]}]}"#,
        )
        .unwrap();
        assert_eq!(
            counted(1, &state),
            "1 cookie and the localStorage of 1 origin, for app.example.test, example.test"
        );
        assert_eq!(counted(0, &StorageState::default()), "0 cookies and the localStorage of 0 origins");
    }
}
