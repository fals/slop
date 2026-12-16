# slop documentation

This is the index of the user documentation for slop, a minimal coding agent harness
whose only tool is bash. New here? Start with [Getting started](getting-started.md).

| Page | What it covers |
|---|---|
| [Getting started](getting-started.md) | Install, first run, TUI and headless mode |
| [Providers](providers.md) | `claude-cli` (Claude subscription), the Anthropic API, OpenAI-compatible endpoints |
| [Configuration](configuration.md) | Config files and layering, every key, environment variables, `--bare` |
| [TUI](tui.md) | Keys, slash commands, `@file` tags, colors, the status bar |
| [Hooks](hooks.md) | Claude Code compatible hooks: events, decisions, timeouts |
| [Skills](skills.md) | `SKILL.md` format, discovery paths, what goes into the prompt |
| [Control socket](control-socket.md) | The per-session socket, `slop ctl`, the protocol, nested agents |
| [Sessions](sessions.md) | Transcripts, `--continue` and `--resume`, compaction |
| [How it works](how-it-works.md) | The agent loop, running commands, editing files, format errors |
| [Philosophy](philosophy.md) | The fixed core, and how to build an integration on the socket |
| [Benchmarks](benchmarks.md) | slop against Claude Code: results, method, how to rerun |
| [Sandbox](sandbox.md) | Run slop inside a nono sandbox, confined to your project |
| [FAQ](faq.md) | Short answers to common questions |

Also in this directory: the design decisions in [adr/](adr/) and the original brief
for the project in [spec.md](spec.md). To change slop, read
[CONTRIBUTING.md](../CONTRIBUTING.md). To try it in a container, see the
[playground](../playground/README.md).
