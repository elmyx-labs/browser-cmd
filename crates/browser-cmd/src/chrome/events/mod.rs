//! What the browser volunteers, routed to who keeps it: which frames hold which
//! documents, whether a page is still moving, what a dialog or a download or a
//! failed request said, the tab's own log, its traffic, and the browser's
//! pages. The reader of the connection applies every event here; everything
//! above reads it back.

mod activity;
mod downloads;
mod frames;
mod logs;
mod notes;
pub(crate) mod targets;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde_json::{Value, json};

use crate::settings::Dialogs;
use activity::Activity;
use downloads::{Downloads, Owner, download};
use frames::Frames;
use logs::Logs;
pub(crate) use notes::Note;
use notes::Notes;

#[derive(Default)]
pub(crate) struct Events {
    frames: Frames,
    activity: Activity,
    notes: Notes,
    logs: Logs,
    downloads: Downloads,
    pub(crate) traffic: crate::chrome::traffic::Traffic,
    pub(crate) boundary: crate::chrome::boundary::Boundary,
    pub(crate) targets: targets::Targets,
    /// Sessions attached and not yet detached, recorded before the attaching caller wakes.
    pub(crate) attachments: HashSet<String>,
    /// The user agent override every target is started with, when the browser's
    /// own names it headless.
    pub(crate) disguise: Option<Value>,
    /// Sessions whose page asked for a file since they were last asked about
    /// it, with the input that asked when the browser named one.
    choosers: HashMap<String, Option<i64>>,
    /// Sessions whose every request the browser answers with an empty page, sent nowhere.
    blank: HashSet<String>,
    /// The tab told it has the focus, and the session that told it.
    pub(crate) focused: Option<(String, String)>,
    /// The browser is attaching this connection to the targets it already has,
    /// none of them held: they are told from the sessions it asks for itself.
    pub(crate) joining: bool,
    /// The tempo a dialog is read at before it is answered: a person's at 1, none at 0.
    pub(crate) pace: f64,
    /// When a target last stopped and has not been started again since: a
    /// service worker the browser retired while a request was on its way to it.
    pub(crate) stopped: Option<std::time::Instant>,
}

impl Events {
    /// Apply one message from the browser. A dialog must be answered at once or
    /// its tab stops answering anything, and a target held at its start must be
    /// let go, so the commands to send come back.
    pub(crate) fn apply(&mut self, message: &Value, dialogs: Dialogs) -> Vec<Reply> {
        let session = message["sessionId"].as_str();
        let params = &message["params"];
        let method = message["method"].as_str().unwrap_or_default();
        match session {
            Some(session) => {
                self.frames.event(session, method, params);
                self.activity.event(session, method, params);
                self.traffic.event(session, method, params);
            }
            None => self.targets.event(method, params),
        }
        if method == "Target.targetInfoChanged" {
            self.boundary.loaded(&params["targetInfo"]);
        }
        if method == "Target.targetDestroyed"
            && let Some(target) = params["targetId"].as_str()
        {
            self.notes.closed(target);
            self.downloads.close(target);
            self.traffic.asked.remove(target);
        }
        if method == "Target.detachedFromTarget"
            && let Some(session) = params["sessionId"].as_str()
        {
            if let Some(target) = params["targetId"].as_str() {
                self.release(session, target);
            }
            self.detach(session);
        }
        if message.get("id").is_some() {
            return Vec::new();
        }
        self.volunteered(session.unwrap_or_default(), method, params, dialogs)
    }

    fn detach(&mut self, session: &str) {
        self.attachments.remove(session);
        self.choosers.remove(session);
        self.blank.remove(session);
        self.frames.detach(session);
        self.activity.detach(session);
        self.notes.detach(session);
        self.logs.detach(session);
        self.downloads.detach(session);
        self.traffic.detach(session);
        self.boundary.detach(session);
    }

    /// Whether this tab's page asked for a file since it was last asked about
    /// it, and the input that asked.
    pub(crate) fn chooser_opened(&mut self, session: &str) -> Option<Option<i64>> {
        self.choosers.remove(session)
    }

    /// Answer every request this tab pauses from now on with an empty page.
    pub(crate) fn answer_blank(&mut self, session: &str) {
        self.blank.insert(session.to_owned());
    }

