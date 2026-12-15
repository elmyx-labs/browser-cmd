//! Pointing at a thing on a real page: clicks by name and by ref, hover,
//! drag and right click, and aiming that lands inside frames, shadow roots,
//! oversized targets and the viewport that is really there.

use super::*;

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_drags_a_slider_and_every_state_says_where_it_is() {
    let address = serve(r#"<!doctype html><title>t</title>
            <style>body{margin:0;height:3000px} input{width:400px;margin:40px}</style>
            <h1>Volume</h1>
            <input type="range" min="0" max="100" value="0" aria-label="Volume">
            <p id="level">0</p>
            <script>document.querySelector('input').oninput = e => level.textContent = e.target.value</script>"#.to_owned());
    on_page(address, async |session, opened| {
        assert!(opened.output.contains("Scroll: 0 of "), "no position on open: {}", opened.output);
        assert!(opened.output.contains("(top)"), "{}", opened.output);

        // The thumb sits at the left edge of the track at value 0; the
        // drag runs to its right edge.
        let track = session
            .execute("eval", json!({ "expression": "(r => [r.left + 8, r.top + r.height / 2, r.right - 8])(document.querySelector('input').getBoundingClientRect())" }))
            .await;
        let edges: Vec<f64> =
            track.output.lines().find_map(|line| serde_json::from_str(line).ok()).unwrap_or_default();
        assert_eq!(edges.len(), 3, "{}", track.output);
        let dragged = session
            .execute("drag", json!({ "from": { "x": edges[0], "y": edges[1] }, "to": { "x": edges[2], "y": edges[1] } }))
            .await;
        assert!(dragged.ok, "{}", dragged.output);
        assert!(dragged.output.starts_with("Dragged"), "{}", dragged.output);
        let level = session
            .execute("eval", json!({ "expression": "Number(level.textContent)" }))
            .await;
        let value: f64 = level.output.lines().find_map(|line| line.trim().parse().ok()).expect(&level.output);
        assert!(value >= 90.0, "the slider did not follow the drag: {value}");

        // The same by ref: the thumb is where the element is, and a drag
        // from it back toward the left edge lowers the value.
        let back = session
            .execute("drag", json!({ "from": { "ref": "Volume" }, "to": { "x": edges[0], "y": edges[1] } }))
            .await;
        assert!(back.ok, "{}", back.output);
        let lowered = session
            .execute("eval", json!({ "expression": "Number(level.textContent)" }))
            .await;
        let lower: f64 = lowered.output.lines().find_map(|line| line.trim().parse().ok()).expect(&lowered.output);
        assert!(lower < value, "the second drag did not move it back: {lower} after {value}");

        let down = session.execute("scroll", json!({ "direction": "down", "amount": 5000 })).await;
        assert!(down.ok, "{}", down.output);
        assert!(down.output.contains("(bottom)"), "the state does not say it is at the end: {}", down.output);
    })
    .await;
}

/// A control revealed only on hover appears in the state after the hover,
/// marked new, since a person would now see it.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_shows_what_a_hover_reveals() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <style>.menu{position:relative}.pop{display:none}.menu:hover .pop{display:block}</style>
        <div class="menu"><button>Account</button><div class="pop"><a href="/settings">Settings</a></div></div>"#
            .to_owned(),
    );
    on_page(address, async |session, opened| {
        assert!(
            !opened.output.contains("Settings"),
            "the hidden link was in the state before hover: {}",
            opened.output
        );
        let hovered = session.execute("hover", json!({ "ref": "Account" })).await;
        assert!(hovered.ok, "{}", hovered.output);
        assert!(
            hovered.output.contains("\"Settings\""),
            "the hover-revealed link is not in the state: {}",
            hovered.output
        );
        assert!(
            hovered.output.contains("Settings\" @e") && hovered.output.contains("[new]"),
            "it is not marked new: {}",
            hovered.output
        );
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_by_name_below_the_fold() {
    // A role-less styled control (name-search path, not the ref path) placed
    // far below the opening viewport.
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="height:3000px">a tall page</div>
        <div style="cursor:pointer" onclick="document.querySelector('#out').textContent='opened'">Sign up</div>
        <p id="out">closed</p>
        <div style="height:1500px">and more below</div>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        // The control sits 3000px down, below the opening viewport.
        let clicked = session.execute("click", json!({ "ref": "Sign up" })).await;
        assert!(clicked.ok, "a control below the fold was not clicked by name: {}", clicked.output);
        let read = session
            .execute("eval", json!({ "expression": "document.querySelector('#out').textContent" }))
            .await;
        assert!(read.output.contains("opened"), "the off-screen click did not land: {}", read.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_a_role_less_control_by_text() {
    // A div that only a stylesheet and an onclick make a button — the shape of
    // a react-select box or a hand-rolled dropdown, invisible to the tree.
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="cursor:pointer" onclick="document.querySelector('#out').textContent='opened'">Open the menu</div>
        <p id="out">closed</p>"#
            .to_owned(),
    );
    on_page(address, async |session, opened| {
        // The div has no interactive role, so the tree gives it no ref.
        assert!(!opened.output.contains("Open the menu"), "a styled div got a ref: {}", opened.output);
        let clicked = session.execute("click", json!({ "ref": "Open the menu" })).await;
        assert!(clicked.ok, "role-less control not clicked by text: {}", clicked.output);
        let read = session
            .execute("eval", json!({ "expression": "document.querySelector('#out').textContent" }))
            .await;
        assert!(read.output.contains("opened"), "the click did not land on the control: {}", read.output);
    })
    .await;
}

/// A stylesheet set inside a control is not among its words: it neither makes
/// the control a match for a name nor shows in the list of those that match.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_names_a_role_less_control_by_its_words_and_not_its_stylesheet() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="cursor:pointer" onclick="out.textContent='declined'"><style>.agree{display:block}</style>Decline cookies</div>
        <div style="cursor:pointer" onclick="out.textContent='agreed'">I agree</div>
        <div style="cursor:pointer" onclick="out.textContent='settings'">Cookie settings</div>
        <p id="out">unanswered</p>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let several = session.execute("click", json!({ "ref": "cookie" })).await;
        let listed = r#""cookie" matches several clickable things: ["Decline cookies","Cookie settings"]"#;
        assert!(!several.ok && several.output.contains(listed), "{}", several.output);
        let clicked = session.execute("click", json!({ "ref": "Agree" })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("agreed"), "{}", read.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_right_clicks_for_a_context_menu() {
    let address = serve(
        "<!doctype html><meta charset=utf-8><title>t</title><button aria-label='cell'>Cell</button><p id=out>idle</p><script>document.querySelector('button').addEventListener('contextmenu', e => { e.preventDefault(); out.textContent = 'menu'; });</script>".to_owned(),
    );
    on_page(address, async |session, _| {
        let right = session.execute("click", json!({ "ref": "cell", "right": true })).await;
        assert!(right.ok, "{}", right.output);
        assert!(right.output.contains("Right-clicked"), "not announced as a right click: {}", right.output);
        let read = session
            .execute("eval", json!({ "expression": "document.getElementById('out').textContent" }))
            .await;
        assert!(read.output.contains("menu"), "the context menu did not fire: {}", read.output);
    })
    .await;
}

/// The box model must carry the offset of both frames, not just the outer one.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_inside_a_nested_iframe() {
    // An iframe inside an iframe, each offset down the page, the button in the
    // innermost one — the shape of an embedded widget inside an embed.
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="height:120px">outer top</div>
        <iframe style="width:600px;height:400px" srcdoc='
          <div style=&quot;height:90px&quot;>middle top</div>
          <iframe style=&quot;width:400px;height:250px&quot; srcdoc=&quot;
            <button onclick=&amp;quot;document.title=String(Date.now())&amp;quot; id=b>Deep button</button>
          &quot;></iframe>
        '></iframe>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Deep button" })).await;
        assert!(clicked.ok, "a button two iframes deep was not clicked: {}", clicked.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_by_name_inside_a_shadow_root() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <my-widget></my-widget><p id="out">idle</p>
        <script>
          customElements.define('my-widget', class extends HTMLElement {
            connectedCallback() {
              const root = this.attachShadow({ mode: 'open' });
              const d = document.createElement('div');
              d.style.cursor = 'pointer';
              d.textContent = 'Add to cart';
              d.onclick = () => { document.querySelector('#out').textContent = 'added'; };
              root.appendChild(d);
            }
          });
        </script>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Add to cart" })).await;
        assert!(clicked.ok, "a control in a shadow root was not clicked by name: {}", clicked.output);
        let read = session
            .execute("eval", json!({ "expression": "document.querySelector('#out').textContent" }))
            .await;
        assert!(read.output.contains("added"), "the shadow-DOM click did not land: {}", read.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_reaches_into_a_shadow_root() {
    // elementFromPoint stops at the shadow host; the aim check must descend
    // or it reads the control as covered by the host div.
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title><div id=host></div>
        <script>
          const sr = host.attachShadow({ mode: 'open' });
          sr.innerHTML = '<input aria-label="name" style="display:block;margin:8px"><button>Save</button><p id=out>waiting</p>';
          sr.querySelector('button').onclick = () => { sr.getElementById('out').textContent = 'saved ' + sr.querySelector('input').value; };
        </script>"#
            .to_owned(),
    );
    on_page(address, async |session, opened| {
        assert!(opened.output.contains("\"name\""), "the shadow input got no ref: {}", opened.output);
        let typed = session.execute("type", json!({ "ref": "name", "text": "Ada" })).await;
        assert!(typed.ok, "could not type into the shadow control: {}", typed.output);
        let clicked = session.execute("click", json!({ "ref": "Save" })).await;
        assert!(clicked.ok, "could not click the shadow button: {}", clicked.output);
        let read = session
            .execute("eval", json!({ "expression": "host.shadowRoot.getElementById('out').textContent" }))
            .await;
        assert!(read.output.contains("saved Ada"), "the shadow interaction did not land: {}", read.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_reaches_into_an_iframe() {
    // A form in a frame offset down the page: a frame's own coordinates would
    // aim above it, and the aim check would call it covered by the iframe.
    let address = serve(
        "<!doctype html><meta charset=utf-8><title>t</title><h1 style='height:120px'>Header</h1><iframe style='width:320px;height:160px' srcdoc=\"<input aria-label='field'><button onclick='out.textContent=&quot;got:&quot;+document.querySelector(String.fromCharCode(105,110,112,117,116)).value'>Send</button><p id=out>idle</p>\"></iframe>".to_owned(),
    );
    on_page(address, async |session, opened| {
        assert!(opened.output.contains("\"field\""), "the iframe input got no ref: {}", opened.output);
        let typed = session.execute("type", json!({ "ref": "field", "text": "hello" })).await;
        assert!(typed.ok, "could not type into the iframe control: {}", typed.output);
        let clicked = session.execute("click", json!({ "ref": "Send" })).await;
        assert!(clicked.ok, "could not click the iframe button: {}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "document.querySelector('iframe').contentDocument.getElementById('out').textContent" })).await;
        assert!(read.output.contains("got:hello"), "the iframe interaction did not land: {}", read.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn oversized_targets_are_clicked_inside_the_actual_viewport() {
    let address = serve("<!doctype html><button style='width:4000px;height:4000px' onclick=\"this.dataset.clicks=String(Number(this.dataset.clicks||0)+1)\">Huge target</button>".into());
    on_page(address, async |session, _| {
        for _ in 0..3 {
            let clicked = session.execute("click", json!({"ref":"Huge target"})).await;
            assert!(clicked.ok, "{}", clicked.output);
        }
        let tab = session.current().await.unwrap();
        assert_eq!(
            session
                .document
                .world
                .evaluate(&tab, "document.querySelector('button').dataset.clicks")
                .await
                .unwrap(),
            "3"
        );
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn unavailable_viewport_does_not_turn_into_guessed_coordinates() {
    let address =
        serve("<!doctype html><button onclick=\"this.dataset.clicked='yes'\">Target</button>".into());
    on_page(address, async |session, _| {
        let tab = session.current().await.unwrap();
        session.document.world.evaluate(&tab, "Object.defineProperty(window,'innerWidth',{get(){throw Error('fixture viewport unavailable')}}); true").await.unwrap();
        let clicked = session.execute("click", json!({"ref":"Target"})).await;
        assert!(!clicked.ok && clicked.output.contains("viewport unavailable"), "{}", clicked.output);
        assert_eq!(session.document.world.evaluate(&tab, "document.querySelector('button').hasAttribute('data-clicked')").await.unwrap(), false);
    })
    .await;
}

/// A floating label drawn over its own field, as Google Flights draws
/// "Where to?", is part of the field: typing goes through it.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_types_through_a_floating_label_over_its_own_field() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="position:relative"><input id=to aria-label="Where to?" style="width:200px;height:30px">
        <span onclick="to.focus()" style="position:absolute;left:0;top:0;width:200px;height:30px">Where to?</span></div>
        <button>Search</button>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let typed = session.execute("type", json!({ "ref": "Where to?", "text": "Lisbon" })).await;
        assert!(typed.ok, "{}", typed.output);
        let read = session.execute("eval", json!({ "expression": "to.value" })).await;
        assert!(read.output.contains("Lisbon"), "{}", read.output);
    })
    .await;
}

/// A radio drawn as a tile whose label text sits over the input, as Apple's
/// configurator does: clicking the radio clicks its own label.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_a_radio_under_its_own_label_tile() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="position:relative;height:60px"><input type=radio name=p id=lease style="position:absolute;margin:0;width:300px;height:60px">
        <label for=lease style="position:absolute;left:0;top:0;width:300px;height:60px;background:#eee"><span>Lease from $38.99/mo.</span></label></div>
        <input type=radio name=p id=buy><label for=buy>Buy</label>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Lease from $38.99/mo." })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "lease.checked" })).await;
        assert!(read.output.contains("true"), "{}", read.output);
    })
    .await;
}

/// A visually hidden radio and the swatch in its label are in different
/// places. The parent behind the tiny input is not the radio.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_the_exposed_label_of_a_clipped_radio() {
    let address = serve(
        r#"<!doctype html><title>t</title>
        <div style="position:relative;padding:16px" onclick="if(event.target===this) document.title='miss'">
        <input id=silver type=radio name=color aria-label=Silver
            style="position:absolute;left:2px;top:2px;width:1px;height:1px;clip-path:inset(50%)">
        <label for=silver style="display:inline-block"><img width=32 height=32 alt="" title=Silver></label>
        </div><input id=black type=radio name=color><label for=black>Black</label>"#
            .into(),
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Silver" })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session
            .execute(
                "eval",
                json!({ "expression": "silver.checked && !black.checked && document.title === 't'" }),
            )
            .await;
        assert!(read.output.contains("true"), "{}", read.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_refuses_a_clipped_radio_with_another_control_over_its_label() {
    let address = serve(
        r#"<!doctype html><title>t</title>
        <div style="position:relative;padding:16px">
        <input id=silver type=radio name=color aria-label=Silver
            style="position:absolute;left:2px;top:2px;width:1px;height:1px;clip-path:inset(50%)">
        <label for=silver style="display:block;width:60px;height:30px"><button style="width:100%;height:100%" onclick="document.title='wrong'">Help</button></label>
        </div>"#.into(),
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Silver" })).await;
        assert!(!clicked.ok && clicked.output.contains("element is covered by"), "{}", clicked.output);
        let read = session
            .execute("eval", json!({ "expression": "!silver.checked && document.title === 't'" }))
            .await;
        assert!(read.output.contains("true"), "{}", read.output);
    })
    .await;
}

/// A panel with a control of its own laid over a field is not the field's,
/// even when it shares the field's wrapper: still refused as a cover.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_still_refuses_a_field_under_an_unrelated_panel() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="position:relative"><input id=city aria-label=City style="width:200px;height:30px">
        <div style="position:absolute;left:0;top:0;width:300px;height:60px;background:#fff">Sign in to see prices <button>Sign in</button></div></div>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let typed = session.execute("type", json!({ "ref": "City", "text": "Lisbon" })).await;
        assert!(!typed.ok && typed.output.contains("is covered by"), "{}", typed.output);
    })
    .await;
}

/// The cover's own control is a cover too, wherever in the panel the pointer
/// would land: a button laid over the whole field is not the field's label.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_refuses_a_field_under_a_button_of_its_wrapper() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="position:relative"><input id=city aria-label=City style="width:200px;height:30px">
        <button style="position:absolute;left:0;top:0;width:300px;height:60px">Sign in</button></div>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let typed = session.execute("type", json!({ "ref": "City", "text": "Lisbon" })).await;
        assert!(!typed.ok && typed.output.contains("is covered by"), "{}", typed.output);
    })
    .await;
}

/// A cover with no words on it is told by its place and size, so it can be
/// looked at or clicked: its tag alone names nothing to act on.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_tells_a_wordless_cover_by_where_it_is() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title><style>body{margin:0}</style>
        <button>Buy</button><div style="position:fixed;left:0;top:0;width:400px;height:200px"></div>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Buy" })).await;
        let told = "is covered by a div with no words on it, 400x200 with its middle at 200,100;";
        assert!(!clicked.ok && clicked.output.contains(told), "{}", clicked.output);
    })
    .await;
}

/// A label over its field that does not pass the click on lets the keys go
/// elsewhere: the type fails loudly rather than reporting text it never put.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_typing_whose_keys_miss_the_field_says_so() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <div style="position:relative"><input id=to aria-label="Where to?" style="width:200px;height:30px">
        <span style="position:absolute;left:0;top:0;width:200px;height:30px">Where to?</span></div>
        <button>Search</button>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let typed = session.execute("type", json!({ "ref": "Where to?", "text": "Lisbon" })).await;
        assert!(!typed.ok && typed.output.contains("did not reach it"), "{}", typed.output);
    })
    .await;
}

