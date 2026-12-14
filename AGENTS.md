# Working on browser-cmd

browser-cmd is one Rust binary (`crates/browser-cmd`) plus the agent skill that teaches an agent to use it
(`skills/browser-cmd/SKILL.md`, installed by the installers for every coding agent they find, and shipped
through the manifests at the repository root).

## Build and check

```sh
cargo build --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked          # no Chrome needed
```

Tests that drive a real Chrome on local fixtures are `#[ignore]`d. Run them only on a machine with Google
Chrome, headless, with a fresh profile:

```sh
BROWSER_CMD_HEADLESS=1 cargo test --workspace --locked -- --include-ignored --skip public_
```

`public_detection_*` tests visit public third-party sites; never run them in CI or by default.

## Layout

- `crates/browser-cmd/src/` by layer; [ARCHITECTURE.md](ARCHITECTURE.md) says what each owns.
  `tests/layers.rs` fails the build when a module uses a layer above its own, and `tests/cdp_boundary.rs`
  when a CDP method is sent outside the module that owns it.
- `crates/browser-cmd/src/api/command.rs` is the one command catalogue: `--help`, argument parsing and
  dispatch all read it. [docs/commands.md](docs/commands.md) is generated from its help text.
- `crates/browser-cmd/src/tests/` real-Chrome tests; `crates/browser-cmd/tests/` tests of the built binary.
- `skills/` the agent skill. The repository root is the plugin every host installs: `.claude-plugin/`
  (Claude Code, and its marketplace), `plugin.json` and `.agents/plugins/marketplace.json` (Codex, Hermes,
  Goose), `gemini-extension.json` (Gemini CLI), `package.json` (npm and Pi).
- `npm/` the npm launcher and the script that makes one package per platform from the release archives.
- `docs/` user documentation; `install.sh` and `install.ps1` the installers; `.github/workflows/` CI and releases.

## Branches

- `main` holds releases only: every commit on it is a released, tagged version, and the installers and the
  README's install line read from it. Nothing is committed to `main` directly.
- `develop` is where work lands. A change is a branch off `develop` (`improve/…`, `fix/…`) merged back into
  it once the checks above pass.
- A release is `develop` merged into `main` with the version bumped and tagged `vX.Y.Z`; the tag starts the
  release workflow.

## Conventions

- Minimal code: the fewest lines that do the job. Remove dead code; do not comment it out.
- One file, one responsibility. Composition over inheritance.
- Unit tests sit beside their code; test names say the behaviour they check.
- Every `BROWSER_CMD_*` variable is read through `src/env.rs`, strictly: a value that does not parse is an
  error. A new one is listed in [docs/configuration.md](docs/configuration.md).
- A new or changed command updates its `about` text, then `docs/commands.md`, and the skill if an agent
  needs to know.
- The crate version in `Cargo.toml` and the version in every manifest move together; CI checks it.

## The command API changes only after a run

What an agent sees of browser-cmd — a command's name, arguments and help text, the text a command prints,
the skill — was arrived at by reading traces of agents at work, and each form it accepts is one they
already wrote. So:

- No command is added, removed or renamed, no argument or output changed, and no existing syntax given a
  second meaning, on the strength of a request, a competitor's feature list or an idea alone.
- A change to it starts from traces: how agents already try to do the thing, and what they write.
- It lands only after a run on the validation tasks with the change, set beside a run without it, and
  after the traces of both were read, not only the scores compared. If those tasks do not exercise the
  change, tasks that do are collected first and run.
- Settings that are off by default, flags for programs (`--json`) and what happens around the commands
  (installing, packaging, the daemon) are held to the same run when they change what an agent reads,
  `--help` included.

## Browser hygiene

Close only what you started. Use a fresh profile (`BROWSER_CMD_PROFILE`), an explicit session and a
separate daemon address (`BROWSER_CMD_ADDR`) for browser checks. Never attach to or kill a personal
Chrome, and never read browser profiles or credentials.