    /// Keep this tab's traffic for `network`, and say its failed requests when `noted`.
    pub(crate) fn watch_network(&mut self, session: &str, noted: bool) {
        self.traffic.record(session);
        if noted {
            self.notes.notice_failures(session);
        }
    }

    /// A target the browser attached this connection to by itself, held at its
    /// start when it is new. An override set on a tab reaches that tab's
    /// document and nothing else: a popup's first request, a frame or a worker
    /// in a process of its own would each name the browser headless. So each
    /// is given the same identity before its first script runs, a document is
    /// told to hold what it starts the same way, and then it is let go. What
    /// carries no identity is let go and, when the browser itself announced
    /// it, left; what a page announced (`parent` is that page's session) ends
    /// with the page, and the browser's own session knows no session of a page's.
    /// An opened window inherits the site boundary before its first request.
    fn held(&mut self, parent: &str, params: &Value) -> Vec<Reply> {
        let Some(session) = params["sessionId"].as_str() else { return Vec::new() };
        let waiting = params["waitingForDebugger"] == true;
        // With no identity to give, a session not held at its start is one this
        // connection asked for, unless the browser is still joining it to what it had.
        if self.disguise.is_none() && !waiting && !self.joining {
            return Vec::new();
        }
        let command = |method: &str, params: Value| Reply::now(Some(session), method, params);
        let kind = params["targetInfo"]["type"].as_str().unwrap_or_default();
        let document = matches!(kind, "page" | "iframe");
        let mut commands = Vec::new();
        // A worker has no Network domain; the same override is the Emulation domain's there.
        let overriding = match kind {
            "page" | "iframe" => Some("Network.setUserAgentOverride"),
            "service_worker" | "shared_worker" => Some("Emulation.setUserAgentOverride"),
            _ => None,
        };
        if let (Some(method), Some(identity)) = (overriding, &self.disguise) {
            commands.push(command(method, identity.clone()));
        }
        if document && self.disguise.is_some() {
            commands
                .push(command("Target.setAutoAttach", hold_targets(&["service_worker", "shared_worker"])));
        }
        if waiting && self.boundary.opened(session, &params["targetInfo"]) {
            let holding = crate::chrome::boundary::holding();
            commands.extend(holding.into_iter().map(|(method, params)| command(method, params)));
        }
        // The override lives as long as the session that set it; a session
        // that set none is not kept.
        let kept = !commands.is_empty();
        if waiting {
            commands.push(command("Runtime.runIfWaitingForDebugger", json!({})));
        }
        if !kept && parent.is_empty() {
            commands.push(Reply::now(None, "Target.detachFromTarget", json!({ "sessionId": session })));
        }
        commands
    }

