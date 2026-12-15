//! A session with cookies of its own (`BROWSER_CMD_ISOLATED`) on a real
//! browser: two of them signed in to one site as different users, a sign-in
//! loaded into one and saved out of it, a clean retry inside one, a borrowed
//! tab that stays where it is, what comes back after the browser or the
//! daemon is replaced, a person's own Chrome, and the identity its tabs are told.

use super::*;

/// A site that signs whoever asks for `/signin/NAME` in as NAME — a cookie the
/// server sets and a name the page keeps in localStorage — and says on every
/// page who is signed in and what is stored.
fn site() -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            // One thread per connection: see `serve`.
            std::thread::spawn(move || {
                let mut request = [0_u8; 8192];
                let read = std::io::Read::read(&mut stream, &mut request).unwrap_or_default();
                let asked = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = asked.split_whitespace().nth(1).unwrap_or_default();
                let signing = path.strip_prefix("/signin/");
                let cookie =
                    asked.lines().find_map(|line| line.split_once("who=")).map(|(_, who)| who.trim());
                let who = signing.or(cookie).map_or("Signed out".into(), |who| format!("Signed in as {who}"));
                let store =
                    signing.map_or(String::new(), |who| format!("localStorage.setItem('who', '{who}');"));
                let body = format!(
                    "<!doctype html><title>t</title><h1>{who}</h1><h2 id=stored></h2><script>{store}
                     stored.textContent = 'stored: ' + (localStorage.getItem('who') || 'nothing');</script>"
                );
                let cookie =
                    signing.map_or(String::new(), |who| format!("Set-Cookie: who={who}; Path=/\r\n"));
                let response = format!(
                    "HTTP/1.1 200 OK\r\n{cookie}Content-Length: {}\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            });
        }
    });
    address
}

/// What a session reads at a path of the site.
async fn read(session: &mut Session, address: std::net::SocketAddr, path: &str) -> String {
    let read = session.execute("navigate", json!({ "url": format!("http://{address}{path}") })).await;
    assert!(read.ok, "{}", read.output);
    read.output
}

