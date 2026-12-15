//! What a ref names: a handle that outlived its element or its document is
//! refused rather than rebound, and a name that matches twice picks nothing.

use super::*;

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_named_click_refreshes_but_stale_handles_and_ambiguity_refuse() {
    let addr = serve(r#"<!doctype html><title>Refresh</title>
        <button id='choose' onclick="document.getElementById('count').textContent=Number(document.getElementById('count').textContent)+1">Choose</button>
        <output id='count'>0</output>"#.into());
    on_page(addr, async |session, _| {
        let node = session.document.refs.resolve("Choose", &["button"]).unwrap();
        let old = format!("@{}", session.document.refs.handle_for(node).unwrap());
        let tab = session.current().await.unwrap();
        session.document.world.evaluate(&tab, "document.getElementById('choose').replaceWith(document.getElementById('choose').cloneNode(true))").await.unwrap();
        let stale = session.execute("click", json!({"ref":old})).await;
        assert!(!stale.ok, "a stale handle must not silently rebind");
        assert!(stale.output.contains("it is now @"), "but the replacement is named: {}", stale.output);
        let fresh = session.execute("click", json!({"ref":"Choose"})).await;
        assert!(fresh.ok, "{}", fresh.output);
        assert_eq!(session.document.world.evaluate(&tab, "document.getElementById('count').textContent").await.unwrap(), "1");
        session.document.world.evaluate(&tab, "document.body.append(document.getElementById('choose').cloneNode(true))").await.unwrap();
        let ambiguous = session.execute("click", json!({"ref":"Choose"})).await;
        assert!(!ambiguous.ok, "an ambiguous fresh name must not pick a button");
        let reason = ambiguous.output.lines().next().unwrap();
        assert_eq!(reason.matches("@e").count(), 2, "{reason}");
        assert_eq!(session.document.world.evaluate(&tab, "document.getElementById('count').textContent").await.unwrap(), "1");
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn cached_refs_follow_frame_documents_without_invalidating_unrelated_or_same_document_refs() {
    let address = serve(r#"<!doctype html><button>Main</button><iframe id="child" srcdoc="<button>Child</button><iframe srcdoc='&lt;button&gt;Grandchild&lt;/button&gt;'></iframe>"></iframe>"#.into());
    on_page(address, async |handler, _| {
        let refs = handler.document.refs.references();
        let find = |name| refs.iter().find(|reference| reference.name == name).unwrap().clone();
        let main = find("Main");
        let child = find("Child");
        let grandchild = find("Grandchild");
        let tab = handler.current().await.unwrap();
        let before = tab.cdp.events().navigation_epoch(&tab.session);
        handler
            .document
            .world
            .evaluate(&tab, "history.pushState(null, '', '#same-document'); true")
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while tab.cdp.events().navigation_epoch(&tab.session) == before {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(handler.node(&main.handle).is_ok());
        assert!(handler.node(&child.handle).is_ok());
        let epoch = tab.cdp.events().frame_document(&tab.session, &child.frame_id);
        let replacement =
            "<button onclick=\"parent.document.body.dataset.clicked='yes'\">Replacement</button>";
        handler
            .document
            .world
            .evaluate(&tab, &format!("document.getElementById('child').srcdoc={}; true", json!(replacement)))
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while tab.cdp.events().frame_document(&tab.session, &child.frame_id) == epoch {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(handler.node(&child.handle).is_err(), "cached child ref survived a document replacement");
        assert!(
            handler.node(&grandchild.handle).is_err(),
            "descendant ref survived replacement of its ancestor"
        );
        assert!(handler.node(&main.handle).is_ok(), "unrelated main-document ref was invalidated");
        let rejected = handler.execute("click", json!({"ref":format!("@{}", child.handle)})).await;
        assert!(!rejected.ok && rejected.output.contains("document binding"), "{}", rejected.output);
        assert_eq!(
            handler
                .document
                .world
                .evaluate(&tab, "document.body.dataset.clicked || 'untouched'")
                .await
                .unwrap(),
            "untouched"
        );
        let accepted = handler.execute("click", json!({"ref":format!("@{}", main.handle)})).await;
        assert!(accepted.ok, "{}", accepted.output);
        tab.call("Page.navigate", json!({"url":format!("http://{address}/next")})).await.unwrap();
        handler.settle(&tab).await;
        assert!(
            handler.node(&main.handle).is_err(),
            "cached main ref survived external navigation without a snapshot"
        );
    })
    .await;
}

/// A page writes a name with non-breaking and narrow spaces; typed with
/// ordinary ones it is still that name, for a click, a select and a scroll.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_finds_a_name_written_with_non_breaking_spaces() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <button onclick="out.textContent+='button '">36&nbsp;mo. at 8:25&#8239;PM</button>
        <div style="cursor:pointer" onclick="out.textContent+='tile '">M5&nbsp;Max&#8239;chip</div>
        <select aria-label="Term"><option>12 mo.<option>24&nbsp;mo.&#8239;plan</select>
        <p id=out></p>
        <div style="height:3000px"></div>
        <h2 id=far>Your new MacBook&nbsp;Pro&#8239;now.</h2>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        for name in ["36 mo. at 8:25 PM", "M5 Max chip"] {
            let clicked = session.execute("click", json!({ "ref": name })).await;
            assert!(clicked.ok, "{name}: {}", clicked.output);
        }
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("button tile"), "{}", read.output);
        let selected = session.execute("select", json!({ "ref": "Term", "option": "24 mo. plan" })).await;
        assert!(selected.ok, "{}", selected.output);
        let scrolled = session.execute("scroll", json!({ "to": "Your new MacBook Pro now." })).await;
        assert!(scrolled.ok, "{}", scrolled.output);
        let seen = session
            .execute("eval", json!({ "expression": "(() => { const r = far.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()" }))
            .await;
        assert!(seen.output.contains("true"), "the text was not brought into view: {}", seen.output);
    })
    .await;
}

/// A frame attached or loaded while an action aims moves the tab's epoch, not
/// the document the ref is of: the action aims once more instead of failing.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_acts_by_ref_while_frames_of_the_page_come_and_go() {
    // `storm()` attaches and detaches a frame every millisecond, for a
    // bounded time or until the press arrives; a script outside the page's
    // world starts it with an event.
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <button onclick="count.textContent=Number(count.textContent)+1">Add</button><output id="count">0</output>
        <input id="Note" aria-label="Note">
        <script>
        let until = 0, last = 0;
        const channel = new MessageChannel();
        channel.port1.onmessage = () => {
            if (performance.now() - last >= 1) {
                document.body.append(document.createElement('iframe'));
                document.body.lastChild.remove();
                last = performance.now();
            }
            if (performance.now() < until) channel.port2.postMessage(0);
        };
        function storm() { until = performance.now() + 60; channel.port2.postMessage(0); }
        document.addEventListener('mousedown', () => until = 0, true);
        document.addEventListener('storm', storm);
        </script>"#
            .to_owned(),
    );
    on_page(address, async |session, opened| {
        let handle = |name: &str| {
            let line = opened.output.lines().find(|line| line.contains(name)).unwrap_or_default();
            line.split_whitespace().find(|word| word.starts_with('@')).expect("a ref").to_owned()
        };
        let (add, note) = (handle("\"Add\""), handle("\"Note\""));
        // While a click aims, and while a field is looked at before its click.
        for (command, args) in
            [("click", json!({ "ref": add })), ("type", json!({ "ref": note, "text": "kept" }))]
        {
            let start = "document.dispatchEvent(new Event('storm'))";
            let started = session.execute("eval", json!({ "expression": start })).await;
            assert!(started.ok, "{}", started.output);
            let acted = session.execute(command, args).await;
            assert!(acted.ok, "{command}: {}", acted.output);
        }
        let read = session.execute("eval", json!({ "expression": "count.textContent + Note.value" })).await;
        assert!(read.output.contains("1kept"), "{}", read.output);
    })
    .await;
}