/// A list that loads rows above the target while the pointer travels to it,
/// as a Maps result list does: the click aims once more and lands.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_aims_again_at_a_target_that_moved_under_the_pointer() {
    let address = serve(moving(true));
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "See more" })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("opened"), "{}", read.output);
    })
    .await;
}

/// A target that moves every time the pointer does is not chased: the second
/// miss is refused, and nothing is clicked.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_refuses_a_target_that_keeps_moving_under_the_pointer() {
    let address = serve(moving(false));
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "See more" })).await;
        let told = "the target moved before the click landed — \"Capital Parking\" is under the cursor now";
        assert!(!clicked.ok && clicked.output.contains(told), "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("closed"), "{}", read.output);
    })
    .await;
}

/// A page whose button is pushed down by a row put above it when the pointer
/// comes over it: the first time only, or every time.
fn moving(once: bool) -> String {
    format!(
        r#"<!doctype html><meta charset=utf-8><title>t</title><style>body{{margin:0}} #rows div{{height:40px}}</style>
        <div id="rows"></div><button onclick="out.textContent='opened'">See more</button><p id="out">closed</p>
        <script>
        document.querySelector('button').addEventListener('mouseover',
            () => rows.insertAdjacentHTML('beforeend', '<div>Capital Parking</div>'), {{ once: {once} }});
        </script>"#
    )
}

