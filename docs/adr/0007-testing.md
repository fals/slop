# ADR 0007: Testing with prova and a PTY

Status: accepted

## Decision
- `prova` drives all suites (`prova.toml`): unit (`cargo test --lib --bins`) and
  e2e (`cargo test --tests`).
- Model I/O is tested against an in-process fake OpenAI/Anthropic server
  (`tests/common`), never a real model.
- TUI tests spawn the real `slop` binary in a pseudo-terminal (portable-pty), feed
  keystrokes, and assert on the rendered screen parsed with `vt100`.
