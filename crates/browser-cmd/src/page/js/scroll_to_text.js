function (text) {
  // The innermost visible element whose text carries the words, brought to the
  // middle of the view. A page writes its spaces as it likes — non-breaking,
  // narrow, several — and whoever types the words writes one ordinary space.
  const plain = (s) => s.replace(/\s+/g, ' ').trim().toLowerCase();
  const want = plain(text);
  const shown = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const all = [...document.querySelectorAll('body *')].filter((el) =>
    shown(el) && plain(el.textContent).includes(want));
  const leaf = all.find((el) => !all.some((other) => other !== el && el.contains(other)));
  if (!leaf) return false;
  leaf.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  return true;
}
