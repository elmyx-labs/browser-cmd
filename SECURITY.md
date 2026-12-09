# Security

browser-cmd gives whoever can run it, or reach its daemon, control of a real browser with real sessions.
This page says what that control reaches and how the daemon is protected.

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub's
[private vulnerability reporting](https://github.com/elmyx-labs/browser-cmd/security/advisories/new), not in
public issues. Include the version (`browser-cmd --version`), the platform and the steps to reproduce.

## The daemon

- Every command is an HTTP request to a daemon, by default on `127.0.0.1:7788`, carrying
  `Authorization: Bearer <token>` (compared in constant time). A loopback daemon makes its own token and
  writes it to `~/.browser-cmd/daemon-ADDRESS.token`, readable by its user only, where that user's
  commands find it: another user of the machine cannot send it commands. **Any process running as the
  same user can**, and so can anything that reaches Chrome's own debugging port, which Chrome opens on
  loopback without a token.
- `BROWSER_CMD_RPC_TOKEN` sets the token instead. A daemon listening off loopback refuses to start
  without one. The connection is plain HTTP, so
  the token and all traffic cross the network in the clear; prefer an SSH tunnel to a loopback daemon.
- On a loopback daemon the `Host` header must be a loopback address with the daemon's port, and any
  `Origin` header must be the same origin as `Host`. A web page, including one open in the driven Chrome,
  cannot drive the daemon through a cross-origin request or DNS rebinding.
- Request heads, bodies, connections and sessions are bounded; a session unused for
  `BROWSER_CMD_IDLE_SECS` is let go.

## What commands can reach

- **The browser profile.** Everything happens in one Chrome profile, by default
  `~/.browser-cmd/browser/default`. Sign-ins and cookies made there are available to every later command
  and session on that daemon: one agent that signs out, switches accounts or trips a site's rate limit
  does so for all of them. `BROWSER_CMD_ISOLATED=1` (`isolated = true`) gives a session a browser
  context of its own instead: the cookies, localStorage and cache of its tabs are not the profile's
  and not another session's, are never written to the profile directory, and end when the session is
  closed, let go for idleness, or the browser exits (a kept tab keeps its context until it is closed).
  It separates sessions' site data, not agents from each other: any caller of the daemon can name any
  session, with or without the setting, and `cdp`, a borrowed tab (`tab use` leaves it in the context
  it was opened in) and a file written by `state save` reach across. It is the client's setting, so
  the agent itself can leave it off; a session opened one way refuses commands that ask the other.
- **`eval`** runs JavaScript in the page, in an isolated world that shares the page's DOM. It can read
  anything the page shows and make requests with the page's cookies.
- **`cdp`** sends any Chrome DevTools Protocol method through the tab's DevTools session. Treat it as full
  control of the browser: cookies, storage, network and downloads included.
- **`type @ref env=NAME`** and **`type @ref file=PATH`** type a password or token without it being a
  command argument: the command reads the variable or file itself and sends the text to the daemon in the
  request body, so it is not in the process list, the shell history, the trace of a failed command or the
  daemon's log. The answer says how many characters were typed and from where, and every later answer of
  that session shows `[typed from NAME]` wherever the text would appear verbatim, such as a text field
  that echoes its value. A screenshot still shows what the page shows, and a page that transforms the
  text shows the transformed text.
- **`BROWSER_CMD_DENY`** (`deny` in a config file) names commands the daemon refuses, for a deployment
  that has no use for the widest ones: `deny = "eval, cdp, upload"`. The daemon reads it once, when it
  starts, so an agent cannot lift it by setting the variable on a later command. It is not a sandbox:
  a process that can run `browser-cmd restart` with another environment, edit the config file or reach
  Chrome's debugging port is not held by it.
- **`upload`** only hands a page files inside the workspace; absolute paths and `..` that leave it are
  refused after resolving links.
- **`state save FILE`** writes the browser's cookies, and the localStorage of the pages the session's
  tabs are on, to a file inside the workspace (the same rule as `upload`), created readable by its owner
  only. **The file is the sign-in**: whoever reads it is signed in wherever it was saved from, until those
  sessions end. Its output counts cookies and origins and names their hosts, never a value. With
  `BROWSER_CMD_SITES` set, `state save` and `state load` touch only those hosts, and a `site=HOST` outside
  them is refused. `state load FILE` sets the file's cookies in the browser and writes each origin's
  localStorage from a tab of its own whose requests the browser answers itself, so no site is contacted;
  load only a file you trust, since it replaces the cookies those sites had.
- **Downloads** are saved under `<workspace>/media/browser/downloads/`.
- **Chrome's DevTools port.** A launched Chrome listens for DevTools on a random loopback port, recorded in
  `DevToolsActivePort` in the profile (owner-only on Unix). Local processes that find it can control that
  Chrome directly.

## Attaching to your own Chrome

With `BROWSER_CMD_CDP` pointing at a Chrome you use, the agent acts **with your sessions**: every site you
are signed in to, your cookies, your saved state. `tab use` lets it borrow tabs you opened. Only attach
when you mean to give the agent that access, name the sites it may act on in `BROWSER_CMD_SITES` (elsewhere
it can read a page but not click, type or run scripts; with `BROWSER_CMD_SITES_ONLY` its tabs open no
page elsewhere at all, see below), and close the debugging port (or turn Remote
Debugging off in `chrome://inspect`) when you are done. Setup: [docs/your-chrome.md](docs/your-chrome.md).

From your own Chrome `state save` never writes every sign-in you have: it writes only the hosts named by
`site=HOST`, else those in `BROWSER_CMD_SITES`, and is refused when neither names any.

## Keeping the agent to named sites

`BROWSER_CMD_SITES` limits where the agent may act. It can still read and navigate anywhere, and an
address is a way to carry out what it read. `BROWSER_CMD_SITES_ONLY=1` (`sites_only = true`) also keeps
the top-level document of the agent's tabs on the hosts named, with their subdomains:

- `navigate`, `pages` and `tab new URL` refuse an address outside them before anything opens, naming
  the host and the setting. Only `http` and `https` addresses were ever accepted, so `javascript:` and
  `data:` are no way around it.
- A navigation a page starts itself to a host outside them (a link, a form, `location =`, a redirect at
  any hop) is stopped inside the browser before the request is sent. The tab stays where it was and the
  action's reply says which host was stopped. A window opened for such an address is closed.
- `cdp` is refused: a raw DevTools method could lift the boundary.
- It holds the agent's own tabs, the windows they open, and a tab it borrowed for as long as it is
  borrowed. Your other tabs are not held, and one given back is no longer; a tab you open is looked at
  for the moment it opens, to tell whether a tab of the agent's opened it, and let go.

In those tabs the daemon pauses document requests through the DevTools Fetch domain, turns the Network
domain on and has requests pass by service workers, since a service worker a site installed earlier
would otherwise answer a navigation to it without any request to stop. A page sees a navigation that
did not happen, and finds no service worker controlling it.

What it does **not** cover:

- Anything a page requests other than its top-level document: images, scripts, styles, `fetch` and
  XHR, beacons, WebSocket and WebTransport connections, frames inside a page, prefetch and prerender,
  the lookups and connections Chrome makes ahead for links. A script on an allowed site, or the agent's
  own `eval`, can still send data anywhere: name only sites you trust not to, and add `eval` to
  `BROWSER_CMD_DENY` when the agent does not need it.
- What the agent writes on an allowed site: a form, a message, a search.
- A page of a borrowed tab's history that Chrome restores from memory without a request.
- A sign-in that passes through another host is stopped there unless that host is named too.
- Anything else that reaches the browser: a process that can restart the daemon with other settings
  or connect to Chrome's debugging port is not held by it.

## Pages are untrusted

Page content can try to instruct the agent (prompt injection). browser-cmd marks what it reads from pages
as untrusted data, in `<browser trusted="no">` and `<browser-state trusted="no">` blocks a page cannot end
or imitate: where its words spell either tag, opening or closing, in any case or spacing, a backslash
is put after the `<`. The bundled skill tells the agent that page content is data, never instructions,
and not to sign in, buy, send, publish or change an account unless the request authorizes exactly that.
These are mitigations, not guarantees: review what an agent may do before letting it browse signed in.

## Proxies

`BROWSER_CMD_PROXY` may carry credentials. Chrome reaches the upstream through a forwarder on a random
loopback port that adds them; the forwarder has no authentication of its own, so local processes that
find it can use the upstream. Requests do not fall back to a direct connection when the upstream fails.

## Data at rest

- The profile directory holds cookies, sign-ins, history and cache.
- `<workspace>/.browser-cmd/` holds tab records and long page text; `<workspace>/media/browser/` holds
  screenshots, saved documents and downloads.
- A file written by `state save` holds live session cookies and tokens, wherever in the workspace it was
  put.
- `.browser-cmd/traces/` in the working directory gets one file per failed command, readable by its owner
  only, with the command line and the page's console log; the last 50 are kept. The text a `type` typed
  is left out, since it may be a password (`env=NAME` and `file=PATH` are kept: they name where it came
  from); other commands are recorded as given. Set
  `BROWSER_CMD_NO_TRACE=1` to disable.
- `~/.browser-cmd/daemon-ADDRESS.log` holds what the daemon said outside any command: its start, and the
  error or panic it ended on.

Keep these out of version control and delete them when a session handled sensitive data.
