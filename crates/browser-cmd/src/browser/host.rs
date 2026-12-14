//! The browser a session runs in: the Chrome process this crate owns, the
//! proxy in front of it, and the settings every session reads. One host serves
//! many sessions; the process outlives any one of them.

use std::rc::Rc;

use crate::browser::identity::Identity;
use crate::chrome::cdp::Cdp;
use crate::{Error, Result, Settings};

/// One browser, shared by every session on it.
pub struct Host {
    pub(crate) settings: Settings,
    pub(crate) shared: tokio::sync::Mutex<Option<Rc<Shared>>>,
    /// What a layer above keeps of this browser across its connections, opaque here.
    pub(crate) above: std::cell::OnceCell<Rc<dyn std::any::Any>>,
    /// The profile is this host's while it holds this: see [`Host::own_profile`].
    pub(crate) owned: std::cell::RefCell<Option<std::fs::File>>,
}

pub(crate) struct Shared {
    pub(crate) cdp: Rc<Cdp>,
    pub(crate) identity: Option<Identity>,
    /// Process/proxy ownership survives replacement of a CDP connection.
    pub(crate) process: Option<Rc<BrowserProcess>>,
}

pub(crate) struct BrowserProcess {
    pub(crate) chrome: std::cell::RefCell<tokio::process::Child>,
    pub(crate) proxy: Option<ProxyTask>,
}

impl BrowserProcess {
    pub(crate) fn alive(&self) -> Result<bool> {
        Ok(self.chrome.borrow_mut().try_wait()?.is_none())
    }

