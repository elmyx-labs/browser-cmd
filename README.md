<p align="center">
  <img alt="browser-cmd" src="docs/assets/logo.svg" width="420">
</p>

<p align="center">
  <strong>A real Chrome for AI agents, driven from the shell.</strong>
</p>

<p align="center">
  <a href="https://github.com/elmyx-labs/browser-cmd/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/elmyx-labs/browser-cmd/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/elmyx-labs/browser-cmd/releases"><img alt="Release" src="https://img.shields.io/github/v/release/elmyx-labs/browser-cmd?color=0B0D12&label=release"></a>
  <a href="https://github.com/elmyx-labs/browser-cmd-webvoyager"><img alt="WebVoyager 611/615" src="https://img.shields.io/badge/WebVoyager-611%2F615-0B0D12"></a>
  <a href="https://github.com/elmyx-labs/browser-cmd-bu-bench#results"><img alt="BU Bench V1 96/100" src="https://img.shields.io/badge/BU%20Bench%20V1-96%2F100-0B0D12"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-0B0D12"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#what-it-is-for">What it is for</a> ·
  <a href="docs/agents.md">Your agent</a> ·
  <a href="docs/your-chrome.md">Your Chrome</a> ·
  <a href="docs/commands.md">Commands</a> ·
  <a href="#results">Results</a>
</p>

---

browser-cmd lets a coding agent (Claude Code, Codex, Gemini CLI, opencode, Pi, Hermes, Goose and any other
that runs shell commands) do a task on a real website: in a Chrome of its own, or in the Chrome you are
signed in to, without taking your windows or your focus.

Each command is one browser action and prints the page back as a compact accessibility tree with refs, so
the agent acts by reference instead of guessing selectors or pixels:

```console
$ browser-cmd navigate https://www.apple.com
Navigated.
<browser-state trusted="no">
URL: https://www.apple.com/
Title: Apple
Scroll: 0 of 5071 (top)

- heading "Apple" [level=1]
- link "Store" @ehvj.2
- link "Mac" @ehvj.4
- link "iPhone" @ehvj.8
- button "Search apple.com" @ehvj.24
- heading "MacBook Pro" [level=2]
- link "Learn more, MacBook Pro 14 and 16 inch" @ehvj.26
…
$ browser-cmd click @ehvj.26
```

## Install

One command installs the binary and the browser-cmd skill for every coding agent found on this machine:

```sh
curl -fsSL https://raw.githubusercontent.com/elmyx-labs/browser-cmd/main/install.sh | sh
```

Or with a package manager; `npx skills add` then gives the skill to your agents:

```sh
npm install -g @elmyx-labs/browser-cmd     # or: cargo install --locked browser-cmd
npx skills add elmyx-labs/browser-cmd
```

Then ask your agent for anything that needs a website. [Your agent](docs/agents.md) has the setup for each
one, plugins and extensions included.

**If you are an agent** setting this up: run the installer line above, then tell the person what it
printed (which agents got the skill, and that a session already running may need `/reload-skills` in
Claude Code or `/reload` in Pi before the command appears). From then on any task that needs a website
is yours; the skill tells you how.

The installer verifies the release's SHA-256 checksum and puts `browser-cmd` in `~/.local/bin`
(`BROWSER_CMD_INSTALL_DIR` changes it, `BROWSER_CMD_INSTALL_VERSION=v0.3.0` pins a release,
`--no-skills` installs only the binary). macOS and Linux, x86_64 and arm64. browser-cmd needs **Google
Chrome** (stable) and finds it in the usual install locations or on `PATH`; otherwise set
`BROWSER_CMD_EXECUTABLE`. Google publishes no Chrome for arm64 Linux: there, install Chromium and name it
in `BROWSER_CMD_EXECUTABLE`.

<details>
<summary>Windows, or from source</summary>

Windows is experimental: the commands run, but downloads are not reported yet and paths are printed
with both separators. In PowerShell, the same installer:

```powershell
irm https://raw.githubusercontent.com/elmyx-labs/browser-cmd/main/install.ps1 | iex
```

From source, with Rust 1.89 or newer (the skill is then `skills/browser-cmd/SKILL.md` in this
repository):

```sh
cargo install --locked --git https://github.com/elmyx-labs/browser-cmd browser-cmd
```

</details>

## What it is for

- **Your signed-in Chrome, behind your windows.** One switch in `chrome://inspect` and `chrome = "mine"`
  in a config file, and the agent works in the Chrome you use every day, with your sign-ins, on the sites
  you name. Its tabs open in windows of their own behind yours and nothing takes your focus.
  [Using your own Chrome](docs/your-chrome.md).
- **A site that turns an automated browser away.** A stable Google Chrome that presents itself as an
  ordinary user's browser, with pointer and keyboard at a person's tempo.
- **Every command comes back.** A command answers within about half a minute even on a stuck tab and says
  what it knows: done, not started, or outcome unknown. A headless browser nobody uses stops by itself.
- **The page after every action.** An action prints the full tree on a new page and only what changed on a
  page already shown, a box ticked or a tab selected included, so the agent needs no separate snapshot call
  between steps. A failed action ends with the page as it stands.
- **Signed in once, used anywhere.** `state save` writes a sign-in to a file and `state load` brings it to
  a headless browser on a server or in CI, or to a [browser running elsewhere](docs/remote-browser.md).
- **Kept to the sites you name.** `sites` limits where the agent may act, `sites_only` where its tabs may
  go at all, and `deny` which commands the daemon runs. [Security](SECURITY.md) says what each covers.