    /// A message with no id is an event the browser volunteered: a dialog to
    /// answer, a download to report once it lands, a request the page asked
    /// for and did not get, a log line.
    fn volunteered(&mut self, session: &str, method: &str, params: &Value, dialogs: Dialogs) -> Vec<Reply> {
        match method {
            "Page.javascriptDialogOpening" => {
                let kind = params["type"].as_str().unwrap_or("modal");
                let accepted = dialogs.accepts(kind);
                let message = params["message"].as_str().unwrap_or_default().into();
                self.notes.add(session, Note::Dialog { kind: kind.into(), message, accepted });
                // Nobody answers a dialog in the millisecond it opens, and the
                // page that opened it can time the answer.
                let read = READ_DIALOG.0 + (READ_DIALOG.1 - READ_DIALOG.0) * chance();
                return vec![Reply {
                    after: Duration::from_secs_f64(read * self.pace),
                    ..Reply::now(
                        Some(session),
                        "Page.handleJavaScriptDialog",
                        json!({ "accept": accepted, "promptText": params["defaultPrompt"] }),
                    )
                }];
            }
            "Page.fileChooserOpened" => {
                self.choosers.insert(session.to_owned(), params["backendNodeId"].as_i64());
            }
            // A worker whose session is kept is held again each time the
            // browser starts it, with no new attachment to say so: a service
            // worker stopped when idle and started for the next request of
            // its site would never answer it.
            "Inspector.targetReloadedAfterCrash" if self.disguise.is_some() => {
                self.stopped = None;
                return vec![Reply::now(Some(session), "Runtime.runIfWaitingForDebugger", json!({}))];
            }
            "Fetch.requestPaused" if self.blank.contains(session) => {
                let empty = json!({
                    "requestId": params["requestId"], "responseCode": 200,
                    "responseHeaders": [{ "name": "Content-Type", "value": "text/html" }],
                });
                return vec![Reply::now(Some(session), "Fetch.fulfillRequest", empty)];
            }
            "Target.attachedToTarget" if self.disguise.is_some() || !self.boundary.sites.is_empty() => {
                return self.held(session, params);
            }
            // A paused request holds its tab until it is answered.
            "Fetch.requestPaused" => {
                let Some((method, answer, stopped)) = self.boundary.paused(session, params) else {
                    return Vec::new();
                };
                let mut replies = vec![Reply::now(Some(session), method, answer)];
                if let Some(stopped) = stopped {
                    // By target, for whichever session of the agent's holds the tab that asked.
                    self.notes.hold(&stopped.asked, vec![Note::Outside { host: stopped.host }]);
                    let closed = stopped.window.map(|window| json!({ "targetId": window }));
                    replies.extend(closed.map(|window| Reply::now(None, "Target.closeTarget", window)));
                }
                return replies;
            }
            // A window a page opens takes the focus from it, as the browser
            // does it: at once, not when the session comes to follow it there.
            "Target.targetCreated" if params["targetInfo"]["type"] == "page" => {
                let opener = params["targetInfo"]["openerId"].as_str();
                if let Some((_, session)) = self.focused.take_if(|(target, _)| opener == Some(target)) {
                    let unfocused = json!({ "enabled": false });
                    return vec![Reply::now(Some(&session), "Emulation.setFocusEmulationEnabled", unfocused)];
                }
            }
            // Browser events carry a frame id at begin, then only a guid. Capture
            // the frame's observers at begin; never assign a file to the next caller.
            "Browser.downloadWillBegin" => {
                if let (Some(guid), Some(frame), Some(name)) = (
                    params["guid"].as_str(),
                    params["frameId"].as_str(),
                    params["suggestedFilename"].as_str(),
                ) {
                    let owners: Vec<_> = self.frames.observers(frame).cloned().map(Owner::Session).collect();
                    if !owners.is_empty() {
                        self.downloads.started.insert(guid.into(), (name.into(), owners));
                    }
                }
            }
            "Browser.downloadProgress"
                if matches!(params["state"].as_str(), Some("completed" | "canceled")) =>
            {
                if let Some(guid) = params["guid"].as_str()
                    && let Some((name, owners)) = self.downloads.started.remove(guid)
                {
                    let note = download(name, guid, params);
                    for owner in owners {
                        match owner {
                            Owner::Session(session) => self.notes.add(&session, note.clone()),
                            Owner::Target(target) => self.notes.hold(&target, vec![note.clone()]),
                        }
                    }
                }
            }
            // Reported only when the operator asked for it, because it takes
            // `Network.enable`, and every domain enabled is one more tell.
            "Network.loadingFailed" if self.notes.failures_noticed(session) => self.notes.add(
                session,
                Note::Failed {
                    kind: params["type"].as_str().unwrap_or("resource").to_lowercase(),
                    reason: params["errorText"].as_str().unwrap_or("no reason given").into(),
                },
            ),
            "Network.responseReceived"
                if params["response"]["status"].as_u64().unwrap_or_default() >= 400
                    && self.notes.failures_noticed(session) =>
            {
                let response = &params["response"];
                let url = response["url"].as_str().unwrap_or_default().into();
                self.notes.add(
                    session,
                    Note::Refused { url, status: response["status"].as_u64().unwrap_or_default() },
                )
            }
            "Inspector.targetCrashed" => {
                self.stopped = Some(std::time::Instant::now());
                self.notes.add(session, Note::Crashed);
            }
            "Log.entryAdded" if !session.is_empty() => self.logs.add(session, &params["entry"]),
            _ => {}
        }
        Vec::new()
    }

    pub(crate) fn network_quiet(&self, session: &str) -> bool {
        self.activity.network_quiet(session)
    }

    /// A counter that moves on every committed navigation and every frame
    /// attached or detached. A page that leaves and returns to the same URL
    /// during a capture still moves it, which an identity comparison cannot see.
    pub(crate) fn navigation_epoch(&self, session: &str) -> u64 {
        self.activity.navigation_epoch(session)
    }

