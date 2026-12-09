//! One agent's session: its tabs, the current one's document, the hand it acts with,
//! its output, and the memory that tells it when it is going in circles.

mod after;
mod awareness;
pub(crate) mod document;
pub(crate) mod land;
pub(crate) mod notes;
mod output;
mod page;
mod pdf;
mod state;
mod visual;
pub(crate) mod wall;

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use serde_json::Value;

use crate::browser::host::Host;
use crate::chrome::tab::Tab;
use crate::input::hand::Hand;
use crate::tabs::book::Book;
use crate::{Error, Result, Settings};

pub(crate) use after::after;
use awareness::Awareness;
use document::Document;
use output::Output;
pub(crate) use output::{Element, Image, Outcome, Page};

/// What a command does with a session and its arguments.
pub(crate) type Run =
    for<'a> fn(&'a mut Session, Value) -> Pin<Box<dyn Future<Output = Result<String>> + 'a>>;

/// The commands that only read the page, so one that raced a re-render is run again.
const READS: &[&str] = &["snapshot", "text", "images", "markup", "extract", "evidence", "verify"];

/// How many left tabs' documents a session keeps.
const PARKED: usize = 16;

pub(crate) struct Session {
    pub(crate) host: Rc<Host>,
    pub(crate) book: Book,
    pub(crate) document: Document,
    /// What this session knew of the documents of tabs it left, by target, so
    /// coming back to one says what changed there rather than all of it.
    parked: std::collections::HashMap<String, Document>,
    pub(crate) hand: Hand,
    pub(crate) output: Output,
    awareness: Awareness,
    /// What this session typed from a variable or a file, and the name it came
    /// by: no answer of the session shows it.
    secrets: Vec<(String, String)>,
    /// The running command named an element the document does not have.
    missed: std::cell::Cell<bool>,
    /// When its last command finished, so an idle session can be let go.
    pub(crate) used: std::time::Instant,
    /// `close` ended it: its slot is free.
    pub(crate) ended: bool,
}

impl Host {
    /// A session of its own on this browser, under a name of its own, kept
    /// nowhere: its own tabs and handles.
    #[cfg(test)]
    pub(crate) fn session(self: &Rc<Self>) -> Session {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let name = format!("test{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        Session::new(self.clone(), &name, None)
    }

    /// A caller's session, whose tabs are kept in the workspace under its
    /// name; `isolated`, they live in a browser context of its own.
    #[must_use]
    pub(crate) fn named_session(self: &Rc<Self>, name: &str, isolated: bool) -> Session {
        let file = crate::tabs::store::path(self.settings(), name, isolated);
        let mut session = Session::new(self.clone(), name, Some(file));
        session.book.isolated = isolated;
        session
    }
}

impl Session {
    pub(crate) fn new(host: Rc<Host>, name: &str, file: Option<std::path::PathBuf>) -> Self {
        let settings = host.settings();
        Self {
            awareness: Awareness::new(settings.awareness),
            hand: Hand::new(settings.pace),
            book: Book::new(&host, name, file),
            document: Document::new(),
            parked: std::collections::HashMap::new(),
            output: Output::new(),
            secrets: Vec::new(),
            missed: std::cell::Cell::new(false),
            used: std::time::Instant::now(),
            ended: false,
            host,
        }
    }

    /// The host of the active tab, when `name` would act on a page there and
    /// the sites allowed (`BROWSER_CMD_SITES`) do not include it.
    async fn outside_sites(&self, name: &str) -> Option<String> {
        let settings = self.host.settings();
        let acts_on_page = matches!(
            name,
            "click" | "type" | "press" | "select" | "choose" | "drag" | "upload" | "eval" | "cdp"
        );
        if settings.sites.is_empty() || !acts_on_page {
            return None;
        }
        let url = self.book.active.as_ref()?.url().await.ok()?;
        let host = url::Url::parse(&url).ok()?.host_str()?.to_ascii_lowercase();
        (!settings.allows(&host)).then_some(host)
    }

