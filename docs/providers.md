# Providers

slop talks to a model through one of three backends. All three behave the same: slop
sends a system prompt and the transcript as plain text and reads plain text back.
No provider tool-calling API is used ([ADR 0004](adr/0004-models.md)).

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
provider's default above. `--provider` on the command line keeps the configured model
when it names the same provider; switching to another provider also switches to that
provider's default model (a model name belongs to one provider), unless `--model` or
`SLOP_MODEL` names one.

## claude-cli: your Claude Pro/Max plan

```sh
claude auth login               # once; Claude Code handles the login
slop                            # no API keys set -> claude-cli
slop --provider claude-cli --model sonnet -p "fix the failing test"
```

- slop runs the official `claude` binary as its model. You need Claude Code
  installed and logged in; the login, plan and billing are Claude Code's own.
- **One persistent `claude` process per slop session.** It is started as
  `claude -p --input-format stream-json --output-format stream-json --tools ""
  --system-prompt <slop's prompt> --model <model> --no-session-persistence
  --setting-sources "" ...`. Claude Code's own tools, MCP servers, settings and slash
  commands are all off: it is only the model.
- Each step sends one user line and reads the reply. If the transcript changes in a
  way the process has not seen (clear, compaction, resume, interrupt, error) the
  process is restarted and the earlier history is sent as its first message.
- Model names are whatever `claude --model` accepts (`opus`, `sonnet`, a full id).
- `--base-url` / `SLOP_BASE_URL` / `base_url` are passed to `claude` as
  `ANTHROPIC_BASE_URL`, Claude Code's own setting for a proxy you run.
- Use another `claude` binary with `claude_bin = "/path/to/claude"` in config.
- Token usage is exact: it is the change in Claude Code's `modelUsage` totals per
  turn.

**slop never reads, copies or replays Claude Code credentials or OAuth tokens.**
Authentication is entirely inside the official `claude` binary.

## anthropic: the Messages API

```sh
export ANTHROPIC_API_KEY=sk-ant-...
slop -p "add a test for parse()"
slop --model claude-sonnet-4-5 -p "..."            # any model id the API accepts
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

Any server that implements streaming `/v1/chat/completions`: OpenAI, OpenRouter,
LiteLLM, vLLM, Ollama, llama.cpp server and so on.

| Setting | Source |
|---|---|
| Key | `OPENAI_API_KEY` (sent as `Authorization: Bearer`); no key, no header |
| Key from another variable | `api_key_env = "MY_VAR"` in config |
| Endpoint | `--base-url`, else `SLOP_BASE_URL`, else `base_url` in config, else `https://api.openai.com` |

The path `/v1/chat/completions` is appended to the base URL. If the base URL already
ends in `/v1`, only `/chat/completions` is appended. Trailing slashes are ignored.

### OpenAI

```sh
export OPENAI_API_KEY=sk-...
slop --model gpt-5 -p "..."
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
cat > .slop/config.toml <<'EOF'
provider = "openai"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"
model = "anthropic/claude-sonnet-4.5"
EOF
slop
```

## Retries and errors

On the HTTP backends, connection failures, HTTP 429 and 5xx responses, and
overloaded/rate-limit stream errors are retried up to 3 times with backoff (0.5 s,
1 s, 2 s), as long as no text has streamed yet. Other HTTP errors end the turn with
the status and the start of the response body.

## Token usage

Every backend reports usage (uncached input, cache write, cache read, output, calls).
It is shown in the TUI status bar and, with `-v`, as the last stderr line of a
headless run. When slop cuts a stream early (see [How it works](how-it-works.md)) an
HTTP backend never sends its final usage chunk, so output tokens are then estimated
at about 4 characters per token.
