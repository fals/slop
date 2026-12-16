# ADR 0003: One control socket per session

Status: accepted

## Decision
Each session listens on a Unix socket `$XDG_RUNTIME_DIR/slop/<session-id>.sock`
(fallback `/tmp/slop-$UID/`), mode 0600, directory 0700 (owner-only trust boundary).
Protocol: newline-delimited JSON, one request per line, replies/events as lines.

Requests:
- `{"op":"status"}` -> session id, cwd, model, busy, parent, children
- `{"op":"inject","text":"..."}` -> queue a user message (runs when idle)
- `{"op":"interrupt"}` -> cancel the current model call / command
- `{"op":"subscribe"}` -> stream every event (`{"event":...}`) until disconnect
- `{"op":"clear"}`, `{"op":"compact"}`, `{"op":"model","model":"..."}`
- `{"op":"register_child","id":"...","socket":"...","task":"..."}` -> used by nested agents,
  which keep the connection open and end with `{"op":"child_done","success":true}`. If it
  closes without that, the child was killed. The parent emits `child_done` either way.

Env exported to every bash command: `SLOP_SESSION_ID`, `SLOP_SOCKET`.
Nested agents: the model runs `slop -p "task"` from bash. The child sees
`SLOP_SOCKET` as its parent, registers itself, and streams its final answer to stdout.
An interactive parent runs longer sub-agents in the background and has the answer
injected into itself, labelled `[sub-agent result: ...]`, so its turn can end. The
prompt does not offer this to a headless parent, which exits with its turn.
Resuming a session emits `resumed` (the earlier transcript) after `session_started`.
`slop ctl <socket|id> <op> [text]` (and `raw <json>`) is the CLI client so humans and agents can drive any
session (`slop ctl list` lists live sockets).

## Consequences
Everything controllable from bash; no network exposure.
