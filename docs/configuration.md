# Configuration

browser-cmd needs no configuration: it finds Google Chrome, starts a daemon on first use and keeps a
profile under `~/.browser-cmd`. Everything below is optional.

## Config files

Every setting below can be written once instead of exported each time, in `~/.browser-cmd/config.toml`
for this machine and in `<workspace>/.browser-cmd/config.toml` for one project (the workspace is the git
work tree around the working directory, else the directory itself). The keys are the variable names
without `BROWSER_CMD_`, lowercased; the workspace file overrides the home file, and an environment
variable overrides both.

```toml
# ~/.browser-cmd/config.toml
chrome = "mine"                  # work in the Chrome I am signed in to (see your-chrome.md)
sites = "mail.google.com, github.com"
sites_only = true                # and its tabs open no page anywhere else
deny = "eval, cdp, upload"       # commands the daemon refuses
follow = true                    # bring the tab the agent turns to forward, to watch it work
headless = false                 # a browser with a window; headless without this line
```

The files are flat `key = value` lines with `#` comments, strings quoted; tables and arrays are not
read. A malformed file is an error for every command, never a silent default.

## Environment variables

All variables are read strictly: blank counts as unset, and a value that does not parse is an error,
never a silent default. Yes/no values accept `1`, `true`, `yes`, `on` and `0`, `false`, `no`, `off`.

The daemon reads the browser settings once, when it starts, from the environment and config files of
the command that started it. To change them, run `browser-cmd restart`: the daemon stops, its Chrome
closes gracefully, and a new daemon starts with the current settings.

### Browser (read by the daemon)