/// A result row as Google Flights builds it: the link is an empty box under
/// the row's text, with a button of its own beside it. The words over the box
/// are its face, so clicking the link picks the row.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_an_empty_link_through_the_row_text_laid_over_it() {
    let address = serve(rows(&[""]));
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Select flight 0" })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("picked 0"), "{}", read.output);
    })
    .await;
}

/// The middle of a row is another element's. A narrow, exposed strip
/// still belongs to the link and a real pointer there reaches it alone.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_the_exposed_part_of_a_link_instead_of_its_cover() {
    let address = serve(
        r#"<!doctype html><title>t</title>
        <div style="position:relative;width:700px;height:74px">
        <div role=link tabindex=0 aria-label="Select flight" style="position:absolute;inset:0"
             onclick="document.title=event.isTrusted?'selected':'untrusted'"></div>
        <span id=over style="position:absolute;inset:0 0 0 12px">3 stops</span>
        <button style="position:absolute;right:0" onclick="document.title='details'">Details</button></div>
        <script>over.addEventListener('click', () => document.title='wrong');</script>"#
            .into(),
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Select flight" })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "document.title" })).await;
        assert!(read.output.contains("selected"), "{}", read.output);
    })
    .await;
}

/// A listener registered by script does not appear in the markup. Either
/// the text or a wrapper between it and the row may intercept a click.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_refuses_an_empty_link_under_text_with_its_own_listener() {
    for markup in ["Price insights", "<span style='display:block;height:100%'>Price insights</span>"] {
        let address = serve(rows(&[&format!(
            r#"<div id="cover" style="position:absolute;inset:0;background:white">{markup}</div>
            <script>cover.addEventListener('click', e => {{
                e.stopPropagation(); out.textContent = 'wrong action';
            }});</script>"#
        )]));
        on_page(address, async |session, _| {
            let clicked = session.execute("click", json!({ "ref": "Select flight 0" })).await;
            let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
            assert!(read.output.contains("nothing picked"), "{}", read.output);
            assert!(!clicked.ok && clicked.output.contains("element is covered by"), "{}", clicked.output);
        })
        .await;
    }
}

