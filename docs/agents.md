# Your agent

browser-cmd is a binary and a skill. The binary drives Chrome; the skill is one file,
[`skills/browser-cmd/SKILL.md`](../skills/browser-cmd/SKILL.md), that teaches an agent to use it. The
[installer](../README.md#install) puts both in place for every agent it finds. This page says where each
agent reads the skill, and the other ways to give it one.

| Agent | The installer writes the skill to | Use it |
| --- | --- | --- |
| Claude Code | `~/.claude/skills/browser-cmd` | ask, or `/browser-cmd <task>` |
| Codex | `~/.agents/skills/browser-cmd` | ask, or mention `$browser-cmd` |
| Gemini CLI | `~/.agents/skills/browser-cmd` | ask |
| opencode | `~/.agents/skills/browser-cmd` | ask |
| Pi | `~/.agents/skills/browser-cmd` | ask, or `/skill:browser-cmd <task>` |
| Goose | `~/.agents/skills/browser-cmd` | ask |
| Hermes | `~/.hermes/skills/browser-cmd` | ask |

An agent that was running during the install sees the skill in its next session; Claude Code takes it at
once with `/reload-skills`, Pi with `/reload`.

## Without the installer

With the binary on `PATH` (from npm, cargo or a release archive), the skill alone comes from:

```sh
npx skills add elmyx-labs/browser-cmd
```

It asks which agents to install for. For one project, copy `skills/browser-cmd/SKILL.md` to
`.agents/skills/browser-cmd/SKILL.md` in it (`.claude/skills/browser-cmd/SKILL.md` for Claude Code).

## As a plugin or an extension

The repository is itself the plugin, for setups that manage plugins centrally. The binary still comes
from the installer or a package manager.

Claude Code:

```sh
claude plugin marketplace add elmyx-labs/browser-cmd
claude plugin install browser-cmd@browser-cmd
```

For one session without installing anything, run `claude --plugin-dir path/to/browser-cmd`.

Gemini CLI:

```sh
gemini extensions install https://github.com/elmyx-labs/browser-cmd
```

Pi:

```sh
pi install npm:@elmyx-labs/browser-cmd
```

## In a sandbox

If the agent runs in a sandbox that cannot start Chrome, start the daemon outside it with
`browser-cmd --serve` and give the agent `BROWSER_CMD_NO_SPAWN=1`.
