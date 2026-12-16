# ADR 0004: Model backends

Status: accepted

## Decision
Three backends behind one `complete(system, messages) -> stream of text` function:
1. `anthropic`: Messages API, streaming SSE. `base_url` configurable (default
   `https://api.anthropic.com`, or `ANTHROPIC_BASE_URL`), key from `ANTHROPIC_API_KEY`
   or `ANTHROPIC_AUTH_TOKEN` (bearer). Works with any Anthropic-compatible proxy.
2. `openai`: OpenAI-compatible `/v1/chat/completions` streaming. `base_url` + key env
   configurable. Covers local proxies, OpenRouter, vLLM, Ollama, LiteLLM.
3. `claude-cli`: the official `claude` binary, one long-lived process per slop session
   (`claude -p --input-format stream-json --output-format stream-json --tools ""
   --system-prompt ... --no-session-persistence --setting-sources ""`), so one Claude
   Code session per slop session with real multi-turn messages. Each step sends one
   stream-json user line and reads until its `result` event. The process is reused
   while slop's transcript equals what it has seen plus one new user turn; on clear,
   compaction, resume, interrupt or error it is killed and restarted, and the earlier
   history goes in flattened as the first message. This uses the user's own Claude
   login and plan through Anthropic's own client. Measured cost: ~550 extra input
   tokens per session (Claude Code's own preamble, cached) and ~0.8 s startup once.
   To stop a reply after its command, slop sends a stream-json interrupt, which Claude
   Code reports to the model as `[Request interrupted by user]`. The system prompt for
   this provider says that this marker is not from the user.

Slop never reads, copies or replays Claude Code's stored OAuth credentials. Using a
subscription is done only through Anthropic's own client (option 3) or a proxy the
user runs and is responsible for (options 1/2 with `base_url`).

Config: `~/.config/slop/config.toml`, overridden by `<project>/.slop/config.toml`,
then env (`SLOP_PROVIDER`, `SLOP_MODEL`, `SLOP_BASE_URL`), then CLI flags.
