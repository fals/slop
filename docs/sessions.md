# Sessions

This page explains where slop stores a session, how to resume one, and what
compaction does.

A session is one run of `slop`. It has one id, one transcript and one
[control socket](control-socket.md). The TUI status bar, `/status` and
`slop ctl list` show the id.

## Transcripts

Each session writes its transcript to:

```text
~/.local/share/slop/sessions/<session-id>.jsonl     # $XDG_DATA_HOME/slop/sessions/
```

Each line is one JSON object, `{"role":"user"|"assistant","content":"..."}`. The
transcript is exactly what the model sees: your messages (with attached `@file`
blocks and hook context), the model's replies, and command results as user messages
of the form:

```text
<returncode>0</returncode>
<output>
...
</output>
```

Roles always alternate: consecutive messages of the same role are merged. Hooks get
the path as `transcript_path`.

Find recent sessions:

```sh
ls -t ~/.local/share/slop/sessions/ | head
```

## Resume

```sh
slop --continue            # or -c: the most recently modified transcript
slop --resume 6760a1b2c3d4 # a session by id
slop -c -p "now add the docs for it"
```

Resuming starts a new session, with a new id and a new transcript file that begins
with a copy of the old one. The old file is not changed. `SessionStart` hooks
run with source `resume`. The model sees the full earlier conversation. The TUI
shows it, and socket subscribers get it in a `resumed` event.

## Clear

`/clear` in the TUI or `slop ctl <id> clear` empties the transcript (the file too)
and runs `SessionStart` hooks with source `clear`.

## Compaction

Compaction replaces the transcript with a model-written handoff summary: the task and
constraints, decisions, files touched, current state and next steps. The transcript
then holds two messages, the summary and a short acknowledgement, and work goes on
from there.

- Automatic: before each model call, when the transcript exceeds `compact_at_chars`
  characters (default 400000). See [Configuration](configuration.md).
- Manual: `/compact` in the TUI or `slop ctl <id> compact`.
- `PreCompact` hooks run first with `trigger` `manual` or `auto`. A block cancels a
  manual compaction only.
- The summary call sees each earlier message truncated to 8000 characters.
- The TUI shows `conversation compacted` and the summary.
