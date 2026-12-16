# Contributing to slop

This page is for people who want to change slop: setup, tests, rules and commit
style.

slop is a minimal, bash-only coding agent harness, and changes should keep it small.
Before changing behaviour, read [README.md](README.md), [AGENTS.md](AGENTS.md) and
the design decisions in [docs/adr/](docs/adr/). User docs are in [docs/](docs/).

## Dev setup

You need:

- a recent stable Rust toolchain (edition 2024)
- [prova](https://github.com/fals/prova), the test and experiment runner that every
  test run goes through
- [cargo-nextest](https://nexte.st) (`cargo install cargo-nextest --locked`), which
  the prova suites use to run the tests

```sh
git clone https://github.com/fals/slop && cd slop
prova init                      # installs the prova skills and the AGENTS.md section
cargo build --release           # target/release/slop
```

After any change to the test setup, run `prova adopt` to compare it with
`prova.toml`, then `prova adopt --verify <suite> --filter <test>` for each suite.

## Tests

Run every test through prova, never bare `cargo test`. prova records each run, so it
can tell new failures from old and flaky ones.

| Suite | Contents |
|---|---|
| `unit` | In-binary module tests |
| `e2e` | The real binary against a fake model server, headless and in a PTY |
| `default` | Both |

```sh
prova run unit --until first-failure     # fast loop
prova run e2e --until done
prova run e2e --select <name>            # one test
prova run e2e --repeat 10                # check for flakiness
prova run default --until done           # must pass before a change is done
```

- New behaviour needs a test. User-visible TUI behaviour needs a PTY test in
  `tests/tui.rs`.
- Tests never call a real model. Use `tests/common::FakeModel`.
- A claim that a change is faster or uses fewer tokens needs a `prova exp`
  experiment with a verdict. See [docs/benchmarks.md](docs/benchmarks.md).

## Design changes need an ADR

A change that contradicts an ADR needs a new or amended ADR in `docs/adr/` in the
same commit. Keep ADRs short: context, decision, consequences.

## Rules

- Keep it lean. No speculative abstractions, no traits with one implementation, no
  new dependency without a reason in the commit message.
- Only bash is a tool. Do not add tool-calling APIs or MCP to the core.
- TUI colors are the ANSI 16 named colors and `Reset` only, never RGB or indexed
  colors above 15. Honour `NO_COLOR`. A PTY test enforces this.
- Never read or reuse Claude Code credentials or OAuth tokens. Subscription use goes
  only through the official `claude` binary (the `claude-cli` provider) or a proxy
  the user runs.

## Layout

| Path | Contents |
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
| `playground/` | Container for trying slop on rustlings |

## Commit style

- Subject: `area: what changed`, lower case, no trailing period, about 70 characters
  at most. `area` is the module or directory: `agent`, `model`, `tui`, `socket`,
  `hooks`, `skills`, `tests`, `bench`, `playground`, `docs`.
- Body: wrapped at about 72 columns. Say why, and what was measured. Do not list
  files. Name any new dependency and the reason for it.

```text
agent: stop generation at the end of the first command

A text-action model has no tool-call stop: after writing a command it
imagines the output and keeps issuing calls. The delta callback now
returns whether to continue; the agent stops once the first complete
action is in and keeps the reply up to there.
```
