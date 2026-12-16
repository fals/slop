# Changelog

Notable changes to slop, newest release first.

## v0.3.0

- TUI: a command shows as `● Bash(...)` with its output under it. The dot blinks while
  it runs, then turns green, or red if it failed or was interrupted.
- TUI: messages queued during a turn stay below that turn's output.
- TUI: commands fold to one line; click one to unfold it, or press Ctrl+O for all. Long
  output unfolds the same way.
- TUI: typing `/` opens a menu of commands and skills with descriptions; Enter runs the
  selected one. `/help` and `/skills` are readable tables.
- TUI: a sub-agent shows as `● Agent(task)` with the same dot as a command, and the status
  bar counts the running ones. New socket op and event: `child_done`.
- `claude-cli`: the model no longer takes slop's own stop after each command for an
  interrupt by you.
- TUI: URLs are underlined, and a click opens them in the browser.
- TUI: context that hooks add for the model, such as at `SessionStart`, folds to one
  line, and a resumed session shows your messages without it.

## v0.2.0

- TUI: drag with the mouse to select transcript text; releasing copies it.
- The system prompt states the command timeout and the output limit, and project
  instructions or a skill can ask for a tool's output to be read whole.
- Interactive sessions are told to run longer sub-agents in the background. The
  answer arrives as a labelled message, so you can keep typing meanwhile.
- Skill descriptions in the prompt are cut at 500 characters, not 300.
- Only `bash` blocks are run. `sh` and `shell` blocks, which models write as examples
  for you, used to run too.
- TUI: a command shows once, not as a `bash` block and again as `$ command`.

## v0.1.0

First release.

- Agent loop: bash is the only tool. The model sends one ```` ```bash ```` block per
  reply and slop runs it in a fresh `bash -c`. Generation stops when the first
  command closes. Files are edited with Python heredocs that assert an exact match.
  A reply in a tool-call format that cannot run gets a correction message.
  (ADR 0001, 0008)
- Providers (ADR 0004):
  - `claude-cli`: your Claude plan through the official `claude` binary, one
    persistent process per session, with exact token usage.
  - `anthropic`: the Anthropic API or a compatible proxy.
  - `openai`: any OpenAI-compatible endpoint.
- Hooks: Claude Code compatible `settings.json` hooks for `SessionStart`,
  `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`, `PreCompact` and
  `SessionEnd`, with exit code 2 and JSON decisions. (ADR 0005)
- Skills: `SKILL.md` discovery. Only the name and description go into the prompt.
  (ADR 0002)
- CLI: stdout holds only the result. Exit codes are 0 done, 1 failed, 2 usage
  error. A usage error names the slop command for what was asked, a failed
  headless turn ends with the `next: slop --resume <id>` command, and `--help`
  lists examples, environment variables and exit codes.
- Control socket: one Unix socket per session with the ops `inject`, `interrupt`,
  `subscribe`, `status`, `clear`, `compact` and `model`, the `slop ctl` client, and
  nested agents. Integrations use the socket; there is no plugin system.
  (ADR 0003, 0009)
- TUI: `@file` tags with Tab completion, input history, a live token counter, and
  the earlier conversation on `--continue` and `--resume`. ANSI 16 colors only, so
  it follows your terminal theme. `NO_COLOR` is honoured. (ADR 0006)
- Headless mode: `slop -p`, with progress and token usage on stderr under `-v`.
- Sessions: JSONL transcripts, `--continue`, `--resume` and compaction.
- Tests: 86 tests, run through [prova](https://github.com/fals/prova). End-to-end
  tests drive the real binary against a fake model, headless and in a PTY.
  (ADR 0007)
- Benchmark: 8 tasks scored by hidden checks. Against Claude Code with the same
  model, slop used 28% fewer uncached tokens, 24% fewer output tokens and 91% fewer
  total tokens, and both passed every check. See
  [docs/benchmarks.md](docs/benchmarks.md).
- Sandbox: `slop-nono` runs slop inside a [nono](https://nono.sh) sandbox, with
  profiles for API providers and for claude-cli.
- Release: static binaries for Linux and macOS, x86_64 and arm64, and `install.sh`.
- Playground: a container that starts the slop TUI on a tutorial project.
