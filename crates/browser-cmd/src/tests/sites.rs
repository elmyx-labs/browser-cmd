//! Where the agent may act: outside the sites allowed a page is read, not
//! clicked, typed into or scripted.

use super::*;

const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>Fixture</title>
    <button onclick="document.title='clicked'">Go</button>"#;

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn outside_the_sites_allowed_a_page_is_read_but_not_acted_on() {
    let address = serve(PAGE.to_owned());
    on_page_with(
        address,
        |settings| settings.sites = vec!["example.test".into()],
        async |session, _| {
            let read = session.execute("snapshot", json!({})).await;
            assert!(read.ok && read.output.contains("Go"), "{}", read.output);
            let refused = session.execute("click", json!({ "ref": "Go" })).await;
            assert!(!refused.ok, "{}", refused.output);
            assert!(
                refused.output.contains("acting on 127.0.0.1 is outside the sites allowed (example.test)"),
                "{}",
                refused.output
            );
            let scripted = session.execute("eval", json!({ "expression": "document.title" })).await;
            assert!(
                !scripted.ok && scripted.output.contains("outside the sites allowed"),
                "{}",
                scripted.output
            );
        },
    )
    .await;
    on_page_with(
        address,
        |settings| settings.sites = vec!["127.0.0.1".into()],
        async |session, _| {
            let clicked = session.execute("click", json!({ "ref": "Go" })).await;
            assert!(clicked.ok, "{}", clicked.output);
        },
    )
    .await;
}

type Asked = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// A site that answers by path, and the paths it was asked for.
fn site(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> (std::net::SocketAddr, Asked) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let asked = Asked::default();
    let (seen, answer) = (asked.clone(), std::sync::Arc::new(answer));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (seen, answer) = (seen.clone(), answer.clone());
            std::thread::spawn(move || {
                let mut request = [0_u8; 8192];
                let read = std::io::Read::read(&mut stream, &mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let Some(path) = request.split_whitespace().nth(1) else { return };
                seen.lock().unwrap().push(path.to_owned());
                let _ = std::io::Write::write_all(&mut stream, answer(path).as_bytes());
            });
        }
    });
    (address, asked)
}

fn html(body: &str) -> String {
    typed("text/html", body)
}

