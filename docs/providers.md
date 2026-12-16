# Providers

This page shows how to connect slop to a model: a Claude subscription, the Anthropic
API, or any OpenAI-compatible endpoint.

All three providers work the same way: slop sends a system prompt and the
transcript as plain text and reads plain text back. It uses no provider tool-calling
API ([ADR 0004](adr/0004-models.md)).

| Provider | `--provider` | Talks to | Default model |
|---|---|---|---|
| Claude subscription | `claude-cli` | the official `claude` binary | `opus` |
| Anthropic API | `anthropic` | `POST <base>/v1/messages` (streaming) | `claude-opus-5-5` |
| OpenAI-compatible | `openai` | `POST <base>/v1/chat/completions` (streaming) | `gpt-5` |

## How the provider is picked

First match wins:

1. `--provider <name>` on the command line.
2. `SLOP_PROVIDER` in the environment.
3. `provider = "..."` in a [config file](configuration.md).
4. Auto-detection from the environment:
   - `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_BASE_URL` set: `anthropic`
   - else `OPENAI_API_KEY` set: `openai`
   - else: `claude-cli`

The model is `--model`, else `SLOP_MODEL`, else `model` in config, else the
provider's default from the table above.

A model name belongs to one provider. So when `--provider` names a different
provider than the config does, slop uses that provider's default model, unless
`--model` or `SLOP_MODEL` names one.

## claude-cli: your Claude Pro/Max plan

[![How a turn flows from you through hooks to the claude process and back through bash](../assets/diagrams/flow-claude.svg)](../assets/diagrams/flow-claude.svg)

```sh
claude auth login               # once; Claude Code handles the login
slop                            # no API keys set -> claude-cli
slop --provider claude-cli --model sonnet -p "fix the failing test"
```

- slop runs the official `claude` binary as its model. You need Claude Code
  installed and logged in; the login, plan and billing are Claude Code's own.
- There is one persistent `claude` process per slop session. It is started as
  `claude -p --input-format stream-json --output-format stream-json --tools ""
  --system-prompt <slop's prompt> --model <model> --no-session-persistence
  --setting-sources "" ...`. Claude Code's own tools, MCP servers, settings and slash
  commands are all off, so it acts only as the model.
- Each step sends one user line and reads the reply. If the transcript changes in a
  way the process has not seen (clear, compaction, resume, interrupt, error) the
  process is restarted and the earlier history is sent as its first message.
- Model names are whatever `claude --model` accepts (`opus`, `sonnet`, a full id).
- `--base-url` / `SLOP_BASE_URL` / `base_url` are passed to `claude` as
  `ANTHROPIC_BASE_URL`, Claude Code's own setting for a proxy you run.
- Use another `claude` binary with `claude_bin = "/path/to/claude"` in config.
- Token usage is exact: it is the change in Claude Code's `modelUsage` totals after
  each model call.

slop never reads, copies or replays Claude Code credentials or OAuth tokens.
Authentication happens inside the official `claude` binary.

## anthropic: the Messages API

```sh
export ANTHROPIC_API_KEY=sk-ant-...
slop -p "add a test for parse()"
slop --model claude-sonnet-4-5 -p "add a test for parse()"   # any model id the API accepts
```

| Setting | Source |
|---|---|
| Key | `ANTHROPIC_API_KEY` (sent as `x-api-key`), else `ANTHROPIC_AUTH_TOKEN` (sent as `Authorization: Bearer`) |
| Key from another variable | `api_key_env = "MY_VAR"` in config (sent as `x-api-key`) |
| Endpoint | `--base-url`, else `SLOP_BASE_URL`, else `base_url` in config, else `ANTHROPIC_BASE_URL`, else `https://api.anthropic.com` |

Any Anthropic-compatible proxy works through the base URL:

```sh
ANTHROPIC_BASE_URL=http://localhost:8082 ANTHROPIC_AUTH_TOKEN=dummy slop
```

Prompt caching is requested on the system prompt and the last user message.

## openai: OpenAI-compatible endpoints

This provider works with any server that implements streaming
`/v1/chat/completions`, such as OpenAI, OpenRouter, LiteLLM, vLLM, Ollama and the
llama.cpp server.

| Setting | Source |
|---|---|
| Key | `OPENAI_API_KEY` (sent as `Authorization: Bearer`). With no key, no header is sent. |
| Key from another variable | `api_key_env = "MY_VAR"` in config |
| Endpoint | `--base-url`, else `SLOP_BASE_URL`, else `base_url` in config, else `https://api.openai.com` |

The path `/v1/chat/completions` is appended to the base URL. If the base URL already
ends in `/v1`, only `/chat/completions` is appended. Trailing slashes are ignored.

### OpenAI

```sh
export OPENAI_API_KEY=sk-...
slop --model gpt-5 -p "add a test for parse()"
```

### Ollama (local)

No key is needed, so name the provider explicitly:

```sh
ollama pull qwen2.5-coder
slop --provider openai --base-url http://localhost:11434 --model qwen2.5-coder
```

### LiteLLM proxy

```sh
litellm --model anthropic/claude-sonnet-4-5 --port 4000 &
OPENAI_API_KEY=sk-litellm slop --provider openai --base-url http://localhost:4000 --model anthropic/claude-sonnet-4-5
```

### OpenRouter

```sh
export OPENROUTER_API_KEY=sk-or-...
mkdir -p .slop && cat > .slop/config.toml <<'EOF'
provider = "openai"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"
model = "anthropic/claude-sonnet-4.5"
EOF
slop
```

## Retries and errors

On the HTTP providers (`anthropic` and `openai`), connection failures, HTTP 429 and 5xx responses, and
overloaded/rate-limit stream errors are retried up to 3 times with backoff (0.5 s,
1 s, 2 s), as long as no text has streamed yet. Other HTTP errors end the turn with
the status and the start of the response body.

## Token usage

Every provider reports usage: uncached input, cache write, cache read, output and
the number of calls. The TUI status bar shows it, and a headless run with `-v`
prints it as the last stderr line.

On the HTTP providers, output tokens can be an estimate. When slop cuts a stream
at the end of the first command (see [How it works](how-it-works.md#one-command-per-reply)),
the server never sends its final usage chunk, so slop counts about 4 characters per
token.
