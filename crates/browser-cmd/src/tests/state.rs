//! Signed-in state as a file: saved from one browser, loaded into another
//! with a profile of its own, which is then signed in.

use super::*;

/// A site that signs in at `/signin` — a cookie the server sets and a token
/// the page keeps in localStorage — and says on every page whether it is.
/// With it, how many requests it has answered.
fn site() -> (std::net::SocketAddr, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let answered = asked.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let answered = answered.clone();
            // One thread per connection: see `serve`.
            std::thread::spawn(move || {
                let mut request = [0_u8; 8192];
                let read = std::io::Read::read(&mut stream, &mut request).unwrap_or_default();
                let asked = String::from_utf8_lossy(&request[..read]).into_owned();
                if asked.starts_with("GET ") {
                    answered.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                let signing = asked.starts_with("GET /signin");
                let who = if asked.contains("who=ada-7f3") { "Signed in as ada" } else { "Signed out" };
                let body = format!(
                    "<!doctype html><title>t</title><h1>{who}</h1><h2 id=token></h2><script>
                     if ({signing}) localStorage.setItem('token', 'tok-91c');
                     token.textContent = localStorage.getItem('token') ? 'token kept' : 'no token';</script>"
                );
                let cookie = if signing { "Set-Cookie: who=ada-7f3; Path=/; HttpOnly\r\n" } else { "" };
                let response = format!(
                    "HTTP/1.1 200 OK\r\n{cookie}Content-Length: {}\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            });
        }
    });
    (address, asked)
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_saves_a_sign_in_to_a_file_and_another_profile_loads_it() {
    let (address, asked) = site();
    let saved = on_page(address, async |session, first| {
        assert!(first.output.contains("Signed out") && first.output.contains("no token"), "{}", first.output);
        let signed = session.execute("navigate", json!({ "url": format!("http://{address}/signin") })).await;
        assert!(signed.output.contains("token kept"), "{}", signed.output);

        let elsewhere = session.execute("state", json!({"action":"save", "file":"../state.json"})).await;
        assert!(!elsewhere.ok && elsewhere.output.contains("inside the workspace"), "{}", elsewhere.output);
        let other = json!({"action":"save", "file":"other.json", "site":["example.test"]});
        let other = session.execute("state", other).await;
        assert!(
            other.output.starts_with("Saved 0 cookies and the localStorage of 0 origins to"),
            "{}",
            other.output
        );

        let save = session.execute("state", json!({"action":"save", "file":"state.json"})).await;
        assert!(save.ok, "{}", save.output);
        assert!(
            save.output.starts_with("Saved 1 cookie and the localStorage of 1 origin, for 127.0.0.1 to"),
            "{}",
            save.output
        );
        assert!(!save.output.contains("ada-7f3") && !save.output.contains("tok-91c"), "{}", save.output);
        let path = session.settings().workspace.join("state.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::read_to_string(path).unwrap()
    })
    .await;
    let file: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        file,
        json!({
            "cookies": [{"name":"who", "value":"ada-7f3", "domain":"127.0.0.1", "path":"/", "expires":-1,
                         "httpOnly":true, "secure":false, "sameSite":"Lax"}],
            "origins": [{"origin": format!("http://{address}"),
                         "localStorage": [{"name":"token", "value":"tok-91c"}]}],
        }),
        "the file is Playwright's storageState"
    );

    on_page(address, async |session, first| {
        assert!(first.output.contains("Signed out") && first.output.contains("no token"), "{}", first.output);
        std::fs::write(session.settings().workspace.join("state.json"), &saved).unwrap();
        let before = asked.load(std::sync::atomic::Ordering::Relaxed);
        let load = session.execute("state", json!({"action":"load", "file":"state.json"})).await;
        assert!(load.ok, "{}", load.output);
        let during = asked.load(std::sync::atomic::Ordering::Relaxed) - before;
        assert_eq!(during, 0, "the site is asked nothing while its localStorage is put in place");
        assert!(
            load.output.starts_with("Loaded 1 cookie and the localStorage of 1 origin, for 127.0.0.1 from"),
            "{}",
            load.output
        );
        assert!(!load.output.contains("ada-7f3") && !load.output.contains("tok-91c"), "{}", load.output);
        let tabs = session.execute("tab", json!({ "action": "list" })).await;
        assert_eq!(
            tabs.output.matches(" — ").count(),
            1,
            "the tab it loaded through is closed: {}",
            tabs.output
        );
        let again = session.execute("navigate", json!({ "url": format!("http://{address}") })).await;
        assert!(again.output.contains("Signed in as ada"), "the cookie came across: {}", again.output);
        assert!(again.output.contains("token kept"), "the localStorage came across: {}", again.output);
    })
    .await;
}
