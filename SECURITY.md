# Security

slop runs model-written bash on your machine with your permissions. Run it in a
directory and environment you are willing to let an agent change (the
[playground container](playground/README.md) is a good default), and use hooks
(`PreToolUse`, see [docs/hooks.md](docs/hooks.md)) to block commands you never want run.

slop never reads, copies or replays Claude Code's stored credentials. Subscription
use goes only through the official `claude` binary.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private vulnerability reporting
("Security" tab, "Report a vulnerability") with steps to reproduce.
