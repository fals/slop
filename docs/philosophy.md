# Philosophy

This page explains what belongs in slop's core, what does not, and how to build an
integration outside it.

slop has a small, fixed core of four parts:

| Part | What it is for |
|---|---|
| bash | The only tool. Files, tests, git, package managers, other agents, and MCP servers through a command-line client. |
| [skills](skills.md) | Knowledge the model reads on demand. A skill costs one prompt line until it is used. |
| [hooks](hooks.md) | Policy, checked synchronously at each step: allow, block or rewrite a command, add context, or keep the turn going at `Stop`. Claude Code compatible. |
| [control socket](control-socket.md) | The integration API. One Unix socket per session. Any process can inject messages, watch every event, interrupt, or switch model. |

The core has no plugin system, extension API, tool registry or MCP client, and none
is planned. Each of them makes the prompt bigger and gives the model more ways to
choose wrong. slop's token results ([benchmarks](benchmarks.md)) come from leaving
them out. The design record is
[ADR 0009](adr/0009-integrations-through-the-socket.md).

## Built with slop

The first release was bootstrapped with Claude Code. Since then, slop is developed in
slop, and using it daily decides what gets fixed. The first two changes made this way:

- Waiting for a sub-agent blocked the conversation. Sub-agents now run in the
  background and report back over the [control socket](control-socket.md#nested-agents).
- Text in the TUI could not be selected. Dragging now [copies it](tui.md#keys).

## Building an integration

An integration is a separate program, in any language, that talks to a session over
its socket. Because it runs in its own process, it cannot crash the agent, and it
adds nothing to the prompt until it injects a message. The full protocol is in
[Control socket](control-socket.md).

Find the session: `slop ctl list`, or `$SLOP_SOCKET` inside it.

Inject a document into the conversation. It becomes the next user message:

```sh
slop ctl <id> inject - < docs/api-guidelines.md
{ echo "Review this diff against our rules:"; git diff; } | slop ctl <id> inject -
```

Watch every command the agent runs. `subscribe` prints one JSON event per line:

```sh
slop ctl <id> subscribe | jq -c 'select(.event == "command_start") | .command'
```

React to events. This interrupts the session when a command names a protected file.
Replace `<id>` with the session id:

```sh
slop ctl <id> subscribe | jq --unbuffered -r 'select(.event == "command_start") | .command' |
  while read -r cmd; do
    case "$cmd" in *prod.env*) slop ctl <id> interrupt ;; esac
  done
```

From any language, the socket speaks newline-delimited JSON. `sock_path` is the
session's socket path:

```python
import json, socket
s = socket.socket(socket.AF_UNIX); s.connect(sock_path)
s.sendall(json.dumps({"op": "inject", "text": "ticket #42 was updated: ..."}).encode() + b"\n")
print(s.makefile().readline())   # {"ok":true,"queued":true}
```

Programs that fit this model:

- an editor that sends the open file and the selection
- a chat bot that relays messages both ways
- a CI job that injects failing test output
- a memory or retrieval service that injects relevant notes
- a dashboard that reads token usage from `usage` events

## Choosing where a feature goes

1. Can a program on the socket do it? Build it there.
2. Must it decide something synchronously at each step? Write a hook.
3. Is it knowledge or a procedure? Write a skill.
4. Is it a tool? Make it a command on `PATH`.
5. None of these? Propose a new socket op or event in an ADR.
