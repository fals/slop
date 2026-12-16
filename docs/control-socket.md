# Control socket

Every slop session, TUI or headless, listens on its own Unix socket. This page is
for anyone who wants to script a session or build an integration: it covers the
`slop ctl` client, nested agents and the wire protocol. The design record is
[ADR 0003](adr/0003-session-socket.md).

## Socket location

```text
$XDG_RUNTIME_DIR/slop/<session-id>.sock      # usually /run/user/$UID/slop/
/tmp/slop-$UID/<session-id>.sock             # when XDG_RUNTIME_DIR is unset
```

The directory has mode 0700 and the socket 0600, so only your user can connect. slop
refuses to use a socket directory owned by someone else or readable by others. The
socket is removed when the session ends.

Inside the session, every command gets `SLOP_SESSION_ID` and `SLOP_SOCKET`, so the
agent can drive its own session or others. The TUI status bar and `/status` show the
id and path.

## `slop ctl`

```text
slop ctl list
slop ctl <id|socket> status|interrupt|clear|compact|subscribe
slop ctl <id|socket> model <name>
slop ctl <id|socket> inject <text...|->
slop ctl <id|socket> raw '<json>'
```

The target is a session id (looked up in the socket directory) or, if it contains a
`/`, a socket path.

| Command | Effect | Prints |
|---|---|---|
| `list` | List live sessions; stale socket files are removed | `<id>  busy\|idle  <model>  <cwd>` per line |
| `status` | Session state | Pretty JSON: `id`, `cwd`, `model`, `busy`, `socket`, `parent`, `children` |
| `inject <text...>` | Queue a user message (words are joined with spaces); runs now if idle, after the current turn if busy | `{"ok":true,"queued":true}` |
| `inject -` | Same, with the text read from stdin | `{"ok":true,"queued":true}` |
| `interrupt` | Cancel the current model call or command | `{"ok":true}` |
| `clear` | Clear the conversation | `{"ok":true}` |
| `compact` | Compact the conversation | `{"ok":true}` |
| `model <name>` | Switch model | `{"ok":true}` |
| `subscribe` | Stream every event as JSON lines until the session ends or you press Ctrl+C | `{"ok":true}`, then events |
| `raw '<json>'` | Send one raw request line, print the reply | the reply |

`slop ctl` exits 1 when the session replies with `"ok": false` or has no socket
(the error then ends with `next: slop ctl list`), and 2 for a usage error, such as an
unknown op. `list` with no live session prints nothing on stdout and
`no live sessions` on stderr, so a script reading ids from stdout sees none.

## Examples

Inject a message into a running session:

```sh
slop ctl list
# 6760a1b2c3d4  busy  opus  /home/me/proj
slop ctl 6760a1b2c3d4 inject "also update the README when you are done"
git diff | slop ctl 6760a1b2c3d4 inject -
```

Stop the running command or model call:

```sh
slop ctl 6760a1b2c3d4 interrupt
```

Watch a session from another terminal:

```sh
slop ctl 6760a1b2c3d4 subscribe | jq -r 'select(.event=="command_start") | .command'
```

Switch model mid-session, or start over:

```sh
slop ctl 6760a1b2c3d4 model sonnet
slop ctl 6760a1b2c3d4 clear
```

## Nested agents

The agent can start a sub-agent from bash:

```bash
slop -p "write unit tests for src/parse.rs; report which cases fail"
```

- The child prints its final answer on stdout, which the parent reads as command
  output.
- The child sees the parent's `SLOP_SOCKET` and registers with it
  (`register_child`). The parent's TUI shows it as `● Agent(<task>)`,
  and `status` lists it under `children`; the child's `status` shows `parent`.
- The child has its own socket, so you can talk to it like any session:

```sh
slop ctl 6760a1b2c3d4 status          # children: [{"id":"6760a1c0beef","socket":"..."}]
slop ctl 6760a1c0beef subscribe       # watch the sub-agent
slop ctl 6760a1c0beef interrupt
```

A command blocks the parent's turn until it ends. In the TUI, the agent is told to run
longer sub-agents in the background and have the answer injected into its own session:

```bash
(echo '[sub-agent result: parser]'; slop -p "review src/parse.rs" 2>&1) |
  slop ctl "$SLOP_SOCKET" inject - >/dev/null 2>&1 &
```

The turn ends at once, so you can keep typing, and the answer arrives as a labelled
message. A headless parent exits when its turn ends, so it is not offered this.

## Protocol

The protocol is newline-delimited JSON. Send one request object per line. Each
request gets one reply line, and a connection can carry many requests. A request
line is limited to 1 MiB.

| Request | Reply |
|---|---|
| `{"op":"status"}` | `{"ok":true,"id":..,"cwd":..,"model":..,"busy":..,"socket":..,"parent":..,"children":[{"id":..,"socket":..}]}` |
| `{"op":"inject","text":"..."}` | `{"ok":true,"queued":true}` |
| `{"op":"interrupt"}` | `{"ok":true}` |
| `{"op":"clear"}` | `{"ok":true}` |
| `{"op":"compact"}` | `{"ok":true}` |
| `{"op":"model","model":"sonnet"}` | `{"ok":true}` |
| `{"op":"register_child","id":"...","socket":"...","task":"..."}` | `{"ok":true}` (used by nested agents, which keep the connection open) |
| `{"op":"child_done","success":true}` | `{"ok":true}` (on the connection that registered the child; closing it without this counts as a failure) |
| `{"op":"subscribe"}` | `{"ok":true}`, then one event per line until the session ends or you disconnect |

Errors: `{"ok":false,"error":"..."}` (bad JSON, missing `op`, unknown op, missing
field).

With `socat`:

```sh
echo '{"op":"status"}' | socat - UNIX-CONNECT:"$XDG_RUNTIME_DIR/slop/6760a1b2c3d4.sock"
```

### Events

Each event is an object with an `event` field:

| `event` | Fields |
|---|---|
| `session_started` | `id`, `socket`, `cwd`, `model` |
| `resumed` | `messages`: the earlier transcript (`role`, `content`), once, when resuming |
| `user_message` | `text` (typed, injected, or from `/skill`) |
| `turn_started` | |
| `assistant_delta` | `text` (streamed chunk) |
| `assistant_done` | `text` (full reply, cut after the first command) |
| `command_start` | `command` |
| `command_done` | `command`, `output`, `exit_code`, `truncated` |
| `hook` | `hook_event`, `text`, `blocking` |
| `info` | `text` (e.g. `interrupted`) |
| `error` | `text` |
| `usage` | `last`, `total`: each `{input, cache_write, cache_read, output, calls}` |
| `turn_done` | `final_text` (the last reply; empty on error or interrupt) |
| `child_registered` | `id`, `socket`, `task` |
| `child_done` | `id`, `ok` |
| `model_changed` | `model` |
| `cleared` | |
| `compacted` | `summary` |
| `session_ended` | |
