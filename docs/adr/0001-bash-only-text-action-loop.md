# ADR 0001: Bash-only agent loop with text actions

Status: accepted

## Context
Harness-engineering results (mini-swe-agent, SWE-agent's agent-computer interface
work, ReAct) show a minimal loop whose only tool is a shell performs on par with
large tool suites, while being easier to reason about, test, and port across models.

## Decision
- The agent has exactly one capability: run a bash command.
- Actions are expressed in plain text: the model answers with at most one fenced
  ` ```bash ` block. No provider tool-calling API is used. This makes every backend
  (Anthropic, OpenAI-compatible, the official `claude` CLI) behave identically.
- Only the language `bash` marks a command. ` ```sh `, ` ```shell ` and other blocks are
  text: models write them as examples for the user, and slop used to run those.
- Loop: user turn -> model -> if a bash block exists, run it, append the observation
  as a user message, repeat; if no bash block, the turn ends and the text is the reply.
- Each command runs in a fresh `bash -c` with the session cwd (stateless, like
  mini-swe-agent). `cd` persistence is not provided; the prompt says so.
- Observations: exit code + combined stdout/stderr, truncated head+tail at a fixed
  budget, with a note telling the model how to see more (`head`, `sed -n`).
- Per-command timeout (default 120 s), process group killed on timeout/interrupt.
- A step cap per user turn (default 100) guards runaway loops.
- MCP is not built in. MCP tools are reachable from bash via any CLI client.

## Consequences
Small surface, uniform across models. Lost: parallel tool calls, structured edit tools;
editing is done with shell tools (`sed`, heredocs, `python3`, `patch`).