/// Google Flights hears the row's click at the document, not on the row, and
/// lets the pointer pass through the link: no listener on the row vouches for
/// it, and the page's own word that the link takes no click does.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_a_link_the_pointer_passes_through_by_its_row() {
    let address = serve(
        rows(&[""])
            .replace(r#"<li onclick="out.textContent='picked 0'">"#, "<li>")
            .replace("[role=link]{", "[role=link]{pointer-events:none;")
            + "<script>document.addEventListener('click', (e) => {
            if (e.target.closest('li') && !e.target.closest('button')) out.textContent = 'picked 0';
        })</script>",
    );
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Select flight 0" })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("picked 0"), "{}", read.output);
    })
    .await;
}

/// The row must handle the click on behalf of the link. Geometry alone
/// cannot make sibling text forward an event to a link.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_refuses_an_empty_link_when_the_row_does_not_share_its_click() {
    let address = serve(rows(&[
        "<script>document.currentScript.parentElement.onclick = null;</script>",
        r#"<script>document.currentScript.parentElement.querySelector('[role=link]').addEventListener('click', e => e.stopPropagation());</script>"#,
    ]));
    on_page(address, async |session, _| {
        for row in 0..2 {
            let clicked = session.execute("click", json!({ "ref": format!("Select flight {row}") })).await;
            assert!(!clicked.ok && clicked.output.contains("element is covered by"), "{}", clicked.output);
        }
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("nothing picked"), "{}", read.output);
    })
    .await;
}

