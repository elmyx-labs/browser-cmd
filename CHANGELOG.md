# Changelog

## Unreleased

- Each `cdp` address has a daemon of its own (`~/.browser-cmd/daemon-cdp-*`), on any free port: a
  workspace whose config names a `cdp` no longer takes over the default daemon the other workspaces use.
  `restart` and `stop` also stop the daemon the workspace left on an address it has since changed, and say
  `daemon: stopped at …, left from another cdp address`.
- An error about `cdp`, and `doctor`, say where the setting came from: `BROWSER_CMD_CDP`, or the config
  file and line (`…/.browser-cmd/config.toml:1 (cdp)`).
- A person's Chrome that was restarted is found at its new port without `browser-cmd restart`.
- The token a daemon makes for itself is kept in `~/.browser-cmd/<slot>.token` and removed when the daemon
  stops; it was a file for each port the daemon ever had.
- The skill and `docs/your-chrome.md` have an agent reach a person's Chrome for one task with
  `BROWSER_CMD_CHROME=mine` before each command, not by writing `chrome = "mine"` into the workspace's
  config, which later sessions there inherited.
- A challenge page caught while it reloads itself is looked at again and named: `navigate` answers
  `Still behind a Cloudflare challenge …`; it answered a plain `Navigated.` over the challenge's empty page.

## 0.3.1

- `click` on a link the page lets the pointer pass through (`pointer-events: none`), laid over a row whose
  text takes the click, clicks the row: a Google Flights result is picked by its link, which was refused as
  covered by the row's text.
- An action whose page closes its tab a moment later, while the page settles, ends on the tab the session
  was on before and says `This tab closed; switched to …`; it failed with `Session with given id not found`.

## 0.3.0

Commands that reach what they were aimed at, and say so when they did not.

- `browser-cmd --session NAME COMMAND` selects a session for one command or batch.
- A `click` that closes its own tab is no longer refused when the browser does not answer the release that
  closed it ("Session with given id not found", or an outcome unknown after 20 s): the tab being gone is the
  answer, and the reply says the tab closed and where the session is now.
- On Windows the command that starts the daemon no longer hands it the pipes its caller reads: a program
  that captured the output waited until the daemon stopped, 15 minutes later or never.
- When a name fits several controls, the refusal keeps their refs even when a text search also
  finds multiple matches. If a scroll text search misses a panel name followed by a direction
  and a distance, it suggests the wheel command for the unique matching ref.
- `network` accepts a leading query fragment containing `=` as an address filter. Its options
  `find=`, `body=` and `max_bytes=` keep their meanings.
- `choose` skips decorative rows without shifting the click to a different option, refuses
  duplicate exact matches and stops sending keys when the list has closed. A row whose text
  changed after ranking is checked again before returning a ref or sending input.
- `pages` retries a read once if the document changes during capture, without repeating navigation.
- `state load` validates cookie and local storage records before applying them and checks the
  restored cookie values. A malformed record can no longer silently store the word undefined.
- A click can reach a clipped radio through its own label. A drag between matching handles in
  a sortable list crosses the target midpoint in the direction of travel.
- A headless browser no longer leaves a site's service worker held when the browser starts it again: a
  navigation that goes through the worker (a loaded Google Maps opened at another of its addresses) was
  refused with "did not start answering" in 0.2.0. A service or shared worker has one session, the
  browser's, and is let go again each time it starts.
- Looking for a CAPTCHA's checkbox no longer waits out a browser call's whole patience on a page whose
  document the browser will not hand over: a navigation, `back` or click that lands on some Google results
  pages took 20 s and more, and takes 2 to 5 s.
- `retry-clean` on a blank tab reopens the address that went unanswered: the one a navigation there got no
  answer from, or the page shown by the tab it took over from when that one was closed for not answering.
  It was refused with "browser navigation accepts only http and https, not about".