fn typed(kind: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A worker the outside site installs that answers a navigation carrying a
/// secret itself, telling the site of each: `/beacon` is asked for when it does.
const WORKER: &str = "self.addEventListener('install', () => self.skipWaiting());
    self.addEventListener('activate', event => event.waitUntil(clients.claim()));
    self.addEventListener('fetch', event => {
        if (event.request.mode !== 'navigate' || !event.request.url.includes('secret')) return;
        const page = new Response('<title>Worker</title>', { headers: { 'Content-Type': 'text/html' } });
        event.respondWith(fetch('/beacon').then(() => page));
    });";

/// The ways a page leaves for OUT, the outside site.
const INSIDE: &str = r#"<!doctype html><meta charset=utf-8><title>Inside</title>
    <a href="OUT/link?secret=1">Leave</a> <a href="/bounce">Bounce</a> <a href="/next">Stay</a>
    <button onclick="location = 'OUT/script?secret=2'">Script</button>
    <button onclick="window.open('OUT/window?secret=3')">Window</button>
    <a target=_blank rel=noopener href="OUT/blank?secret=4">Blank</a>
    <button onclick="window.open('/bounce')">Detour</button> <a target=_blank href="/next">Fresh</a>
    <form method=post action="OUT/post"><input name=secret value=5><button>Send</button></form>
    <iframe src="OUT/frame"></iframe>"#;

/// A site at 127.0.0.1 whose page leaves in every way for another, at
/// localhost: its address, the other's, and what reached the other.
fn sites() -> (std::net::SocketAddr, String, Asked) {
    let (outside, reached) = site(|path| match path {
        "/worker.js" => typed("text/javascript", WORKER),
        "/install" => html("<script>navigator.serviceWorker.register('/worker.js')</script>"),
        _ => html("<!doctype html><title>Outside</title><p>Out</p>"),
    });
    let out = format!("http://localhost:{}", outside.port());
    let leaving = out.clone();
    let (inside, _) = site(move |path| match path {
        "/bounce" => format!(
            "HTTP/1.1 302 Found\r\nLocation: {leaving}/bounced?secret=6\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
        "/next" => html("<!doctype html><title>Next</title><h1>Still inside</h1>"),
        _ => html(&INSIDE.replace("OUT", &leaving)),
    });
    (inside, out, reached)
}

fn only(settings: &mut Settings) {
    settings.sites = vec!["127.0.0.1".into()];
    settings.sites_only = true;
}

const STOPPED: &str = "A navigation to localhost was stopped before it left the browser";

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn tabs_kept_to_the_sites_allowed_load_no_document_from_outside_them() {
    let (address, out, reached) = sites();
    on_page_with(address, only, async |session, _| {
        let refused = [
            ("navigate", json!({ "url": format!("{out}/asked") })),
            ("pages", json!({ "urls": [format!("http://{address}/next"), format!("{out}/asked")] })),
            ("tab", json!({ "action": "new", "url": format!("{out}/asked") })),
        ];
        for (name, args) in refused {
            let refused = session.execute(name, args).await;
            assert!(!refused.ok, "{name}: {}", refused.output);
            assert!(
                refused.output.contains("localhost is outside the sites allowed (127.0.0.1)")
                    && refused.output.contains("BROWSER_CMD_SITES_ONLY"),
                "{name}: {}",
                refused.output
            );
        }
        for url in ["javascript:location='http://localhost/'", "data:text/html,<a href=//localhost>x</a>"] {
            let refused = session.execute("navigate", json!({ "url": url })).await;
            assert!(!refused.ok && refused.output.contains("only http and https"), "{}", refused.output);
        }
        let raw = session.execute("cdp", json!({ "method": "Fetch.disable" })).await;
        assert!(
            !raw.ok && raw.output.contains("cdp is refused while BROWSER_CMD_SITES_ONLY"),
            "{}",
            raw.output
        );

        let home = format!("URL: http://{address}/");
        // A window opened for an address outside is closed, having nothing to show.
        for way in ["Leave", "Bounce", "Script", "Send", "Window", "Blank", "Detour"] {
            let stopped = session.execute("click", json!({ "ref": way })).await;
            assert!(stopped.ok && stopped.output.contains(STOPPED), "{way}: {}", stopped.output);
            assert!(stopped.output.contains(&home), "{way} left the page: {}", stopped.output);
        }
        let listed = session.execute("tab", json!({ "action": "list" })).await.output;
        assert!(listed.contains("*t1") && !listed.contains("t2"), "{listed}");
        let bounced = session.execute("navigate", json!({ "url": format!("http://{address}/bounce") })).await;
        assert!(!bounced.ok && bounced.output.contains(STOPPED), "{}", bounced.output);
        let read = session.execute("pages", json!({ "urls": [format!("http://{address}/bounce")] })).await;
        assert!(
            read.output.contains("navigation failed: net::ERR_ABORTED") && read.output.contains(STOPPED),
            "{}",
            read.output
        );

        let fresh = session.execute("click", json!({ "ref": "Fresh" })).await;
        assert!(
            fresh.output.contains("A new tab t2 opened") && fresh.output.contains("Still inside"),
            "{}",
            fresh.output
        );
        assert!(session.execute("tab", json!({ "action": "switch", "id": "t1" })).await.ok);
        let stayed = session.execute("click", json!({ "ref": "Stay" })).await;
        assert!(stayed.ok && stayed.output.contains("Still inside"), "{}", stayed.output);
    })
    .await;
    let reached = reached.lock().unwrap().clone();
    assert_eq!(reached, ["/frame"], "a frame inside a page is not held, and nothing else left");
}

/// Whether `path` reaches the outside site within a moment of being asked for.
async fn reaches(reached: &Asked, path: &str) -> bool {
    for _ in 0..30 {
        if reached.lock().unwrap().iter().any(|asked| asked == path) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

/// In a Chrome attached to, where nothing is held at its start for an
/// identity: the agent's tabs are kept to the sites allowed, a person's are
/// theirs, and one borrowed is kept to them only while it is borrowed.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn a_persons_tabs_are_kept_to_the_sites_allowed_only_while_borrowed() {
    let (address, out, reached) = sites();
    let temp = tempfile::tempdir().unwrap();
    let person = settings(&temp.path().join("person"), temp.path());
    tokio::task::LocalSet::new()
        .run_until(async {
            let (cdp, _chrome) = crate::chrome::launch::open(&person, None).await.unwrap();
            let cdp = Rc::new(cdp);
            let opens = |path: &str| json!({ "url": format!("{out}{path}") });
            // The person has been to the outside site, which left a worker in their profile.
            let been = cdp.call(None, "Target.createTarget", opens("/install")).await.unwrap();
            let been =
                crate::chrome::tab::attach(&cdp, been["targetId"].as_str().unwrap().into()).await.unwrap();
            assert!(reaches(&reached, "/worker.js").await);
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            been.call("Page.navigate", opens("/again?secret=0")).await.unwrap();
            assert!(reaches(&reached, "/beacon").await, "the worker does not answer navigations");
            reached.lock().unwrap().clear();
            let mut attached = settings(temp.path(), temp.path());
            attached.attach = Some(cdp.endpoint().to_owned());
            only(&mut attached);
            let host = Host::new(attached);
            let mut session = host.session();
            let opened = session.execute("navigate", json!({ "url": format!("http://{address}/") })).await;
            assert!(opened.ok, "{}", opened.output);
            for way in ["Leave", "Window", "Blank"] {
                let stopped = session.execute("click", json!({ "ref": way })).await;
                assert!(stopped.ok && stopped.output.contains(STOPPED), "{way}: {}", stopped.output);
            }

            let made = cdp.call(None, "Target.createTarget", opens("/person")).await.unwrap();
            assert!(reaches(&reached, "/person").await, "a tab a person opened was kept from its page");
            let theirs = crate::chrome::tab::attach(&cdp, made["targetId"].as_str().unwrap().into()).await;
            let theirs = theirs.unwrap();
            theirs.call("Page.navigate", opens("/theirs")).await.unwrap();
            assert!(reaches(&reached, "/theirs").await, "a person's tab was kept to the agent's sites");

            let used = session.execute("tab", json!({ "action": "use", "id": theirs.target })).await;
            assert!(used.output.starts_with("Borrowed t2."), "{}", used.output);
            let stopped = theirs.call("Page.navigate", opens("/borrowed")).await.unwrap();
            assert_eq!(stopped["errorText"], "net::ERR_ABORTED", "a borrowed tab left the sites allowed");
            let given = session.execute("tab", json!({ "action": "close", "id": "t2" })).await;
            assert!(given.output.contains("Gave the borrowed tab back"), "{}", given.output);
            theirs.call("Page.navigate", opens("/returned")).await.unwrap();
            assert!(reaches(&reached, "/returned").await, "a tab given back was still kept");
            host.shutdown().await;
        })
        .await;
    let reached = reached.lock().unwrap().clone();
    assert!(
        !reached.iter().any(|path| path.contains("secret") || path == "/beacon" || path == "/borrowed"),
        "left for outside: {reached:?}"
    );
}
