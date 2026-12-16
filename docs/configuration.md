# Configuration

This page lists every config file, key and environment variable slop reads. slop
runs with no configuration, so everything here is optional.

## Layering

Later layers override earlier ones, key by key:

1. Built-in defaults
2. User config: `~/.config/slop/config.toml` (`$XDG_CONFIG_HOME/slop/config.toml` if set)
3. Project config: `<project>/.slop/config.toml`
4. Environment: `SLOP_PROVIDER`, `SLOP_MODEL`, `SLOP_BASE_URL`
5. Command line: `--provider`, `--model`, `--base-url`

The project is the nearest ancestor of the current directory that contains
`.git`. With no git repository it is the current directory. A missing config file is
skipped. A file that is not valid TOML is an error.

## Keys

All keys are top-level in `config.toml`.

| Key | Default | Meaning |
|---|---|---|
| `provider` | auto (see [Providers](providers.md#how-the-provider-is-picked)) | `"claude-cli"`, `"anthropic"` or `"openai"` |
| `model` | per provider: `opus`, `claude-opus-5-5`, `gpt-5` | Model name passed to the backend |
| `base_url` | provider default | Endpoint for `anthropic` / `openai`; for `claude-cli`, passed to `claude` as `ANTHROPIC_BASE_URL` |
| `api_key_env` | `ANTHROPIC_API_KEY` / `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY` | Name of the env var that holds the API key |
| `max_tokens` | `16000` | Max output tokens per model call (HTTP backends) |
| `claude_bin` | `"claude"` | Path of the official Claude Code binary for `claude-cli` |
| `max_steps` | `100` | Max model calls per turn. At the limit the turn ends with "step limit reached". |
| `command_timeout_secs` | `120` | Timeout per command. On timeout the command's whole process group is killed. |
| `output_limit` | `20000` | Max characters of command output fed back to the model (head and tail kept) |
| `compact_at_chars` | `400000` | Transcript size in characters that triggers auto-compaction |

Example `~/.config/slop/config.toml`:

```toml
provider = "claude-cli"
model = "sonnet"
command_timeout_secs = 300
```

Example `<project>/.slop/config.toml` for a local model:

```toml
provider = "openai"
base_url = "http://localhost:11434"
model = "qwen2.5-coder"
max_steps = 50
```

## Environment variables

Read by slop:

| Variable | Effect |
|---|---|
| `SLOP_PROVIDER` | Provider, overrides config |
| `SLOP_MODEL` | Model, overrides config. Kept when `--provider` switches provider. |
| `SLOP_BASE_URL` | Endpoint, overrides config |
| `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` | Anthropic key (`x-api-key` / bearer); either selects `anthropic` by default |
| `ANTHROPIC_BASE_URL` | Anthropic endpoint when no `base_url` is set; selects `anthropic` by default |
| `OPENAI_API_KEY` | OpenAI-compatible key; selects `openai` by default when no Anthropic variable is set |
| `NO_COLOR` | Non-empty: TUI without colors |
| `XDG_CONFIG_HOME` | Base for `slop/config.toml`, `slop/settings.json`, `slop/skills` (default `~/.config`) |
| `XDG_DATA_HOME` | Base for `slop/sessions/` transcripts (default `~/.local/share`) |
| `XDG_RUNTIME_DIR` | Base for `slop/<id>.sock` control sockets (fallback `/tmp/slop-$UID`) |
| `SLOP_SOCKET` | Set by a parent slop session; a `slop` started with it registers as a child |

Empty values count as unset.

Set by slop in every command the agent runs:

| Variable | Value |
|---|---|
| `SLOP_SESSION_ID` | This session's id |
| `SLOP_SOCKET` | This session's control socket path |
| `CLAUDE_PROJECT_DIR` | The project directory |
| `PATH` | The directory of the running `slop` binary prepended, so nested `slop -p` works |
| `PAGER`, `GIT_PAGER` | `cat` |
| `TERM` | `dumb` |
| `NO_COLOR` | `1` |

Commands run with stdin closed (`/dev/null`).

## Instruction files

Unless `--bare` is given, these files are added to the system prompt (each capped at
20 KiB):

- `<project>/AGENTS.md`
- `<project>/CLAUDE.md`
- `~/.claude/CLAUDE.md`

The prompt also gets the working directory, project directory, OS, date and current
git branch.

## Other files slop reads or writes

| Path | Used for |
|---|---|
| `~/.claude/settings.json`, `~/.config/slop/settings.json`, `<project>/.claude/settings.json`, `<project>/.claude/settings.local.json` | [Hooks](hooks.md) |
| `~/.claude/skills`, `~/.config/slop/skills`, `<project>/.claude/skills`, `<project>/.slop/skills` | [Skills](skills.md) |
| `~/.local/share/slop/sessions/<id>.jsonl` | [Transcripts](sessions.md) |
| `$XDG_RUNTIME_DIR/slop/<id>.sock` | [Control socket](control-socket.md) |

## `--bare`

`--bare` starts a session with no hooks, no skills and no instruction files
(`AGENTS.md`, `CLAUDE.md`). Config files and env vars still apply. Use it for
reproducible runs and benchmarks:

```sh
slop --bare -p "run the tests and fix the first failure"
```