| Variable | Default | Effect |
| --- | --- | --- |
| `BROWSER_CMD_PROFILE` | `~/.browser-cmd/browser/default` | Chrome's user data directory: cookies, sign-ins and history a site remembers. Created with owner-only permissions on Unix. |
| `BROWSER_CMD_CHROME` | `own` | `own`: browser-cmd's own Chrome, launched on its profile (or the one `BROWSER_CMD_CDP` names). `mine`: the Chrome you use every day, through the Remote Debugging switch in `chrome://inspect` (Chrome 144 or later); Chrome asks you to allow the connection, and the agent's tabs then open in windows of their own behind yours. Its daemon listens on `127.0.0.1:7789` by default, beside the one for `own`. Setup: [your-chrome.md](your-chrome.md). |
| `BROWSER_CMD_SITES` | all | Comma-separated hosts, with their subdomains, the agent may act on. On a page elsewhere it can read, navigate and scroll, but `click`, `type`, `press`, `select`, `choose`, `drag`, `upload`, `eval` and `cdp` are refused with the host named. `state save` and `state load` are held to these hosts, and on your own Chrome `state save` needs them or `site=HOST`. |
| `BROWSER_CMD_SITES_ONLY` | no | Yes/no; needs `BROWSER_CMD_SITES`. The agent's tabs load no top-level document from a host outside the sites named: `navigate`, `pages` and `tab new URL` refuse such an address before anything opens, and a navigation the page starts itself (a link, a form, a script, a redirect, a new window) is stopped before the request leaves, the tab left where it was and the action's reply saying so. `cdp` is refused, since it could lift this. In those tabs it turns on the DevTools Fetch and Network domains and passes by service workers. It does not cover what a page fetches for itself; what it covers and what it does not is in [SECURITY.md](../SECURITY.md#keeping-the-agent-to-named-sites). |
| `BROWSER_CMD_DENY` | none | Comma-separated commands the daemon refuses, such as `eval, cdp, upload`: each answers that the daemon refuses it and names this setting, and nothing is done in the browser. A name that is not a command the daemon runs (`browser-cmd --help` lists them; `back` and `forward` are `navigate`) is an error at startup. The daemon reads it when it starts, so setting the variable on a later command changes nothing; it is changed here or in a config file and applied with `browser-cmd restart`. `batch` sends its lines one by one, so a refused line stops the batch there, with the lines before it done. |
| `BROWSER_CMD_FOLLOW` | no | Yes/no: in a headed browser, `tab switch`, `tab use` and the screenshots of `tab check` bring the tab's window, and the browser with it, to the front, to watch the agent work; it takes your focus each time. Off, nothing is brought forward: every tab of the agent has a window of its own behind your windows, shown and running there, and the one the agent works in is the one page told it has the focus, as the page in front of a person is. Headless there is nothing to show, and tabs are brought to the front freely. |
| `BROWSER_CMD_CDP` | unset | Attach to a running Chrome instead of launching one: its `http://HOST:PORT` DevTools endpoint (preferred: it survives a Chrome restart) or a `ws://` debugger URL. Nothing is launched, overridden or closed, and the launch settings below have no effect. Setup: [your-chrome.md](your-chrome.md). `https://` and `wss://` reach a browser on another machine or a cloud browser over TLS; its query string is never printed. See [remote-browser.md](remote-browser.md). |
| `BROWSER_CMD_CDP_HEADERS` | none | Request headers sent when connecting to `BROWSER_CMD_CDP`, for a service that takes its key in a header: `Name: value` entries separated by `;`, as in `Authorization: Bearer KEY; X-Project: NAME`. Needs `BROWSER_CMD_CDP`. The values are never printed. See [remote-browser.md](remote-browser.md). |
| `BROWSER_CMD_EXECUTABLE` | discovered | The Chrome binary to launch. Without it, browser-cmd looks for stable Google Chrome in the standard install locations, then on `PATH`, then (macOS) via Spotlight; Chromium, Beta, Dev, Canary and Chrome for Testing are not picked. |
| `BROWSER_CMD_HEADLESS` | yes | Yes/no. Headless, no window opens on your desktop. Set it to no and `restart` for a browser with a window: to watch the agent, for `tab show`, or for a site that checks. A page can tell a headless browser from one with a window: it refuses a permission request at once, `print()` and fullscreen do nothing a window does, and a sandboxed frame or a shared or service worker can name it headless. A headed browser needs a display (a virtual one on a server). |
| `BROWSER_CMD_NO_SANDBOX` | no | Yes/no: pass `--no-sandbox`, for containers that cannot run Chrome's sandbox. |
| `BROWSER_CMD_ARGS` | none | Extra Chrome flags, split on whitespace, added after browser-cmd's own. |
| `BROWSER_CMD_WINDOW` | `1440,900` | `WIDTH,HEIGHT` of the headless window in CSS pixels. The screen around it is a laptop's on macOS (1512×982 at 2x) and a desktop's elsewhere (1920×1080); a headed browser has the real one. |
| `BROWSER_CMD_LANGUAGE` | `en-US,en` | Comma-separated language tags for `Accept-Language` and `navigator.languages`. |
| `BROWSER_CMD_TIMEZONE` | the machine's | IANA zone (such as `Europe/Berlin`) Chrome runs in, passed to Chrome as `TZ`. |
| `BROWSER_CMD_PROXY` | none | Upstream proxy: `http://[user:pass@]host[:port]` or `socks5://[user:pass@]host[:port]` (`socks://` is the same; `socks5h://` is refused because names are resolved locally). Chrome reaches it through a forwarder on a loopback port, which adds the credentials; QUIC and non-proxied WebRTC UDP are disabled, and autoplay needs a user gesture. If the upstream fails, requests fail rather than going direct. |
| `BROWSER_CMD_PROXY_HOSTS` | all hosts | Comma-separated hosts that go through the proxy, with their subdomains; everything else goes direct. Requires `BROWSER_CMD_PROXY`. |
| `BROWSER_CMD_DIALOGS` | `alerts` | How JavaScript dialogs are answered: `alerts` accepts alerts and dismisses confirms, prompts and leave-page questions; `accept` accepts all; `dismiss` dismisses all. |
| `BROWSER_CMD_PACE` | `1` | Multiplier on the human pauses between pointer and keyboard steps, from `0` (no pauses, no wandering pointer) to `100`. At `1` the hand moves, types and reads at a person's tempo; below it, faster than one, which a page that times input can tell. |
| `BROWSER_CMD_NETWORK` | no | Yes/no: every tab keeps its data responses from its first request, for `network`. Otherwise a tab records from its first `network` command on. Enables the DevTools Network domain. |
| `BROWSER_CMD_NETWORK_NOTES` | no | Yes/no: report requests the page made and did not get. Enables the DevTools Network domain. |
| `BROWSER_CMD_CANVAS_TEXT` | no | Yes/no: record the text pages draw on 2D canvases, so the page state can say it. Wraps the page's canvas functions, which a page can detect. |
| `BROWSER_CMD_AWARENESS` | yes | Yes/no: tell the agent when it is repeating itself or making no progress. |

### Daemon and client

| Variable | Default | Effect |
| --- | --- | --- |
| `BROWSER_CMD_ADDR` | the default daemon's | `HOST:PORT` of the daemon, for both the client and `--serve` without an address. A client only starts a daemon itself on a loopback address. Unset, there is one default daemon for each user (beside `daemon-mine` under `BROWSER_CMD_CHROME=mine` and `daemon-cdp-*` under `BROWSER_CMD_CDP`): `own` listens on `127.0.0.1:7788` (`127.0.0.1:7789` for `mine`) when free and any free loopback port otherwise, writing where to `~/.browser-cmd/<slot>.addr`. Each `cdp` address has a daemon of its own, so `restart` and `stop` also stop the one this workspace started for an address it has since changed. |
| `BROWSER_CMD_SESSION` | one per workspace | Session name. A leading `--session NAME` overrides this for one command or batch. By default every command in the same workspace shares one session (its tabs and refs); a name gives two callers in one workspace separate sessions. |
| `BROWSER_CMD_ISOLATED` | no | Yes/no: the session keeps cookies of its own. Every tab it opens lives in a browser context that belongs to the session alone, so its cookies, localStorage and cache are not the profile's and not another session's, and end with the session. Each command reads it and sends it to the daemon; a session is isolated or not from its first command. See [A session with cookies of its own](#a-session-with-cookies-of-its-own). |
| `BROWSER_CMD_WORKSPACE` | git work tree, else the working directory | The workspace root: what the default session is named after, and, for the daemon, where its files go (see below). |
| `BROWSER_CMD_RPC_TOKEN` | one the daemon makes | Bearer token the client sends and the daemon requires. A loopback daemon without one makes its own and keeps it in `~/.browser-cmd/<slot>.token` (or `daemon-ADDRESS.token` when `BROWSER_CMD_ADDR` is set), readable by its user only, and removes it on clean shutdown. Required for a daemon listening off loopback. Visible ASCII only. |
| `BROWSER_CMD_RPC_SECS` | `600` | Client-side deadline for one command, in seconds. The daemon also answers each request within 100 seconds (or this value, if lower) and reports the outcome as unknown when a command runs longer. |
| `BROWSER_CMD_IDLE_SECS` | `7200` | How long a session may sit unused before the daemon lets it go. |
| `BROWSER_CMD_STOP_IDLE_SECS` | `900` headless, else never | The daemon stops, closing its Chrome, after this long without a command; the next command starts it again, and `tab restore` reopens the kept tabs. Unset, a headless Chrome of browser-cmd's own stops after 15 minutes: nobody reads it, and while it runs, opening Google Chrome on macOS brings up its menu bar with no window instead of your Chrome. A browser with a window or your own Chrome (`mine`) never stops by itself, since you may be reading its tabs. `0` never stops. |
| `BROWSER_CMD_NO_SPAWN` | no | Yes/no: never start a daemon or a browser. A command fails if no daemon answers, and `--serve` refuses to run. For sandboxes where the browser belongs to someone else. |
| `BROWSER_CMD_BRIEF` | no | Yes/no: print one line for each action that worked, as `--brief` does. |
| `BROWSER_CMD_JSON` | no | Yes/no: print one JSON object on stdout for every invocation, as `--json` does; see [JSON output](commands.md#json-output). |
| `BROWSER_CMD_NO_TRACE` | no | Yes/no: do not write failure traces. |

### Other variables

- `TZ`: `browser-cmd status` prints the local date and time zone from `BROWSER_CMD_TIMEZONE`, else `TZ`,
  else the zone `/etc/localtime` links to.
- `HOME`: the daemon's home directory is `$HOME/.browser-cmd` (the current directory's `.browser-cmd` if
  `HOME` is unset).

## A session with cookies of its own

Sessions on one daemon share one Chrome profile: a sign-in made by one is there for all, and so is a
sign-out, a switched account or a site's rate limit. `BROWSER_CMD_ISOLATED=1` (`isolated = true` in a
config file) gives the session of the command a browser context of its own instead, as an Incognito
window is one: every tab the session opens lives there, with cookies, localStorage and cache no other
session and no tab of the profile sees. Two agents can be signed in to one site as two users.

```sh
BROWSER_CMD_SESSION=buyer BROWSER_CMD_ISOLATED=1 browser-cmd state load buyer.json
BROWSER_CMD_SESSION=buyer BROWSER_CMD_ISOLATED=1 browser-cmd navigate https://shop.example/orders
```

- **From the first command.** The setting belongs to the client, not the daemon, and is read by every
  command. A session is isolated or not from its first one. A later command that says otherwise is not
  run: it answers with the code `session-mismatch`, names the session and says to `close` it or to use
  another `BROWSER_CMD_SESSION`. Tabs are never moved from one context to another. `close` is the one
  command that runs either way. Set it where every command of the agent sees it: the workspace's
  `.browser-cmd/config.toml`, or the agent's environment.
- **Signing in.** An isolated session starts signed out everywhere. `state load FILE` sets a saved
  sign-in in the session's own context and nowhere else; `state save FILE` writes the session's own
  cookies, never the profile's.
- **When it ends.** `close` closes the session's tabs and its context, cookies with them. A session
  let go after `BROWSER_CMD_IDLE_SECS` loses its context and the tabs in it the same way, where a
  session sharing the profile only lets go of tabs that stay open. A kept tab is left open in both
  cases, and its context with it, until a session of the same name, isolated again, closes it.
- **`retry-clean`** opens the page in a fresh context that becomes the session's own: later tabs open
  there, and the context left is closed once no tab of the session is in it. `keep_signin=true`
  carries the site's cookies from the session's context, not from the profile.
- **`tab use`** borrows a tab where it is. A person's tab stays in the context it was opened in, with
  the cookies there, and the answer says so; a tab the session opens from it is in the session's own.
- **After a restart.** The context lives in the browser's memory and ends with the browser.
  `browser-cmd restart`, or a daemon stopped for being unused, closes browser-cmd's own Chrome: the
  session's next command says its context is gone, the session starts with
  none of its cookies, tabs that were not kept are gone, and `tab restore` reopens the kept ones at
  their addresses in the session's new context, signed out. A daemon that finds the browser still
  running, as with a Chrome it attached to, takes the context back with its tabs and cookies. The
  tab records of an isolated session are kept apart from those of a session of the same name that
  shares the profile, so neither takes back the other's tabs.
- **What stays the browser's.** The proxy, the user agent and client hints, the screen, the time zone
  and the downloads folder are those of every tab. The list of languages is not always: Chrome
  builds it for such a context from the first language named and its own, so with the default
  `en-US,en` it is the same, while on an English Chrome `fr-FR,fr` is presented as
  `fr-FR,fr,en-US,en` and `en-GB,en,fr` as `en-GB,en-US,en`, in `navigator.languages` and in
  `Accept-Language`. Extensions do not run there unless they are allowed in Incognito.
- **In your own Chrome** it is an Incognito-like window of its own behind yours, without your
  sign-ins; see [your-chrome.md](your-chrome.md#what-happens-in-your-chrome).

## What is typed, and how

`type` presses a key for every character a US keyboard has, held as a finger holds it and with Shift
for capitals and symbols, so a page sees `keydown`, `keypress`, `input` and `keyup` for each. Any other
character — Cyrillic, an accented letter, an emoji — is inserted as text, which a page sees as `input`
without key events, the way it sees a paste or an input method. Both reach every field; a page that
watches for keystrokes sees the difference.

## Files

| Path | What is there |
| --- | --- |
| `~/.browser-cmd/browser/default/` | The default Chrome profile, plus `browser-cmd-launch`, the command line it was started with (a Chrome left running on the profile is reused only if it matches). |
| `<workspace>/.browser-cmd/` | Session tab records (`tabs-*.json`; an isolated session's apart from the shared one's of that name), long text and network bodies saved whole (`text-NNNN.txt`, …); the newest 200 of each kind are kept. |
| `<workspace>/media/browser/` | Screenshots and saved documents (such as PDFs). |
| `<workspace>/media/browser/downloads/` | Files the page downloads. |
| `./.browser-cmd/used` | An empty marker that browser-cmd ran a command in this directory. |
| `./.browser-cmd/traces/` | A trace per failed command (the command without what `type` typed, the error and the browser log), in the directory the command ran in; the last 50 are kept. |
| `~/.browser-cmd/daemon.log`, `daemon-ADDRESS.log` | What the default daemon, or the one at that address, said outside any command: its start, and the error or panic it ended on. Started over once it passes 1 MB. |
| `~/.browser-cmd/daemon.addr`, `daemon.lock`, `daemon.token` | Where the default daemon listens, the lock it holds while it does, and its bearer token: an address is believed only while its lock is held, so one left by a daemon that died is ignored (`daemon-mine.*` for your Chrome, `daemon-cdp-*.*` for `BROWSER_CMD_CDP`, with a `.workspace` that names the workspace which started it). |

`<workspace>` is the workspace of the directory the daemon was started from. A daemon started by a
command in one project and then used from another keeps writing to the first one's workspace; give each
project its own `BROWSER_CMD_ADDR` when that matters, and with it its own `BROWSER_CMD_PROFILE`: a
profile belongs to one daemon at a time, and a second daemon started on it says so. `upload` only accepts files inside the workspace.

Add `.browser-cmd/` (and `media/browser/` if you do not want screenshots tracked) to your `.gitignore`.