/// A session of a host with cookies of its own, kept nowhere.
fn isolated(host: &Rc<Host>) -> Session {
    let mut session = host.session();
    session.book.isolated = true;
    session
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn two_isolated_sessions_signed_in_as_different_users_never_see_each_others_cookies() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let host = Host::new(settings(temp.path(), temp.path()));
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut ada, mut bob, mut shared) = (isolated(&host), isolated(&host), host.session());
            assert!(read(&mut ada, address, "/signin/ada").await.contains("Signed in as ada"));
            assert!(read(&mut bob, address, "/signin/bob").await.contains("Signed in as bob"));
            for (session, who, stored) in [
                (&mut ada, "Signed in as ada", "stored: ada"),
                (&mut bob, "Signed in as bob", "stored: bob"),
                (&mut shared, "Signed out", "stored: nothing"),
            ] {
                let page = read(session, address, "/").await;
                assert!(page.contains(who) && page.contains(stored), "{who}: {page}");
            }
            let second = json!({ "action": "new", "url": format!("http://{address}/") });
            let second = ada.execute("tab", second).await.output;
            assert!(
                second.contains("Signed in as ada"),
                "every tab of the session is in its context: {second}"
            );

            let browser = host.shared().await.unwrap();
            let profile = crate::tabs::cookies::all(&browser.cdp, None).await.unwrap();
            assert!(profile.iter().all(|cookie| cookie["name"] != "who"), "the profile was given a sign-in");
            assert_eq!(browser.cdp.contexts().await.unwrap().0.len(), 2, "one context for each session");

            let ended = ada.execute("close", json!({})).await.output;
            assert!(ended.contains("Closed t1, t2. Closed this session's browser context."), "{ended}");
            assert_eq!(browser.cdp.contexts().await.unwrap().0.len(), 1, "its cookies ended with it");
            assert!(read(&mut ada, address, "/").await.contains("Signed out"), "a session opened anew");
            assert!(read(&mut bob, address, "/").await.contains("Signed in as bob"));
            host.shutdown().await;
        })
        .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn a_sign_in_is_saved_out_of_an_isolated_session_and_loaded_into_another_and_nowhere_else() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let host = Host::new(settings(temp.path(), temp.path()));
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut ada, mut other, mut shared) = (isolated(&host), isolated(&host), host.session());
            assert!(read(&mut shared, address, "/signin/eve").await.contains("Signed in as eve"));
            assert!(read(&mut ada, address, "/signin/ada").await.contains("Signed in as ada"));
            let saved = ada.execute("state", json!({"action":"save", "file":"ada.json"})).await;
            assert!(
                saved.output.starts_with("Saved 1 cookie and the localStorage of 1 origin, for 127.0.0.1 to"),
                "{}",
                saved.output
            );
            let file = std::fs::read_to_string(temp.path().join("ada.json")).unwrap();
            assert!(file.contains("ada") && !file.contains("eve"), "the profile's sign-in was saved: {file}");

            let loaded = other.execute("state", json!({"action":"load", "file":"ada.json"})).await;
            assert!(
                loaded.output.starts_with("Loaded 1 cookie and the localStorage of 1 origin"),
                "{}",
                loaded.output
            );
            let page = read(&mut other, address, "/").await;
            assert!(page.contains("Signed in as ada") && page.contains("stored: ada"), "{page}");
            let page = read(&mut shared, address, "/").await;
            assert!(page.contains("Signed in as eve") && page.contains("stored: eve"), "{page}");
            host.shutdown().await;
        })
        .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn a_clean_retry_inside_an_isolated_session_leaves_it_isolated_in_a_new_context() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let host = Host::new(settings(temp.path(), temp.path()));
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut ada, mut shared) = (isolated(&host), host.session());
            assert!(read(&mut ada, address, "/signin/ada").await.contains("Signed in as ada"));
            assert!(read(&mut ada, address, "/").await.contains("Signed in as ada"));
            let first = ada.book.context.as_deref().unwrap().to_owned();
            let carried = ada.execute("retry-clean", json!({ "keep_signin": true })).await.output;
            assert!(
                carried.contains("carrying 1 cookie") && carried.contains("Signed in as ada"),
                "{carried}"
            );
            let clean = ada.execute("retry-clean", json!({})).await.output;
            assert!(clean.contains("Signed out"), "{clean}");
            let next = json!({ "action": "new", "url": format!("http://{address}/") });
            assert!(ada.execute("tab", next).await.output.contains("Signed out"), "a later tab left it");
            let browser = host.shared().await.unwrap();
            let contexts = browser.cdp.contexts().await.unwrap().0;
            assert_eq!(contexts.len(), 1, "the contexts it left were let go");
            assert!(!contexts.contains(&first));
            assert!(read(&mut shared, address, "/").await.contains("Signed out"));
            host.shutdown().await;
        })
        .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn a_borrowed_tab_stays_in_the_context_it_was_opened_in_and_the_answer_says_so() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let host = Host::new(settings(temp.path(), temp.path()));
    tokio::task::LocalSet::new()
        .run_until(async {
            let browser = host.shared().await.unwrap();
            let theirs = json!({ "url": format!("http://{address}/signin/eve") });
            let theirs = browser.cdp.call(None, "Target.createTarget", theirs).await.unwrap();
            let theirs = theirs["targetId"].as_str().unwrap().to_owned();
            let mut session = isolated(&host);
            let used = session.execute("tab", json!({ "action": "use", "id": theirs })).await.output;
            assert!(
                used.starts_with(
                    "Borrowed t1, which stays in the browser context it was opened in: the cookies there \
                     are not this session's own."
                ),
                "{used}"
            );
            let here = json!({ "url": format!("http://{address}/"), "here": true });
            let here = session.execute("navigate", here).await.output;
            assert!(here.contains("Signed in as eve"), "{here}");
            let own =
                session.execute("navigate", json!({ "url": format!("http://{address}/") })).await.output;
            assert!(own.contains("t1 is borrowed, so this opened in a new tab, t2"), "{own}");
            assert!(own.contains("Signed out"), "its own tab took the borrowed one's cookies: {own}");
            assert!(!session.book.registry.named("t1").unwrap().isolated);
            assert!(session.book.registry.named("t2").unwrap().isolated);
            let back = session.execute("tab", json!({ "action": "switch", "id": "t1" })).await.output;
            assert!(back.starts_with("Switched to t1."), "said once, when it was borrowed: {back}");
            host.shutdown().await;
        })
        .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn an_isolated_context_ends_with_the_browser_and_is_taken_back_by_a_daemon_that_finds_it_alive() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let settings = settings(temp.path(), temp.path());
    tokio::task::LocalSet::new()
        .run_until(async {
            let first = Host::new(settings.clone());
            let mut session = first.named_session("cli-own", true);
            assert!(read(&mut session, address, "/signin/ada").await.contains("Signed in as ada"));
            assert!(read(&mut session, address, "/").await.contains("Signed in as ada"));
            assert!(session.execute("tab", json!({ "action": "keep" })).await.ok);
            // The daemon goes and its Chrome stays, as in `kept.rs`.
            drop(session);
            first.owned.borrow_mut().take();

            let again = Host::new(settings.clone());
            let mut apart = again.named_session("cli-own", false);
            let listed = apart.execute("tab", json!({ "action": "list" })).await.output;
            assert!(
                listed.contains("Not any session's"),
                "the shared session took an isolated tab: {listed}"
            );
            let mut session = again.named_session("cli-own", true);
            let listed = session.execute("tab", json!({ "action": "list" })).await.output;
            assert!(listed.contains(&format!("*t1 kept ok http://{address}/")), "{listed}");
            let next = json!({ "action": "new", "url": format!("http://{address}/") });
            let next = session.execute("tab", next).await.output;
            assert!(next.contains("Signed in as ada"), "the context was taken back with its cookies: {next}");
            drop((session, apart));
            again.shutdown().await;
            first.shutdown().await;

            let third = Host::new(settings);
            let mut session = third.named_session("cli-own", true);
            let listed = session.execute("tab", json!({ "action": "list" })).await.output;
            assert!(
                listed.contains("This session's own browser context is gone, with the browser")
                    && listed.contains("`state load` signs it in again")
                    && listed
                        .contains("Kept tab t1 did not outlast an earlier run; `tab restore` reopens it"),
                "{listed}"
            );
            assert!(!listed.contains(" t2 "), "a tab not kept came back: {listed}");
            let restored = session.execute("tab", json!({ "action": "restore" })).await.output;
            assert_eq!(restored, "Restored kept tab t1.");
            let page = session.execute("snapshot", json!({})).await.output;
            assert!(page.contains("Signed out"), "reopened in its new context, without the sign-in: {page}");
            assert!(session.book.registry.named("t1").unwrap().isolated);
            let browser = third.shared().await.unwrap();
            let profile = crate::tabs::cookies::all(&browser.cdp, None).await.unwrap();
            assert!(profile.iter().all(|cookie| cookie["name"] != "who"));
            third.shutdown().await;
        })
        .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn in_a_chrome_attached_to_an_isolated_session_has_a_window_and_cookies_apart_from_the_persons() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let person = settings(&temp.path().join("person"), temp.path());
    tokio::task::LocalSet::new()
        .run_until(async {
            let (cdp, _chrome) = crate::chrome::launch::open(&person, None).await.unwrap();
            let theirs = json!({ "url": format!("http://{address}/signin/eve") });
            let theirs = cdp.call(None, "Target.createTarget", theirs).await.unwrap();
            let theirs = theirs["targetId"].as_str().unwrap().to_owned();
            let mut attached = settings(temp.path(), temp.path());
            attached.attach = Some(cdp.endpoint().to_owned());
            let host = Host::new(attached);
            let mut session = isolated(&host);
            assert!(read(&mut session, address, "/").await.contains("Signed out"), "the person's sign-in");
            assert!(read(&mut session, address, "/signin/ada").await.contains("Signed in as ada"));
            let own = session.book.active.as_ref().unwrap().target.clone();
            let window = async |target: &str| {
                let window = cdp.call(None, "Browser.getWindowForTarget", json!({ "targetId": target }));
                window.await.unwrap()["windowId"].clone()
            };
            assert_ne!(window(&own).await, window(&theirs).await, "not in a window of its own");
            let persons = crate::tabs::cookies::all(&cdp, None).await.unwrap();
            let who: Vec<&Value> = persons.iter().filter(|cookie| cookie["name"] == "who").collect();
            assert!(who.len() == 1 && who[0]["value"] == "eve", "the person's cookies were touched");

            let ended = session.execute("close", json!({})).await.output;
            assert!(ended.contains("Closed t1. Closed this session's browser context."), "{ended}");
            assert!(cdp.contexts().await.unwrap().0.is_empty());
            assert!(cdp.target_exists(&theirs).await.unwrap(), "the person's tab was closed");
        })
        .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn a_tab_of_an_isolated_session_is_told_the_identity_every_tab_is() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let mut settings = settings(temp.path(), temp.path());
    settings.language = "fr-FR,fr".into();
    let host = Host::new(settings);
    tokio::task::LocalSet::new()
        .run_until(async {
            let seen = r#"JSON.stringify([navigator.userAgent, navigator.language, navigator.platform,
                navigator.userAgentData.brands, screen.width, screen.height, devicePixelRatio,
                Intl.DateTimeFormat().resolvedOptions().timeZone])"#;
            let mut told = Vec::new();
            for mut session in [host.session(), isolated(&host)] {
                read(&mut session, address, "/").await;
                let said = session.execute("eval", json!({ "expression": seen })).await;
                assert!(said.ok, "{}", said.output);
                told.push(said.output);
            }
            assert_eq!(told[0], told[1]);
            assert!(told[1].contains("fr-FR") && !told[1].contains("Headless"), "{}", told[1]);
            host.shutdown().await;
        })
        .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn a_kept_tab_of_an_isolated_session_comes_back_signed_out_once_the_browser_is_replaced() {
    let address = site();
    let temp = tempfile::tempdir().unwrap();
    let host = Host::new(settings(temp.path(), temp.path()));
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut session = isolated(&host);
            assert!(read(&mut session, address, "/signin/ada").await.contains("Signed in as ada"));
            assert!(read(&mut session, address, "/").await.contains("Signed in as ada"));
            assert!(session.execute("tab", json!({ "action": "keep" })).await.ok);
            host.shutdown().await;
            let read = session.execute("snapshot", json!({})).await.output;
            assert!(
                read.contains("previous isolated context is unavailable")
                    && read.contains("Restored kept tab t1 after the browser was replaced."),
                "{read}"
            );
            assert!(read.contains("Signed out"), "in its new context, without the sign-in: {read}");
            assert!(session.book.home(&session.book.active.as_ref().unwrap().target).is_some());
            host.shutdown().await;
        })
        .await;
}
