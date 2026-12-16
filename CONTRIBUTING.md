# Contributing to slop

slop is a minimal, bash-only coding agent harness. Keep it that way: read
[README.md](README.md), [AGENTS.md](AGENTS.md) and the design decisions in
[docs/adr/](docs/adr/) before changing behaviour. User docs are in [docs/](docs/).

## Dev setup

You need:

- a recent stable Rust toolchain (edition 2024)
- [cargo-nextest](https://nexte.st) (`cargo install cargo-nextest --locked`): the
  prova suites run tests through it
- [prova](https://github.com/fals/prova): every test run goes through it

```sh
git clone <this repository> slop && cd slop
prova init                      # installs the prova skills and the AGENTS.md section
cargo build --release           # target/release/slop
```

After any change to the test setup, run `prova adopt` to compare with `prova.toml`,
then `prova adopt --verify <suite> --filter <test>` for each suite.

## Tests: prova is mandatory

Never run bare `cargo test`; run every test through prova so each run lands in its
history (new, old and flaky failures).

| Suite | What |
|---|---|
| `unit` | In-binary module tests |
| `e2e` | The real binary against a fake model server, headless and in a PTY |
| `default` | Everything |

```sh
prova run unit --until first-failure     # fast loop
prova run e2e --until done
prova run e2e --select <name>            # one test
prova run e2e --repeat 10                # flaky?
prova run default --until done           # required before a change is done
```

- New behaviour needs a test. User-visible TUI behaviour needs a PTY test in
  `tests/tui.rs`.
- Tests never call a real model: use `tests/common::FakeModel`.
- Claims that a change is faster or better go through `prova exp` with a frozen
  protocol and a verdict (see [docs/benchmarks.md](docs/benchmarks.md)), not
  eyeballed timings.

## Design changes need an ADR

A change that contradicts an ADR needs a new or amended ADR in `docs/adr/` in the
same commit. Keep ADRs short: context, decision, consequences.

## Rules

- **Lean.** No speculative abstractions, no traits with one implementation, no new
  dependency without a reason in the commit message.
- **Only bash is a tool.** Do not add tool-calling APIs or MCP into the core.
- **TUI colors:** ANSI 16 named colors and `Reset` only, never RGB or indexed colors
  above 15. Honour `NO_COLOR`. A PTY test enforces this.
- **Credentials:** never read or reuse Claude Code credentials or OAuth tokens.
  Subscription use goes only through the official `claude` binary (the `claude-cli`
  provider) or a proxy the user runs.

## Layout

| Path | What |
|---|---|
| `src/main.rs` | CLI: TUI, headless `-p`, `ctl` |
| `src/agent.rs` | Session loop: prompt, bash exec, hooks, compaction, transcript (ADR 0001) |
| `src/model.rs` | Backends: anthropic, openai-compatible, claude-cli (ADR 0004) |
| `src/hooks.rs` | Claude Code compatible hooks (ADR 0005) |
| `src/skills.rs` | `SKILL.md` discovery (ADR 0002) |
| `src/socket.rs` | Per-session control socket and `slop ctl` (ADR 0003) |
| `src/tui.rs`, `src/tags.rs` | Terminal UI and `@file` tags (ADR 0006) |
| `src/types.rs`, `src/config.rs` | Shared types; config layering |
| `tests/` | e2e: real binary vs fake model server, headless and in a PTY (ADR 0007) |
| `bench/` | slop vs Claude Code benchmark |
| `playground/` | Container to try slop on rustlings |

## Commit style

Match `git log`:

- Subject: `area: what changed`, lower case, no trailing period, about 70 characters
  at most. `area` is the module or directory: `agent`, `model`, `tui`, `socket`,
  `hooks`, `skills`, `tests`, `bench`, `playground`, `docs`.
- Body: wrapped at about 72 columns, says why and what was measured, not a list of
  files. Name any new dependency and the reason for it.

```text
agent: stop generation at the end of the first command

A text-action model has no tool-call stop: after writing a command it
imagines the output and keeps issuing calls. The delta callback now
returns whether to continue; the agent stops once the first complete
action is in and keeps the reply up to there.
```
