function(from, to) {
    // When sorting by the pointer's side of a row's midpoint, releasing
    // short of that line can leave the row in its old position. Cross it
    // slightly, still on the same handle. Only consider peer list items.
    if (this.ownerDocument !== document || document.elementFromPoint(...to) !== this) return null;
    const source = document.elementFromPoint(...from);
    const handle = el => el && !el.matches('input,[role=slider]') &&
        ['grab', 'move'].includes(getComputedStyle(el).cursor);
    if (!handle(source) || !handle(this)) return null;
    const first = source.closest('li,[role=listitem]'), last = this.closest('li,[role=listitem]');
    if (!first || !last || first === last || first.parentElement !== last.parentElement) return null;

    const a = source.getBoundingClientRect(), b = this.getBoundingClientRect();
    if (a.width !== b.width || a.height !== b.height) return null;
    const dx = b.left - a.left, dy = b.top - a.top;
    let x = b.left + b.width / 2, y = b.top + b.height / 2;
    if (!dx && Math.abs(dy) >= b.height && b.height >= 8) y += 2 * Math.sign(dy);
    else if (!dy && Math.abs(dx) >= b.width && b.width >= 8) x += 2 * Math.sign(dx);
    else return null;
    return document.elementFromPoint(x, y) === this ? [x, y] : null;
}
