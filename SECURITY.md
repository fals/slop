# Security

This page says what slop can do to your machine and how to report a vulnerability.

slop runs model-written bash on your machine with your permissions. It does not ask
before running a command. To limit what it can do:

- Run it in a [nono](https://nono.sh) sandbox with `slop-nono`, so commands can change
  your project and nothing else. See [docs/sandbox.md](docs/sandbox.md).
- Run it in a directory and environment you are willing to let an agent change. The
  [playground container](playground/README.md) is one such environment.
- Block commands you never want run with a `PreToolUse` hook. See
  [docs/hooks.md](docs/hooks.md).

slop never reads, copies or replays Claude Code's stored credentials. Subscription
use goes only through the official `claude` binary.

[![Security model: slop and every command it runs inside the nono sandbox, network through the nono proxy](assets/diagrams/security-nono.svg)](assets/diagrams/security-nono.svg)

## Reporting a vulnerability

Do not open a public issue. Use GitHub's private vulnerability reporting (the
"Security" tab, then "Report a vulnerability") and include steps to reproduce.
