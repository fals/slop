# AGENTS.md

Guide for coding agents (and humans) working on slop.

## What slop is
A minimal bash-only coding agent harness in Rust. Read `README.md` for goals and
`docs/adr/` for every design decision before changing behaviour. A change that
contradicts an ADR needs a new or amended ADR in the same commit.

## Layout
- `src/main.rs` CLI: TUI, headless `-p`, `ctl`
- `src/agent.rs` session loop (ADR 0001): prompt, bash exec, hooks, compaction, transcript
- `src/model.rs` backends (ADR 0004): anthropic, openai-compatible, claude-cli
- `src/hooks.rs` Claude Code compatible hooks (ADR 0005)
- `src/skills.rs` SKILL.md discovery (ADR 0002)
- `src/socket.rs` per-session control socket and `slop ctl` (ADR 0003)
- `src/tui.rs`, `src/tags.rs` terminal UI and `@file` tags (ADR 0006)
- `src/types.rs` shared Message / Event / Command, `src/config.rs` config layering
- `tests/` e2e: real binary vs fake model server, headless and in a PTY (ADR 0007)

## Rules
- Lean: no speculative abstractions, no traits with one implementation, no new
  dependency without a reason in the commit message.
- Only bash is a tool. Do not add tool-calling APIs or MCP into the core.
- No plugin system or extension API (ADR 0009): integrations are separate processes on
  the control socket, hooks, skills or commands. A new need becomes a socket op/event.
- TUI colors: ANSI 16 named colors and `Reset` only. Never RGB or indexed > 15.
  Honour `NO_COLOR`. A PTY test enforces this.
- Never read or reuse Claude Code credentials/OAuth tokens. Subscription use goes
  only through the official `claude` binary (claude-cli provider) or a user proxy.
- Tests never call a real model: use `tests/common::FakeModel`.

## Testing: prova is mandatory
All test runs go through [prova](https://github.com/fals/prova), never bare
`cargo test`, so every run lands in history (new / old / flaky failures).
A project hook (`.claude/hooks/no-bare-cargo-test.py`) blocks bare `cargo test`.

- Setup in a fresh clone: `prova init` (skills + this section), and after any change
  to the test setup `prova adopt` to compare with `prova.toml`, then
  `prova adopt --verify <suite> --filter <test>` for each suite.
- Suites (`prova.toml`): `unit` (in-binary module tests), `e2e` (headless + TUI in
  a PTY), `default` (all).
- Loop: `prova run unit --until first-failure`, then `prova run e2e --until done`;
  one test: `prova run e2e --select <name>`; flaky? `prova run e2e --repeat 10`.
- A change is done only when `prova run default --until done` passes.
- New behaviour needs a test; user-visible TUI behaviour needs a PTY test in `tests/tui.rs`.

<!-- prova:begin -->
## Tests and experiments: use prova

This project runs tests and performance experiments through `prova`.
Do not run test commands directly or wrap them in timeouts.

- Tests: `prova run <suite> --until first-failure` (or `--until done`); fix the first
  failure while it runs. Several suites: `prova run a b c --until done` (a line
  each, the full output only for one that did not pass), never a shell loop.
  Skill: `prova-test`.
- Claims that a change is better (faster, fewer steps, more accurate): `prova exp ...` with a
  frozen protocol and a verdict. Skill: `prova-experiment`.
- Algorithms and protocols: write the specification first, check it, then
  implement and judge with it as the oracle. Skill: `prova-spec`.
- The exit code is the verdict: a run passes when the command exits 0 and
  fails on any other exit. Keep the runner's exit intact in scripts (a pipe
  without `pipefail`, `|| true`, make's `-` and `; exit 0` turn a failure
  into a pass); `prova adopt` names those lines, and a `note:` under a
  pass says what the output showed that the exit did not.
- Suites are in `prova.toml`; no `prova.toml` yet? Start with skill
  `prova-adopt`. History lives in the prova home (`PROVA_HOME`, default
  `~/.local/share/prova`), shared by all clones and worktrees.
- Read prova's output whole; never filter it with grep, head or tail, or
  script over its JSON: it is short and ends with warnings and the `next:`
  command. Experiments: `prova exp status a b c` (verdict first, a short
  block each), `prova exp trials --since N`, `prova exp list [PATTERN]`.
  Commands from other tools (`show`, `runs`, `log`, `compare`) get the real
  one: `prova status`, `prova output`, `prova diff`. A missing view is a prova bug to
  report, not a script to write. In Claude Code, the `prova guard` hook
  that `prova init` installs blocks filtered output, reads of prova's
  store and, once `prova.toml` defines suites, their commands run without
  prova.
- The skills are in `.agents/skills/<name>/SKILL.md` (also `.claude/skills/`):
  read the one named above when its task comes up.
<!-- prova:end -->
