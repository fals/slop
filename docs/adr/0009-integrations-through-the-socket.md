# ADR 0009: Integrations live outside the core, through the socket

Status: accepted

## Context
Agent harnesses grow plugin systems, extension APIs, tool registries and MCP clients.
Each one adds prompt tokens, code paths and ways for the model to pick the wrong tool.
slop's results come from staying small (ADR 0001, ADR 0008).

## Decision
The core is fixed: the loop, bash, hooks (ADR 0005), skills (ADR 0002) and one control
socket per session (ADR 0003). There is no plugin API, no in-process extension point
and no MCP client in the core.

An integration is a separate process that talks to a session:
- **socket** (asynchronous, any language): inject a message or a whole document into the
  conversation (`inject`), watch every event (`subscribe`), `interrupt`, `clear`,
  `compact`, switch `model`, drive nested agents. IDEs, chat bots, CI, schedulers,
  memory or retrieval systems, dashboards.
- **hooks** (synchronous, per step): allow, block or rewrite a command, add context
  before or after a step, keep the agent going at Stop.
- **skills**: knowledge the model reads on demand.
- **bash**: every tool, including MCP servers through a CLI client.

A feature request is answered in that order: can it be an external process on the
socket, a hook, a skill or a command? Only if none fits does the core change, and then
by a new socket op or event (amending ADR 0003), not by a plugin mechanism.

## Consequences
The prompt stays the same size whatever is integrated. Integrations can be written in
any language, crash without taking the session down, and are tested against the same
NDJSON protocol. The socket protocol is the public API: changes to it are compatible
(new ops and events, new fields) or need an ADR.
