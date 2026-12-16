# Sessions

A session is one run of `slop`: one id, one transcript, one
[control socket](control-socket.md). The id is shown in the TUI status bar and by
`/status` and `slop ctl list`.

## Transcripts

Each session writes its transcript to:

```text
~/.local/share/slop/sessions/<session-id>.jsonl     # $XDG_DATA_HOME/slop/sessions/
```

One JSON object per line, `{"role":"user"|"assistant","content":"..."}`, exactly what
the model sees: your messages (with attached `@file` blocks and hook context),
the model's replies, and command results as user messages of the form:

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

Resuming starts a **new** session (new id, new transcript file) whose transcript
begins with a copy of the old one; the old file is not changed. `SessionStart` hooks
run with source `resume`. The model sees the full earlier conversation, and the TUI
shows it (a `resumed` event carries it to the TUI and to socket subscribers).

## Clear

`/clear` in the TUI or `slop ctl <id> clear` empties the transcript (the file too)
and runs `SessionStart` hooks with source `clear`.

## Compaction

Compaction replaces the transcript with a model-written handoff summary: the task and
constraints, decisions, files touched, current state and next steps. The transcript
then holds two messages, the summary and a short acknowledgement, and work goes on
from there.

- **Auto:** before each model call, when the transcript exceeds `compact_at_chars`
  characters (default 400000). See [Configuration](configuration.md).
- **Manual:** `/compact` in the TUI or `slop ctl <id> compact`.
- `PreCompact` hooks run first with `trigger` `manual` or `auto`; a block cancels a
  manual compaction only.
- The summary call sees each earlier message truncated to 8000 characters.
- The TUI shows `conversation compacted` and the summary.
