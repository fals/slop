# Philosophy

slop is a small, fixed core with everything else outside it.

| Part | What it is for |
|---|---|
| **bash** | The only tool. Files, tests, git, package managers, MCP servers (through a CLI client), other agents. |
| **skills** | Knowledge the model reads on demand (`SKILL.md`), costing nothing until used. |
| **hooks** | Synchronous policy at each step: allow, block or rewrite a command, add context, keep going at Stop. Claude Code compatible. |
| **control socket** | The integration API. One Unix socket per session; any process can inject messages or documents, watch every event, interrupt, switch model, drive nested agents. |

There is no plugin system, no extension API, no tool registry and no MCP client in
the core, and there will not be one. Each of those makes the prompt bigger and gives
the model more ways to choose wrong; slop's token and speed results come from not
having them ([benchmarks](benchmarks.md)). Design record: [ADR 0009](adr/0009-integrations-through-the-socket.md).

## Building an integration

An integration is a separate program, in any language, that talks to a session over
its socket ([protocol](control-socket.md)). It cannot slow the agent down, cannot
crash it, and does not add a single token to the prompt until it injects something.

Find the session: `slop ctl list`, or `$SLOP_SOCKET` inside it.

Inject a document into the conversation (it runs as the next user turn):

```sh
slop ctl <id> inject - < docs/api-guidelines.md
{ echo "Review this diff against our rules:"; git diff; } | slop ctl <id> inject -
```

Watch everything the agent does (one JSON event per line):

```sh
slop ctl <id> subscribe | jq -c 'select(.event == "command_start") | .command'
```

React to events: here, interrupt when the agent touches a protected path.

```sh
slop ctl <id> subscribe | jq --unbuffered -r 'select(.event == "command_start") | .command' |
  while read -r cmd; do
    case "$cmd" in *prod.env*) slop ctl <id> interrupt ;; esac
  done
```

From any language, the socket is newline-delimited JSON:

```python
import json, socket
s = socket.socket(socket.AF_UNIX); s.connect(sock_path)
s.sendall(json.dumps({"op": "inject", "text": "ticket #42 was updated: ..."}).encode() + b"\n")
print(s.makefile().readline())   # {"ok":true,"queued":true}
```

Ideas that fit this shape: an editor sending the open file and selection, a chat bot
relaying messages both ways, a CI job injecting failing test output, a memory or
retrieval service injecting relevant notes before each turn (or a `UserPromptSubmit`
hook doing it synchronously), a dashboard of token usage from `usage` events.

## Choosing where a feature goes

1. Can a program on the socket do it? Build it there.
2. Does it need to decide something at each step, synchronously? A hook.
3. Is it knowledge or a procedure? A skill.
4. Is it a tool? A command on `PATH`.
5. None of the above: propose a new socket op or event (an ADR), not a plugin.
