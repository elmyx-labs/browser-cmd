# A browser that runs somewhere else

browser-cmd can drive a Chrome it did not start and that is not on this machine: a cloud browser that
hands out a DevTools address, or a Chrome on another machine behind a TLS relay. Use it when the
pages must be opened from another network, when this machine cannot run Chrome, or when the browser is
a service you already pay for. The commands, the refs and the page state are the same; what differs is
below.

## The two settings

| Setting | Config key | What it is |
| --- | --- | --- |
| `BROWSER_CMD_CDP` | `cdp` | The browser's DevTools address: a `wss://` (or `ws://`) debugger URL, used as given, or an `https://HOST[:PORT]` (or `http://`) endpoint, which is asked for its debugger URL at `/json/version`. |
| `BROWSER_CMD_CDP_HEADERS` | `cdp_headers` | Request headers sent when connecting, for a service that takes its key in a header: `Name: value` entries separated by `;`. A value is visible ASCII and so cannot itself hold a `;`. Needs `BROWSER_CMD_CDP`. |

```sh
export BROWSER_CMD_CDP="wss://browser.example.com/devtools/browser/SESSION?token=TOKEN"
export BROWSER_CMD_CDP_HEADERS="Authorization: Bearer KEY; X-Project: NAME"   # only if the service asks for headers
browser-cmd navigate https://example.org
```

or once, in a config file:

```toml
cdp = "https://chrome.internal.example.com:9443"
cdp_headers = "Authorization: Bearer KEY"
```

The daemon reads both when it starts: after changing either, run `browser-cmd restart`. It also stops
the daemon still connected to the address this workspace used before.

- `https://` and `wss://` are TLS, checked against the certificate authorities this machine trusts. For
  a relay with a certificate of your own authority, name that authority's PEM file in `SSL_CERT_FILE`
  for the command that starts the daemon.
- With an `https://` endpoint the query string and the headers go on the `/json/version` request and
  on the WebSocket after it, and a `ws://` debugger URL the Chrome behind the relay names for itself is
  taken as that path on the relay's own address. The endpoint is a host and port; a path in it is not
  used.
- A `wss://` address names one session. When the service ends that session, start a new one, set its
  address and `restart`.
- The header values, the query string of the address, and a user and password in it are credentials:
  `doctor`, errors, traces and the daemon log show the address without them (`wss://host/path?…`) and
  never show the headers. They are in the environment or the config file you put them in; keep that
  file out of version control. Over `http://` or `ws://` to another machine they cross the network in
  the clear.

## What is different on a remote browser

browser-cmd counts the browser as remote when the host in `BROWSER_CMD_CDP` is not `localhost` or a
loopback address. A remote browser reached through a tunnel on `127.0.0.1` therefore counts as local,
and `upload` will then hand it a path it cannot read.

- `upload` is refused, and says so: it hands Chrome the path of a file, and the remote machine does not
  have this machine's files.
- Downloads stay on the remote machine, wherever that browser keeps them. browser-cmd neither moves
  them here nor reports them, as with any Chrome it attaches to; fetching them is the service's.
- Screenshots, saved documents, `text`, `network` bodies and `state save` and `state load` work: their
  data travels over the DevTools connection and the files are written and read on this machine.
- Nothing is launched, reconfigured or closed, as with any Chrome attached to: `BROWSER_CMD_PROXY`,
  `BROWSER_CMD_PROFILE`, `BROWSER_CMD_HEADLESS`, `BROWSER_CMD_WINDOW`, `BROWSER_CMD_LANGUAGE` and
  `BROWSER_CMD_TIMEZONE` have no effect. The network, proxy, profile and window are whatever the
  service gave that browser.
- `browser-cmd close` closes the session's tabs, and `stop` ends the daemon and its connection; neither
  ends the remote browser. A service that bills by the session needs the session ended there.
- The daemon does not stop by itself while idle, and holds its connection open until it is stopped. Set
  `BROWSER_CMD_STOP_IDLE_SECS` if an open connection is what keeps a paid session alive.
- Each tab opens in a window of its own, as in any Chrome attached to. `BROWSER_CMD_FOLLOW` only
  matters to whoever watches that browser's screen.
- Every command is a round trip to the remote machine, so each takes longer than on a local browser.