    async fn wait_exit(&self, deadline: tokio::time::Instant) {
        while self.alive().unwrap_or(false) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

pub(crate) struct ProxyTask(pub(crate) tokio::task::JoinHandle<()>);
impl Drop for ProxyTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Drop for BrowserProcess {
    fn drop(&mut self) {
        let _ = self.chrome.get_mut().start_kill();
    }
}

impl Host {
    #[must_use]
    pub fn new(settings: Settings) -> Rc<Self> {
        Rc::new(Self {
            settings,
            shared: tokio::sync::Mutex::new(None),
            above: std::cell::OnceCell::new(),
            owned: std::cell::RefCell::new(None),
        })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Close the browser gracefully so it writes cookies and localStorage to
    /// the profile before it exits — a hard kill loses a fresh sign-in, which
    /// is what makes a session outlast the run. Best-effort: if the browser
    /// does not go on its own, the kill in Drop still ends it. A Chrome on the
    /// profile that an earlier daemon started is closed too; one this host only
    /// attached to is left as it is.
    pub async fn shutdown(&self) {
        // Whatever happens below, the profile is no longer this host's to hold.
        let _released = self.owned.borrow_mut().take();
        // Nor is one a person has yet to let this host into waited for: that may take them minutes.
        if self.settings.attach.is_some() {
            return;
        }
        let slot = self.shared.lock().await;
        let Some(shared) = slot.as_ref() else { return };
        let deadline = tokio::time::Instant::now() + self.settings.waits.close;
        let Some(process) = &shared.process else {
            // No child to wait on: the profile's lock says when it went.
            let _ = tokio::time::timeout_at(deadline, self.close(shared)).await;
            crate::chrome::launch::released(&self.settings.profile, deadline).await;
            return;
        };
        if process.alive().unwrap_or(false) {
            let _ = tokio::time::timeout_at(deadline, self.close(shared)).await;
            process.wait_exit(deadline).await;
            // A Chrome that would not close is killed, not left behind: an
            // orphan outlives its profile and crashes when that is removed.
            if process.alive().unwrap_or(false) {
                let _ = process.chrome.borrow_mut().start_kill();
                // The kill is only sent; the process is gone once it has been reaped.
                process.wait_exit(tokio::time::Instant::now() + self.settings.waits.close).await;
            }
        }
        if !process.alive().unwrap_or(true)
            && let Some(proxy) = &process.proxy
        {
            proxy.0.abort();
        }
    }

    /// One daemon to a profile: a second would share the first one's Chrome,
    /// close it for both on its way out and send its downloads elsewhere. The
    /// lock is the system's, so it goes with the process that held it — a
    /// moment after that process, which is what a daemon just stopped is waited for.
    async fn own_profile(&self) -> Result<()> {
        if self.owned.borrow().is_some() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.settings.profile)?;
        let lock = std::fs::File::create(self.settings.profile.join("browser-cmd-owner"))?;
        let patience = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        while lock.try_lock().is_err() {
            if tokio::time::Instant::now() >= patience {
                return Err(Error::Config(format!(
                    "the profile {} is in use by another browser-cmd daemon; give this one its own \
                     BROWSER_CMD_PROFILE, or use that daemon's BROWSER_CMD_ADDR",
                    self.settings.profile.display()
                )));
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        *self.owned.borrow_mut() = Some(lock);
        Ok(())
    }

    /// Ask the browser to close, over a new connection to its endpoint when
    /// the last one dropped; cleanup never launches Chrome.
    async fn close(&self, shared: &Shared) -> Result<()> {
        let reconnected;
        let cdp = match shared.cdp.alive() {
            true => &*shared.cdp,
            false => {
                reconnected =
                    Cdp::connect(shared.cdp.endpoint(), self.settings.waits.close, self.settings.dialogs)
                        .await?;
                &reconnected
            }
        };
        cdp.call(None, "Browser.close", serde_json::json!({})).await.map(drop)
    }

    /// The browser while it runs and answers, without starting one; one being
    /// started or reconnected for another session is waited for.
    pub(crate) async fn running(&self) -> Option<Rc<Shared>> {
        self.shared.lock().await.clone().filter(|shared| shared.cdp.alive())
    }

    /// Whether a person's own Chrome has yet to let this host in: no browser
    /// answers, or one is being connected to, which there waits for them to
    /// click Allow. Asked without waiting for that.
    pub(crate) fn awaits_person(&self) -> bool {
        let connected =
            self.shared.try_lock().is_ok_and(|slot| slot.as_ref().is_some_and(|it| it.cdp.alive()));
        self.settings.mine && !connected
    }

    /// The browser, started on first use and again if it went away. The lock
    /// is what keeps two sessions from starting two Chromes on one profile.
    /// A connection made ready for tabs: the browser's pages known, its pace
    /// set, and the identity a headless browser wears put on.
    async fn ready(&self, cdp: &Cdp, identity: Option<&Identity>) -> Result<()> {
        cdp.discover().await?;
        cdp.pace(self.settings.pace);
        if let Some(identity) = identity {
            cdp.disguise(identity.overrides()).await?;
        }
        if self.settings.sites_only {
            cdp.bound(self.settings.sites.clone()).await?;
        }
        Ok(())
    }

    pub(crate) async fn shared(&self) -> Result<Rc<Shared>> {
        let mut slot = self.shared.lock().await;
        if let Some(shared) = &*slot
            && shared.cdp.alive()
        {
            return Ok(shared.clone());
        }
        if let Some(previous) = &*slot
            && let Some(process) = &previous.process
            && process.alive()?
        {
            // A lost debugging socket is not browser death. Reconnect to this
            // process's exact endpoint and retain its existing proxy and owner.
            // A process that lives but no longer answers at all is hung: it is
            // stopped, never run beside, and the next command starts afresh.
            let cdp = match Cdp::connect(
                previous.cdp.endpoint(),
                self.settings.waits.request,
                self.settings.dialogs,
            )
            .await
            {
                Ok(cdp) => cdp,
                Err(error) => {
                    let _ = process.chrome.borrow_mut().start_kill();
                    process.wait_exit(tokio::time::Instant::now() + self.settings.waits.close).await;
                    return Err(Error::Tool(format!(
                        "the browser stopped answering ({error}) and was stopped; the next command starts a \
                         fresh one, so its tabs and page state are gone: navigate to the page again"
                    )));
                }
            };
            self.ready(&cdp, previous.identity.as_ref()).await?;
            let shared = Rc::new(Shared {
                cdp: Rc::new(cdp),
                identity: previous.identity.clone(),
                process: Some(process.clone()),
            });
            *slot = Some(shared.clone());
            return Ok(shared);
        }
        if self.settings.attach.is_none() {
            self.own_profile().await?;
        }
        let guard = match (&self.settings.proxy, &self.settings.attach) {
            (Some(upstream), None) => {
                let (address, task) =
                    crate::chrome::proxy::start(upstream.clone(), Default::default()).await?;
                Some((address, ProxyTask(task)))
            }
            _ => None,
        };
        let proxy = guard.as_ref().map(|(address, _)| *address);
        let (cdp, chrome) = crate::chrome::launch::open(&self.settings, proxy).await?;
        let cdp = Rc::new(cdp);
        let identity = match self.settings.attach.is_none() && self.settings.headless {
            true => Some(crate::browser::identity::identity(&cdp, &self.settings).await?),
            false => None,
        };
        self.ready(&cdp, identity.as_ref()).await?;
        let shared = Rc::new(Shared {
            cdp,
            identity,
            process: chrome.map(|chrome| {
                Rc::new(BrowserProcess {
                    chrome: std::cell::RefCell::new(chrome),
                    proxy: guard.map(|(_, task)| task),
                })
            }),
        });
        *slot = Some(shared.clone());
        Ok(shared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A Chrome that lets each connection in `after` it was made, as a person's
    /// does once they click Allow, then answers every command: where it
    /// listens, and how many connections it was asked for.
    async fn asking_chrome(after: std::time::Duration) -> (String, std::sync::Arc<AtomicUsize>) {
        use futures_util::{SinkExt, StreamExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/devtools/browser/its-own", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(async move {
                    tokio::time::sleep(after).await;
                    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else { return };
                    while let Some(Ok(message)) = socket.next().await {
                        let Ok(request) = serde_json::from_str::<serde_json::Value>(&message.to_string())
                        else {
                            continue;
                        };
                        let answer = serde_json::json!({ "id": request["id"], "result": {} }).to_string();
                        let _ = socket.send(answer.into()).await;
                    }
                });
            }
        });
        (endpoint, asked)
    }

    fn mine(endpoint: String, temp: &tempfile::TempDir) -> Settings {
        let mut settings = Settings::new(temp.path(), temp.path());
        (settings.mine, settings.attach) = (true, Some(endpoint));
        settings
    }

    #[test]
    fn a_person_gets_minutes_and_not_forever_to_allow_the_connection() {
        let allow = crate::settings::Waits::default().allow;
        assert!((120..=600).contains(&allow.as_secs()), "{allow:?}");
    }

    #[tokio::test]
    async fn a_persons_chrome_is_asked_once_and_waited_for_past_a_commands_own_patience() {
        let temp = tempfile::tempdir().unwrap();
        let (endpoint, asked) = asking_chrome(std::time::Duration::from_secs(2)).await;
        let mut settings = mine(endpoint, &temp);
        // Wide apart, so a machine busy with other tests still tells the two waits apart.
        settings.waits.request = std::time::Duration::from_millis(500);
        let host = Host::new(settings);
        assert!(host.awaits_person(), "before anything asked");
        let joining = async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            assert!(host.awaits_person(), "while the person has not clicked");
            host.shared().await
        };
        let (first, second) = tokio::join!(host.shared(), joining);
        assert!(
            Rc::ptr_eq(&first.unwrap(), &second.unwrap()),
            "the second command joined the first one's wait"
        );
        assert_eq!(asked.load(Ordering::Relaxed), 1, "Chrome was asked for more than one connection");
        assert!(!host.awaits_person());
    }

    #[tokio::test]
    async fn a_person_who_never_allows_is_waited_for_once_and_no_longer_than_they_are_given() {
        let temp = tempfile::tempdir().unwrap();
        let (endpoint, asked) = asking_chrome(std::time::Duration::from_secs(60)).await;
        let mut settings = mine(endpoint, &temp);
        settings.waits.allow = std::time::Duration::from_millis(300);
        let host = Host::new(settings);
        let refused = host.shared().await.err().expect("nobody clicked Allow").to_string();
        assert!(
            refused.contains("did not let browser-cmd in") && refused.contains("click Allow"),
            "{refused}"
        );
        assert_eq!(asked.load(Ordering::Relaxed), 1, "the wait was one connection, not one tried again");
        assert!(host.awaits_person());
        let (waited, stopped) = tokio::join!(host.shared(), async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            tokio::time::timeout(std::time::Duration::from_millis(100), host.shutdown()).await
        });
        assert!(waited.is_err() && stopped.is_ok(), "a daemon waiting for the person could not be stopped");
    }

    #[tokio::test(start_paused = true)]
    async fn a_profile_belongs_to_one_host_until_that_host_is_gone() {
        let temp = tempfile::tempdir().unwrap();
        let host = || Host::new(Settings::new(temp.path(), temp.path()));
        let (first, second) = (host(), host());
        first.own_profile().await.unwrap();
        first.own_profile().await.unwrap();
        let refused = second.own_profile().await.unwrap_err().to_string();
        assert!(refused.contains("in use by another browser-cmd daemon"), "{refused}");
        first.owned.borrow_mut().take();
        second.own_profile().await.unwrap();
    }
}
