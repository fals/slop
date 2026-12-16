<div align="center">

<img src="assets/wordmark.svg" alt="slop" width="420">

**The coding agent whose only tool is bash.**

A minimal agent harness in Rust that uses fewer tokens than Claude Code on the same
tasks. Skills instead of MCP, Claude Code compatible hooks, a control socket per
session, and your terminal's own colors.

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

A model with one shell needs a smaller prompt than a model with a toolbox, and has
fewer ways to pick the wrong tool. slop is built on that idea:

- Bash is the only tool. The model replies with one ```` ```bash ```` block; slop
  runs it and returns the output. Files, tests, git, sub-agents and MCP clients are
  all reached through the shell.
- Edits are short Python heredocs with exact-match asserts, so one step can read,
  change and test.
- Generation is cut as soon as the command block closes, so the model never runs
  ahead and guesses the output.
- The system prompt is short, so most of what you pay for is your task.

The core is fixed: bash is the tool, skills hold knowledge, hooks enforce policy, and
the control socket is the integration API. There is no plugin system and no MCP
client in the core. An editor, chat bot or CI job is a separate program that talks to
a session over its socket. [Philosophy](docs/philosophy.md) explains why.

slop is built with slop. The first release was bootstrapped with Claude Code; since
then, slop works on its own code in its own terminal UI.

## Install

Linux (x86_64, aarch64) and macOS (Apple silicon, Intel):

```sh
curl -fsSL https://raw.githubusercontent.com/fals/slop/main/install.sh | sh
```

The script checks the release checksum and installs `slop` and `slop-nono` (the
[sandboxed](docs/sandbox.md) launcher) into `~/.local/bin`. `SLOP_VERSION=v0.3.0`
pins a version and `SLOP_INSTALL_DIR` picks another directory.

With Docker: the image `ghcr.io/fals/slop` holds only the static binary (amd64 and
arm64). Copy it into an image that has `bash`:

```dockerfile
COPY --from=ghcr.io/fals/slop:v0.3.0 /slop /usr/local/bin/slop
```

Release tarballs with checksums are on the
[releases page](https://github.com/fals/slop/releases). From source:
`cargo install --git https://github.com/fals/slop`. All options are in
[Getting started](docs/getting-started.md#install).

## Quick start

```sh
claude auth login                # once: the default claude-cli provider uses your Claude plan
cd your-project
slop                             # TUI: / for commands, @path attaches a file, Tab completes
slop -p "fix the failing test"   # headless: final answer on stdout, -v for progress on stderr
slop-nono                        # the same TUI inside a nono sandbox: writes stay in the project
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
slop ctl <id> inject "also update the docs"    # queue a message
slop ctl <id> inject - < docs/guidelines.md    # queue a document from stdin
slop ctl <id> subscribe | jq -c .              # watch every event
```

To try slop without touching your machine, `playground/run.sh` starts the TUI in a
[container](playground/README.md) with a tutorial repository.

## Features

- [Providers](docs/providers.md): your Claude subscription through the official
  `claude` binary, the Anthropic API, or any OpenAI-compatible endpoint (OpenRouter,
  LiteLLM, Ollama).
- [Hooks](docs/hooks.md): Claude Code compatible `settings.json` hooks. Exit code 2
  blocks a command.
- [Skills](docs/skills.md): `SKILL.md` files, read by the model only when needed.
  Compatible with `.claude/skills`.
- [Control socket](docs/control-socket.md): one Unix socket per session. Inject
  messages, interrupt, stream events, switch model, drive nested agents.
- [TUI](docs/tui.md): `@file` tags with Tab completion and a live token counter.
  ANSI 16 colors only, so it follows your terminal theme. `NO_COLOR` is honoured.
- [Headless mode](docs/getting-started.md#tui-and-headless-mode): `slop -p "..."`
  for scripts and CI.
- [Sessions](docs/sessions.md): transcripts on disk, `--continue`, `--resume`,
  compaction.

## Benchmark

slop and Claude Code ran the same 8 coding tasks with the same model (sonnet). Hidden
checks, which the agent never sees, scored the results. Numbers are per run of all 8
tasks.

| Metric | Claude Code | slop | Difference |
|---|---|---|---|
| Uncached tokens | 93.4k | 67.4k | -28% |
| Output tokens | 21.7k | 16.8k | -24% |
| Total tokens, including cache reads | 1.42M | 116.5k | -91% |
| Model calls | 38 | 33 | -13% |
| Time | 151 s | 137 s | about the same |
| Hidden checks passed | 100% | 100% | equal |

[docs/benchmarks.md](docs/benchmarks.md) has the method and the commands to
reproduce it.

## How it works

<a href="assets/diagrams/flow-claude.svg"><img src="assets/diagrams/flow-claude.svg" width="100%" alt="How a turn flows from you through hooks to the claude process and back through bash"></a>

Details are in [docs/how-it-works.md](docs/how-it-works.md) and the design records in
[docs/adr/](docs/adr/).

## Documentation

Start with [Getting started](docs/getting-started.md). The
[documentation index](docs/README.md) lists every page. The original brief for the
project is [docs/spec.md](docs/spec.md).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md). Tests run through
[prova](https://github.com/fals/prova), a test and experiment runner. Design changes
come with an ADR.

## Security

slop runs model-written bash with your permissions and does not ask first. To confine
it to your project, run it as `slop-nono`, inside a [nono](https://nono.sh) sandbox:
see [docs/sandbox.md](docs/sandbox.md). Read [SECURITY.md](SECURITY.md). slop never reads Claude Code's credentials: subscription
use goes only through the official `claude` binary.

<a href="assets/diagrams/security-nono.svg"><img src="assets/diagrams/security-nono.svg" width="100%" alt="Security model: slop and every command it runs inside the nono sandbox, network through the nono proxy"></a>

## License

[Apache-2.0](LICENSE)
