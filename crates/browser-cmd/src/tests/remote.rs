//! A browser reached through a relay that asks for a header, as one run
//! elsewhere is: both forms of its address, and what is said when it refuses.

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::settings::remote::Headers;

/// A relay in front of the Chrome on `port` that lets a request through only
/// with its header, and takes the query string off before Chrome sees it.
async fn relay(port: u16) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = client.read_u8().await else { return };
                    head.push(byte);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                if !head.to_ascii_lowercase().contains("\r\nauthorization: bearer s3cret-header\r\n") {
                    let refusal =
                        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = client.write_all(refusal.as_bytes()).await;
                    return;
                }
                let (line, rest) = head.split_once("\r\n").unwrap();
                let line = match line.split_once('?') {
                    Some((target, _)) => format!("{target} HTTP/1.1"),
                    None => line.to_owned(),
                };
                let Ok(mut chrome) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else {
                    return;
                };
                let _ = chrome.write_all(format!("{line}\r\n{rest}").as_bytes()).await;
                let _ = tokio::io::copy_bidirectional(&mut client, &mut chrome).await;
            });
        }
    });
    address
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn a_browser_behind_a_relay_is_reached_with_its_headers_and_no_secret_is_said_when_it_refuses() {
    let page = serve("<!doctype html><title>Reached</title><h1>Through the relay</h1>".to_owned());
    let temp = tempfile::tempdir().unwrap();
    let theirs = settings(&temp.path().join("theirs"), temp.path());
    tokio::task::LocalSet::new()
        .run_until(async {
            let (cdp, _chrome) = crate::chrome::launch::open(&theirs, None).await.unwrap();
            let chrome = url::Url::parse(cdp.endpoint()).unwrap();
            let relay = relay(chrome.port().unwrap()).await;
            let addresses = [
                format!("http://{relay}?token=s3cret-query"),
                format!("ws://{relay}{}?token=s3cret-query", chrome.path()),
            ];
            for address in addresses {
                let mut attached = settings(temp.path(), temp.path());
                attached.attach = Some(address.clone());
                let open = json!({ "url": format!("http://{page}") });

                let refused = Host::new(attached.clone()).session().execute("navigate", open.clone()).await;
                assert!(!refused.ok && !refused.output.contains("s3cret"), "{address}: {}", refused.output);

                attached.cdp_headers = Headers::parse("Authorization: Bearer s3cret-header").unwrap();
                let host = Host::new(attached);
                let mut session = host.session();
                let opened = session.execute("navigate", open).await;
                assert!(
                    opened.ok && opened.output.contains("Through the relay"),
                    "{address}: {}",
                    opened.output
                );
                let shot = session.execute("screenshot", json!({ "full_page": false })).await;
                assert!(shot.ok && !shot.images.is_empty(), "{address}: {}", shot.output);
                host.shutdown().await;
            }
            assert!(cdp.alive(), "a browser attached to is left running");
        })
        .await;
}