    pub(crate) fn navigation_quiet(&self, session: &str, interval: Duration) -> bool {
        self.activity.navigation_quiet(session, interval)
    }

    /// The notes a tab volunteered, those its target held from an earlier attachment first.
    pub(crate) fn take_notes(&mut self, session: &str, target: &str) -> Vec<Note> {
        self.notes.take(session, target)
    }

    /// A page reloaded since its renderer died: its crash is no longer news.
    pub(crate) fn reloaded(&mut self, session: &str, target: &str) {
        self.notes.reloaded(session, target);
    }

    /// A session let go, by this connection or by the browser: what it has
    /// not said yet, and the downloads it was to be told of, wait for its target.
    pub(crate) fn release(&mut self, session: &str, target: &str) {
        self.attachments.remove(session);
        self.downloads.release(session, target);
        self.notes.release(session, target);
    }

    /// The rolling window of log entries, newest last, left in place so a later
    /// `console` reads the same history.
    pub(crate) fn logs(&self, session: &str) -> Vec<Value> {
        self.logs.read(session)
    }

    /// The generation of the document a frame holds, as last seen.
    pub(crate) fn frame_document(&self, session: &str, frame: &str) -> Option<u64> {
        self.frames.documents.get(frame).and_then(|sessions| sessions.get(session)).copied()
    }

    /// Seed frame ownership from a tree that already exists: an open document
    /// need not emit `frameNavigated` after the Page domain is enabled.
    pub(crate) fn register_frames(&mut self, session: &str, tree: &Value) {
        self.frames.register(session, tree);
    }
}

/// A command the connection sends on the browser's own account, and how long
/// from now: at once, but for an answer a person would take time over.
pub(crate) struct Reply {
    pub(crate) session: Option<String>,
    pub(crate) method: String,
    pub(crate) params: Value,
    pub(crate) after: Duration,
}

impl Reply {
    fn now(session: Option<&str>, method: &str, params: Value) -> Self {
        Self { session: session.map(str::to_owned), method: method.to_owned(), params, after: Duration::ZERO }
    }
}

/// How long a person reads a dialog before answering it, in seconds.
const READ_DIALOG: (f64, f64) = (0.8, 2.2);

/// Uniform in `0..1`, from the randomness the standard library seeds its maps with.
fn chance() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let drawn = std::collections::hash_map::RandomState::new().build_hasher().finish();
    (drawn >> 11) as f64 / (1_u64 << 53) as f64
}

/// Attach to every target started from here on, each held until it is let go,
/// but for the kinds in `left`. A service or shared worker is the browser's
/// to announce: a page that announced it too would give it a second session,
/// each to be answered for whenever the worker starts again.
pub(crate) fn hold_targets(left: &[&str]) -> Value {
    // Naming a filter replaces the browser's own, which leaves these two out.
    let mut filter: Vec<Value> =
        left.iter().chain(&["browser", "tab"]).map(|kind| json!({ "type": kind, "exclude": true })).collect();
    filter.push(json!({}));
    json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": filter })
}

#[cfg(test)]
mod tests {
    use super::logs::LOG_RING;
    use super::notes::MAX_NOTES;
    use super::*;

    fn apply(events: &mut Events, message: Value) {
        events.apply(&message, Dialogs::Accept);
    }

    #[test]
    fn a_tab_told_to_answers_what_it_asks_for_with_an_empty_page_and_no_other_does() {
        let mut events = Events::default();
        let paused = json!({"sessionId":"a","method":"Fetch.requestPaused","params":{"requestId":"r1"}});
        assert!(events.apply(&paused, Dialogs::Accept).is_empty());
        events.answer_blank("a");
        let answer = events.apply(&paused, Dialogs::Accept).pop().unwrap();
        assert_eq!((answer.method.as_str(), answer.session.as_deref()), ("Fetch.fulfillRequest", Some("a")));
        assert_eq!(
            (&answer.params["requestId"], &answer.params["responseCode"]),
            (&json!("r1"), &json!(200))
        );
        apply(&mut events, json!({"method":"Target.detachedFromTarget","params":{"sessionId":"a"}}));
        assert!(events.apply(&paused, Dialogs::Accept).is_empty());
    }

