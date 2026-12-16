# ADR 0005: Claude Code compatible hooks

Status: accepted

## Decision
Hooks are read from the same files and format as Claude Code:
`~/.claude/settings.json`, `<project>/.claude/settings.json`,
`<project>/.claude/settings.local.json` (plus `~/.config/slop/settings.json`).
Shape: `hooks.<Event>[] = { matcher?, hooks: [{type:"command", command, timeout?}] }`.

Events: SessionStart, UserPromptSubmit, PreToolUse, PostToolUse, Stop, SessionEnd,
PreCompact. (Notification is not emitted: slop has no permission prompts or idle notices.) The tool name is always `Bash`, `tool_input = {command, description}`.
Input JSON on stdin: `session_id, transcript_path, cwd, hook_event_name, ...` per event.
Matcher is a regex on tool name (empty / `*` = all).

Output semantics:
- exit 0: success; stdout JSON parsed if present. For SessionStart/UserPromptSubmit
  plain stdout and `hookSpecificOutput.additionalContext` are added as context.
- exit 2: blocking. PreToolUse: command not run, stderr fed to the model.
  UserPromptSubmit: prompt dropped, stderr shown. Stop: stderr fed to model, loop continues.
- JSON: `decision: "block"` + `reason`, `continue: false` + `stopReason`,
  `hookSpecificOutput.permissionDecision: "deny"|"allow"|"ask"` +
  `permissionDecisionReason`, `updatedInput.command` for PreToolUse.
- Other exit codes: non-blocking error, shown to user.
Env: `CLAUDE_PROJECT_DIR` set to the project root for compatibility.

## Consequences
Existing user hooks work unchanged.