- **Several agents at once.** Each workspace gets its own session and tabs on one warm daemon, with no
  flag to pass. `--session NAME` names another, and `isolated` gives each session cookies of its own.
- **Commands at the level of the task.** `choose` for autocompletes, `extract` for rows, `pages` to read a
  dozen URLs in one call, `evidence`, `verify` and kept tabs to show what the agent saw, not just say it.
- **One binary, any agent.** A CLI is the one interface every coding agent already has. No SDK, no MCP
  server, no browser extension. `--json` gives a program that wraps it one object per command.

browser-cmd is built for doing a task on someone else's site. For testing your own frontend, with video
recording, network mocking, device emulation and browsers other than Chrome,
[Playwright CLI](https://github.com/microsoft/playwright-cli) and
[agent-browser](https://github.com/vercel-labs/agent-browser) go further.

## A short session

```sh
browser-cmd navigate https://example.com      # opens the page, prints its state with refs
browser-cmd snapshot full                     # the full readable accessibility tree
browser-cmd click @e4803152.3                 # refs are opaque: copy them whole from the latest state
browser-cmd type @e4803152.5 "hello" submit   # type into a field and press Enter
browser-cmd scroll down 500                   # 500 px; scroll "Reviews" goes to that text
browser-cmd text                              # the rendered page text, bounded
browser-cmd extract fields='{"title":"h2","link":"a@href"}' each=article
browser-cmd verify text="Order placed"        # fails unless the page says it
browser-cmd screenshot                        # saved under media/browser/
browser-cmd state save shop.json              # the sign-in, for state load in another browser
browser-cmd close                             # end the session; the browser stays warm
```

A failed command exits non-zero, repeats its reason on stderr and leaves a trace under
`.browser-cmd/traces/`. `browser-cmd status` says whether the daemon is up, `browser-cmd doctor` what a
command would run into (no Chrome found, a daemon of another build), and `browser-cmd --help` lists
every command.

To upgrade, run the installer again: the next command replaces a running daemon of the older build.
The installer also writes the skill again, so pass `--no-skills` if you have edited yours. To remove browser-cmd, run `browser-cmd stop` (the
daemon's Chrome closes with it), then delete the binary, `~/.browser-cmd` and the
`browser-cmd` folder under `~/.claude/skills`, `~/.agents/skills` and `~/.hermes/skills`.

## Results

### WebVoyager

On the 615-task [WebVoyager](https://github.com/omxyz/webvoyager) benchmark, a Codex gpt-6.1-sol agent using
browser-cmd and its compact skill, with no site-specific prompts:

| Judge | Passed | Score |
| --- | ---: | ---: |
| GPT-5.5 (leaderboard judge) | 611 / 615 | **99.35%** |
| gpt-5.6-sol | 612 / 615 | 99.51% |
| Claude Opus 5.5 | 610 / 615 | 99.19% |
| Gemini 3.8 Flash | 613 / 615 | 99.67% |

Every trajectory, screenshot and verdict, with the method and its limitations, is in
[browser-cmd-webvoyager](https://github.com/elmyx-labs/browser-cmd-webvoyager).

### BU Bench V1

On [BU Bench V1](https://github.com/browser-use/benchmark), 100 live-web tasks across BrowseComp, GAIA,
InteractionTests, OM2W2 and WebBenchREAD, the same agent, with a second model that cannot browse reviewing
its answers.

The same saved run was evaluated by four judges under two protocols:

| Judge | BU prompts | Aside prompt |
| --- | ---: | ---: |
| GPT-5.5 | **96 / 100** | **97 / 100** |
| Gemini 2.5 Flash | 96 / 100 | 96 / 100 |
| gpt-5.6-sol | 94 / 100 | 96 / 100 |
| Claude Opus 5.5 | 89 / 100 | 95 / 100 |

One task whose result came through a site's internal host is counted as failed whatever the judges said.
The same rule applies to both columns. BU prompts receive the final answer and the last ten screenshots;
Aside's prompt evaluates trajectory text without a separate final-result block or screenshots. No browser tasks
were rerun for the additional judging.

All eight sets of per-task verdicts, raw scores, an account of every miss and comparisons with other published
runs are in [browser-cmd-bu-bench](https://github.com/elmyx-labs/browser-cmd-bu-bench).
The [judging report](https://github.com/elmyx-labs/browser-cmd-bu-bench/blob/main/results/reports/20261108-judging-protocols.md)
explains the two protocols and the differences in their scores.

## Documentation

- [Your agent](docs/agents.md) — setup for Claude Code, Codex, Gemini CLI, opencode, Pi, Hermes and Goose
- [Using your own Chrome](docs/your-chrome.md) — attach the agent to a Chrome you signed in to
- [Remote browsers](docs/remote-browser.md) — attach to a browser on another machine or service
- [Commands](docs/commands.md) — every command, argument and output mode
- [Configuration](docs/configuration.md) — `BROWSER_CMD_*` variables and where files go
- [Security](SECURITY.md) — what the daemon exposes and what an agent can reach
- [Measured](docs/measured.md) — timings, leftover processes and output sizes, and how to repeat them
- [Architecture](ARCHITECTURE.md) — the layers of the binary
- [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md) — working on browser-cmd
- [Where Desire Paths Lead](https://bes-dev.com/posts/where-desire-paths-lead/) — how browser-cmd was designed

## License

[Apache-2.0](LICENSE)
