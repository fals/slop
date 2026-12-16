# slop documentation

slop is a minimal coding agent harness written in Rust. Its only tool is bash: the
model replies with one fenced ```` ```bash ```` block, slop runs it, and feeds the
output back. Everything else (files, tests, git, sub-agents, MCP clients) is reached
through the shell.

## Pages

| Page | What it covers |
|---|---|
| [Philosophy](philosophy.md) | The fixed core, and why integrations go through the socket |
| [Getting started](getting-started.md) | Install, first run, TUI vs headless `-p`, the playground container |
| [Providers](providers.md) | `claude-cli` (Claude subscription), `anthropic` API, OpenAI-compatible proxies |
| [Configuration](configuration.md) | Config files and layering, every key, env vars, `--bare` |
| [TUI](tui.md) | Keys, slash commands, `@file` tags, colors, the status bar |
| [Hooks](hooks.md) | Claude Code compatible hooks: events, decisions, timeouts |
| [Skills](skills.md) | `SKILL.md` format, discovery paths, progressive disclosure |
| [Control socket](control-socket.md) | Per-session socket, NDJSON protocol, `slop ctl`, nested agents |
| [Sessions](sessions.md) | Transcripts, `--continue` / `--resume`, compaction |
| [How it works](how-it-works.md) | The agent loop, output handling, format errors |
| [Benchmarks](benchmarks.md) | What `bench/` measures and how to run it |
| [FAQ](faq.md) | Short answers to common questions |

Contributing: see [CONTRIBUTING.md](../CONTRIBUTING.md). Design decisions live in
[docs/adr/](adr/).