- `type` and `choose` put the text into the field that took the focus when the named combobox, searchbox or
  textbox was clicked: the field of a dialog it opens (Google Flights' "Where from?"), the input it reveals
  or wraps (Google Maps). `choose` picks from that field's list once it answers what was typed, not from the
  list the dialog opened with. They were refused with "the keys did not reach it" or "not an input";
  anything else that takes no text is refused as before, without a click.
- `choose` recognizes a committed label when the field changes and the list closes, even if the
  suggestion included a longer description.
- A name the page writes with non-breaking or narrow spaces ("36 mo." with U+00A0 in it) is found when typed
  with ordinary ones: by `click`, `type` and the other actions that take a name, by `select` for an option
  and by `scroll TEXT`.
- A stylesheet or script set inside a control without a role is no longer read as its name: `click "All"` on a
  Google consent page listed CSS source among the things the name matched.
- `click` aims once more at a target the page moved while the pointer was on its way (a Google Maps list
  loading rows above it), and says "the target moved before the click landed" only when it is gone from
  under the pointer the second time too.
- An action by ref no longer fails with "document changed during capture" because a frame of the page
  attached or loaded while it was aiming (a game in a frame, right after `navigate`): it aims once more when
  the ref's own document still stands, and never after the press.
- A click on an empty row link can use an exposed point on the link itself. Overlying text
  is accepted only when the row handles the click and neither branch intercepts it.
- A button inside a closed shadow root whose host has no box (a newsletter pop-up) is no longer refused as
  covered by a node "0x0". A layer inside the shadow root is a cover as before, and so is an empty node
  whose pseudo-element paints over a control (a backdrop, the thumb over Booking's price slider).
- `scroll down 500` scrolls 500 px, as `scroll down amount=500` does: a number after the direction was
  dropped and the page scrolled the default 700 px. A number alone is still text to scroll to.
- An `eval` line in a `batch` hands the page its expression as written: `eval document.querySelector('h1').id`
  lost its quotes to the line's splitting and failed in the page. Expressions starting with a quote, `-`
  and the `--raw` and `--brief` flags read as before.
- An action's reply prints a control whose state changed, marked `[changed]`: a checkbox ticked, a button
  enabled, a tab selected or a menu expanded changed no value, so the reply counted them unchanged and a
  `snapshot` was needed to see them.

Getting browser-cmd, and giving it to an agent.

- `npm install -g @elmyx-labs/browser-cmd` (and `npx`) installs the release binary for the platform;
  `cargo install --locked browser-cmd` builds it from crates.io.
- The skill is `skills/browser-cmd/SKILL.md` at the repository root, where `npx skills add
  elmyx-labs/browser-cmd` and every host's plugin format look for it. The repository is a plugin for Claude
  Code, Codex, Hermes and Goose, an extension for Gemini CLI and a package for Pi.
- The installers also give the skill to Gemini CLI, opencode, Goose and Hermes when they are installed.

What a person signed in to.

- `state save FILE` writes the browser's cookies and the localStorage of the session's open tabs to a file
  in the workspace, in Playwright's storageState format (owner-only on Unix, inherited directory permissions on Windows).
  `state load FILE` puts them back, so a sign-in made once in a window or in your own Chrome is there headless, on another
  machine or profile. `site=HOST` holds either to named hosts, and from your own Chrome only named hosts, or
  those in `BROWSER_CMD_SITES`, are ever written.
- `BROWSER_CMD_ISOLATED=1` gives each session its own browser context and cookies.
- Remote connections accept HTTPS and WSS endpoints with optional request headers.
  See [Remote browsers](docs/remote-browser.md).

Where the agent may go, and what it may run.

- `BROWSER_CMD_SITES_ONLY` keeps the agent's tabs on the sites named in `BROWSER_CMD_SITES`: an address
  outside them is refused, and a link, form, script, redirect or new window that leaves is stopped before
  the request is sent and said in the reply. `BROWSER_CMD_DENY` names commands the daemon refuses.
- A page that writes `<browser-state>` or `</browser>` in any case or spacing no longer reads as a block of
  ours.
- In your own Chrome you get five minutes to click Allow and are asked once: the command says at once that
  it is waiting, and a later one joins the wait.

For a program that wraps the CLI.

- `--json`, before the command, or `BROWSER_CMD_JSON=1`, prints one JSON object in place of the
  text: `ok`, the command, the text as `output`, the active tab with its URL and title, every ref of the
  page state as `elements`, the `files` the command saved, and on failure an `error` with a stable `code`
  (`element-not-found`, `site-not-allowed`, `busy`, `daemon-unreachable`, `unacknowledged`, …). `batch`
  answers with one object holding one for each line. Without the flag every command prints what it printed.

## 0.2.0

What surrounds the commands: telling builds apart, releasing, and finding out what went wrong.

- `--version` and the daemon name the commit they were built from, so a daemon left running by an older
  build of the same version is replaced by the next command instead of answering it.
- `doctor` says what a command would run into without starting a browser: the build and where it is, the
  Chrome it would launch, and the daemon.
- `tab show [tN]` puts a tab's window in front of the person, whatever `BROWSER_CMD_FOLLOW` says, for
  the sign-in, second factor or challenge only they can pass; a headless browser says it has no window
  and how to get one.
- A tab that left one browser call unanswered gets a short wait for the next ones until it answers
  again, so a command on a stuck tab ends in about half a minute instead of at the 100 s deadline.
- A command that waited behind another one, or found every session taken, says it was not started and
  why, instead of an unconfirmed outcome.
- A failure trace leaves out what `type` typed, is readable by its owner only, and the last 50 are kept;
  writing it no longer waits on a daemon that did not answer.
- The daemon keeps a log of its start and of the error or panic it ended on, in
  `~/.browser-cmd/daemon-ADDRESS.log`, and a daemon that dies at startup points to it.
- No stable Chrome found: the message names the Chromium, Beta or "for Testing" builds it passed over.
  Chrome leaving over its sandbox: the message names `BROWSER_CMD_NO_SANDBOX`.
- Something that is not browser-cmd on the daemon's port is reported as that, and is no longer asked to
  restart.
- A profile belongs to one daemon at a time: a second daemon started on it says so instead of sharing
  the first one's Chrome and closing it on the way out.
- A loopback daemon requires a token it makes for itself and keeps where only its user reads it, so
  another user of the machine cannot drive it; commands find the token by themselves.
- `stop` stops the daemon and its Chrome. A daemon with a headless Chrome of its own stops by itself once
  unused for 15 minutes: left running, it kept macOS from opening the person's Chrome, which came up as
  a menu bar with no window. `BROWSER_CMD_STOP_IDLE_SECS` sets how long, `0` never; a headed browser or
  the person's own Chrome never stops by itself.
- Long page text and network bodies saved to the workspace keep their newest 200 of each kind, so the
  names never run out.
- Releases run the checks CI runs before building, start each binary once before publishing it, attest
  where each archive was built, and refuse a tag that already has a release. CI runs the real-Chrome
  tests on Linux and macOS on a pinned toolchain, and on Windows to say how far it is: Windows is
  experimental until its downloads are reported and its paths printed one way.

What a page sees of the browser and of the hand on it, measured against an ordinary Chrome on the same
machine and brought to match it.

- Launch: `Notification` and push are there again, Widevine works, a link's `ping` is sent, and a headed
  window no longer carries Chrome's warning bar about an unsupported flag. Chrome's own components are
  updated as in any Chrome, also through a proxy when one is set.
- Headless: a frame from another site and a window a page opens name the same browser as the page from
  their first request, and the virtual screen has a Mac display's colour depth. A sandboxed frame and a
  shared or service worker can still name themselves headless, and a headless browser still answers a
  permission request, `print()` and fullscreen as no window does: for a site that checks, use a headed
  browser.
- Pointer: a pressed button reports a mouse's pressure, a double click has a hand's gap between its two
  presses, travel speeds up and slows down, a press lands near the middle of its target more often than
  near its edge, and an element out of view is scrolled to with the wheel, in the notches a wheel turns in.
- Keyboard: a key is held as long as a finger holds it, a capital or a symbol presses Shift first, every
  key of a US keyboard is typed as a key, and typing starts a moment after the click that focused the
  field.
- A JavaScript dialog is answered after the time it takes to read it, scaled by `BROWSER_CMD_PACE`.
- `upload` clicks a file input a person could click and answers its chooser; an input a page hides is
  handed its file directly, as before.
- A window a page opens takes the focus from the page that opened it at once.

## 0.1.0

First public release.

- `browser-cmd`: a single binary that drives an installed Google Chrome over the DevTools Protocol through
  a warm daemon, with the page as an accessibility tree with refs that stay valid across commands.
- Commands to navigate, click, hover, drag, type, choose and select, press keys, scroll, read text,
  extract rows, read the page's own network data, take screenshots, check evidence, manage tabs, upload
  files, evaluate JavaScript and send raw DevTools calls; `batch` runs several in one call.
- Attach to a running Chrome (`BROWSER_CMD_CDP`), or to the Chrome you are signed in to
  (`BROWSER_CMD_CHROME=mine`, through Chrome's own Remote Debugging switch in `chrome://inspect`), with
  `tab use active` for the tab in front of you; upstream HTTP and SOCKS5 proxies with credentials; and
  per-workspace sessions.
- A headed browser shows a page what a person's browser would: the agent's tabs each have a window of
  their own behind the person's, shown and running there, the one the agent works in is the one told it
  has the focus, and nothing is brought in front of the person unless they ask (`BROWSER_CMD_FOLLOW`).
  Headless, tabs share a window and are brought to the front freely, as before.
- A daemon of another build of browser-cmd is replaced by the next command, not spoken to.
- Settings in `~/.browser-cmd/config.toml` and `<workspace>/.browser-cmd/config.toml` as well as
  `BROWSER_CMD_*` variables; `browser-cmd restart` applies changed settings.
- `BROWSER_CMD_SITES`: the hosts the agent may act on; elsewhere a page is read, not clicked, typed into
  or scripted.
- The browser-cmd agent skill, installed for Claude Code, Codex and Pi by the installer; also a Claude
  Code plugin and a Pi package.
- Prebuilt binaries for Linux and macOS (x86_64, arm64) and Windows (x86_64), and installers for each.