    #[test]
    fn a_completed_download_belongs_to_its_original_frame_observers() {
        let mut events = Events::default();
        events.register_frames("a", &json!({"frame":{"id":"root"},"childFrames":[{"frame":{"id":"child"}}]}));
        events.register_frames("b", &json!({"frame":{"id":"other"}}));
        apply(
            &mut events,
            json!({"method":"Browser.downloadWillBegin","params":{"guid":"g","frameId":"child","suggestedFilename":"report.csv"}}),
        );
        apply(
            &mut events,
            json!({"sessionId":"a","method":"Page.frameDetached","params":{"frameId":"child"}}),
        );
        events.register_frames("b", &json!({"frame":{"id":"child"}}));
        apply(
            &mut events,
            json!({"method":"Browser.downloadProgress","params":{"guid":"g","state":"completed","receivedBytes":12}}),
        );
        assert!(events.take_notes("b", "B").is_empty(), "another caller must not steal a completion");
        let notes = events.take_notes("a", "A");
        assert!(
            matches!(&notes[..], [Note::Download { record, .. }] if record["suggestedFilename"] == "report.csv")
        );
        assert!(events.take_notes("a", "A").is_empty());
        assert!(events.downloads.started.is_empty());
    }

    #[test]
    fn unknown_downloads_are_not_broadcast_and_detachment_reclaims_tracking() {
        let mut events = Events::default();
        apply(
            &mut events,
            json!({"method":"Browser.downloadWillBegin","params":{"guid":"unknown","frameId":"unknown","suggestedFilename":"private.csv"}}),
        );
        assert!(events.downloads.started.is_empty());
        events.register_frames("a", &json!({"frame":{"id":"root"}}));
        apply(
            &mut events,
            json!({"method":"Browser.downloadWillBegin","params":{"guid":"known","frameId":"root","suggestedFilename":"report.csv"}}),
        );
        apply(&mut events, json!({"method":"Target.detachedFromTarget","params":{"sessionId":"a"}}));
        assert!(events.frames.documents.is_empty() && events.downloads.started.is_empty());
        for guid in ["known", "unknown"] {
            apply(
                &mut events,
                json!({"method":"Browser.downloadProgress","params":{"guid":guid,"state":"completed"}}),
            );
        }
        assert!(events.take_notes("a", "A").is_empty());
        assert!(events.take_notes("b", "B").is_empty());
    }

    #[test]
    fn noisy_tabs_cannot_crowd_out_another_tabs_notes_or_logs() {
        let mut events = Events::default();
        events.watch_network("a", true);
        events.watch_network("b", true);
        apply(
            &mut events,
            json!({"sessionId":"c","method":"Network.loadingFailed","params":{"errorText":"unasked"}}),
        );
        assert!(events.take_notes("c", "C").is_empty(), "failures are said only where asked for");
        for n in 0..MAX_NOTES + LOG_RING {
            apply(
                &mut events,
                json!({"sessionId":"a","method":"Network.loadingFailed","params":{"errorText":format!("a-{n}")}}),
            );
            apply(
                &mut events,
                json!({"sessionId":"a","method":"Log.entryAdded","params":{"entry":{"text":format!("a-{n}")}}}),
            );
        }
        apply(
            &mut events,
            json!({"sessionId":"b","method":"Network.loadingFailed","params":{"errorText":"b-failure"}}),
        );
        apply(
            &mut events,
            json!({"sessionId":"b","method":"Log.entryAdded","params":{"entry":{"text":"b-log"}}}),
        );
        assert_eq!(events.take_notes("b", "B").len(), 1);
        assert_eq!(events.take_notes("a", "A").len(), MAX_NOTES);
        assert_eq!(events.logs("b"), vec![json!({"text":"b-log","level":"info","source":"other","url":""})]);
        assert_eq!(events.logs("a").len(), LOG_RING);
        assert!(events.logs("unknown").is_empty());
    }

