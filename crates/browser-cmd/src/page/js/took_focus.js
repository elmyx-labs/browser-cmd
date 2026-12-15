function (clicked) {
  // Called on the combobox, searchbox or textbox named to type into, before
  // the click that focuses it and after. After: the element taking text that took the focus instead —
  // one inside it, or one shown only since the click that did not have the
  // focus before, as the field of a dialog the click opened.
  const FIELDS = ':read-write,[role=combobox],[role=searchbox],[role=textbox]';
  const shown = (e) => e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  let focused = document.activeElement;
  while (focused?.shadowRoot?.activeElement) focused = focused.shadowRoot.activeElement;
  if (!clicked) {
    globalThis.__typing = { focused, shown: new WeakSet([...document.querySelectorAll(FIELDS)].filter(shown)) };
    return null;
  }
  const before = globalThis.__typing;
  const took = focused && focused !== this && focused.matches(FIELDS)
    && (this.contains(focused) || (focused !== before.focused && !before.shown.has(focused)));
  return took ? { node: focused, detail: null } : null;
}
