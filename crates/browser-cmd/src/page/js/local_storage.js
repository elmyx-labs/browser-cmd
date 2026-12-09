function () {
    // A document with no origin of its own has no storage, and asking throws.
    try {
        const entries = [];
        for (let at = 0; at < localStorage.length; at++) {
            const name = localStorage.key(at);
            entries.push({ name, value: localStorage.getItem(name) });
        }
        return { origin: location.origin, entries };
    } catch {
        return null;
    }
}