    #[test]
    fn notes_not_taken_before_a_session_is_let_go_wait_for_its_target() {
        let mut events = Events::default();
        apply(&mut events, json!({"sessionId":"a","method":"Inspector.targetCrashed","params":{}}));
        events.release("a", "T");
        apply(&mut events, json!({"method":"Target.detachedFromTarget","params":{"sessionId":"a"}}));
        assert!(events.take_notes("b", "U").is_empty(), "another target's are not its");
        assert_eq!(events.take_notes("b", "T"), [Note::Crashed]);
        assert!(events.take_notes("b", "T").is_empty(), "said once");
        apply(&mut events, json!({"sessionId":"c","method":"Inspector.targetCrashed","params":{}}));
        events.release("c", "V");
        events.traffic.asked.insert("V".into());
        apply(&mut events, json!({"method":"Target.targetDestroyed","params":{"targetId":"V"}}));
        assert!(events.take_notes("d", "V").is_empty(), "a closed page's notes go with it");
        assert!(events.traffic.asked.is_empty(), "and the asking to record it");
        apply(&mut events, json!({"sessionId":"e","method":"Inspector.targetCrashed","params":{}}));
        apply(
            &mut events,
            json!({"method":"Target.detachedFromTarget","params":{"sessionId":"e","targetId":"W"}}),
        );
        assert_eq!(events.take_notes("f", "W"), [Note::Crashed], "the browser letting go keeps them too");
    }

    #[test]
    fn a_download_that_ends_after_its_tab_was_let_go_waits_for_that_tab() {
        let mut events = Events::default();
        for (session, guid) in [("a", "kept"), ("b", "closed")] {
            events.register_frames(session, &json!({"frame":{"id":session}}));
            apply(
                &mut events,
                json!({"method":"Browser.downloadWillBegin","params":{"guid":guid,"frameId":session,"suggestedFilename":"r.csv"}}),
            );
        }
        events.release("a", "A");
        apply(
            &mut events,
            json!({"method":"Target.detachedFromTarget","params":{"sessionId":"b","targetId":"B"}}),
        );
        apply(&mut events, json!({"method":"Target.targetDestroyed","params":{"targetId":"B"}}));
        assert_eq!(events.downloads.started.len(), 1, "a closed page's downloads go with it");
        for guid in ["kept", "closed"] {
            apply(
                &mut events,
                json!({"method":"Browser.downloadProgress","params":{"guid":guid,"state":"completed"}}),
            );
        }
        assert!(events.take_notes("a", "B").is_empty());
        assert!(matches!(&events.take_notes("c", "A")[..], [Note::Download { completed: true, .. }]));
    }

    #[test]
    fn a_dialog_is_answered_at_once_and_reported_to_its_tab() {
        let mut events = Events::default();
        let answer = events
            .apply(&json!({"sessionId":"a","method":"Page.javascriptDialogOpening","params":{"type":"confirm","message":"Sure?"}}), Dialogs::AlertsOnly)
            .remove(0);
        assert_eq!(answer.method, "Page.handleJavaScriptDialog");
        assert_eq!(answer.params["accept"], false);
        assert_eq!(answer.after, Duration::ZERO, "no tempo, no wait");
        assert!(matches!(&events.take_notes("a", "A")[..], [Note::Dialog { accepted: false, .. }]));
    }

    #[test]
    fn requested_navigation_and_active_loading_are_distinct_and_frame_scoped() {
        let mut events = Events::default();
        apply(
            &mut events,
            json!({"sessionId":"s","method":"Page.frameRequestedNavigation","params":{"frameId":"main","disposition":"currentTab"}}),
        );
        apply(
            &mut events,
            json!({"sessionId":"s","method":"Page.frameStoppedLoading","params":{"frameId":"child"}}),
        );
        assert!(!events.navigation_quiet("s", Duration::from_secs(1)));
        apply(
            &mut events,
            json!({"sessionId":"s","method":"Page.frameStartedLoading","params":{"frameId":"main"}}),
        );
        assert!(!events.navigation_quiet("s", Duration::ZERO));
        apply(
            &mut events,
            json!({"sessionId":"s","method":"Page.frameStoppedLoading","params":{"frameId":"main"}}),
        );
        assert!(events.navigation_quiet("s", Duration::ZERO));
    }

