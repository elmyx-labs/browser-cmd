function (index) {
  const c = globalThis.__choose;
  return c?.current(index) ? { node: c.options[index], detail: null } : null;
}
