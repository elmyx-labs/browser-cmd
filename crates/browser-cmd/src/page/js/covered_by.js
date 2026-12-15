function(x, y, alternate) {
    // Enough of the cover to recognise and act on it; its whole
    // text is the dialog, which the state below already carries.
    const COVER_CHARS = 160;
    const CONTROLS = 'a[href],button,input,select,textarea,[tabindex],[role=button],[role=link],[role=checkbox],[role=radio],[role=option],[role=combobox],[role=textbox]';
    // Inside a frame the point is in the top page's coordinates,
    // which this frame's elementFromPoint cannot read; trust the
    // box model that placed it and do not second-guess the cover.
    if (this.ownerDocument !== document) return null;
    const radio = this.matches?.('input[type=radio]');
    const empty = !this.firstElementChild && !this.textContent?.trim();
    const rowLink = empty && this.matches?.('[role=link]');
    const labelHit = (label, hit) => {
        if (!label.contains(hit)) return false;
        if (!radio) return true;
        // A button or a link within a label has its own action.
        for (let e = hit; e !== label; e = e.parentElement) {
            if (e.matches(CONTROLS + ',a,[onclick],[contenteditable]')) return false;
        }
        return true;
    };
    // Only after a covered aim. The label is the visible part of a clipped
    // radio. An empty link under a row of text may itself be exposed at an
    // edge. Hit-test the point before returning it, and again after travel.
    if (alternate) {
        if (!this.isConnected || this.getRootNode() !== document) return null;
        if (radio && this.matches(':enabled')) {
            for (const label of this.labels) {
                const r = label.getBoundingClientRect();
                const x = r.left + r.width / 2, y = r.top + r.height / 2;
                if (r.width && r.height && labelHit(label, document.elementFromPoint(x, y))) return [x, y];
            }
        }
        if (rowLink) {
            const r = this.getBoundingClientRect();
            if (r.width < 8 || r.height < 8) return null;
            const xs = [r.left + r.width / 2, r.left + 4, r.right - 4];
            const ys = [r.top + r.height / 2, r.top + 4, r.bottom - 4];
            for (const x of xs) for (const y of ys) {
                if (document.elementFromPoint(x, y) === this) return [x, y];
            }
        }
        return null;
    }
    let hit = document.elementFromPoint(x, y);
    if (!hit && (radio || rowLink)) hit = document.documentElement;
    // elementFromPoint stops at a shadow host; descend through
    // shadow roots to the real element the point is over, so a
    // control inside a web component is not read as "covered".
    while (hit && hit.shadowRoot) {
        const inner = hit.shadowRoot.elementFromPoint(x, y);
        if (!inner || inner === hit) break;
        hit = inner;
    }
    // A closed shadow root is not descended into: the document stops at its
    // host. When that host holds the target, the target's own root says what
    // in it the point is over.
    const holds = (outer) => { for (let e = this; e; e = e.parentNode || e.host) if (e === outer) return true; };
    if (hit && !hit.contains(this) && holds(hit)) hit = this.getRootNode().elementFromPoint(x, y) || hit;
    if (!hit || hit === this || this.contains(hit)) return null;
    if (hit.contains(this) && !radio && !rowLink) return null;
    // Part of the target itself: text inside its label, or a floating label,
    // placeholder or twin input sharing a wrapper with no other control. The
    // page's body is no control's wrapper.
    if ([...(this.labels || [])].some((label) => labelHit(label, hit))) return null;
    let shared = hit.parentElement;
    while (shared && !shared.contains(this)) shared = shared.parentElement;
    // What is hit counts as the target's own only when it takes the text itself,
    // as a twin input does: a button over the field is a control of its own.
    const TWIN = 'textarea,[contenteditable],input:not([type=button],[type=submit],[type=reset],[type=image],[type=checkbox],[type=radio],[type=file])';
    const other = (e) => (e !== hit || !hit.matches(TWIN)) && !e.contains(this) && !this.contains(e);
    if (shared && shared !== document.body && (!empty || this.matches(TWIN))
        && ![...shared.querySelectorAll(CONTROLS)].some(other)) return null;
    // Words laid over an empty box that is the control — a result row whose link
    // is a bare backing under the row's text — are the control's face: a person
    // clicks the row there. Only plain words inside that box count, in nothing a
    // click would mean something else by: a control, a handler, a tooltip or
    // dialog, a layer pinned to the window. And only in a wrapper about the
    // size of the box, which makes it a row and not the page.
    const APART = CONTROLS + ',a,[onclick],[role=tooltip],[role=dialog],[aria-modal=true],dialog';
    const apart = (e) => e.matches(APART) || e.onclick || /fixed|sticky/.test(getComputedStyle(e).position);
    const [face, own, row] = [hit, this, shared || hit].map((e) => e.getBoundingClientRect());
    if (shared && shared !== document.body && rowLink && !hit.contains(this)
        && (hit.innerText || '').trim()
        && face.left >= own.left && face.top >= own.top && face.right <= own.right && face.bottom <= own.bottom
        && row.width * row.height <= 2 * own.width * own.height) {
        let plain = true;
        for (let e = hit; e !== shared; e = e.parentElement) plain &&= !apart(e);
        // Markup cannot tell whether a listener installed with addEventListener
        // intercepts the click. Let Chrome check both paths to the common row.
        if (plain) {
            // A link the page lets the pointer pass through cannot take the click
            // itself: the row under it is the only face it has.
            if (getComputedStyle(this).pointerEvents === 'none') return null;
            const branch = (e) => {
                while (e.parentElement !== shared) e = e.parentElement;
                return e;
            };
            return { node: hit, detail: JSON.stringify(hit.innerText.trim().slice(0, COVER_CHARS)),
                clickParent: shared, clickFace: branch(hit), clickTarget: branch(this) };
        }
    }
    const words = (hit.getAttribute('aria-label') || hit.innerText || '').trim().slice(0, COVER_CHARS);
    if (words) return { node: hit, detail: JSON.stringify(words) };
    // Nothing to call it by: where it is, so it can be looked at or clicked.
    const box = hit.getBoundingClientRect();
    const middle = (low, size, limit) => Math.round((Math.max(low, 0) + Math.min(low + size, limit)) / 2);
    const size = `${Math.round(box.width)}x${Math.round(box.height)}`;
    const centre = `${middle(box.left, box.width, innerWidth)},${middle(box.top, box.height, innerHeight)}`;
    return { node: hit, detail: `a ${hit.tagName.toLowerCase()} with no words on it, ${size} with its middle at ${centre}` };
}