    #[test]
    fn the_navigation_epoch_moves_on_round_trips_and_is_session_scoped() {
        let mut events = Events::default();
        for url in ["https://example.org/other", "https://example.org/start"] {
            apply(
                &mut events,
                json!({"sessionId":"a","method":"Page.frameNavigated","params":{"frame":{"url":url}}}),
            );
        }
        apply(&mut events, json!({"sessionId":"b","method":"Page.frameDetached","params":{}}));
        apply(&mut events, json!({"sessionId":"a","method":"Log.entryAdded","params":{"entry":{}}}));
        assert_eq!(events.navigation_epoch("a"), 2);
        assert_eq!(events.navigation_epoch("b"), 1);
    }

    /// A popup, a frame and a worker held at their start are given the
    /// identity before they are let go; a document also holds what it starts.
    #[test]
    fn a_held_target_is_given_the_identity_then_let_go() {
        let mut events = Events { disguise: Some(json!({ "userAgent": "UA" })), ..Events::default() };
        let mut told = |parent: Option<&str>, kind: &str, waiting: bool| -> Vec<Reply> {
            let mut attached = json!({"method":"Target.attachedToTarget","params":{"sessionId":"new","targetInfo":{"type":kind},"waitingForDebugger":waiting}});
            if let Some(parent) = parent {
                attached["sessionId"] = json!(parent);
            }
            events.apply(&attached, Dialogs::Accept)
        };
        let mut sent = |kind: &str, waiting: bool| -> Vec<String> {
            told(None, kind, waiting).into_iter().map(|command| command.method).collect()
        };
        let document =
            ["Network.setUserAgentOverride", "Target.setAutoAttach", "Runtime.runIfWaitingForDebugger"];
        assert_eq!(sent("page", true), document);
        assert_eq!(sent("iframe", true), document);
        assert_eq!(sent("page", false), document[..2], "a page already open is not waiting");
        for worker in ["service_worker", "shared_worker"] {
            assert_eq!(
                sent(worker, true),
                ["Emulation.setUserAgentOverride", "Runtime.runIfWaitingForDebugger"]
            );
        }
        assert_eq!(sent("other", true), ["Runtime.runIfWaitingForDebugger", "Target.detachFromTarget"]);
        // What a page announced is let go and ends with the page.
        let methods: Vec<String> =
            told(Some("page"), "worker", true).into_iter().map(|command| command.method).collect();
        assert_eq!(methods, ["Runtime.runIfWaitingForDebugger"]);
    }

