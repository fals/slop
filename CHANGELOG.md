# Changelog

## v0.1.0

First release.

- **Agent loop** (ADR 0001, 0008): bash is the only tool. One ```` ```bash ```` block per
  reply, run in a fresh `bash -c`. Generation stops when the first command closes.
  Files are edited as Python heredocs with exact-match asserts, and unrunnable
  tool-call formats get format feedback.
- **Providers** (ADR 0004):
  - `claude-cli`: your Claude plan through the official `claude` binary, one persistent
    process per session, with exact token usage.
  - `anthropic`: the Anthropic API or a proxy.
  - `openai`: any OpenAI-compatible endpoint.
- **Hooks** (ADR 0005): Claude Code compatible `settings.json` hooks.
  - Events: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`,
    `SessionEnd`, `PreCompact`.
  - Exit code 2 and JSON decisions.
- **Skills** (ADR 0002): `SKILL.md` discovery with progressive disclosure.
- **Control socket** (ADR 0003, 0009): one Unix socket per session.
  - Ops: `inject`, `interrupt`, `subscribe`, `status`, `clear`, `compact`, `model`.
  - `slop ctl` client, and nested agents.
  - The socket is the integration API; there is no plugin system.
- **TUI** (ADR 0006):
  - `@file` tags with Tab completion, and history.
  - ANSI 16 colors only, so it follows your terminal theme; `NO_COLOR` is honoured.
  - Live token counter.
  - Shows the earlier conversation on `--continue` / `--resume`.
- **Headless**: `slop -p`, with progress and token usage on stderr under `-v`.
- **Sessions**: JSONL transcripts, `--continue`, `--resume`, and compaction.
- **Tests** (ADR 0007): 86 tests through prova. End-to-end tests drive the real binary
  against a fake model, both headless and in a PTY.
- **Benchmark**: 8 tasks, scored by hidden checks.
  - Against Claude Code with the same model: -27.8% uncached tokens (CI -38.7% to
    -14.4%), -24% output tokens and -91% total tokens, with the same 100% pass rate
    (prova experiment `harness4`).
- **Playground**: a container that starts slop in the TUI on a tutorial project.
