# How it works

This page describes what slop does with a user message, for readers who want to
understand or debug its behaviour.

slop is a loop around one action: run a bash command. The model writes the command
as plain text, so every backend behaves the same
([ADR 0001](adr/0001-bash-only-text-action-loop.md)).

The terms used across these docs: a session is one run of `slop`. A turn starts with
a user message and ends with the model's final reply. A step is one model call and
the command it asks for.

[![How a turn flows from you through hooks to the claude process and back through bash](../assets/diagrams/flow-claude.svg)](../assets/diagrams/flow-claude.svg)

## The loop

For each user message:

1. `UserPromptSubmit` hooks run; the message enters the transcript.
2. The model gets the system prompt and the transcript and streams a reply.
3. If the reply has a ```` ```bash ```` block (also ```` ```sh ````, ```` ```shell ````):
   `PreToolUse` hooks run, then the command runs, then `PostToolUse` hooks. The
   result goes back as the next user message, and the loop repeats from 2.
4. If the reply has no command, `Stop` hooks run. Unless one blocks, the turn ends
   and that reply is the answer.

A turn that reaches `max_steps` model calls (default 100) ends with the error "step
limit reached".

```text
user: fix the failing test
assistant: Run the tests first.
           ```bash
           cargo test 2>&1 | tail -20
           ```
user:      <returncode>101</returncode>
           <output>
           ... assertion failed: parse("") ...
           </output>
assistant: ...
```

## One command per reply

The model must send exactly one bash block per reply. Without a tool-call API there
is nothing to stop a model after its command, and it tends to keep writing: it
imagines the output and issues more commands. So slop stops generation as soon as
the first complete command is in, and keeps the reply only up to there. HTTP backends drop the stream;
`claude-cli` sends Claude Code's stream-json interrupt, and the process survives
([ADR 0008](adr/0008-edit-command.md)).

If a reply still holds several blocks, only the first runs and the model is told so.

## Running commands

- Each command is a fresh `bash -c` in the session's working directory. No `cd`,
  export or other shell state survives between commands. The prompt says so, and
  the model chains with `&&`.
- stdin is `/dev/null`. The environment is described in
  [Configuration](configuration.md#environment-variables).
- stdout and stderr are merged in arrival order.
- A command may run for `command_timeout_secs` (default 120). On timeout or
  interrupt the whole process group is killed and the model is told why.
- Output over `output_limit` characters (default 20000) keeps the head and the tail
  with a note: `[... N chars omitted; use head/tail/sed -n/grep to see specific parts ...]`.

## Editing files

There are no edit tools. The system prompt asks the model to work in a few large
steps: one `python3 - <<'EOF'` script per change that applies every edit by exact
replacement (with an assert that the old text occurs once) and then runs the check:

````text
```bash
python3 - <<'EOF'
from pathlib import Path
import subprocess
p = Path("src/calc.py")
s = p.read_text()
old = "return a - b"
assert s.count(old) == 1, old
p.write_text(s.replace(old, "return a + b"))
print(subprocess.run(["python3", "-m", "pytest", "-q"], capture_output=True, text=True).stdout[-2000:])
EOF
```
````

New files are written with `cat > file <<'EOF'`. Existing files are never rewritten
whole. A custom `slop edit` command was tried and dropped: it did not make slop
faster and lowered the pass rate ([ADR 0008](adr/0008-edit-command.md)).

## Format errors

- Claude-style tool-call XML (`<invoke name="bash"><parameter name="command">...`,
  or a `command` / `bash` / `shell` / `cmd` / `script` parameter) is accepted and
  run like a bash block. Models trained on tool use write it out of habit, and
  rejecting it would cost another model call. Stray closing tags (`</parameter>`,
  `</invoke>`) at the end of a fenced command are stripped.
- Only `bash` blocks run. A block marked `sh` or `shell` is an example for you.
- A reply that looks like an attempted action but has nothing runnable (other
  tool-call syntax, a bash fence that never closes) gets one correction message:
  "Your reply contained no runnable command. Only bash runs here ...". If the next
  reply is the same, the turn ends.

## The system prompt

The system prompt has three parts:

- How to act: one block per reply, non-interactive commands, editing with Python
  scripts, terse replies, verify before claiming success.
- How to start sub-agents and use the control socket.
- The environment: working directory, project directory, OS, date, git branch.

Unless `--bare` is given, the [instruction files](configuration.md#instruction-files)
and the [skills](skills.md) list follow.

## Design decisions

| ADR | Topic |
|---|---|
| [0001](adr/0001-bash-only-text-action-loop.md) | Bash-only loop with text actions |
| [0002](adr/0002-skills.md) | Skills as files, progressive disclosure |
| [0003](adr/0003-session-socket.md) | One control socket per session |
| [0004](adr/0004-models.md) | Model backends |
| [0005](adr/0005-hooks.md) | Claude Code compatible hooks |
| [0006](adr/0006-tui.md) | TUI uses the terminal's own theme |
| [0007](adr/0007-testing.md) | Testing with [prova](https://github.com/fals/prova) and a PTY |
| [0008](adr/0008-edit-command.md) | How the agent edits files; stopping at the first command |
| [0009](adr/0009-integrations-through-the-socket.md) | Integrations go through the socket |