    #[test]
    fn a_page_holds_no_worker_the_browser_announces() {
        let left = |held: Value| -> Vec<String> {
            let filter = held["filter"].as_array().unwrap().clone();
            assert_eq!(filter.last(), Some(&json!({})), "everything else is held");
            filter
                .iter()
                .filter(|entry| entry["exclude"] == true)
                .map(|entry| entry["type"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(left(hold_targets(&[])), ["browser", "tab"]);
        let mut events = Events { disguise: Some(json!({ "userAgent": "UA" })), ..Events::default() };
        let attached = json!({"method":"Target.attachedToTarget","params":{"sessionId":"new","targetInfo":{"type":"page"},"waitingForDebugger":true}});
        let held = events.apply(&attached, Dialogs::Accept).remove(1);
        assert_eq!(left(held.params), ["service_worker", "shared_worker", "browser", "tab"]);
    }

    #[test]
    fn a_target_that_stopped_is_remembered_until_it_starts_again() {
        let mut events = Events { disguise: Some(json!({ "userAgent": "UA" })), ..Events::default() };
        assert!(events.stopped.is_none());
        apply(&mut events, json!({"sessionId":"worker","method":"Inspector.targetCrashed","params":{}}));
        assert!(events.stopped.is_some());
        apply(
            &mut events,
            json!({"sessionId":"worker","method":"Inspector.targetReloadedAfterCrash","params":{}}),
        );
        assert!(events.stopped.is_none());
    }

    #[test]
    fn a_kept_worker_started_again_is_let_go_again() {
        let restarted =
            json!({"sessionId":"worker","method":"Inspector.targetReloadedAfterCrash","params":{}});
        let mut events = Events { disguise: Some(json!({ "userAgent": "UA" })), ..Events::default() };
        let told = events.apply(&restarted, Dialogs::Accept);
        assert_eq!(told.len(), 1);
        assert_eq!(
            (told[0].session.as_deref(), told[0].method.as_str()),
            (Some("worker"), "Runtime.runIfWaitingForDebugger")
        );
        assert!(Events::default().apply(&restarted, Dialogs::Accept).is_empty());
    }

    /// With no identity to give, only the window a held tab opened is kept, and held.
    #[test]
    fn a_window_a_tab_kept_to_the_sites_allowed_opens_is_kept_to_them_from_its_start() {
        let mut events = Events::default();
        events.boundary.sites = vec!["shop.test".into()];
        events.boundary.holds("tab", "T");
        let attached = |session: &str, opener: &str, waiting: bool| {
            let info = json!({"type":"page","targetId":"P","openerId":opener});
            json!({"method":"Target.attachedToTarget","params":{"sessionId":session,"targetInfo":info,"waitingForDebugger":waiting}})
        };
        events.joining = true;
        let met = events.apply(&attached("theirs", "T", false), Dialogs::Accept);
        assert_eq!(met[0].method, "Target.detachFromTarget", "a page it already had is let go untouched");
        events.joining = false;
        assert!(
            events.apply(&attached("asked", "T", false), Dialogs::Accept).is_empty(),
            "one asked for stays"
        );
        let mut sent = |session: &str, opener: &str| -> Vec<String> {
            let commands = events.apply(&attached(session, opener, true), Dialogs::Accept);
            commands.into_iter().map(|command| command.method).collect()
        };
        assert_eq!(
            sent("theirs", "somebody"),
            ["Runtime.runIfWaitingForDebugger", "Target.detachFromTarget"]
        );
        assert_eq!(
            sent("popup", "T"),
            [
                "Network.enable",
                "Network.setBypassServiceWorker",
                "Fetch.enable",
                "Runtime.runIfWaitingForDebugger"
            ]
        );
        let paused = |url: &str| json!({"sessionId":"popup","method":"Fetch.requestPaused","params":{"requestId":"r","frameId":"P","resourceType":"Document","request":{"url":url}}});
        let mut answered = |url: &str| -> Vec<String> {
            events.apply(&paused(url), Dialogs::Accept).into_iter().map(|command| command.method).collect()
        };
        assert_eq!(answered("https://evil.test/?stolen"), ["Fetch.failRequest", "Target.closeTarget"]);
        assert_eq!(answered("https://shop.test/"), ["Fetch.continueRequest"]);
        let loaded = json!({"method":"Target.targetInfoChanged","params":{"targetInfo":{"targetId":"P","type":"page","url":"https://shop.test/"}}});
        events.apply(&loaded, Dialogs::Accept);
        let mut answered = |url: &str| -> Vec<String> {
            events.apply(&paused(url), Dialogs::Accept).into_iter().map(|command| command.method).collect()
        };
        assert_eq!(
            answered("https://evil.test/?stolen"),
            ["Fetch.failRequest"],
            "a window with a page stays"
        );
        assert_eq!(events.take_notes("tab", "T"), [Note::Outside { host: "evil.test".into() }]);
        assert_eq!(events.take_notes("later", "P"), [Note::Outside { host: "evil.test".into() }]);
        let unasked = json!({"sessionId":"theirs","method":"Fetch.requestPaused","params":{"requestId":"r"}});
        assert!(events.apply(&unasked, Dialogs::Accept).is_empty(), "another tool's pause is its to answer");
    }

    #[test]
    fn nothing_is_held_or_overridden_where_the_browser_names_itself_truthfully() {
        let attached = json!({"method":"Target.attachedToTarget","params":{"sessionId":"new","targetInfo":{"type":"page"},"waitingForDebugger":true}});
        assert!(Events::default().apply(&attached, Dialogs::Accept).is_empty());
    }

    #[test]
    fn a_window_a_page_opens_takes_the_focus_from_it_at_once() {
        let mut events = Events { focused: Some(("opener".into(), "session".into())), ..Events::default() };
        let created = |opener: &str| json!({"method":"Target.targetCreated","params":{"targetInfo":{"targetId":"new","type":"page","openerId":opener}}});
        assert!(events.apply(&created("another"), Dialogs::Accept).is_empty());
        let told = events.apply(&created("opener"), Dialogs::Accept);
        assert_eq!(told[0].session.as_deref(), Some("session"));
        assert_eq!(told[0].params["enabled"], false);
        assert!(events.focused.is_none());
    }
}
