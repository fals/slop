<div align="center">

<img src="assets/wordmark.svg" alt="slop" width="420">

**The coding agent whose only tool is bash.**

A minimal, fast, token-frugal agent harness in Rust. Skills instead of MCP, Claude Code
hooks by design, a control socket per session, and your terminal's own colors.

![Rust](https://img.shields.io/badge/rust-2024-b4e33d?style=flat-square&logo=rust&logoColor=white)
![tools](https://img.shields.io/badge/tools-bash%20only-ffa62b?style=flat-square)
![MCP](https://img.shields.io/badge/MCP-none-6b7585?style=flat-square)
![tests](https://img.shields.io/badge/tests-prova-6b7585?style=flat-square)
![license](https://img.shields.io/badge/license-Apache--2.0-6b7585?style=flat-square)

[Getting started](docs/getting-started.md) ·
[Docs](docs/README.md) ·
[How it works](docs/how-it-works.md) ·
[Benchmarks](docs/benchmarks.md) ·
[Playground](playground/README.md) ·
[Changelog](CHANGELOG.md) ·
[Contributing](CONTRIBUTING.md)

</div>

---

## Why slop

Research on agent harnesses keeps finding the same thing: a model with one shell
beats a model with a toolbox. Fewer tools means a smaller prompt, fewer wrong tool
choices, and fewer round trips. slop is that idea, built from scratch and kept small:

- **Bash is the only tool.** The model replies with one ```` ```bash ```` block; slop
  runs it and returns the output. Files, tests, git, sub-agents and MCP clients are all
  reached through the shell.
- **Code mode editing.** Edits are short Python heredocs with exact-match asserts:
  one step can read, change and test, instead of a dozen tool calls.
- **Stops at the first command.** Generation is cut as soon as the command block
  closes, so the model never runs ahead and guesses the output.
- **Small prompt, cache-friendly.** slop sends a short system prompt instead of a large
  one, so most of what is billed is your task, not the harness.

## Philosophy

A small, fixed core: **bash** is the only tool, **skills** hold knowledge, **hooks**
enforce policy, and the per-session **control socket** is the integration API. There
is no plugin system and no MCP client in the core. Editors, chat bots, CI, memory
systems: each is a separate program that injects messages or documents and watches
events over the socket, so nothing integrated ever grows the prompt.
[Read more](docs/philosophy.md).

```sh
slop ctl <id> inject - < docs/api-guidelines.md     # put a document into the conversation
slop ctl <id> subscribe | jq -c .                   # watch every event
```

## Features

| | |
|---|---|
| **Providers** | Your Claude subscription through the official `claude` binary (one persistent process per session), the Anthropic API, or any OpenAI-compatible endpoint (OpenRouter, LiteLLM, Ollama, ...) |
| **Hooks** | Claude Code compatible `settings.json` hooks: `PreToolUse`, `PostToolUse`, `UserPromptSubmit`, `Stop`, `SessionStart`, `SessionEnd`, `PreCompact`; exit code 2 blocks |
| **Skills** | `SKILL.md` discovery with progressive disclosure, compatible with `.claude/skills` |
| **Control socket** | One Unix socket per session: inject messages, interrupt, stream events, switch model, drive nested agents with `slop ctl` |
| **TUI** | `@file` tags with Tab completion, ANSI 16 colors only so it follows your terminal theme, `NO_COLOR` honoured, live token counter |
| **Headless** | `slop -p "..."` for scripts and CI-style runs; final answer on stdout |
| **Sessions** | Transcripts on disk, `--continue` / `--resume`, compaction |
| **Tested** | End-to-end tests drive the real binary against a fake model, headless and in a real PTY, through [prova](https://github.com/fals/prova) |

## Quick start

```sh
cargo install --path .           # or: cargo build --release  -> target/release/slop
claude auth login                # once: the default claude-cli provider uses your own Claude plan
slop                             # TUI (/help, @path tags, Tab completes)
slop -p "fix the failing test"   # headless; final answer on stdout, -v for progress on stderr
```

Other providers:

```sh
ANTHROPIC_API_KEY=... slop
OPENAI_API_KEY=... slop --provider openai --base-url https://openrouter.ai/api/v1 --model <model>
slop --provider openai --base-url http://localhost:11434 --model qwen2.5-coder   # Ollama
```

Talk to a running session from another terminal:

```sh
slop ctl list                                  # live sessions
slop ctl <id> inject "also update the docs"    # or: status | interrupt | subscribe | compact | model <name>
```

Want to try it on a real project without touching your machine? The
[playground container](playground/README.md) starts slop in the TUI on a tutorial repo:
`playground/run.sh`.

## Benchmark

Same model (sonnet), same 8 tasks (3 of them multi-file), both harnesses bare, scored
by hidden checks the agent never sees. prova experiment `harness4`: 5 + 5 interleaved
trials, rank test, Claude Code as the baseline.

| metric (per trial, 8 tasks) | Claude Code | slop | change [95% CI] |
|---|---|---|---|
| uncached tokens (primary) | 93.4k | 67.4k | **-27.8%** [-38.7%, -14.4%], p=0.008 |
| output tokens | 21.7k | 16.8k | -24.4% [-31.6%, -13.1%] |
| total tokens incl. cache reads | 1.42M | 116.5k | -91.4% [-98.4%, -81.9%] |
| model calls | 38 | 33 | -13.2% [-18.4%, -5.3%] |
| agent time | 150.8 s | 137.1 s | -9.1% [-18.5%, +3.8%] (not significant) |
| hidden checks passed | 100% | 100% | equal |

Method and how to rerun it: [docs/benchmarks.md](docs/benchmarks.md).

## How it works

```
 you ──► prompt ──► model ──► one ```bash block ──► bash -c ──► output ──┐
                     ▲                                                    │
                     └──────────── hooks (PreToolUse / PostToolUse) ◄─────┘
          a reply with no bash block ends the turn
```

Details: [docs/how-it-works.md](docs/how-it-works.md) and the design records in
[docs/adr/](docs/adr/).

## Using your Claude subscription

The `claude-cli` provider drives the official `claude` binary in its documented
stream-json mode. Claude Code handles login and billing itself; slop never reads,
copies or replays its credentials. See [docs/providers.md](docs/providers.md).

## Documentation

[Getting started](docs/getting-started.md) ·
[Philosophy](docs/philosophy.md) ·
[Providers](docs/providers.md) ·
[Configuration](docs/configuration.md) ·
[TUI](docs/tui.md) ·
[Hooks](docs/hooks.md) ·
[Skills](docs/skills.md) ·
[Control socket](docs/control-socket.md) ·
[Sessions](docs/sessions.md) ·
[FAQ](docs/faq.md) ·
[Original spec](docs/spec.md)

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md). Every test run goes
through prova (`prova run default --until done`), design changes come with an ADR, and
any "faster" or "fewer tokens" claim needs a `prova exp` verdict.

Security: slop runs model-written bash with your permissions. Read [SECURITY.md](SECURITY.md).

## License

[Apache-2.0](LICENSE)