    /// Run one command the caller has looked up: its name, whether it is meant
    /// to move the page, whether it acts on a tab, and what it does.
    pub(crate) async fn perform(
        &mut self,
        name: &str,
        changing: bool,
        acting: bool,
        run: Run,
        args: Value,
        detailed: bool,
    ) -> Outcome {
        self.output.picture = None;
        self.output.saved.borrow_mut().clear();
        self.missed.set(false);
        let revision = self.document.refs.revision();
        let asked = args.to_string();
        // What is open before an action that may open or close a tab; after()
        // follows it, and a command that ends without after() is followed here.
        if let (Some(text), Some(from)) = (args["text"].as_str(), args["secret"].as_str())
            && !text.is_empty()
            && !self.secrets.iter().any(|(known, _)| known == text)
        {
            self.secrets.push((text.to_owned(), from.to_owned()));
        }
        let restored = crate::tabs::begin(self, changing, acting).await;
        let outside = self.outside_sites(name).await;
        let refused = outside.is_some();
        let mut result = match outside {
            _ if name == "cdp" && self.settings().sites_only => Err(Error::Tool(
                "cdp is refused while BROWSER_CMD_SITES_ONLY keeps the agent's tabs on the sites allowed: a raw \
                 DevTools method could lift that"
                    .into(),
            )),
            Some(host) => Err(Error::Tool(format!(
                "acting on {host} is outside the sites allowed ({}); the page can be read, not acted on",
                self.host.settings().sites.join(", ")
            ))),
            None => match run(self, args.clone()).await {
                Err(Error::DocumentChanged) if READS.contains(&name) => {
                    if let Some(tab) = self.book.active.clone() {
                        self.settle(&tab).await;
                    }
                    run(self, args).await
                }
                result => result,
            },
        };
        if let (Ok(output), Some(tab)) = (&mut result, self.book.active.clone())
            && let Ok((_, notes)) = crate::tabs::follow(self, &tab).await
        {
            output.extend(notes.iter().map(|note| format!("\n{note}")));
        }
        // Only an action meant to move the page enters the trajectory memory; a
        // re-look (snapshot, text) is not progress and must not read as a loop.
        let awareness = match changing {
            true => {
                self.awareness_note((name, asked), result.is_ok(), self.document.refs.revision() != revision)
            }
            false => None,
        };
        let mut output = match &result {
            Ok(output) => output.clone(),
            Err(error) => crate::text::fence::inert(&format!("Error: {error}")),
        };
        if matches!(result, Err(Error::Unacknowledged(_)))
            && let Some((notes, next)) = crate::tabs::close::replace_hung(self).await
        {
            output.extend(notes.iter().map(|note| format!("\n{}", notes::event(note))));
            let then = match next {
                Some(url) => format!("switched to {}", crate::web::shown(&url)),
                None => "the next command opens a fresh tab".into(),
            };
            output.push_str(&format!(
                "\nThe tab stopped answering and was closed; {then}, so navigate to the page again or take \
                 another route."
            ));
        }
        output.extend(restored.iter().map(|note| format!("\n{note}")));
        // A failure that leaves the caller needing to look again ends with the
        // look: the page as it stands, with the refs to go on with. Not after
        // `wait`, whose answer is owed within the time it was given.
        if let Err(Error::Tool(_) | Error::Cdp(_) | Error::Timeout(_) | Error::DocumentChanged) = &result
            && (changing && !matches!(name, "eval" | "wait") || name == "hover" || self.missed.get())
            && let Some(tab) = self.book.active.clone()
            && let Ok(state) = after(self, &tab, "Page now").await
        {
            output.push_str(&format!("\n\n{state}"));
        }
        self.book.save();
        self.used = std::time::Instant::now();
        if let Some(awareness) = awareness {
            output.push_str("\n\n");
            output.push_str(&awareness);
        }
        // A field that echoes its value, an error that quotes it, a later reading.
        for (text, from) in &self.secrets {
            output = output.replace(text, &format!("[typed from {from}]"));
        }
        let page = match detailed {
            true => Some(self.page(self.document.refs.revision() != revision).await),
            false => None,
        };
        match result {
            Ok(_) => Outcome {
                ok: true,
                output,
                images: self.output.picture.take().into_iter().collect(),
                page,
                ..Outcome::default()
            },
            Err(error) => {
                let code = match &error {
                    _ if refused => "site-not-allowed",
                    Error::Tool(_) if self.missed.get() => "element-not-found",
                    error => error.code(),
                };
                Outcome { code: Some(code.into()), page, ..Outcome::failed(output, error.kind()) }
            }
        }
    }

    fn awareness_note(&mut self, action: (&str, String), ok: bool, captured: bool) -> Option<String> {
        let settled =
            self.book.active.as_ref().is_some_and(|tab| {
                tab.cdp.events().navigation_quiet(&tab.session, self.settings().waits.quiet)
            });
        self.awareness.observe(action, ok, self.document.signature.filter(|_| captured && settled))
    }

    pub(crate) fn settings(&self) -> &Settings {
        self.host.settings()
    }

    /// Wait for the page to come to rest after an input that may move it.
    pub(crate) async fn settle(&mut self, tab: &Tab) -> crate::page::settle::Settled {
        crate::page::settle::settle(&mut self.document.world, tab, &self.host.settings().waits).await
    }

    /// A saved file's path as the agent names it: from the workspace.
    pub(crate) fn relative(&self, path: &std::path::Path) -> String {
        path.strip_prefix(&self.settings().workspace).unwrap_or(path).display().to_string()
    }

    /// This session's tab, opened on first use; a tab it did not already have
    /// comes with a document nothing is known about yet.
    pub(crate) async fn current(&mut self) -> Result<Tab> {
        let (tab, fresh) = crate::tabs::current(self).await?;
        if fresh {
            self.document.forget();
        }
        Ok(tab)
    }

    /// The node a ref or a visible name addresses in the current document.
    pub(crate) fn node(&self, target: &str) -> Result<i64> {
        self.resolve(target, &[])
    }

    /// An element to put text into.
    pub(crate) fn field(&self, target: &str) -> Result<i64> {
        self.resolve(target, &["textbox", "searchbox", "combobox", "spinbutton"])
    }

    pub(crate) fn resolve(&self, target: &str, roles: &[&str]) -> Result<i64> {
        self.document.resolve(self.book.active.as_ref(), target, roles).inspect_err(|_| self.missed.set(true))
    }
}

impl crate::tabs::Holder for Session {
    fn book(&mut self) -> &mut Book {
        &mut self.book
    }

    fn host(&self) -> Rc<Host> {
        self.host.clone()
    }

    fn switched(&mut self, left: Option<String>, next: Option<String>) {
        if left == next {
            self.document.forget();
            return;
        }
        let mut known = next.and_then(|target| self.parked.remove(&target)).unwrap_or_else(Document::new);
        known.told = std::mem::take(&mut self.document.told);
        let leaving = std::mem::replace(&mut self.document, known);
        if let Some(target) = left {
            if self.parked.len() >= PARKED {
                self.parked.clear();
            }
            self.parked.insert(target, leaving);
        }
    }
}