/// What lies over such a row and is not its text is still a cover: a tooltip,
/// words with a handler, another control, a dialog, a layer pinned to the
/// window inside the row, and a banner over the page.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_still_refuses_an_empty_link_under_what_is_not_its_row_text() {
    let over = "position:absolute;left:0;top:0;width:100%;height:100%;background:#fff";
    let address = serve(rows(&[
        &format!(r#"<div role="tooltip" style="{over}">Layover tooltip</div>"#),
        &format!(r#"<span onclick="event.stopPropagation()" style="{over}">Price insights</span>"#),
        &format!(r#"<button style="{over}">Track prices</button>"#),
        &format!(r#"<div role="dialog" style="{over}">Sign in to book</div>"#),
        r#"<div style="position:fixed;left:0;top:296px;width:700px;height:74px;background:#fff">Pinned notice</div>"#,
        r#"</li></ul><div style="position:absolute;left:0;top:370px;width:700px;height:74px;background:#fff">We use cookies</div><ul><li>"#,
    ]));
    on_page(address, async |session, _| {
        let covers = [
            "Layover tooltip",
            "Price insights",
            "Track prices",
            "Sign in to book",
            "Pinned notice",
            "We use cookies",
        ];
        for (row, cover) in covers.iter().enumerate() {
            let clicked = session.execute("click", json!({ "ref": format!("Select flight {row}") })).await;
            let told = format!("{cover}\"; clear it first — click it, press Escape or scroll");
            assert!(
                !clicked.ok
                    && clicked.output.contains("element is covered by")
                    && clicked.output.contains(&told),
                "{cover}: {}",
                clicked.output
            );
        }
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("nothing picked"), "{}", read.output);
    })
    .await;
}

/// Rows 74 px high, each an empty link under its text and beside a button,
/// with `extra` markup set last in its row.
fn rows(extras: &[&str]) -> String {
    let rows: String = extras
        .iter()
        .enumerate()
        .map(|(row, extra)| {
            format!(
                r#"<li onclick="out.textContent='picked {row}'">
                <div role="link" tabindex="0" aria-label="Select flight {row}"></div>
                <span>KUL 18 hr 55 min</span><span>-17% emissions</span>
                <button aria-label="Flight details {row}" onclick="event.stopPropagation()">v</button>{extra}</li>"#
            )
        })
        .collect();
    format!(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <style>body,ul{{margin:0;padding:0}} li{{position:relative;display:flex;width:700px;height:74px;list-style:none}}
        [role=link]{{position:absolute;inset:0}} span{{position:relative;flex:1}} button{{position:relative;width:20px}}</style>
        <ul>{rows}</ul><p id="out">nothing picked</p>"#
    )
}

/// The host of a closed shadow root drawn as `display: contents` around a
/// button is what the document finds under the point, and has no box: the
/// button's own root says the point is over the button.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_clicks_a_button_in_a_closed_shadow_root_whose_host_has_no_box() {
    let address = serve(boxless("", ""));
    on_page(address, async |session, _| {
        let clicked = session.execute("click", json!({ "ref": "Not now, thanks" })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
        assert!(read.output.contains("dismissed"), "{}", read.output);
    })
    .await;
}

/// A cover is still one when a closed shadow root or a node with no box is
/// in the way of seeing it: a layer inside the shadow root, a layer of the
/// document over it, a bare node whose pseudo-element is a backdrop, and a
/// bare node whose pseudo-element paints a slider's thumb over the slider —
/// a click there would set the slider wherever it fell.
#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_still_refuses_a_control_under_a_cover_painted_by_a_node_with_no_box() {
    let layer = "position:fixed;left:0;top:0;width:400px;height:100px";
    let backdrop = r#"<style>#veil{position:fixed;left:0;top:0;width:0;height:0}
        #veil::after{content:'';position:fixed;left:0;top:0;width:400px;height:300px}</style><div id="veil"></div>"#;
    let bare = "is covered by a div with no words on it, 0x0 with its middle at 0,";
    let button = "Not now, thanks";
    for (inside, outside, name, told) in [
        (
            format!(r#"<div style="{layer}">Subscribe first</div>"#),
            String::new(),
            button,
            r#"is covered by "Subscribe first";"#,
        ),
        (
            String::new(),
            format!(r#"<div style="{layer}">We use cookies</div>"#),
            button,
            r#"is covered by "We use cookies";"#,
        ),
        (String::new(), backdrop.to_owned(), button, bare),
        (String::new(), String::new(), "Max.", bare),
    ] {
        on_page(serve(boxless(&inside, &outside)), async |session, _| {
            let clicked = session.execute("click", json!({ "ref": name })).await;
            assert!(!clicked.ok && clicked.output.contains(told), "{name}, {told}: {}", clicked.output);
            let read = session.execute("eval", json!({ "expression": "out.textContent" })).await;
            assert!(!read.output.contains("slid") && !read.output.contains("dismissed"), "{}", read.output);
        })
        .await;
    }
}

/// A button in a closed shadow root whose host has no box, and two sliders
/// laid over each other with the thumb painted by the pseudo-element of an
/// empty node; `inside` goes into the shadow root and `outside` into the page.
fn boxless(inside: &str, outside: &str) -> String {
    format!(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <style>body{{margin:0}} x-pop{{display:contents}} #price{{position:relative;width:300px;height:20px;margin-top:40px}}
        #price input{{position:absolute;left:0;top:0;width:300px;height:20px;margin:0}}
        #thumb{{position:absolute;left:0;top:0}} #thumb::after{{content:'';position:absolute;left:0;top:0;width:300px;height:20px}}</style>
        <x-pop></x-pop>
        <div id="price"><input type="range" aria-label="Min."><input type="range" aria-label="Max."><div id="thumb"></div></div>
        <p id="out"></p>{outside}
        <script>
        const root = document.querySelector('x-pop').attachShadow({{ mode: 'closed' }});
        root.innerHTML = `<button>Not now, thanks</button>{inside}`;
        root.querySelector('button').onclick = () => out.textContent += 'dismissed ';
        document.querySelector('#price').onclick = () => out.textContent += 'slid';
        </script>"#
    )
}
