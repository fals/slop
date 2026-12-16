# Hooks

slop runs Claude Code hooks. This page is for anyone writing a hook or reusing one
from Claude Code: it lists the settings files, events, inputs and outputs.

The files, JSON shape, stdin input, exit codes and JSON output follow Claude Code,
so existing hooks work unchanged ([ADR 0005](adr/0005-hooks.md)). The only tool is
`Bash`, so tool hooks always see `tool_name: "Bash"`.

## Where hooks are read from

The `hooks` object of every one of these files is merged (missing or invalid files
are skipped):

1. `~/.claude/settings.json`
2. `~/.config/slop/settings.json` (`$XDG_CONFIG_HOME/slop/settings.json`)
3. `<project>/.claude/settings.json`
4. `<project>/.claude/settings.local.json`

`--bare` disables all hooks.

## Settings format

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          { "type": "command", "command": "~/.claude/hooks/guard.sh", "timeout": 30 }
        ]
      }
    ]
  }
}
```

- `matcher` is a regex matched against the whole target (anchored). Empty, `*` or
  absent matches everything. An invalid regex is compared as a plain string.
- Only `"type": "command"` hooks run; other types are ignored.
- `timeout` is in seconds, default 60. On timeout the hook's whole process group is
  killed and the hook counts as a non-blocking error.
- All matching hooks of an event run in parallel. The same command string runs once.
- Each command runs with `bash -c` in the session cwd, with `CLAUDE_PROJECT_DIR` set
  to the project directory and the input JSON on stdin.

## Events

| Event | When | Matcher target | Extra input fields |
|---|---|---|---|
| `SessionStart` | Session start, resume, `/clear`, after compaction | `source`: `startup`, `resume`, `clear`, `compact` | `source` |
| `UserPromptSubmit` | Before a user message enters the transcript | (none: always matches) | `prompt` |
| `PreToolUse` | Before each bash command | `Bash` | `tool_name`, `tool_input: {command, description}` |
| `PostToolUse` | After each bash command | `Bash` | `tool_name`, `tool_input`, `tool_response: {stdout, stderr, exit_code, interrupted}` |
| `Stop` | The model replied without a command (the turn would end) | (none) | `stop_hook_active` |
| `PreCompact` | Before compaction | `trigger`: `manual`, `auto` | `trigger`, `custom_instructions` |
| `SessionEnd` | Session shutdown | (none) | `reason: "exit"` |

Every input also has `session_id`, `transcript_path`, `cwd` and `hook_event_name`.

- `tool_response.stdout` holds stdout and stderr merged in the order they were
  written, truncated to `output_limit`, as the model sees them. `stderr` is always
  empty.
- `tool_input.description` is always empty: slop's only tool takes no description.
- Hook commands also get `SLOP_SESSION_ID` in the environment.

`Notification` and `SubagentStop` are not emitted: slop has no permission prompts or
idle notices.

## Output: exit codes

| Exit code | Meaning |
|---|---|
| 0 | Success. stdout is parsed as JSON if it starts with `{`. For `SessionStart` and `UserPromptSubmit`, plain stdout is added as context for the model. |
| 2 | Block. stderr is the reason (see the table below). |
| other | Non-blocking error: the command and its stderr are shown to the user; the session goes on. |

What a block does, per event:

| Event | Block (exit 2, `decision: "block"`, or `permissionDecision: "deny"`) |
|---|---|
| `PreToolUse` | The command is not run; the model gets `Command blocked by hook: <reason>` |
| `PostToolUse` | The reason is appended to the command's output for the model |
| `UserPromptSubmit` | The prompt is dropped; the reason is shown to the user |
| `Stop` | The reason is sent to the model as a user message and the loop goes on (`stop_hook_active` is then `true`) |
| `PreCompact` | A manual `/compact` is cancelled; auto-compaction still runs |
| `SessionStart`, `SessionEnd` | Nothing is blocked; the reason is shown to the user |

## Output: JSON

On exit 0, a JSON object on stdout may contain:

| Field | Effect |
|---|---|
| `decision: "block"` + `reason` | Block, as above |
| `continue: false` + `stopReason` | Ends the turn with `stopReason` as the reply. `PreToolUse`: the command is not run. `PostToolUse`: the command ran, its output is kept, no further model call. `UserPromptSubmit`: the prompt is dropped. `Stop`: wins over `decision: "block"`. |
| `systemMessage` | Shown to the user |
| `hookSpecificOutput.additionalContext` | Context for the model (see below) |
| `hookSpecificOutput.permissionDecision` | `"deny"` blocks, with the reason from `permissionDecisionReason`. `"allow"` runs the command. `"ask"` does not run it and tells the model why: slop has no permission prompt, so a command that needs a person's approval never runs. |
| `hookSpecificOutput.updatedInput.command` | `PreToolUse`: run this command instead |

Where context goes:

- `SessionStart`: held and prepended to the next user message as a
  `<system-reminder>` block.
- `UserPromptSubmit`: appended to the prompt as a `<system-reminder>` block.
- `PreToolUse`, `PostToolUse`: appended to the command's output.

Hook output that reaches the user shows in the TUI in magenta as `[Event] text`, and
with `-v` on stderr in headless mode.

## Examples

Block `rm -rf` (`~/.claude/hooks/no-rm-rf.sh`):

```bash
#!/usr/bin/env bash
cmd=$(jq -r '.tool_input.command')
if grep -qE 'rm\s+-[a-zA-Z]*r[a-zA-Z]*f|rm\s+-[a-zA-Z]*f[a-zA-Z]*r' <<<"$cmd"; then
  echo "rm -rf is not allowed here; delete files one by one" >&2
  exit 2
fi
```

```json
{ "hooks": { "PreToolUse": [ { "matcher": "Bash", "hooks": [
  { "type": "command", "command": "~/.claude/hooks/no-rm-rf.sh" } ] } ] } }
```

Do not let the agent stop while tests fail (`<project>/.claude/settings.json`):

```json
{ "hooks": { "Stop": [ { "hooks": [ { "type": "command", "timeout": 300,
  "command": "cargo test -q >/dev/null 2>&1 || { echo 'tests fail: fix them before finishing' >&2; exit 2; }" } ] } ] } }
```

Add the git status as context at start:

```json
{ "hooks": { "SessionStart": [ { "matcher": "startup|resume", "hooks": [
  { "type": "command", "command": "git status --short" } ] } ] } }
```

Rewrite a command with a `PreToolUse` hook that prints JSON:

```bash
#!/usr/bin/env bash
cmd=$(jq -r '.tool_input.command')
new=${cmd//npm /pnpm }
jq -n --arg c "$new" '{hookSpecificOutput: {hookEventName: "PreToolUse", updatedInput: {command: $c}}}'
```
